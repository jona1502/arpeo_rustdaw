//! Stems: mehrere Dateien einer Ablage, die zusammen einen Song ergeben (ADR 0048, Nachtrag),
//! ohne gpui.
//!
//! Stems laufen Sample für Sample zueinander. Für sie gibt es deshalb nur eine Entscheidung:
//! ein Tempo, ein Versatz aus der Datei mit den sichersten Schlägen, eine Dehnung oder keine
//! ([`plan_stems`]). [`place_stems`] rechnet den Versatz, dabei geht nie hörbares Material
//! verloren. [`plan_files`] fasst das mit den übrigen Dateien der Ablage zusammen.

use std::path::{Path, PathBuf};

use rustdaw_model::{ClipContent, ClipId, Project, TempoMap, Tick};

use crate::song::align::{
    SKIP_SECONDS, is_reliable, nearest_bar_tick, seconds_to_offset, tempo_differs,
};
use crate::song::import::{AssetInfo, AssetTable};
use crate::song::stretch::{bpm_from_name, stretch_ratio};
use crate::song::warp::{
    MAX_LOOP_SECONDS, TOLERANCE, WarpItem, WarpTarget, fills_whole_bars, fold_source_bpm,
    plan_drop, scale_beats, start_whole_bars_on_one, whole_bars, without_stretched,
};
use crate::tempo_detect::{
    BeatInfo, ClipBeats, Detected, TempoDetector, beats_for_clips, detect_with_beats, file_names,
};
use crate::timeline::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit, placement_of};
use crate::transport::bpm_label;

/// Kürzere Dateien können Loops sein, gleiche Länge sagt dann nichts.
pub const MIN_STEM_SECONDS: f64 = 30.0;
/// So viele Sekunden dürfen die Längen von Stems auseinanderliegen.
pub const LENGTH_SECONDS: f64 = 0.1;
/// Oder dieser Anteil der längsten Datei, wenn das mehr ist.
pub const LENGTH_RATIO: f64 = 0.01;
/// Ab dieser Sicherheit der Schläge steht ein erkanntes Tempo fest. Strenger als beim Ausrichten:
/// darunter irrt sich die Erkennung bei Flächen und Gesang oft im Tempo.
const SURE: f32 = 0.8;
/// So viele Stems werden höchstens gleichzeitig ausgewertet.
const MAX_THREADS: usize = 4;
/// Spitzenwerte darunter (-60 dB) gelten als Stille.
const SILENCE: f32 = 0.001;

/// Das Tempo im Dateinamen.
fn name_bpm(path: &Path) -> Option<f64> {
    bpm_from_name(&file_names(&[path.to_path_buf()]).pop()?)
}

/// Der Kern der Stems einer Ablage nach Länge und Namen, leer wenn es keinen gibt: mindestens zwei
/// Dateien ab [`MIN_STEM_SECONDS`], die fast gleich lang sind und deren Namen kein verschiedenes
/// Tempo nennen. Ob sie wirklich zusammengehören, sagt erst ihr Tempo ([`stem_group`]).
pub fn stem_core(targets: &[WarpTarget]) -> Vec<WarpTarget> {
    let mut long: Vec<&WarpTarget> = targets
        .iter()
        .filter(|t| t.duration_seconds >= MIN_STEM_SECONDS)
        .collect();
    long.sort_by(|a, b| b.duration_seconds.total_cmp(&a.duration_seconds));
    let same_length = |from: usize| {
        let longest = long.get(from).map_or(0.0, |t| t.duration_seconds);
        let slack = (longest * LENGTH_RATIO).max(LENGTH_SECONDS);
        long.iter()
            .skip(from)
            .take_while(move |t| longest - t.duration_seconds <= slack)
    };
    // Die größte Gruppe, bei gleicher Größe die längere.
    let Some(from) = (0..long.len())
        .rev()
        .max_by_key(|&from| same_length(from).count())
    else {
        return Vec::new();
    };
    let core: Vec<ClipId> = same_length(from).map(|t| t.clip).collect();
    let mut named = same_length(from).filter_map(|t| name_bpm(&t.path));
    let bpm = named.next();
    if core.len() < 2 || named.any(|other| Some(other) != bpm) {
        return Vec::new();
    }
    let in_core = targets.iter().filter(|t| core.contains(&t.clip));
    in_core.cloned().collect()
}

/// Ob unter den Dateien `files` (Pfad und Dauer) Stems eines ganzen Songs sein können. Dann
/// beginnen alle ab [`MIN_STEM_SECONDS`] am Anfang des Songs, damit sie beisammen liegen.
pub fn has_song_stems(files: impl IntoIterator<Item = (PathBuf, f64)>) -> bool {
    let targets: Vec<WarpTarget> = (0..)
        .zip(files)
        .map(|(i, (path, duration_seconds))| WarpTarget {
            clip: ClipId(i),
            path,
            duration_seconds,
        })
        .collect();
    let core = stem_core(&targets);
    core.iter().any(|t| t.duration_seconds > MAX_LOOP_SECONDS)
}

/// Eine lange Datei der Ablage und was die Erkennung an ihr fand.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// Die Datei.
    pub target: WarpTarget,
    /// Tempo und Schläge, `None` ohne Tempo.
    pub found: Option<Detected>,
}

impl Heard {
    /// Das Tempo, wenn es feststeht: aus dem Namen oder mit fast allen Schlägen auf Einsätzen.
    fn sure_bpm(&self) -> Option<f64> {
        let found = self.found.as_ref()?;
        let sure = found.beats.is_some_and(|b| b.confidence >= SURE);
        (sure || name_bpm(&self.target.path).is_some()).then_some(found.bpm)
    }

    fn confidence(&self) -> (f32, f32) {
        let beats = self.found.as_ref().and_then(|f| f.beats);
        beats.map_or((0.0, 0.0), |b| (b.confidence, b.downbeat_confidence))
    }
}

/// Ob zwei Tempi dasselbe sind, auch halb oder doppelt.
fn same_tempo(a: f64, b: f64) -> bool {
    !tempo_differs(a, b)
}

/// Ob `a` das Tempo `b` in Dreiern oder Vierern gezählt ist, ein häufiger Irrtum der Erkennung.
fn miscounted(a: f64, b: f64) -> bool {
    [2.0 / 3.0, 3.0 / 4.0, 4.0 / 3.0, 3.0 / 2.0]
        .iter()
        .any(|f| same_tempo(a, b * f))
}

/// Welche der langen Dateien `heard` Stems desselben Songs sind, dazu das Tempo aus der mit den
/// sichersten Schlägen. `core` nennt die Clips des Kerns (siehe [`stem_core`]).
///
/// * Eine Datei des Kerns gehört dazu, außer sie hat sicher ein anderes Tempo. Ist sie auf
///   [`LENGTH_SECONDS`] gleich lang, zählt ein verzähltes Tempo ([`miscounted`]) nicht dagegen.
/// * Eine andere lange Datei (am Ende gekürzt) gehört dazu, wenn ihr Tempo sicher dasselbe oder
///   nicht zu erkennen ist und sie nicht wie ein Loop genau ganze Takte füllt.
///
/// Bleiben weniger als zwei vom Kern, sind es keine Stems.
pub fn stem_group(
    heard: &[Heard],
    core: &[ClipId],
    beats_per_bar: u32,
) -> (Vec<WarpTarget>, Option<Detected>) {
    let in_core = |h: &Heard| core.contains(&h.target.clip);
    // Das Tempo, dem die meisten sicheren Dateien des Kerns folgen, sonst das sicherste.
    let votes = |bpm: f64| {
        let same = |h: &&Heard| in_core(h) && h.sure_bpm().is_some_and(|b| same_tempo(b, bpm));
        heard.iter().filter(same).count()
    };
    let mut leader: Option<(&Heard, &Detected)> = None;
    for h in heard.iter().filter(|h| in_core(h)) {
        let Some(found) = &h.found else { continue };
        let rank = |h: &Heard, found: &Detected| (votes(found.bpm), h.confidence());
        if leader.is_none_or(|(l, f)| rank(h, found) > rank(l, f)) {
            leader = Some((h, found));
        }
    }
    let belongs = |h: &Heard| {
        let Some((leader, found)) = leader else {
            // Niemand hat ein Tempo: gleiche Länge genügt.
            return in_core(h);
        };
        let seconds = h.target.duration_seconds;
        match h.sure_bpm() {
            Some(own) if same_tempo(own, found.bpm) => {}
            Some(own) => {
                let gap = (seconds - leader.target.duration_seconds).abs();
                return in_core(h) && gap <= LENGTH_SECONDS && miscounted(own, found.bpm);
            }
            None => {}
        }
        in_core(h) || !fills_whole_bars(seconds, found.bpm, beats_per_bar)
    };
    let group: Vec<&Heard> = heard.iter().filter(|h| belongs(h)).collect();
    if group.iter().filter(|h| in_core(h)).count() < 2 {
        return (Vec::new(), None);
    }
    // Der Takt kommt aus der sichersten Datei mit diesem Tempo, bei Gleichstand aus der ersten.
    let mut best: Option<(&Heard, &Detected)> = None;
    if let Some((_, lead)) = leader {
        for h in &group {
            let Some(found) = h.found.as_ref().filter(|f| same_tempo(f.bpm, lead.bpm)) else {
                continue;
            };
            if best.is_none_or(|(b, _)| h.confidence() > b.confidence()) {
                best = Some((h, found));
            }
        }
    }
    let found = best.map(|(_, found)| found.clone());
    (group.into_iter().map(|h| h.target.clone()).collect(), found)
}

/// Fragt Tempo und Schläge aller Dateien. Ein Tempo im Namen geht vor der Schätzung, und `named`
/// gilt für die Clips `core`, deren Name keins nennt.
fn listen(
    detector: &dyn TempoDetector,
    files: &[WarpTarget],
    core: &[ClipId],
    named: Option<f64>,
    beats_per_bar: u32,
) -> Vec<Heard> {
    let hear = |target: &WarpTarget| {
        let shared = named.filter(|_| core.contains(&target.clip));
        let bpm = name_bpm(&target.path)
            .or(shared)
            .or_else(|| detector.detect(&target.path).ok());
        let found = bpm.map(|bpm| Detected {
            bpm,
            name: file_names(std::slice::from_ref(&target.path))
                .pop()
                .unwrap_or_default(),
            path: target.path.clone(),
            beats: detector.beats(&target.path, bpm, beats_per_bar).ok(),
        });
        Heard {
            target: target.clone(),
            found,
        }
    };
    // Jede Datei wird dekodiert und ausgewertet, bei zehn Stems lohnt sich mehr als ein Kern.
    let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(MAX_THREADS));
    let share = files.len().div_ceil(threads).max(1);
    std::thread::scope(|scope| {
        let parts: Vec<_> = files
            .chunks(share)
            .map(|part| scope.spawn(|| part.iter().map(hear).collect::<Vec<_>>()))
            .collect();
        // Panict eine Auswertung, werden ihre Dateien einzeln behandelt.
        parts
            .into_iter()
            .flat_map(|part| part.join().unwrap_or_default())
            .collect()
    })
}

/// Was mit allen Stems geschieht.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StemAction {
    /// Gemeinsam auf den Takt schieben, `None`: der Takt ist nicht sicher, sie bleiben.
    Align(Option<BeatInfo>),
    /// Gemeinsam von `source_bpm` auf das Projekt Tempo dehnen, dann schieben wie bei
    /// [`StemAction::Align`].
    Stretch {
        /// Tempo der Dateien, schon auf halb oder doppelt gefaltet.
        source_bpm: f64,
        /// Sichere Schläge der Original Datei.
        beats: Option<BeatInfo>,
    },
    /// Der Nutzer hat das Tempo selbst gewählt, sie bleiben.
    OwnTempo,
    /// Der Nutzer hat sie inzwischen selbst verschoben, sie bleiben.
    Moved,
    /// Sie haben ein anderes Tempo als das Projekt, aber nicht sicher genug für eine Dehnung.
    OtherTempo(f64),
}

/// Die eine Entscheidung für alle Stems einer Ablage.
#[derive(Clone, Debug, PartialEq)]
pub struct StemPlan {
    /// Die Clips.
    pub clips: Vec<ClipId>,
    /// Was mit ihnen geschieht.
    pub action: StemAction,
}

/// Entscheidet für alle Stems zusammen, `found` ist ihr Tempo (siehe [`stem_group`]).
/// `project_bpm` ist das Tempo eines Projekts, das schon Audio hat, `None`: die Stems geben das
/// Tempo vor.
///
/// Sind alle ganze Takte lang, ist ihr Anfang die Eins (siehe [`whole_bars`]).
pub fn plan_stems(
    detector: &dyn TempoDetector,
    stems: &[WarpTarget],
    found: Option<&Detected>,
    project_bpm: Option<f64>,
    beats_per_bar: u32,
) -> StemPlan {
    let clips = stems.iter().map(|t| t.clip).collect();
    let Some(d) = found else {
        let action = StemAction::Align(None);
        return StemPlan { clips, action };
    };
    let source_bpm = project_bpm.map_or(d.bpm, |project| fold_source_bpm(d.bpm, project));
    // Bei halbem oder doppeltem Tempo ist ein Takt anders lang: noch einmal fragen.
    let beats = if source_bpm == d.bpm {
        d.beats
    } else {
        detector.beats(&d.path, source_bpm, beats_per_bar).ok()
    };
    let whole = |t: &WarpTarget| whole_bars(t.duration_seconds, source_bpm, beats_per_bar);
    let cut_to_bars = stems.iter().all(|t| whole(t).is_some());
    let beats = beats.filter(is_reliable).map(|beats| {
        let one = stems.first().and_then(whole).filter(|_| cut_to_bars);
        one.unwrap_or(beats)
    });
    let action = match project_bpm {
        None => StemAction::Align(beats),
        Some(project) if (source_bpm / project - 1.0).abs() <= TOLERANCE => {
            StemAction::Align(beats)
        }
        Some(project) => {
            let named = stems.iter().any(|t| name_bpm(&t.path).is_some());
            let short = stems.iter().all(|t| t.duration_seconds <= MAX_LOOP_SECONDS);
            let sure = named || (short && beats.is_some());
            if sure && stretch_ratio(source_bpm, project).is_some() {
                StemAction::Stretch { source_bpm, beats }
            } else {
                StemAction::OtherTempo(d.bpm)
            }
        }
    };
    StemPlan { clips, action }
}

/// Eine Ablage, für die das Tempo zu bestimmen oder an die anzupassen ist.
#[derive(Clone, Debug, PartialEq)]
pub struct DropJob {
    /// Alle Dateien in Ablagereihenfolge.
    pub paths: Vec<PathBuf>,
    /// Die Clips daraus mit Datei und Dauer.
    pub targets: Vec<WarpTarget>,
    /// Schläge je Takt.
    pub beats_per_bar: u32,
    /// Das Tempo des Projekts, `None`: die Ablage gibt es vor.
    pub project_bpm: Option<f64>,
    /// Ob der Nutzer dieses Tempo selbst gewählt hat: dann bleiben Stems, wie sie sind.
    pub own_tempo: bool,
    /// Ob einzelne Dateien mit anderem Tempo gedehnt werden.
    pub warp: bool,
}

/// Ergebnis von [`plan_files`].
#[derive(Clone, Debug, PartialEq)]
pub struct DropPlan {
    /// Das erkannte Tempo, `None` wenn das Projekt es vorgibt oder keine Datei eins hat.
    pub detected: Option<Detected>,
    /// Die Schläge der Clips, die einzeln ausgerichtet werden.
    pub clips: Vec<ClipBeats>,
    /// Was mit den einzelnen Dateien geschieht.
    pub warps: Vec<WarpItem>,
    /// Die gemeinsame Entscheidung für die Stems, `None` ohne Stems.
    pub stems: Option<StemPlan>,
}

/// Wertet eine Ablage aus: Stems gemeinsam, jede andere Datei für sich (siehe
/// [`crate::song::warp`]). Blockiert lange, nur für einen Hintergrund Task.
pub fn plan_files(detector: &dyn TempoDetector, job: &DropJob) -> DropPlan {
    let bars = job.beats_per_bar;
    let core = stem_core(&job.targets);
    let core_clips: Vec<ClipId> = core.iter().map(|t| t.clip).collect();
    // Kurze Dateien sind Loops oder One-Shots und nie Stems.
    let long: Vec<WarpTarget> = job
        .targets
        .iter()
        .filter(|t| !core.is_empty() && t.duration_seconds >= MIN_STEM_SECONDS)
        .cloned()
        .collect();
    let (group, stems, found) = if long.is_empty() {
        (Vec::new(), None, None)
    } else if job.own_tempo {
        let clips = long.iter().map(|t| t.clip).collect();
        let action = StemAction::OwnTempo;
        (long, Some(StemPlan { clips, action }), None)
    } else {
        let named = core.iter().find_map(|t| name_bpm(&t.path));
        let heard = listen(detector, &long, &core_clips, named, bars);
        let (group, found) = stem_group(&heard, &core_clips, bars);
        let plan = (!group.is_empty())
            .then(|| plan_stems(detector, &group, found.as_ref(), job.project_bpm, bars));
        (group, plan, found)
    };
    let is_stem = |clip: ClipId| group.iter().any(|t| t.clip == clip);
    let detected = match job.project_bpm {
        Some(_) => None,
        None => found.or_else(|| {
            let known = |p: &PathBuf| group.iter().any(|t| t.path == *p);
            let rest: Vec<PathBuf> = job.paths.iter().filter(|p| !known(p)).cloned().collect();
            detect_with_beats(detector, &rest, bars)
        }),
    };
    let Some(bpm) = job.project_bpm.or(detected.as_ref().map(|d| d.bpm)) else {
        return DropPlan {
            detected,
            clips: Vec::new(),
            warps: Vec::new(),
            stems,
        };
    };
    let singles: Vec<WarpTarget> = job
        .targets
        .iter()
        .filter(|t| !is_stem(t.clip))
        .cloned()
        .collect();
    let warps = if job.warp {
        let except = detected.as_ref().map(|d| d.path.as_path());
        plan_drop(detector, &singles, bpm, bars, except)
    } else {
        Vec::new()
    };
    let jobs = singles.iter().map(|t| (t.clip, t.path.clone())).collect();
    let jobs = without_stretched(jobs, &warps);
    let known = detected
        .as_ref()
        .map(|d| (d.path.as_path(), d.bpm, d.beats));
    let mut clips = beats_for_clips(detector, &jobs, bpm, bars, known);
    start_whole_bars_on_one(&mut clips, &singles, bpm, bars);
    DropPlan {
        detected,
        clips,
        warps,
        stems,
    }
}

/// Ab wann eine Datei hörbar ist, in Sekunden, nach ihren Spitzenwerten. 0 ohne Spitzenwerte,
/// die ganze Dauer bei einer stillen Datei.
pub fn audible_from(asset: &AssetInfo) -> f64 {
    if asset.peaks.is_empty() {
        return 0.0;
    }
    let first = asset.peaks.iter().position(|p| *p > SILENCE);
    let share = first.unwrap_or(asset.peaks.len()) as f64 / asset.peaks.len() as f64;
    share * asset.duration_seconds
}

/// Der gemeinsame Platz aller Stems.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StemPlace {
    /// Beginn der Clips.
    pub start: Tick,
    /// So viele Sekunden Stille fallen vorn weg.
    pub cut: f64,
}

/// Schiebt Material, das bei `start` beginnt und ab `audible` hörbar ist, auf einen Taktanfang.
///
/// Am Anfang des Songs bleibt der Beginn bei 0: dort fällt nur Stille weg, bis der letzte
/// Taktanfang davor auf Tick 0 liegt. Sonst rückt es auf die nächste Taktlinie, notfalls einen
/// Takt weiter nach rechts. Hörbares fällt nie weg. `None`, wenn das nicht geht oder der Takt
/// unbekannt ist: dann bleibt alles, wo es liegt.
pub fn stem_place(
    map: &TempoMap,
    start: Tick,
    audible: f64,
    beats: Option<&BeatInfo>,
) -> Option<StemPlace> {
    let down = beats?.first_downbeat;
    if !down.is_finite() || down < 0.0 {
        return None;
    }
    let start_s = map.tick_to_seconds(start);
    let near = map.seconds_to_tick(start_s + down + SKIP_SECONDS);
    let line = if start == Tick::ZERO {
        map.bar_start_tick(map.tick_to_barbeat(near).bar)
    } else {
        nearest_bar_tick(map, near)
    };
    let mut to = map.tick_to_seconds(line) - down;
    if (to - start_s).abs() < SKIP_SECONDS {
        return Some(StemPlace { start, cut: 0.0 });
    }
    if to + audible < -SKIP_SECONDS {
        if start == Tick::ZERO {
            return None;
        }
        let next = map.bar_start_tick(map.tick_to_barbeat(line).bar.saturating_add(1));
        to = map.tick_to_seconds(next) - down;
    }
    (to + audible >= -SKIP_SECONDS).then(|| StemPlace {
        start: map.seconds_to_tick(to.max(0.0)),
        cut: (-to).max(0.0),
    })
}

/// Der Platz jedes Stems und seine Datei, wenn alle noch so liegen, wie die Ablage sie angelegt
/// hat (gleicher Beginn, ab Dateianfang). Sonst `None`: dann hat jemand sie schon bearbeitet.
pub fn untouched<'a>(
    project: &Project,
    assets: &'a AssetTable,
    clips: &[ClipId],
) -> Option<Vec<(ClipPlacement, &'a AssetInfo)>> {
    let found: Vec<_> = clips
        .iter()
        .map(|clip| {
            let place = placement_of(project, *clip)?;
            let ClipContent::Audio { asset, .. } = place.clip.content else {
                return None;
            };
            Some((place, assets.get(asset)?))
        })
        .collect::<Option<_>>()?;
    let start = found.first()?.0.clip.start;
    found
        .iter()
        .all(|(p, _)| p.clip.start == start && p.clip.offset == Tick::ZERO)
        .then_some(found)
}

/// `after` an den gemeinsamen Platz gesetzt, in der ganzen Länge der Datei beim Tempo in `map`.
pub fn placed(
    map: &TempoMap,
    asset: &AssetInfo,
    place: StemPlace,
    mut after: ClipPlacement,
) -> ClipPlacement {
    let left = (asset.duration_seconds - place.cut).max(0.0);
    let end = map.seconds_to_tick(map.tick_to_seconds(place.start) + left);
    after.clip.start = place.start;
    after.clip.offset = seconds_to_offset(asset, place.cut);
    after.clip.length = Tick(end.0.saturating_sub(place.start.0).max(1));
    after.clip = after.clip.clamp_fades();
    after
}

/// Was aus dem Verschieben der Stems wurde.
#[derive(Clone, Debug, PartialEq)]
pub enum StemShift {
    /// Diese Edits legen sie gemeinsam auf den Takt.
    Moved(Vec<ReplaceClipEdit>),
    /// Sie liegen schon dort.
    Fits,
    /// Es ginge nur mit Verlust von Hörbarem.
    Blocked,
    /// Es gibt sie nicht mehr so, wie die Ablage sie angelegt hat.
    Edited,
}

/// Legt alle Stems beim Tempo in `map` gemeinsam auf den Takt, noch nicht angewendet.
pub fn place_stems(
    project: &Project,
    map: &TempoMap,
    assets: &AssetTable,
    clips: &[ClipId],
    beats: &BeatInfo,
) -> StemShift {
    let Some(stems) = untouched(project, assets, clips) else {
        return StemShift::Edited;
    };
    let Some(start) = stems.first().map(|s| s.0.clip.start) else {
        return StemShift::Edited;
    };
    let Some(place) = stem_place(map, start, shared_audible(&stems), Some(beats)) else {
        return StemShift::Blocked;
    };
    if place == (StemPlace { start, cut: 0.0 }) {
        return StemShift::Fits;
    }
    let edits = stems.into_iter().map(|(before, asset)| ReplaceClipEdit {
        kind: ClipEditKind::Align,
        after: Some(placed(map, asset, place, before.clone())),
        before: Some(before),
        also: None,
    });
    StemShift::Moved(edits.collect())
}

/// Ab wann der erste der Stems hörbar ist, in Sekunden.
pub fn shared_audible(stems: &[(ClipPlacement, &AssetInfo)]) -> f64 {
    let audible = stems.iter().map(|(_, asset)| audible_from(asset));
    audible.fold(f64::INFINITY, f64::min)
}

/// Der Platz gedehnter Stems: `audible` und `beats` gelten für die Original Dateien. Passt kein
/// Takt, bleibt der Beginn.
pub fn stretched_place(
    map: &TempoMap,
    start: Tick,
    audible: f64,
    beats: Option<&BeatInfo>,
    ratio: f64,
) -> StemPlace {
    let beats = beats.map(|b| scale_beats(b, ratio));
    stem_place(map, start, audible * ratio, beats.as_ref()).unwrap_or(StemPlace { start, cut: 0.0 })
}

/// Meldung für `count` Stems, die nicht gedehnt werden. `shift`: was aus dem Verschieben wurde,
/// `None` ohne Versuch.
pub fn stem_message(
    count: usize,
    action: &StemAction,
    shift: Option<&StemShift>,
    bpm: f64,
) -> String {
    let what = match (action, shift) {
        (StemAction::Moved, _) | (_, Some(StemShift::Edited)) => {
            "nicht verschoben: du hast sie schon bearbeitet".to_owned()
        }
        (StemAction::OwnTempo, _) => format!(
            "nicht verändert: dein Tempo {} BPM gilt",
            bpm_label(bpm as f32)
        ),
        (StemAction::OtherTempo(own), _) => format!(
            "nicht verschoben: sie haben {} BPM, das Projekt {} BPM",
            bpm_label(*own as f32),
            bpm_label(bpm as f32)
        ),
        (_, None) => "nicht verschoben: Takt nicht sicher erkannt".to_owned(),
        (_, Some(StemShift::Moved(_))) => "gemeinsam ausgerichtet".to_owned(),
        (_, Some(StemShift::Fits)) => "schon auf dem Takt".to_owned(),
        (_, Some(StemShift::Blocked)) => {
            "nicht verschoben: vor dem ersten Takt ist schon etwas zu hören".to_owned()
        }
    };
    format!("{count} Stems {what}")
}

#[cfg(test)]
mod tests;
