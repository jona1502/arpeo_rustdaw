//! Offline Rendering für den Export (ADR 0054): der Plan des Plan Bauers in einer eigenen
//! Engine, mit Inserts, Reglerwerten und Master.
//!
//! Die Engine wird aufgebaut wie die laufende: ihre Master Stufe bleibt unberührt (0,8), die
//! Master Lautstärke der Oberfläche wirkt danach als Faktor, wie in der Brücke. Trägt der Plan
//! eine Master Lautstärke Lane, gilt nur sie.
//!
//! **Vorlauf.** `Play` blendet in der Engine [`rustdaw_engine::PLAN_FADE_FRAMES`] Frames ein.
//! Damit die Datei das nicht trägt, liegt der ganze Plan um `LEAD_IN` Frames später, der
//! Vorlauf wird verworfen. Ein Bereich mitten im Song (Schleife) wird vom Songanfang an
//! gerendert und vorn abgeschnitten, so stehen Effekte, Automation und lange Noten wie beim
//! Abspielen von vorn.
//!
//! **Stems.** Die Datei einer Spur trägt ihr Signal nach dem Fader, ohne ihren Ausgang und ihre
//! Sends: ein Bus trägt alles, was in ihn läuft. Dazu bleiben nur die Inhalte, die in die Spur
//! laufen, alles andere, was auf den Master ginge, geht in einen stummen Bus. Die Summe aller
//! Spuren, die auf den Master gehen, ist so der Mix, ohne Master Inserts.
//!
//! Trocken bleibt nur der eigene Inhalt der Spur, vor Inserts, Fader, Pan und Automation. Von
//! den Plugins spielen nur Instrumente. Ein weiterer Ausgang eines Instruments zählt zum Inhalt
//! der Spur, auf der er spielt.

use std::fmt;

use rustdaw_engine::{
    Command, CommandSender, Engine, INSERT_SLOTS, InsertTarget, PLAN_MIX_TRACKS, Plan, PlanTarget,
    PlanTrack, TempoTable, command_queue,
};
use rustdaw_io::AudioBuffer;
use rustdaw_model::{AssetId, Clip, ClipContent, Project, Slot, Track, TrackId};

use crate::clip_loader::Source;
use crate::freeze::{InsertSetting, MAX_TAIL_SECONDS};
use crate::plan_build::{AssetTiming, build_plan, is_frozen_midi, note_span};
use crate::plugin_rack::{Connected, OfflinePlugins, PluginRack};

/// Verworfene Frames vor dem Song, ein Vielfaches der Blockgröße, damit die Stücke der Engine
/// wie beim Abspielen liegen.
const LEAD_IN: usize = 512;
/// Blockgröße beim Rendern in Frames.
const BLOCK_FRAMES: usize = 512;
/// So lange Stille beendet den Ausklang, länger als die längste Pause zwischen zwei Echos.
const SILENCE_SECONDS: f32 = 2.5;
/// Ab diesem Betrag zählt ein Sample als hörbar (etwa -100 dBFS).
const AUDIBLE: f32 = 1e-5;
/// Ausblendung eines am Bereichsende abgeschnittenen Clips in Frames.
const CUT_FADE: u64 = 64;

/// Pegel einer trockenen Spur in der Engine. Der Begrenzer hinter dem Master fasst sie so erst
/// weit über 0 dBFS an, danach wird wieder angehoben.
const DRY_GAIN: f32 = 0.25;
/// Die feste Master Stufe der Engine.
const ENGINE_MASTER: f32 = 0.8;

/// Alles, was den Klang des Exports bestimmt.
#[derive(Clone, Copy)]
pub struct ExportJob<'a> {
    /// Das Projekt, wie die laufende Engine es bekommt (eingefrorene Spuren ersetzt).
    pub project: &'a Project,
    /// Dauer und Ticks der Audio Dateien.
    pub assets: &'a [AssetTiming],
    /// Abtastrate des Exports.
    pub sample_rate: u32,
    /// Belegte Insert Plätze je Spur mit Reglerwerten.
    pub inserts: &'a [(TrackId, Vec<InsertSetting>)],
    /// Belegte Insert Plätze des Masters.
    pub master_inserts: &'a [InsertSetting],
    /// Master Lautstärke der Oberfläche als linearer Faktor.
    pub master_gain: f32,
    /// Die Plugins des Projekts. Zum Rendern starten eigene Instanzen mit deren Zustand.
    pub rack: Option<&'a PluginRack>,
}

/// Welches Signal eine Stem Datei trägt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stem {
    /// Die Spur, Index im Projekt.
    pub track: usize,
    /// Trocken: nur der eigene Inhalt der Spur, vor Inserts, Fader und Pan. Ein Instrument bleibt.
    pub dry: bool,
}

/// Wie lang die Datei wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Length {
    /// Genau so viele Frames.
    Exact(usize),
    /// Bis die Effekte ausgeklungen sind, mindestens der Bereich, höchstens
    /// [`MAX_TAIL_SECONDS`] darüber hinaus.
    Tail,
}

/// Warum nichts gerendert wurde.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenderError {
    /// Abgebrochen.
    Cancelled,
    /// Fehlgeschlagen, mit Meldung.
    Failed(String),
}

impl fmt::Display for RenderError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("Abgebrochen"),
            Self::Failed(why) => f.write_str(why),
        }
    }
}

/// Liefert die Puffer der Audio Clips, im Speicher.
pub type Audio<'a> = dyn FnMut(AssetId) -> Option<Source> + 'a;

fn plan_of(job: &ExportJob, audio: &mut Audio) -> Plan {
    build_plan(1, job.sample_rate, job.project, job.assets, audio)
}

/// Der Bereich in Samples: der ganze Song (bis zum Ende des letzten Clips) oder die Schleife.
pub fn span(job: &ExportJob, loop_only: bool) -> Result<(u64, u64), RenderError> {
    // Die Grenzen hängen nicht an den Puffern.
    let plan = plan_of(job, &mut |_| None);
    let failed = |why: &str| RenderError::Failed(why.to_owned());
    if loop_only {
        plan.loop_range
            .filter(|(a, b)| a < b)
            .ok_or_else(|| failed("Es ist kein Loop Bereich gesetzt"))
    } else {
        plan.song_end
            .filter(|&end| end > 0)
            .map(|end| (0, end))
            .ok_or_else(|| failed("Der Song ist leer"))
    }
}

/// Welche Wege eine Suche geht.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Ways {
    /// Hinter dem Fader: Ausgänge und Sends.
    Faders,
    /// Dazu die weiteren Ausgänge von Plugins.
    Audio,
    /// Dazu die Sidechains, also alles, was den Klang am Ziel mitbestimmt.
    All,
}

/// Die Spuren, die Spur `i` direkt speist.
fn targets(plan: &Plan, i: usize, ways: Ways) -> impl Iterator<Item = usize> {
    let track = plan.tracks.get(i);
    let sends = track.into_iter().flat_map(|t| t.sends.iter().flatten());
    let taps = plan.taps.iter().filter(move |t| t.track == i);
    let keys = plan.keys.iter().filter(move |k| k.source == i);
    track
        .and_then(|t| t.output)
        .into_iter()
        .chain(sends.map(|s| s.target))
        .chain(taps.filter(move |_| ways != Ways::Faders).map(|t| t.target))
        .chain(keys.filter(move |_| ways == Ways::All).map(|k| k.track))
}

/// Ob das Signal der Spur `from` über `ways` bei `to` ankommt (oder sie ist).
fn reaches(plan: &Plan, from: usize, to: usize, ways: Ways) -> bool {
    let mut seen = vec![false; plan.tracks.len()];
    let mut open = vec![from];
    while let Some(i) = open.pop() {
        if i == to {
            return true;
        }
        match seen.get_mut(i) {
            Some(seen) if !*seen => *seen = true,
            _ => continue,
        }
        open.extend(targets(plan, i, ways));
    }
    false
}

/// Ob Spur `i` auf dem Weg eines Solos liegt, wie in der Engine: sie selbst, alles, wohin eine
/// Solo Spur ausgibt, und alles, was in eine Solo Spur läuft. Ohne Solo liegt jede Spur darauf.
/// Ein weiterer Ausgang eines Plugins zählt nur vorwärts.
fn on_solo_path(plan: &Plan) -> Vec<bool> {
    let solos: Vec<usize> = (0..plan.tracks.len())
        .filter(|&i| plan.tracks[i].solo)
        .collect();
    (0..plan.tracks.len())
        .map(|i| {
            solos.is_empty()
                || solos
                    .iter()
                    .any(|&s| reaches(plan, s, i, Ways::Audio) || reaches(plan, i, s, Ways::Faders))
        })
        .collect()
}

/// Ob Spur `i` im Mix zu hören ist. Eine Mute Lane zählt als hörbar.
fn audible(plan: &Plan) -> Vec<bool> {
    let path = on_solo_path(plan);
    (0..plan.tracks.len())
        .map(|i| unmuted(plan, i) && path[i])
        .collect()
}

/// Ob Spur `i` ohne Rücksicht auf ein Solo spielt. Eine Mute Lane zählt als hörbar.
fn unmuted(plan: &Plan, i: usize) -> bool {
    let mut lanes = plan.lanes.iter();
    !plan.tracks[i].mute || lanes.any(|l| l.target == PlanTarget::TrackMute(i))
}

/// Nimmt alles weg, was ab `end` beginnt, und schneidet dort ab, was darüber hinaus läuft.
fn truncate(plan: &mut Plan, end: u64) {
    plan.regions.retain(|r| r.start_sample < end);
    for r in &mut plan.regions {
        let len = end - r.start_sample;
        if r.len_samples > len {
            r.len_samples = len;
            if r.fade.out_len == 0 || r.fade.out_from >= len {
                r.fade.out_len = CUT_FADE.min(len);
                r.fade.out_from = len - r.fade.out_len;
            }
        }
    }
    plan.notes.retain(|n| !n.on || n.sample < end);
    for n in &mut plan.notes {
        n.sample = n.sample.min(end);
    }
}

/// Was eine Spur als Stem taugt.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StemInfo {
    /// Im Mix zu hören (Mute, Solo).
    pub audible: bool,
    /// Hat eigenen Inhalt, oder es läuft welcher hinein.
    pub content: bool,
    /// Hat eigenen Inhalt, geht also auch trocken.
    pub own: bool,
    /// Der Inhalt klingt im Song, so wie das gewählte Scratch Pad ihn spielt.
    pub in_song: bool,
    /// Der Inhalt klingt im Loop Bereich.
    pub in_loop: bool,
}

/// Ob im Platz ein Instrument steckt, das Noten spielt.
fn is_instrument(slot: Option<&Slot>) -> bool {
    slot.and_then(Slot::external).is_some_and(|p| p.instrument)
}

/// Welche Spuren zwischen den Samples `from` und `to` eigene Clips oder Noten spielen.
fn sounding(project: &Project, tempo: &TempoTable, (from, to): (u64, u64)) -> Vec<bool> {
    let meets = |start: u64, end: u64| start < to && end > from;
    let plays = |track: &Track, clip: &Clip| match &clip.content {
        ClipContent::Audio { .. } => meets(
            tempo.tick_to_sample(clip.start.0),
            tempo.tick_to_sample(clip.end().0),
        ),
        ClipContent::Midi { notes } => {
            let mut spans = notes.iter().filter_map(|n| note_span(tempo, clip, n));
            !is_frozen_midi(track) && spans.any(|(on, off, _)| meets(on, off))
        }
    };
    let tracks = project.tracks.iter();
    tracks
        .map(|t| t.clips.iter().any(|c| plays(t, c)))
        .collect()
}

/// Je Spur, was sie als Stem taugt, ohne Audio zu laden.
pub fn stem_infos(job: &ExportJob) -> Vec<StemInfo> {
    let plan = plan_of(job, &mut |_| None);
    let tracks = &job.project.tracks;
    let heard = audible(&plan);
    let clips: Vec<bool> = tracks.iter().map(|t| !t.clips.is_empty()).collect();
    let taps = |j: usize| plan.taps.iter().filter(move |t| t.track == j);
    // Ein Solo woanders leert keinen Bus, es macht ihn nur stumm. Ein weiterer Ausgang geht vor
    // Fader und Mute ab.
    let arrives = |j: usize, i: usize| {
        (unmuted(&plan, j) && reaches(&plan, j, i, Ways::Audio))
            || taps(j).any(|t| reaches(&plan, t.target, i, Ways::Audio))
    };
    let played = |i: usize| {
        let mut taps = plan.taps.iter().filter(|t| t.target == i);
        taps.any(|t| clips[t.track] && is_instrument(tracks[t.track].inserts.get(t.slot)))
    };
    let count = tracks.len().min(plan.tracks.len());
    // Ob in `i` etwas klingt, wenn `sources` eigene Clips spielen.
    let filled = |sources: &[bool], i: usize| {
        sources[i] || i < count && (0..count).any(|j| sources[j] && arrives(j, i))
    };
    let pad = crate::pad_plan::played(job.project);
    let song = match &pad {
        Some(pad) => sounding(&pad.project, &plan.tempo, (0, u64::MAX)),
        None => clips.clone(),
    };
    // Ein gewähltes Pad hat keine Schleife, dort zählt es selbst.
    let within = match plan.loop_range {
        Some(range) => sounding(job.project, &plan.tempo, range),
        None => song.clone(),
    };
    (0..tracks.len())
        .map(|i| StemInfo {
            audible: i < count && heard[i],
            content: filled(&clips, i),
            own: clips[i] || i < count && played(i),
            in_song: filled(&song, i),
            in_loop: filled(&within, i),
        })
        .collect()
}

/// Der stumme Bus für alles, was nicht in die Datei soll: ein neuer Platz, bei voller Belegung
/// eine unbeteiligte Spur.
fn add_sink(plan: &mut Plan, feeds: &[bool]) -> Result<usize, RenderError> {
    let count = plan.tracks.len();
    let sink = if count < PLAN_MIX_TRACKS {
        plan.tracks.push(PlanTrack::default());
        count
    } else {
        (0..PLAN_MIX_TRACKS)
            .find(|&i| !feeds[i])
            .ok_or_else(|| RenderError::Failed("Zu viele Spuren für Stems".to_owned()))?
    };
    plan.tracks[sink] = PlanTrack {
        gain: 0.0,
        ..PlanTrack::default()
    };
    plan.lanes.retain(|l| l.target.track() != Some(sink));
    Ok(sink)
}

/// Stellt den Plan so um, dass nur Spur `stem` nach ihrem Fader auf den Master geht (siehe
/// Moduldoku). Ist sie stumm oder abseits eines Solos, wurde sie ausdrücklich gewählt und klingt
/// trotzdem.
fn isolate(plan: &mut Plan, stem: usize) -> Result<(), RenderError> {
    let feeds: Vec<bool> = (0..plan.tracks.len())
        .map(|i| reaches(plan, i, stem, Ways::All))
        .collect();
    plan.regions.retain(|r| feeds[r.track]);
    plan.notes.retain(|n| feeds[n.track]);
    for (track, feeds) in plan.tracks.iter_mut().zip(&feeds) {
        if !feeds {
            track.inserts = None;
        }
    }
    // Solo vorab auflösen, sonst änderte das Umleiten den Solo Weg.
    if plan.tracks.iter().any(|t| t.solo) {
        let path = on_solo_path(plan);
        for (track, on) in plan.tracks.iter_mut().zip(&path) {
            track.solo = false;
            track.mute |= path[stem] && !on;
        }
        plan.lanes
            .retain(|l| !matches!(l.target, PlanTarget::TrackMute(i) if path[stem] && !path[i]));
    }
    plan.tracks[stem].mute = false;
    let sink = add_sink(plan, &feeds)?;
    for (i, track) in plan.tracks.iter_mut().enumerate() {
        if i == stem {
            track.output = None;
            track.sends = Default::default();
        } else if i != sink && track.output.is_none() {
            track.output = Some(sink);
        }
    }
    Ok(())
}

/// Stellt den Plan so um, dass nur der eigene Inhalt der Spur `stem` herauskommt, trocken (siehe
/// Moduldoku). `instrument` sagt je Spur und Platz, ob dort eines spielt, andere Effekte setzt
/// der Aufrufer nicht ein.
fn isolate_dry(
    plan: &mut Plan,
    stem: usize,
    instrument: &dyn Fn(usize, usize) -> bool,
) -> Result<(), RenderError> {
    let feeds: Vec<bool> = (0..plan.tracks.len())
        .map(|i| {
            let mut taps = plan
                .taps
                .iter()
                .filter(|t| (t.track, t.target) == (i, stem));
            i == stem || taps.any(|t| instrument(i, t.slot))
        })
        .collect();
    plan.regions.retain(|r| r.track == stem);
    plan.notes.retain(|n| feeds[n.track]);
    plan.keys.clear();
    plan.taps
        .retain(|t| feeds[t.track] && instrument(t.track, t.slot));
    plan.lanes.retain(|l| {
        matches!(l.target, PlanTarget::External { track, slot, .. }
            if feeds[track] && instrument(track, usize::from(slot)))
    });
    let sink = add_sink(plan, &feeds)?;
    for (i, track) in plan
        .tracks
        .iter_mut()
        .enumerate()
        .filter(|(i, _)| *i != sink)
    {
        *track = PlanTrack {
            gain: if i == stem { DRY_GAIN } else { 1.0 },
            inserts: track.inserts.filter(|_| feeds.get(i) == Some(&true)),
            output: (i != stem).then_some(sink),
            ..PlanTrack::default()
        };
    }
    Ok(())
}

/// Schiebt alles um `by` Frames nach hinten.
fn shift(plan: &mut Plan, by: u64) {
    for r in &mut plan.regions {
        r.start_sample = r.start_sample.saturating_add(by);
    }
    for n in &mut plan.notes {
        n.sample = n.sample.saturating_add(by);
    }
    for step in plan.guides.iter_mut().flat_map(|g| &mut g.steps) {
        step.at = step.at.saturating_add(by);
    }
    for lane in &mut plan.lanes {
        for p in &mut lane.points {
            p.sample = p.sample.saturating_add(by);
        }
    }
}

/// Schickt einen Befehl. Ist der Ring voll, holt ein leerer Block die Befehle ab.
fn push(tx: &mut CommandSender, engine: &mut Engine, cmd: Command) -> Result<(), RenderError> {
    if tx.send(cmd).is_ok() {
        return Ok(());
    }
    engine.render(&mut []);
    tx.send(cmd)
        .map_err(|_| RenderError::Failed("Befehlswarteschlange voll".to_owned()))
}

fn push_inserts(
    tx: &mut CommandSender,
    engine: &mut Engine,
    target: InsertTarget,
    inserts: &[InsertSetting],
    connected: impl Fn(usize) -> Connected,
    plugins: &mut OfflinePlugins<'_>,
) -> Result<(), RenderError> {
    for i in inserts.iter().filter(|i| i.slot < INSERT_SLOTS) {
        let slot = i.slot;
        if let Some(plugin) = &i.plugin {
            if let Some(fx) = plugins
                .start(plugin, i.bypass, connected(slot))
                .map_err(RenderError::Failed)?
            {
                engine.render(&mut []);
                tx.install_external(target, slot, fx)
                    .map_err(|_| RenderError::Failed("Befehlswarteschlange voll".to_owned()))?;
            }
            continue;
        }
        let kind = Some(i.kind);
        push(tx, engine, Command::SetInsertKind { target, slot, kind })?;
        for (param, &value) in i.values.iter().enumerate() {
            let param = param as u8;
            let cmd = Command::SetInsertParam {
                target,
                slot,
                param,
                value,
            };
            push(tx, engine, cmd)?;
        }
        let bypass = i.bypass;
        let cmd = Command::SetInsertBypass {
            target,
            slot,
            bypass,
        };
        push(tx, engine, cmd)?;
    }
    Ok(())
}

/// Rendert den Bereich. `stem` `None` ist der Mix.
/// `progress` bekommt Werte von 0 bis 1 und liefert `false`, um abzubrechen.
pub fn render(
    job: &ExportJob,
    stem: Option<Stem>,
    span: (u64, u64),
    length: Length,
    audio: &mut Audio,
    progress: &dyn Fn(f32) -> bool,
) -> Result<AudioBuffer, RenderError> {
    let (start, end) = span;
    let mut plan = plan_of(job, audio);
    truncate(&mut plan, end);
    plan.loop_range = None;
    plan.song_end = None;

    // Kette je Spur, wie ihr Index.
    let dry = stem.is_some_and(|s| s.dry);
    let plays = |i: &InsertSetting| i.plugin.as_ref().is_some_and(|p| p.reference.instrument);
    let chains: Vec<(usize, Vec<InsertSetting>)> = job
        .project
        .tracks
        .iter()
        .enumerate()
        .take(PLAN_MIX_TRACKS)
        .filter_map(|(i, t)| {
            let (_, set) = job.inserts.iter().find(|(id, _)| *id == t.id)?;
            let set: Vec<_> = set.iter().filter(|s| !dry || plays(s)).cloned().collect();
            (!set.is_empty()).then_some((i, set))
        })
        .collect();
    for &(i, _) in &chains {
        if let Some(track) = plan.tracks.get_mut(i) {
            track.inserts = Some(i);
        }
    }
    match stem {
        Some(stem) if stem.track >= plan.tracks.len() => {
            return Err(RenderError::Failed("Spur nicht gefunden".to_owned()));
        }
        Some(Stem { track, dry: true }) => isolate_dry(&mut plan, track, &|i, slot| {
            let mut chain = chains.iter().filter(|(c, _)| *c == i);
            chain.any(|(_, set)| set.iter().any(|s| s.slot == slot))
        })?,
        Some(Stem { track, .. }) => isolate(&mut plan, track)?,
        None => {}
    }
    let lane = plan
        .lanes
        .iter()
        .any(|l| l.target == PlanTarget::MasterVolume);
    let gain = if dry {
        // Pan Mitte teilt mit gleicher Leistung auf beide Seiten.
        1.0 / (DRY_GAIN * ENGINE_MASTER * std::f32::consts::FRAC_1_SQRT_2)
    } else if lane || !job.master_gain.is_finite() {
        1.0
    } else {
        job.master_gain.clamp(0.0, 2.0)
    };
    let used: Vec<bool> = (0..plan.tracks.len())
        .map(|i| plan.tracks[i].inserts.is_some())
        .collect();
    let (keys, taps) = (plan.keys.clone(), plan.taps.clone());
    shift(&mut plan, LEAD_IN as u64);

    let rate = job.sample_rate as f32;
    let (mut tx, rx) = command_queue(rate);
    let mut engine = Engine::new(rate, rx, Vec::new());
    tx.set_plan(Box::new(plan))
        .map_err(|_| RenderError::Failed("Plan Warteschlange voll".to_owned()))?;
    let mut plugins = OfflinePlugins::new(job.rack, job.sample_rate);
    for (i, set) in &chains {
        let i = *i;
        if used.get(i) == Some(&true) {
            push_inserts(
                &mut tx,
                &mut engine,
                InsertTarget::Plan(i),
                set,
                |slot| Connected {
                    side: keys.iter().any(|k| (k.track, k.slot) == (i, slot)),
                    outputs: taps.iter().any(|t| (t.track, t.slot) == (i, slot)),
                },
                &mut plugins,
            )?;
        }
    }
    if stem.is_none() {
        push_inserts(
            &mut tx,
            &mut engine,
            InsertTarget::Master,
            job.master_inserts,
            |_| Connected::default(),
            &mut plugins,
        )?;
    }
    push(&mut tx, &mut engine, Command::Play)?;
    // Erst Plan und Befehle übernehmen, sonst fehlt die Latenz ihrer Inserts und die Datei
    // beginnt mit einer Lücke (ADR 0055).
    engine.prepare();

    let body = usize::try_from(end.saturating_sub(start))
        .map_err(|_| RenderError::Failed("Der Bereich ist zu lang".to_owned()))?;
    let skip = LEAD_IN + engine.latency_samples() + start as usize;
    let (least, most) = match length {
        Length::Exact(n) => (n, n),
        Length::Tail => (body, body + MAX_TAIL_SECONDS * job.sample_rate as usize),
    };
    let silence = (SILENCE_SECONDS * rate) as usize;
    let mut left: Vec<f32> = Vec::with_capacity(least);
    let mut right: Vec<f32> = Vec::with_capacity(least);
    let mut block = vec![0.0f32; 2 * BLOCK_FRAMES];
    let mut rendered = 0usize;
    // Länge bis zum letzten hörbaren Frame.
    let mut heard = 0usize;
    while rendered < skip + most {
        let n = (skip + most - rendered).min(BLOCK_FRAMES);
        let slice = &mut block[..n * 2];
        engine.render(slice);
        for i in skip.saturating_sub(rendered)..n {
            let (l, r) = (slice[2 * i], slice[2 * i + 1]);
            left.push(l * gain);
            right.push(r * gain);
            if l.abs().max(r.abs()) > AUDIBLE {
                heard = left.len();
            }
        }
        rendered += n;
        if !progress((rendered as f32 / (skip + least).max(1) as f32).min(0.99)) {
            return Err(RenderError::Cancelled);
        }
        if length == Length::Tail && left.len() >= body && left.len() - body.max(heard) >= silence {
            break;
        }
    }
    plugins.check().map_err(RenderError::Failed)?;
    let keep = match length {
        Length::Exact(n) => n,
        Length::Tail => heard.max(body),
    };
    left.truncate(keep);
    right.truncate(keep);
    Ok(AudioBuffer {
        sample_rate: job.sample_rate,
        left,
        right,
    })
}

#[cfg(test)]
#[path = "render_tests.rs"]
mod tests;
