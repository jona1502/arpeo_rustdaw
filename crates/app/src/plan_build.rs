//! Plan Bauer (ADR 0019, Schritt 3 und 5): macht aus dem Projekt und den geladenen Quellen einen
//! [`Plan`] für die Engine.
//!
//! Reine Funktion ohne gpui und ohne `ui`, damit sie auch ohne das Feature `gui` getestet wird.
//! Die app ruft sie im Thread des Songs (`song_port`), nie im UI Thread und nie im Audio Thread.
//!
//! Umrechnung wie in ADR 0019 beschlossen:
//!
//! * Die Tempo Tabelle kommt aus der `TempoMap` des Projekts ([`TempoTable::from_bpm`]).
//! * Beginn und Länge eines Audio Clips laufen über diese Tabelle (Dauer auf der Zeitleiste).
//!   Beide Ränder werden gerundet wie bei `Seek` in der Engine, Gehörtes und Gesehenes stimmen
//!   also auf das Sample überein.
//! * Der `offset` ins Material wird wie bei der Wellenform in Sekunden ab Tick 0 gerechnet: als
//!   Anteil von `nominal_ticks` an der Dauer der Datei (ADR 0008, Nachtrag). Fehlt diese Angabe,
//!   gilt die Tempo Karte ab Tick 0.
//! * Kein Dehnen: das Material läuft in Originalgeschwindigkeit, der Bereich endet spätestens am
//!   Ende des Materials.
//! * Spuren in der Reihenfolge des Projekts, der Index im Plan ist der Index in
//!   `Project::tracks`. Der Ausgang einer Spur (`Track::output`) wird zum Index ihres Busses im
//!   Plan, ein Ausgang, den `Project::check_output` ablehnt, geht auf den Master.
//! * Sends (`Track::sends`) werden zu `PlanTrack::sends`, Platz für Platz ([`plan_sends`]): nur
//!   von Audio und MIDI Spuren, nur auf Bus Spuren, die es gibt (nie auf die Spur selbst). Alles
//!   andere fällt weg. Ein stummer Send bleibt mit Pegel 0 im Plan, so ist Mute ein Live Wert.
//!   Das Panorama des Sends ist in der Engine eine Balance (ADR 0046), ebenfalls ein Live Wert.
//! * Der Klang des eingebauten Instruments (`Track::instrument`) geht als fertige Parameter mit
//!   ([`plan_instrument`]) und ist ein Live Wert.
//! * Automation Lanes (`Track::lanes`, `Project::master_lanes`) für Pegel, Pan, Mute, Sends,
//!   Master und Insert Parameter werden zu `Plan::lanes`, siehe [`crate::plan_lanes`].
//! * Quellen, die noch laden oder gescheitert sind, fehlen im Plan. Sobald der Lader eine neue
//!   Generation meldet, baut die app den Plan neu.
//! * MIDI Clips (Schritt 6) werden zu Noten Ereignissen: Beginn des Clips plus Tick der Note,
//!   Ein und Aus über dieselbe Tempo Tabelle. Noten werden am Clip Ende abgeschnitten, eine Note
//!   ab dem Ende oder ohne Länge fällt weg. `offset` wirkt wie in Piano Roll und Ghost Notes
//!   nicht, gehört wird, was gezeigt wird. Der Anschlag wird `velocity / 127`.
//! * Das Songende ist das Ende des letzten Clips über alle Spuren (Audio und MIDI), über
//!   dieselbe Tempo Tabelle in Samples. Clips, deren Quelle noch lädt, zählen mit, das Ende
//!   stimmt also mit der Zeitleiste überein. Ohne Clips gibt es kein Songende.

use std::time::Instant;

use crate::clip_loader::Source;
use crate::play_heads::{HeadPlan, PlayHeads};
use rustdaw_dsp::synth_table::synth_params;
use rustdaw_engine::{
    AudioRegion, FadeShape, Guide, MAX_SENDS, NoteEvent, Plan, PlanInstrument, PlanKey, PlanSend,
    PlanTap, PlanTrack, RegionFade, TempoTable,
};
use rustdaw_model::{
    AssetId, Clip, ClipContent, InstrumentKind, Note, PPQ, Project, Tick, Track, TrackKind,
};

/// Was der Plan Bauer über eine Audio Datei wissen muss, aus der `AssetTable` der Oberfläche.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AssetTiming {
    /// Kennung im Projekt.
    pub id: AssetId,
    /// Dauer der Datei in Sekunden.
    pub duration_seconds: f64,
    /// Länge in Ticks bei der Tempo Karte des Imports, ab Tick 0 gerechnet.
    pub nominal_ticks: Tick,
}

/// Vergibt Plan Kennungen: ab 1, steigend. 0 heißt in der Engine "kein Plan" und wird auch nach
/// einem Überlauf nie vergeben.
#[derive(Clone, Copy, Debug, Default)]
pub struct PlanIds {
    last: u32,
}

impl PlanIds {
    /// Zähler vor der ersten Kennung.
    pub fn new() -> Self {
        Self::default()
    }

    /// Die nächste Kennung.
    pub fn next_id(&mut self) -> u32 {
        self.last = self.last.checked_add(1).unwrap_or(1);
        self.last
    }
}

/// Baut den Plan `id` für die Engine Rate `sample_rate`.
///
/// `assets` liefert Dauer und `nominal_ticks` je Quelle (für den Offset), `audio` den geladenen
/// Puffer, `None` für Quellen, die noch nicht bereit sind. Der Plan ist noch nicht normalisiert,
/// das tut `CommandSender::set_plan`.
pub fn build_plan(
    id: u32,
    sample_rate: u32,
    project: &Project,
    assets: &[AssetTiming],
    audio: impl FnMut(AssetId) -> Option<Source>,
) -> Plan {
    let mut heads = PlayHeads::default();
    let heads = heads.begin(None, Instant::now());
    build_live_plan(id, sample_rate, project, assets, audio, heads)
}

/// Wie [`build_plan`] für eine Engine, die gerade spielt: verschobene Ströme bekommen mit `heads`
/// ein Stück ihrer Datei ab der Spielposition mit (siehe [`crate::play_heads`]).
pub fn build_live_plan(
    id: u32,
    sample_rate: u32,
    project: &Project,
    assets: &[AssetTiming],
    mut audio: impl FnMut(AssetId) -> Option<Source>,
    mut heads: HeadPlan<'_>,
) -> Plan {
    // Ein gewähltes Scratch Pad spielt seine Abschnitte statt der Zeitleiste (ADR 0039).
    let played = crate::pad_plan::played(project);
    let project = played.as_ref().map_or(project, |p| &p.project);
    let mut plan = Plan::new(id, sample_rate);
    plan.tempo = tempo_table(sample_rate, project);
    plan.tracks = project
        .tracks
        .iter()
        .map(|t| PlanTrack {
            gain: db_to_gain(t.volume_db),
            pan: t.pan,
            mute: t.mute,
            solo: t.solo,
            // Die Kette vergibt die Brücke je `TrackId` (`insert_sync`).
            inserts: None,
            output: plan_output(project, t),
            sends: plan_sends(project, t),
            instrument: plan_instrument(t),
        })
        .collect();
    (plan.keys, plan.taps) = plan_cables(project);
    // Automation Lanes für Pegel und Pan (ADR 0040), eigenes Modul.
    let lanes = crate::plan_lanes::build(project, &plan.tempo);
    if lanes.dropped > 0 {
        eprintln!(
            "arpeo: {} Automation Lanes über der Grenze von {} fehlen im Plan",
            lanes.dropped,
            rustdaw_engine::PLAN_MAX_LANES
        );
    }
    plan.lanes = lanes.lanes;
    plan.loop_range = project.loop_range.map(|(a, b)| {
        (
            plan.tempo.tick_to_sample(a.0),
            plan.tempo.tick_to_sample(b.0),
        )
    });
    for (index, track) in project.tracks.iter().enumerate() {
        for clip in &track.clips {
            let (asset, gain_db, fades) = match &clip.content {
                ClipContent::Audio {
                    asset,
                    gain_db,
                    fades,
                    ..
                } => (*asset, *gain_db, *fades),
                ClipContent::Midi { notes } => {
                    if !is_frozen_midi(track) {
                        push_notes(&mut plan, index, clip, notes);
                    }
                    continue;
                }
            };
            let Some(source) = audio(asset) else {
                continue;
            };
            let timing = assets.iter().find(|a| a.id == asset);
            let start = plan.tempo.tick_to_sample(clip.start.0);
            let end = plan.tempo.tick_to_sample(clip.end().0);
            let offset =
                seconds_to_samples(offset_seconds(project, timing, clip.offset), sample_rate);
            let material = source.len().saturating_sub(offset);
            let len = end.saturating_sub(start).min(material);
            if len == 0 {
                continue;
            }
            // Gestreamte Bereiche in der Schleife bekommen den Kopf am Schleifenanfang im
            // Speicher (ADR 0031), damit der Wechsel sofort klingt.
            let head = plan
                .loop_range
                .and_then(|lp| head_span(sample_rate, (start, len, offset), lp))
                .and_then(|(from, n)| source.read_head(from, n).map(|(l, r)| (from, l, r)));
            let now = match &source {
                Source::Memory(_) => None,
                Source::Stream(_) => {
                    heads.span(&plan.tempo, sample_rate, asset, (start, len, offset))
                }
            };
            let now = now.and_then(|(from, n)| {
                let (l, r) = heads.read(|| source.read_head(from, n))?;
                Some((from, l, r))
            });
            // Ein Strom wird je Bereich geöffnet und sucht gleich auf den Offset.
            let Some((source, mut cell)) = source.open(offset) else {
                continue;
            };
            if let Some(cell) = cell.as_mut() {
                for (from, l, r) in head.into_iter().chain(now) {
                    cell.set_head(from, l, r);
                }
            }
            plan.streams.extend(cell);
            plan.regions.push(AudioRegion {
                stream_slot: None,
                fade: region_fade(&plan.tempo, clip, fades, start, end),
                start_sample: start,
                len_samples: len,
                source_offset_samples: offset,
                gain: db_to_gain(gain_db),
                track: index,
                audio: source,
            });
        }
    }
    plan.guides = guides(project, sample_rate, &plan.tempo);
    plan.song_end = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .map(|c| c.end())
        .max()
        .map(|end| plan.tempo.tick_to_sample(end.0));
    if let Some(played) = &played {
        // Auch die Stille am Ende gehört zum Pad.
        plan.song_end =
            (played.length > Tick::ZERO).then(|| plan.tempo.tick_to_sample(played.length.0));
    }
    plan
}

/// Länge des Schleifen Kopfes in Millisekunden (ADR 0031).
pub const LOOP_HEAD_MS: u64 = 250;

/// Frames der Quelle, die der Schleifen Kopf eines Bereichs abdeckt: `(Frame der Quelle, Länge)`.
/// `region` ist Beginn, Länge und Offset der Quelle des Bereichs in Samples, `lp` die Schleife.
/// Der Kopf beginnt, wo der Bereich nach dem Wechsel zuerst klingt (Schleifenanfang oder
/// Bereichsbeginn dahinter) und endet nach [`LOOP_HEAD_MS`], spätestens am Ende des Bereichs.
/// `None`, wenn der Bereich die Schleife nicht trifft.
fn head_span(
    rate: u32,
    (start, len, offset): (u64, u64, u64),
    (loop_start, loop_end): (u64, u64),
) -> Option<(u64, usize)> {
    let end = start.saturating_add(len);
    if loop_start >= loop_end || start >= loop_end || end <= loop_start {
        return None;
    }
    let first = start.max(loop_start);
    let n = (u64::from(rate) * LOOP_HEAD_MS / 1000)
        .min(end - first)
        .min(loop_end - first);
    (n > 0).then(|| (offset + (first - start), n as usize))
}

/// Blenden eines Clips in Samples relativ zum Bereichsbeginn. Beide Blendenden laufen über die
/// Tempo Tabelle (wie Beginn und Ende des Clips). Die Ausblendung hängt am Ende des Clips, nicht
/// am Ende des Materials, und die Summe bleibt in der Clip Länge.
fn region_fade(
    tempo: &TempoTable,
    clip: &Clip,
    fades: rustdaw_model::Fades,
    start: u64,
    end: u64,
) -> RegionFade {
    let fades = fades.clamped(clip.length);
    let shape = match fades.curve {
        rustdaw_model::FadeCurve::Linear => FadeShape::Linear,
        rustdaw_model::FadeCurve::EqualPower => FadeShape::EqualPower,
    };
    let in_end = tempo.tick_to_sample(clip.start.0.saturating_add(fades.fade_in.0));
    let out_start = tempo.tick_to_sample(clip.end().0.saturating_sub(fades.fade_out.0));
    RegionFade {
        in_len: in_end.saturating_sub(start),
        out_len: end.saturating_sub(out_start),
        out_from: out_start.saturating_sub(start),
        shape,
    }
}

/// Klang des eingebauten Instruments (ADR 0077), `None` für die Vorgabe. Nur MIDI Spuren haben eines.
pub fn plan_instrument(track: &Track) -> Option<PlanInstrument> {
    let instrument = track.instrument.as_ref()?;
    if track.kind != TrackKind::Midi {
        return None;
    }
    match instrument.kind {
        InstrumentKind::Synth => Some(PlanInstrument::Synth(synth_params(&instrument.values))),
        InstrumentKind::Unknown => None,
    }
}

/// Index der Plan Spur, in deren Bus die Spur ausgibt. `None` (Master), wenn das Modell den
/// Ausgang ablehnen würde (kein Bus, die Spur selbst, ein Kreis, ein verschwundenes Ziel).
fn plan_output(project: &Project, track: &Track) -> Option<usize> {
    let target = track.output?;
    project.check_output(track.id, Some(target)).ok()?;
    project.tracks.iter().position(|t| t.id == target)
}

/// Die Kabel aller Plugins auf Spuren, die wirken ([`Project::active_cables`]).
pub fn plan_cables(project: &Project) -> (Vec<PlanKey>, Vec<PlanTap>) {
    let index = |id| project.tracks.iter().position(|t| t.id == id);
    let (mut keys, mut taps) = (Vec::new(), Vec::new());
    for (track, t) in project.tracks.iter().enumerate() {
        for (slot, cables) in project.active_cables(t) {
            keys.extend(cables.sidechain.and_then(index).map(|source| PlanKey {
                track,
                slot,
                source,
            }));
            taps.extend(cables.targets().filter_map(|(output, id)| {
                Some(PlanTap {
                    track,
                    slot,
                    output,
                    target: index(id)?,
                })
            }));
        }
    }
    (keys, taps)
}

/// Die Sends der Spur als Plan Sends, Platz wie im Modell. Nur Audio und MIDI Spuren senden, nur
/// auf eine andere Spur der Art Bus. Ein Bus sendet nie (so kann kein Send einen Kreis schließen,
/// `Plan::normalize` prüft es trotzdem). Der Pegel ist 0 für einen stummen Send.
pub fn plan_sends(project: &Project, track: &Track) -> [Option<PlanSend>; MAX_SENDS] {
    let mut out = [None; MAX_SENDS];
    if track.kind == TrackKind::Bus {
        return out;
    }
    for (slot, send) in out.iter_mut().zip(&track.sends) {
        let Some(target) = send.target.filter(|&t| t != track.id) else {
            continue;
        };
        let Some(index) = project
            .tracks
            .iter()
            .position(|t| t.id == target && t.kind == TrackKind::Bus)
        else {
            continue;
        };
        *slot = Some(PlanSend {
            target: index,
            level: if send.mute {
                0.0
            } else {
                db_to_gain(send.level_db)
            },
            pre_fader: send.pre_fader,
            pan: send.pan,
        });
    }
    out
}

/// Ob die MIDI Spur eingefroren ist: dann klingt ihre Datei, und die Noten geben nur noch die
/// Melodie für andere vor (`rustdaw_ui::song::freeze::apply`).
fn is_frozen_midi(track: &Track) -> bool {
    let audio = |c: &Clip| matches!(c.content, ClipContent::Audio { .. });
    track.kind == TrackKind::Midi && track.clips.iter().any(audio)
}

/// Die Noten jeder MIDI Spur als Leitmelodie (ADR 0075), auch wenn die Spur stumm ist.
pub fn guides(project: &Project, sample_rate: u32, tempo: &TempoTable) -> Vec<Guide> {
    let midi = |t: &&Track| t.kind == TrackKind::Midi;
    (project.tracks.iter().filter(midi))
        .map(|t| {
            let mut notes = Vec::new();
            for clip in &t.clips {
                if let ClipContent::Midi { notes: list } = &clip.content {
                    let spans = list.iter().filter_map(|n| note_span(tempo, clip, n));
                    notes.extend(spans);
                }
            }
            Guide::new(t.id.0, sample_rate, notes)
        })
        .collect()
}

/// Beginn und Ende einer Note in Samples samt Tonhöhe, am Clip Ende abgeschnitten.
fn note_span(tempo: &TempoTable, clip: &Clip, n: &Note) -> Option<(u64, u64, u8)> {
    if n.start >= clip.length {
        return None;
    }
    let end = n.start.saturating_add(n.length).min(clip.length);
    let at = |t: Tick| tempo.tick_to_sample(clip.start.saturating_add(t).0);
    (end > n.start).then(|| (at(n.start), at(end), n.pitch))
}

/// Hängt Ein und Aus jeder Note von `clip` an, am Clip Ende abgeschnitten.
fn push_notes(plan: &mut Plan, track: usize, clip: &Clip, notes: &[Note]) {
    for n in notes {
        let Some((on, off, _)) = note_span(&plan.tempo, clip, n) else {
            continue;
        };
        let velocity = (f32::from(n.velocity) / 127.0).min(1.0);
        plan.notes.push(NoteEvent {
            sample: on,
            on: true,
            pitch: n.pitch,
            velocity,
            track,
        });
        plan.notes.push(NoteEvent {
            sample: off,
            on: false,
            pitch: n.pitch,
            velocity: 0.0,
            track,
        });
    }
}

/// Tempo Tabelle aus allen Tempo Punkten des Projekts.
fn tempo_table(sample_rate: u32, project: &Project) -> TempoTable {
    // Rampen werden in konstante Stücke zerlegt (ADR 0041, Schritt 4).
    let changes = crate::tempo_ramp::tempo_changes(&project.tempo_map, PPQ);
    TempoTable::from_bpm(sample_rate, u32::try_from(PPQ).unwrap_or(960), &changes)
}

/// Wie weit der Clip in sein Material hineinreicht, in Sekunden.
fn offset_seconds(project: &Project, timing: Option<&AssetTiming>, offset: Tick) -> f64 {
    if offset == Tick::ZERO {
        return 0.0;
    }
    match timing {
        Some(t)
            if t.nominal_ticks.0 > 0
                && t.duration_seconds.is_finite()
                && t.duration_seconds > 0.0 =>
        {
            offset.0 as f64 / t.nominal_ticks.0 as f64 * t.duration_seconds
        }
        _ => project.tempo_map.tick_to_seconds(offset),
    }
}

/// Sekunden in Samples, gerundet. Negativ und NaN ergeben 0, zu groß sättigt.
fn seconds_to_samples(seconds: f64, sample_rate: u32) -> u64 {
    // `as` sättigt und macht aus NaN 0.
    (seconds * f64::from(sample_rate)).round().max(0.0) as u64
}

/// Dezibel in lineare Verstärkung. Nicht endliche Werte bereinigt `Plan::normalize`.
fn db_to_gain(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use rustdaw_engine::{AudioRegion, ClipAudio, NoteEvent};
    use rustdaw_model::{Clip, ClipContent, Note, Rgb, Track, TrackKind};
    use std::sync::Arc;

    const SR: u32 = 48_000;

    /// Audio mit `frames` Frames, links und rechts verschieden.
    fn audio(frames: usize) -> Arc<ClipAudio> {
        Arc::new(ClipAudio::new(
            (0..frames).map(|i| (i % 97) as f32 * 0.001).collect(),
            (0..frames).map(|i| -((i % 89) as f32) * 0.001).collect(),
        ))
    }

    /// Projekt mit `bpm` bei Tick 0 und einer leeren Audio Spur.
    pub(crate) fn project(bpm: f64) -> Project {
        let mut p = Project::new("t");
        p.tempo_map.set_tempo(Tick::ZERO, bpm);
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "a", Rgb(1, 2, 3), TrackKind::Audio));
        p
    }

    /// Legt einen Audio Clip auf Spur `track`.
    pub(crate) fn add_clip(
        p: &mut Project,
        track: usize,
        asset: u32,
        (start, length, offset): (u64, u64, u64),
        gain_db: f32,
    ) {
        let id = p.next_clip_id();
        p.tracks[track].clips.push(Clip {
            comp_of: None,
            id,
            start: Tick(start),
            length: Tick(length),
            offset: Tick(offset),
            name: "c".into(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(asset),
                gain_db,
                fades: rustdaw_model::Fades::NONE,
            },
        });
    }

    /// Legt einen MIDI Clip auf Spur `track`, Noten als `(start, länge, tonhöhe, anschlag)` in
    /// Ticks relativ zum Clip.
    pub(crate) fn add_midi_clip(
        p: &mut Project,
        track: usize,
        (start, length, offset): (u64, u64, u64),
        notes: &[(u64, u64, u8, u8)],
    ) {
        let id = p.next_clip_id();
        p.tracks[track].clips.push(Clip {
            comp_of: None,
            id,
            start: Tick(start),
            length: Tick(length),
            offset: Tick(offset),
            name: "m".into(),
            color: None,
            content: ClipContent::Midi {
                notes: notes
                    .iter()
                    .map(|&(start, length, pitch, velocity)| Note {
                        start: Tick(start),
                        length: Tick(length),
                        pitch,
                        velocity,
                    })
                    .collect(),
            },
        });
    }

    /// Noten des Plans als `(sample, ein, tonhöhe, spur)`, nach Sample und Tonhöhe sortiert.
    fn events(plan: &Plan) -> Vec<(u64, bool, u8, usize)> {
        let mut v: Vec<_> = plan
            .notes
            .iter()
            .map(|n| (n.sample, n.on, n.pitch, n.track))
            .collect();
        v.sort_by_key(|&(s, on, pitch, _)| (s, on, pitch));
        v
    }

    /// Plan mit einer Quelle `frames` lang für jede Kennung.
    fn plan_with(p: &Project, assets: &[AssetTiming], frames: usize) -> Plan {
        let a = audio(frames);
        build_plan(1, SR, p, assets, |_| Some(Source::Memory(Arc::clone(&a))))
    }

    fn one_region(plan: &Plan) -> &AudioRegion {
        assert_eq!(plan.regions.len(), 1, "{:?}", plan.regions);
        &plan.regions[0]
    }

    #[test]
    fn start_and_length_follow_the_tempo_at_120_bpm() {
        let mut p = project(120.0);
        // 960 Ticks sind bei 120 BPM eine halbe Sekunde.
        add_clip(&mut p, 0, 1, (960, 1920, 0), 0.0);
        let plan = plan_with(&p, &[], 96_000);
        let r = one_region(&plan);
        assert_eq!(plan.id, 1);
        assert_eq!(plan.sample_rate, SR);
        assert_eq!(r.start_sample, 24_000);
        assert_eq!(r.len_samples, 48_000);
        assert_eq!(r.source_offset_samples, 0);
        assert_eq!(r.track, 0);
        assert!((r.gain - 1.0).abs() < 1e-6);
    }

    #[test]
    fn fades_become_samples_relative_to_the_region_and_the_clip_end() {
        let mut p = project(120.0);
        // 960 Ticks = 24000 Samples bei 120 BPM. Clip 1920 Ticks lang.
        add_clip(&mut p, 0, 1, (960, 1920, 0), 0.0);
        p.tracks[0].clips[0].content = ClipContent::Audio {
            warp: None,
            asset: AssetId(1),
            gain_db: 0.0,
            fades: rustdaw_model::Fades {
                fade_in: Tick(96),
                fade_out: Tick(480),
                curve: rustdaw_model::FadeCurve::EqualPower,
            },
        };
        let plan = plan_with(&p, &[], 96_000);
        let f = one_region(&plan).fade;
        assert_eq!(f.in_len, 2400);
        assert_eq!(f.out_len, 12_000);
        assert_eq!(f.out_from, 48_000 - 12_000);
        assert_eq!(f.shape, rustdaw_engine::FadeShape::EqualPower);
    }

    #[test]
    fn a_clip_without_fades_has_no_region_fade() {
        let mut p = project(120.0);
        add_clip(&mut p, 0, 1, (0, 1920, 0), 0.0);
        let plan = plan_with(&p, &[], 96_000);
        assert!(one_region(&plan).fade.is_none());
    }

    #[test]
    fn start_and_length_follow_the_tempo_at_90_bpm() {
        let mut p = project(90.0);
        // Ein Viertel dauert bei 90 BPM 2/3 Sekunden, 32000 Samples.
        add_clip(&mut p, 0, 1, (960, 960, 0), 0.0);
        let plan = plan_with(&p, &[], 96_000);
        let r = one_region(&plan);
        assert_eq!(r.start_sample, 32_000);
        assert_eq!(r.len_samples, 32_000);
    }

    #[test]
    fn a_tempo_change_moves_later_clips_but_does_not_stretch_them() {
        let mut p = project(120.0);
        p.tempo_map.set_tempo(Tick(1_920), 60.0);
        // 1920 Ticks bei 120 BPM (1 s) und 960 Ticks bei 60 BPM (1 s).
        add_clip(&mut p, 0, 1, (2_880, 960, 0), 0.0);
        let plan = plan_with(&p, &[], 96_000);
        let r = one_region(&plan);
        assert_eq!(r.start_sample, 96_000);
        assert_eq!(r.len_samples, 48_000);
        assert_eq!(plan.tempo.segments().len(), 2);
        assert_eq!(plan.tempo.tick_to_sample(1_920), 48_000);
    }

    #[test]
    fn the_offset_is_the_share_of_nominal_ticks_in_the_file() {
        let mut p = project(120.0);
        add_clip(&mut p, 0, 1, (0, 960, 480), 0.0);
        let timing = AssetTiming {
            id: AssetId(1),
            duration_seconds: 1.0,
            nominal_ticks: Tick(1_920),
        };
        let r = one_region(&plan_with(&p, &[timing], 96_000)).clone();
        assert_eq!(r.source_offset_samples, 12_000);
        // Nach einer Tempo Änderung zählt weiter der Anteil an der Datei wie bei der
        // Wellenform, nicht das neue Tempo.
        p.tempo_map.set_tempo(Tick::ZERO, 60.0);
        let r = one_region(&plan_with(&p, &[timing], 96_000)).clone();
        assert_eq!(r.source_offset_samples, 12_000);
        assert_eq!(r.len_samples, 48_000, "960 Ticks bei 60 BPM");
    }

    #[test]
    fn without_nominal_ticks_the_offset_follows_the_tempo_map() {
        let mut p = project(90.0);
        add_clip(&mut p, 0, 1, (0, 960, 960), 0.0);
        let plan = plan_with(&p, &[], 96_000);
        assert_eq!(one_region(&plan).source_offset_samples, 32_000);
    }

    #[test]
    fn head_span_starts_where_the_region_first_sounds_after_the_wrap() {
        // 250 ms bei 48 kHz sind 12 000 Frames.
        let lp = (10_000, 100_000);
        // Bereich mit dem Schleifenanfang: Quelle ab Offset plus Abstand zum Beginn.
        assert_eq!(
            head_span(SR, (4_000, 200_000, 500), lp),
            Some((6_500, 12_000))
        );
        // Bereich beginnt erst hinter dem Schleifenanfang: sein eigener Anfang.
        assert_eq!(
            head_span(SR, (20_000, 200_000, 500), lp),
            Some((500, 12_000))
        );
        // Kurzer Bereich und kurze Schleife begrenzen den Kopf.
        assert_eq!(head_span(SR, (20_000, 3_000, 0), lp), Some((0, 3_000)));
        assert_eq!(
            head_span(SR, (0, 50_000, 0), (10_000, 14_000)),
            Some((10_000, 4_000))
        );
        // Vor oder hinter der Schleife: kein Kopf.
        assert_eq!(head_span(SR, (0, 10_000, 0), lp), None);
        assert_eq!(head_span(SR, (100_000, 5_000, 0), lp), None);
        assert_eq!(head_span(SR, (0, 50_000, 0), (5, 5)), None);
    }

    #[test]
    fn gain_db_becomes_linear() {
        let mut p = project(120.0);
        add_clip(&mut p, 0, 1, (0, 960, 0), -6.020_6);
        add_clip(&mut p, 0, 1, (960, 960, 0), 12.0);
        let plan = plan_with(&p, &[], 96_000);
        assert_eq!(plan.regions.len(), 2);
        assert!((plan.regions[0].gain - 0.5).abs() < 1e-4);
        assert!((plan.regions[1].gain - 3.981).abs() < 1e-3);
    }

    #[test]
    fn a_region_ends_with_its_material() {
        let mut p = project(120.0);
        // 1 s Material, Offset 0,25 s, Clip 1 s lang: es bleiben 0,75 s.
        add_clip(&mut p, 0, 1, (0, 1_920, 480), 0.0);
        // Offset hinter dem Material: nichts zu spielen.
        add_clip(&mut p, 0, 1, (3_840, 960, 3_840), 0.0);
        let plan = plan_with(&p, &[], 48_000);
        let r = one_region(&plan);
        assert_eq!(r.source_offset_samples, 12_000);
        assert_eq!(r.len_samples, 36_000);
    }

    #[test]
    fn the_loop_range_becomes_samples() {
        let mut p = project(120.0);
        p.loop_range = Some((Tick(1_920), Tick(3_840)));
        let plan = plan_with(&p, &[], 0);
        assert_eq!(plan.loop_range, Some((48_000, 96_000)));
        p.loop_range = None;
        assert_eq!(plan_with(&p, &[], 0).loop_range, None);
    }

    #[test]
    fn the_song_end_is_the_end_of_the_last_clip_in_samples() {
        let mut p = project(120.0);
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "m", Rgb(0, 0, 0), TrackKind::Midi));
        // Ab Tick 1920 halbes Tempo: 1920 Ticks sind 48000 Samples, danach 50 Samples je Tick.
        p.tempo_map.set_tempo(Tick(1_920), 60.0);
        add_clip(&mut p, 0, 1, (0, 2_880, 0), 0.0);
        // Der MIDI Clip auf der zweiten Spur endet zuletzt, auch ohne Noten.
        add_midi_clip(&mut p, 1, (960, 2_880, 0), &[]);
        let plan = plan_with(&p, &[], 96_000);
        assert_eq!(plan.song_end, Some(48_000 + 1_920 * 50));

        // Endet der Audio Clip zuletzt, gilt sein Ende auf der Zeitleiste, auch wenn das Material
        // vorher aufhört.
        add_clip(&mut p, 0, 1, (3_840, 960, 0), 0.0);
        let plan = plan_with(&p, &[], 10);
        assert_eq!(plan.song_end, Some(48_000 + 2_880 * 50));
    }

    #[test]
    fn clips_still_loading_count_for_the_song_end() {
        let mut p = project(120.0);
        add_clip(&mut p, 0, 1, (0, 960, 0), 0.0);
        add_clip(&mut p, 0, 2, (960, 960, 0), 0.0);
        let plan = build_plan(1, SR, &p, &[], |asset| {
            (asset == AssetId(1)).then(|| Source::Memory(audio(96_000)))
        });
        assert_eq!(plan.regions.len(), 1);
        assert_eq!(plan.song_end, Some(48_000));
    }

    #[test]
    fn an_empty_song_has_no_song_end() {
        let p = project(120.0);
        assert_eq!(plan_with(&p, &[], 0).song_end, None);
    }

    #[test]
    fn sources_that_are_not_loaded_are_left_out() {
        let mut p = project(120.0);
        add_clip(&mut p, 0, 1, (0, 960, 0), 0.0);
        add_clip(&mut p, 0, 2, (960, 960, 0), 0.0);
        let a = audio(96_000);
        let plan = build_plan(1, SR, &p, &[], |asset| {
            (asset == AssetId(2)).then(|| Source::Memory(Arc::clone(&a)))
        });
        let r = one_region(&plan);
        assert_eq!(r.start_sample, 24_000);
        assert!(
            Arc::ptr_eq(&r.audio, &a),
            "der Puffer wird geteilt, nicht kopiert"
        );
    }

    #[test]
    fn tracks_follow_the_project_order_with_their_mixer_values() {
        let mut p = project(120.0);
        for (name, kind) in [("b", TrackKind::Midi), ("c", TrackKind::Audio)] {
            let id = p.next_track_id();
            p.tracks.push(Track::new(id, name, Rgb(0, 0, 0), kind));
        }
        p.tracks[0].mute = true;
        p.tracks[1].solo = true;
        p.tracks[2].volume_db = -6.020_6;
        p.tracks[2].pan = -0.5;
        add_clip(&mut p, 2, 1, (0, 960, 0), 0.0);
        let plan = plan_with(&p, &[], 96_000);
        assert_eq!(plan.tracks.len(), 3);
        assert!(plan.tracks[0].mute && !plan.tracks[0].solo);
        assert!(plan.tracks[1].solo && !plan.tracks[1].mute);
        assert!((plan.tracks[0].gain - 1.0).abs() < 1e-6);
        assert!((plan.tracks[2].gain - 0.5).abs() < 1e-4);
        assert!((plan.tracks[2].pan + 0.5).abs() < 1e-6);
        assert_eq!(one_region(&plan).track, 2);
    }

    #[test]
    fn plan_ids_start_at_one_increase_and_skip_zero() {
        let mut ids = PlanIds::new();
        assert_eq!(ids.next_id(), 1);
        assert_eq!(ids.next_id(), 2);
        let mut ids = PlanIds { last: u32::MAX - 1 };
        assert_eq!(ids.next_id(), u32::MAX);
        assert_eq!(ids.next_id(), 1);
    }

    #[test]
    fn midi_notes_become_note_events_on_the_tempo_table() {
        let mut p = project(120.0);
        // Clip ab Tick 960 (24000 Samples), Note bei Tick 480 im Clip, 960 Ticks lang.
        add_midi_clip(&mut p, 0, (960, 3_840, 0), &[(480, 960, 60, 127)]);
        let plan = plan_with(&p, &[], 0);
        assert!(plan.regions.is_empty());
        assert_eq!(
            events(&plan),
            [(36_000, true, 60, 0), (60_000, false, 60, 0)]
        );
        let on = plan.notes.iter().find(|n| n.on).unwrap();
        assert!((on.velocity - 1.0).abs() < 1e-6);
        let off = plan.notes.iter().find(|n| !n.on).unwrap();
        assert_eq!(off.velocity, 0.0);
    }

    #[test]
    fn velocity_becomes_a_share_of_127() {
        let mut p = project(120.0);
        add_midi_clip(&mut p, 0, (0, 3_840, 0), &[(0, 10, 60, 64), (0, 10, 62, 0)]);
        let plan = plan_with(&p, &[], 0);
        let vel = |pitch| {
            plan.notes
                .iter()
                .find(|n| n.on && n.pitch == pitch)
                .map(|n| n.velocity)
                .unwrap()
        };
        assert!((vel(60) - 64.0 / 127.0).abs() < 1e-6);
        assert_eq!(vel(62), 0.0);
    }

    #[test]
    fn notes_are_cut_at_the_clip_end() {
        let mut p = project(120.0);
        // Clip 1920 Ticks lang ab 0: eine Note läuft über das Ende, eine beginnt genau am Ende,
        // eine dahinter, eine hat keine Länge.
        add_midi_clip(
            &mut p,
            0,
            (0, 1_920, 0),
            &[
                (960, 1_920, 60, 100),
                (1_920, 100, 62, 100),
                (3_000, 100, 64, 100),
                (100, 0, 65, 100),
            ],
        );
        let plan = plan_with(&p, &[], 0);
        assert_eq!(
            events(&plan),
            [(24_000, true, 60, 0), (48_000, false, 60, 0)]
        );
    }

    #[test]
    fn the_offset_is_ignored_like_in_the_piano_roll() {
        // Die Piano Roll und die Ghost Notes zeigen Noten ab dem Clipanfang, `offset` wirkt bei
        // MIDI nicht. Gehört wird, was gezeigt wird.
        let mut p = project(120.0);
        add_midi_clip(&mut p, 0, (960, 1_920, 480), &[(0, 480, 60, 100)]);
        let plan = plan_with(&p, &[], 0);
        assert_eq!(
            events(&plan),
            [(24_000, true, 60, 0), (36_000, false, 60, 0)]
        );
    }

    #[test]
    fn note_times_follow_a_tempo_change() {
        let mut p = project(120.0);
        p.tempo_map.set_tempo(Tick(1_920), 60.0);
        // Clip ab Tick 960: die Note beginnt bei Tick 1440 (36000) und endet bei Tick 2880, also
        // 1920 Ticks bei 120 BPM (48000) plus 960 Ticks bei 60 BPM (48000).
        add_midi_clip(&mut p, 0, (960, 3_840, 0), &[(480, 1_440, 67, 100)]);
        let plan = plan_with(&p, &[], 0);
        assert_eq!(
            events(&plan),
            [(36_000, true, 67, 0), (96_000, false, 67, 0)]
        );
    }

    #[test]
    fn midi_clips_land_on_their_track_next_to_audio() {
        let mut p = project(120.0);
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "m", Rgb(0, 0, 0), TrackKind::Midi));
        add_clip(&mut p, 0, 1, (0, 960, 0), 0.0);
        add_midi_clip(&mut p, 1, (0, 960, 0), &[(0, 480, 48, 100)]);
        add_midi_clip(&mut p, 1, (1_920, 960, 0), &[(0, 480, 50, 100)]);
        let plan = plan_with(&p, &[], 96_000);
        assert_eq!(one_region(&plan).track, 0);
        assert_eq!(
            events(&plan),
            [
                (0, true, 48, 1),
                (12_000, false, 48, 1),
                (48_000, true, 50, 1),
                (60_000, false, 50, 1),
            ]
        );
        assert!(plan.notes.iter().all(|n: &NoteEvent| n.track == 1));
    }

    #[test]
    fn a_midi_clip_sounds_at_the_right_sample_in_the_engine() {
        use crate::offline::render_aligned;
        use rustdaw_engine::{Command, NOTE_RELEASE_SECONDS, demo_engine};

        // Note ab 0,5 s, eine halbe Sekunde lang, auf dem eingebauten Instrument der Spur.
        let mut p = project(120.0);
        add_midi_clip(&mut p, 0, (960, 3_840, 0), &[(0, 960, 57, 100)]);
        let plan = plan_with(&p, &[], 0);
        let (mut engine, mut tx) = demo_engine(SR as f32);
        tx.set_plan(Box::new(plan)).unwrap();
        tx.send(Command::Play).unwrap();
        let release = (NOTE_RELEASE_SECONDS * SR as f32) as usize + 8;
        let out = render_aligned(&mut engine, SR, 48_000 + release + 4_800);
        let onset = out
            .left
            .iter()
            .zip(&out.right)
            .position(|(l, r)| *l != 0.0 || *r != 0.0)
            .expect("die Note klingt");
        assert!(
            (24_000..24_003).contains(&onset),
            "Beginn bei {onset}, erwartet 24000"
        );
        let energy: f32 = out.left[24_000..48_000].iter().map(|s| s * s).sum();
        assert!(energy > 1.0, "Energie {energy}");
        assert!(
            out.left[48_000 + release..]
                .iter()
                .chain(&out.right[48_000 + release..])
                .all(|&s| s == 0.0),
            "die Note endet mit ihrer Release"
        );
        tx.reclaim();
    }

    #[test]
    fn a_loaded_wav_sounds_at_the_right_sample_in_the_engine() {
        use crate::clip_loader::{ClipLoader, DEFAULT_WORKERS};
        use crate::clip_sync::tests::temp_dir;
        use crate::offline::render_aligned;
        use rustdaw_engine::{Command, demo_engine};
        use rustdaw_io::{AudioBuffer, WavFormat, write_wav};

        // 1 s Material bei 48 kHz, links positiv, rechts negativ, nie 0.
        let dir = temp_dir("planwire-e2e");
        let path = dir.join("clip.wav");
        let left: Vec<f32> = (0..48_000).map(|i| 0.1 + (i % 50) as f32 * 0.002).collect();
        let right: Vec<f32> = left.iter().map(|v| -v).collect();
        let file = AudioBuffer {
            sample_rate: SR,
            left: left.clone(),
            right,
        };
        write_wav(&path, &file, WavFormat::Float32).unwrap();
        let mut loader = ClipLoader::new(SR, DEFAULT_WORKERS).unwrap();
        loader.request(AssetId(7), &path);
        loader.wait_idle(std::time::Duration::from_secs(20));

        // Beginn bei 0,5 s, Offset 0,25 s, 1 s lang: es klingen 0,75 s ab Sample 24000.
        let mut p = project(120.0);
        add_clip(&mut p, 0, 7, (960, 1_920, 480), 0.0);
        let timing = AssetTiming {
            id: AssetId(7),
            duration_seconds: 1.0,
            nominal_ticks: Tick(1_920),
        };
        let plan = build_plan(1, SR, &p, &[timing], |a| loader.source(a));
        assert_eq!(plan.regions.len(), 1);

        let (mut engine, mut tx) = demo_engine(SR as f32);
        tx.set_plan(Box::new(plan)).unwrap();
        tx.send(Command::Play).unwrap();
        let out = render_aligned(&mut engine, SR, 72_000);
        let (start, end, offset) = (24_000, 60_000, 12_000);
        assert!(
            out.left[..start].iter().all(|&s| s == 0.0),
            "vor dem Clip ist es still, auch das Testmuster schweigt"
        );
        assert!(out.left[start] > 0.0, "der Clip beginnt sample genau");
        // Hinter der Einblendung des Starts ist der Ausgang das Material mal einem festen Faktor
        // (Pan Mitte, Master), versetzt um Beginn und Offset.
        let k = out.left[start] / left[offset];
        assert!(k > 0.1, "Faktor {k}");
        for i in start..end {
            let want = left[offset + i - start] * k;
            assert!(
                (out.left[i] - want).abs() < 1e-4,
                "Sample {i}: {} statt {want}",
                out.left[i]
            );
            assert!(out.right[i] < 0.0, "rechts das Gegenteil, Sample {i}");
        }
        assert!(
            out.left[end..].iter().all(|s| s.abs() < 1e-6),
            "hinter dem Material ist es still"
        );
        tx.reclaim();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn outputs_become_plan_indices_and_bad_targets_go_to_the_master() {
        let mut p = project(120.0);
        let mut add = |name: &str, kind| {
            let id = p.next_track_id();
            p.tracks.push(Track::new(id, name, Rgb(1, 2, 3), kind));
            id
        };
        let room = add("Room", TrackKind::Bus);
        add("Keys", TrackKind::Midi);
        let hall = add("Hall", TrackKind::Bus);
        // a -> Hall -> Room, Keys auf eine Midi Spur (ungültig), Room auf sich selbst (ungültig).
        p.tracks[0].output = Some(hall);
        p.tracks[1].output = Some(room);
        p.tracks[2].output = Some(p.tracks[0].id);
        p.tracks[3].output = Some(room);
        let plan = build_plan(1, SR, &p, &[], |_| None);
        let got: Vec<_> = plan.tracks.iter().map(|t| t.output).collect();
        assert_eq!(got, [Some(3), None, None, Some(1)]);
        // Ein Ziel, das es nicht mehr gibt, geht auf den Master.
        p.tracks.remove(1);
        let plan = build_plan(2, SR, &p, &[], |_| None);
        assert_eq!(plan.tracks[0].output, Some(2), "Hall rückt auf Index 2");
        assert_eq!(plan.tracks[2].output, None, "Room fehlt");
    }

    #[test]
    fn plugin_cables_become_keys_and_taps() {
        let mut p = project(120.0);
        for name in ["Bass", "Snare"] {
            let id = p.next_track_id();
            p.tracks
                .push(Track::new(id, name, Rgb(1, 2, 3), TrackKind::Audio));
        }
        let ids: Vec<_> = p.tracks.iter().map(|t| t.id).collect();
        let mut cables = rustdaw_model::PluginCables {
            sidechain: Some(ids[0]),
            ..Default::default()
        };
        cables.set_output(3, Some(ids[2]));
        cables.set_output(4, Some(rustdaw_model::TrackId(999)));
        let slot = rustdaw_model::Slot::Plugin {
            name: "P".to_owned(),
            bypass: false,
            external: Some(rustdaw_model::PluginRef {
                id: "a.b".to_owned(),
                path: "/x.clap".into(),
                instance: 1,
                instrument: false,
                cables: Box::new(cables),
            }),
        };
        p.tracks[1].inserts[6] = slot.clone();
        // Der Master hat keine Kabel.
        p.master_inserts[0] = slot;
        let plan = build_plan(1, SR, &p, &[], |_| None);
        let key = PlanKey {
            track: 1,
            slot: 6,
            source: 0,
        };
        let tap = PlanTap {
            track: 1,
            slot: 6,
            output: 3,
            target: 2,
        };
        assert_eq!((plan.keys, plan.taps), (vec![key], vec![tap]));
        // Auf sich selbst oder im Kreis gilt ein Kabel nicht, auch nicht im Export.
        for source in [ids[1], ids[2]] {
            let mut p = p.clone();
            let slot = &mut p.tracks[1].inserts[6];
            if let rustdaw_model::Slot::Plugin {
                external: Some(plugin),
                ..
            } = slot
            {
                plugin.cables.sidechain = Some(source);
            }
            assert!(build_plan(1, SR, &p, &[], |_| None).keys.is_empty());
        }
        // Die Quelle verschwindet, das Kabel auch.
        p.tracks.remove(0);
        let plan = build_plan(2, SR, &p, &[], |_| None);
        assert!(plan.keys.is_empty());
        assert_eq!(plan.taps[0].target, 1);
    }

    #[test]
    fn sends_become_plan_sends_by_slot_and_bad_ones_are_dropped() {
        let mut p = project(120.0);
        let mut add = |name: &str, kind| {
            let id = p.next_track_id();
            p.tracks.push(Track::new(id, name, Rgb(1, 2, 3), kind));
            id
        };
        let hall = add("Hall", TrackKind::Bus);
        let keys = add("Keys", TrackKind::Midi);
        let room = add("Room", TrackKind::Bus);
        let send = |target: Option<rustdaw_model::TrackId>, db, pre, mute| rustdaw_model::Send {
            target,
            level_db: db,
            pan: 0.0,
            mute,
            pre_fader: pre,
        };
        let me = p.tracks[0].id;
        p.tracks[0].sends[0] = send(Some(hall), -6.0, false, false);
        p.tracks[0].sends[2] = send(Some(room), 0.0, true, true); // stumm: Pegel 0
        p.tracks[0].sends[3] = send(Some(keys), 0.0, false, false); // kein Bus
        p.tracks[0].sends[4] = send(Some(me), 0.0, false, false); // auf sich selbst
        p.tracks[0].sends[5] = send(Some(rustdaw_model::TrackId(999)), 0.0, false, false);
        p.tracks[1].sends[1] = send(Some(room), 0.0, false, false); // ein Bus sendet nie
        p.tracks[2].sends[0] = send(Some(hall), 0.0, false, false); // Hall ist ein Bus
        let plan = build_plan(1, SR, &p, &[], |_| None);
        let s = |i: usize| plan.tracks[i].sends;
        let first = s(0)[0].expect("Send A");
        assert_eq!(first.target, 1, "Hall liegt auf Index 1");
        assert!((first.level - db_to_gain(-6.0)).abs() < 1e-6 && !first.pre_fader);
        assert_eq!(s(0)[1], None);
        let muted = s(0)[2].expect("stumm bleibt");
        assert_eq!((muted.target, muted.level, muted.pre_fader), (3, 0.0, true));
        assert!(s(0)[3..].iter().all(Option::is_none));
        assert!(s(1).iter().all(Option::is_none), "ein Bus sendet nie");
        assert!(s(2)[0].is_some(), "die Midi Spur Keys sendet");
        // Das Ziel verschwindet: der Send auch.
        p.tracks.remove(1);
        let plan = build_plan(2, SR, &p, &[], |_| None);
        assert!(plan.tracks[0].sends[0].is_none());
    }

    #[test]
    fn an_audio_send_is_audible_through_the_bus_in_the_engine() {
        use crate::offline::render_aligned;
        use rustdaw_engine::{Command, demo_engine};
        let render = |level_db: f32| {
            let mut p = project(120.0);
            p.tracks[0].kind = TrackKind::Midi;
            p.tracks[0].volume_db = f32::NEG_INFINITY; // Fader zu, nur der Send vor dem Fader
            let id = p.next_track_id();
            p.tracks
                .push(Track::new(id, "Bus", Rgb(1, 2, 3), TrackKind::Bus));
            p.tracks[0].sends[0] = rustdaw_model::Send {
                target: Some(id),
                level_db,
                pre_fader: true,
                ..rustdaw_model::Send::default()
            };
            add_midi_clip(&mut p, 0, (0, 1_920, 0), &[(0, 960, 60, 127)]);
            let plan = build_plan(1, SR, &p, &[], |_| None);
            let (mut engine, mut tx) = demo_engine(SR as f32);
            tx.set_plan(Box::new(plan)).unwrap();
            tx.send(Command::Play).unwrap();
            let out = render_aligned(&mut engine, SR, 12_000);
            out.left.iter().map(|s| s * s).sum::<f32>()
        };
        let unity = render(0.0);
        assert!(unity > 1.0, "der Send klingt: {unity}");
        let ratio = render(-6.0) / unity;
        assert!((ratio - 0.251).abs() < 0.01, "{ratio}");
        assert_eq!(render(f32::NEG_INFINITY), 0.0);
    }

    #[test]
    fn a_midi_track_routed_to_a_bus_sounds_through_the_bus_fader() {
        use crate::offline::render_aligned;
        use rustdaw_engine::{Command, demo_engine};
        let render = |bus_db: f32| {
            let mut p = project(120.0);
            p.tracks[0].kind = TrackKind::Midi;
            let id = p.next_track_id();
            let mut bus = Track::new(id, "Bus", Rgb(1, 2, 3), TrackKind::Bus);
            bus.volume_db = bus_db;
            p.tracks.push(bus);
            p.tracks[0].output = Some(id);
            add_midi_clip(&mut p, 0, (0, 1_920, 0), &[(0, 960, 60, 127)]);
            let plan = build_plan(1, SR, &p, &[], |_| None);
            let (mut engine, mut tx) = demo_engine(SR as f32);
            tx.set_plan(Box::new(plan)).unwrap();
            tx.send(Command::Play).unwrap();
            let out = render_aligned(&mut engine, SR, 12_000);
            out.left.iter().map(|s| s * s).sum::<f32>()
        };
        let unity = render(0.0);
        let quieter = render(-6.0);
        assert!(unity > 1.0, "der Bus klingt: {unity}");
        let ratio = quieter / unity;
        // -6 dB auf dem Bus sind ein Viertel der Energie.
        assert!((ratio - 0.251).abs() < 0.01, "{ratio}");
        assert_eq!(render(f32::NEG_INFINITY), 0.0, "Bus zu, alles still");
    }
}
