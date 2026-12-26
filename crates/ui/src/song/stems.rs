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
/// So genau gleich lang sind nur Spuren aus demselben Export, in Sekunden.
pub const SONG_SECONDS: f64 = 0.001;
/// Weniger Schläge ergeben kein Tempo, auch wenn sie sicher sitzen (vier Takte in 4/4).
const MIN_BEATS: u32 = 16;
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

/// Der Kern der Stems einer Ablage: Dateien, deren Länge und Namen zusammenpassen.
#[derive(Clone, Debug, PartialEq)]
pub struct StemCore {
    /// Die Clips des Kerns.
    pub clips: Vec<ClipId>,
    /// Das Tempo, das ihre Namen nennen.
    pub bpm: Option<f64>,
    /// Ob es sicher die Spuren eines Songs sind: länger als ein Loop und auf [`SONG_SECONDS`]
    /// gleich lang. Zwei verschiedene Songs sind das nicht zufällig.
    pub song: bool,
    /// Ob der Kern länger als ein Loop ist. Solche Dateien beginnen am Anfang des Songs, kürzere
    /// an der Maus, und Stems müssen gleich beginnen.
    long: bool,
}

/// Der Kern unter den Dateien einer Ablage, `None` wenn es keinen gibt.
///
/// Zuerst zählen Dateien eines ganzen Songs ([`StemCore::song`]), nur ein anderes Tempo im Namen
/// schließt eine aus. Sonst mindestens zwei Dateien ab [`MIN_STEM_SECONDS`], die fast gleich lang
/// sind und deren Namen kein verschiedenes Tempo nennen. Ob die zusammengehören, sagt erst ihr
/// Tempo ([`stem_group`]).
pub fn stem_core(targets: &[WarpTarget]) -> Option<StemCore> {
    let class = |long: bool| {
        let mut files: Vec<&WarpTarget> = targets
            .iter()
            .filter(|t| {
                t.duration_seconds >= MIN_STEM_SECONDS && is_long(t.duration_seconds) == long
            })
            .collect();
        files.sort_by(|a, b| b.duration_seconds.total_cmp(&a.duration_seconds));
        files
    };
    let (long, short) = (class(true), class(false));
    let mut same = same_length(&long, |_| SONG_SECONDS);
    let bpm = common_name_bpm(&same);
    same.retain(|t| name_bpm(&t.path).is_none_or(|own| bpm.is_none_or(|bpm| same_tempo(own, bpm))));
    if same.len() >= 2 {
        return Some(StemCore {
            clips: same.iter().map(|t| t.clip).collect(),
            bpm,
            song: true,
            long: true,
        });
    }
    let slack = |longest: f64| (longest * LENGTH_RATIO).max(LENGTH_SECONDS);
    let (long, short) = (same_length(&long, slack), same_length(&short, slack));
    let is_song = long.len() >= short.len();
    let core = if is_song { long } else { short };
    let mut named = core.iter().filter_map(|t| name_bpm(&t.path));
    let bpm = named.next();
    if core.len() < 2 || named.any(|other| Some(other) != bpm) {
        return None;
    }
    Some(StemCore {
        clips: core.iter().map(|t| t.clip).collect(),
        bpm,
        song: false,
        long: is_song,
    })
}

/// Ob eine Datei länger ist als ein Loop.
fn is_long(seconds: f64) -> bool {
    seconds > MAX_LOOP_SECONDS
}

/// Die meisten Dateien aus `files` (von lang nach kurz), die höchstens `slack` (nach der längsten)
/// kürzer sind als die erste davon, bei gleicher Zahl die längeren.
fn same_length<'a>(files: &[&'a WarpTarget], slack: impl Fn(f64) -> f64) -> Vec<&'a WarpTarget> {
    let run = |from: usize| {
        let longest = files.get(from).map_or(0.0, |t| t.duration_seconds);
        let slack = slack(longest);
        files
            .iter()
            .skip(from)
            .take_while(move |t| longest - t.duration_seconds <= slack)
    };
    let from = (0..files.len()).rev().max_by_key(|&from| run(from).count());
    from.map_or_else(Vec::new, |from| run(from).copied().collect())
}

/// Das Tempo, das die meisten Namen nennen, bei Gleichstand das erste.
fn common_name_bpm(files: &[&WarpTarget]) -> Option<f64> {
    let named: Vec<f64> = files.iter().filter_map(|t| name_bpm(&t.path)).collect();
    let votes = |bpm: f64| {
        named
            .iter()
            .filter(|other| same_tempo(bpm, **other))
            .count()
    };
    named.iter().copied().rev().max_by_key(|bpm| votes(*bpm))
}

impl StemCore {
    /// Ob eine Datei außerhalb des Kerns nach Name und Länge dazugehören kann.
    ///
    /// Zu einem ganzen Song gehört auch eine kurze (eine am Ende gekürzte Spur, ein Effekt), sonst
    /// nur eine, die am selben Ort beginnt. Wer ganze Takte füllt, ist ein Loop. Ein anderes Tempo
    /// im Namen schließt aus, bei einer kurzen Datei schon ein Tempo, wenn der Kern keins nennt.
    fn may_join(&self, path: &Path, seconds: f64, beats_per_bar: u32) -> bool {
        let own = name_bpm(path);
        let fits = match (own, self.bpm) {
            (Some(own), Some(core)) => same_tempo(own, core),
            (Some(_), None) => seconds >= MIN_STEM_SECONDS,
            (None, _) => true,
        };
        let is_loop = self
            .bpm
            .or(own)
            .is_some_and(|bpm| fills_whole_bars(seconds, bpm, beats_per_bar));
        let near = seconds >= MIN_STEM_SECONDS && is_long(seconds) == self.long;
        fits && !is_loop && (self.song || near)
    }

    /// Der Kern und alle Dateien aus `targets`, die dazugehören können, in ihrer Reihenfolge.
    fn candidates(&self, targets: &[WarpTarget], beats_per_bar: u32) -> Vec<WarpTarget> {
        let fits = |t: &&WarpTarget| {
            self.clips.contains(&t.clip)
                || self.may_join(&t.path, t.duration_seconds, beats_per_bar)
        };
        targets.iter().filter(fits).cloned().collect()
    }
}

/// Von den Dateien `files` (Pfad und Dauer) die, die zu einem ganzen Song gehören. Sie beginnen
/// alle am Anfang des Songs, auch kurze, damit sie beisammen liegen.
pub fn song_files(
    files: impl IntoIterator<Item = (PathBuf, f64)>,
    beats_per_bar: u32,
) -> Vec<PathBuf> {
    let targets: Vec<WarpTarget> = (0..)
        .zip(files)
        .map(|(i, (path, duration_seconds))| WarpTarget {
            clip: ClipId(i),
            path,
            duration_seconds,
        })
        .collect();
    let Some(core) = stem_core(&targets).filter(|core| core.song) else {
        return Vec::new();
    };
    let files = core.candidates(&targets, beats_per_bar);
    files.into_iter().map(|t| t.path).collect()
}

/// Eine Datei der Ablage und was die Erkennung an ihr fand.
#[derive(Clone, Debug, PartialEq)]
pub struct Heard {
    /// Die Datei.
    pub target: WarpTarget,
    /// Tempo und Schläge, `None` ohne Tempo.
    pub found: Option<Detected>,
}

impl Heard {
    /// Tempo und Schläge, wenn es genug Schläge für ein Tempo sind oder der Name es nennt.
    fn tempo(&self) -> Option<&Detected> {
        let enough = |d: &&Detected| {
            name_bpm(&self.target.path).is_some()
                || d.beats.is_some_and(|b| b.beat_count >= MIN_BEATS)
        };
        self.found.as_ref().filter(enough)
    }

    /// Das Tempo, wenn es feststeht: aus dem Namen oder mit fast allen Schlägen auf Einsätzen.
    fn sure_bpm(&self) -> Option<f64> {
        let found = self.tempo()?;
        let sure = found.beats.is_some_and(|b| b.confidence >= SURE);
        (sure || name_bpm(&self.target.path).is_some()).then_some(found.bpm)
    }

    /// Wie viel die Datei über Tempo und Takt sagt: die Zahl der Schläge, die auf Einsätzen
    /// sitzen, danach die Klarheit der Eins.
    fn weight(&self) -> (f32, f32) {
        let beats = self.tempo().and_then(|f| f.beats);
        beats.map_or((0.0, 0.0), |b| {
            (b.confidence * b.beat_count as f32, b.downbeat_confidence)
        })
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

/// Welche der Dateien `heard` (siehe [`StemCore`]) Stems desselben Songs sind, dazu ihr Tempo aus
/// der Datei mit den meisten sicheren Schlägen.
///
/// * Sind es die Spuren eines ganzen Songs, gehört der Kern immer dazu, egal was die Erkennung
///   sagt. Eine kurze Datei gehört dazu, außer sie füllt beim Tempo des Songs ganze Takte.
/// * Sonst gehört eine Datei des Kerns dazu, außer sie hat sicher ein anderes Tempo.
/// * Eine andere lange Datei gehört dazu, wenn ihr Tempo sicher dasselbe oder nicht zu erkennen ist
///   und sie nicht wie ein Loop genau ganze Takte füllt.
/// * Ist eine Datei auf [`LENGTH_SECONDS`] gleich lang, zählt ein in Dreiern oder Vierern verzähltes
///   Tempo nicht gegen sie.
///
/// Bleiben weniger als zwei vom Kern, sind es keine Stems.
pub fn stem_group(
    heard: &[Heard],
    core: &StemCore,
    beats_per_bar: u32,
) -> (Vec<WarpTarget>, Option<Detected>) {
    let in_core = |h: &Heard| core.clips.contains(&h.target.clip);
    // Das Tempo, dem die meisten sicheren Dateien des Kerns folgen, sonst das mit den meisten
    // Schlägen. Sagt der Kern nichts, die übrigen.
    let votes = |bpm: f64| {
        let same = |h: &&Heard| in_core(h) && h.sure_bpm().is_some_and(|b| same_tempo(b, bpm));
        heard.iter().filter(same).count()
    };
    let mut leader: Option<(&Heard, &Detected)> = None;
    for h in heard {
        let Some(found) = h.tempo() else { continue };
        let rank = |h: &Heard, found: &Detected| (in_core(h), votes(found.bpm), h.weight());
        if leader.is_none_or(|(l, f)| rank(h, found) > rank(l, f)) {
            leader = Some((h, found));
        }
    }
    let belongs = |h: &Heard| {
        if core.song && in_core(h) {
            return true;
        }
        let Some((leader, found)) = leader else {
            // Niemand hat ein Tempo: Länge und Name genügen.
            return core.song || in_core(h);
        };
        let seconds = h.target.duration_seconds;
        let is_loop = fills_whole_bars(seconds, found.bpm, beats_per_bar);
        match h.sure_bpm() {
            // Bei einer kurzen Datei sagt ein geschätztes Tempo nichts.
            _ if seconds < MIN_STEM_SECONDS => !is_loop,
            Some(own) if !same_tempo(own, found.bpm) => {
                let gap = (seconds - leader.target.duration_seconds).abs();
                gap <= LENGTH_SECONDS && miscounted(own, found.bpm)
            }
            _ => in_core(h) || !is_loop,
        }
    };
    let group: Vec<&Heard> = heard.iter().filter(|h| belongs(h)).collect();
    if group.iter().filter(|h| in_core(h)).count() < 2 {
        return (Vec::new(), None);
    }
    // Der Takt kommt aus der Datei mit den meisten sicheren Schlägen in diesem Tempo, bei
    // Gleichstand aus der ersten.
    let mut best: Option<(&Heard, &Detected)> = None;
    if let Some((_, lead)) = leader {
        for h in &group {
            let Some(found) = h.tempo().filter(|f| same_tempo(f.bpm, lead.bpm)) else {
                continue;
            };
            if best.is_none_or(|(b, _)| h.weight() > b.weight()) {
                best = Some((h, found));
            }
        }
    }
    let found = best.map(|(_, found)| found.clone());
    (group.into_iter().map(|h| h.target.clone()).collect(), found)
}

/// Fragt Tempo und Schläge der Dateien ab [`MIN_STEM_SECONDS`], kürzere sagen darüber nichts. Ein
/// Tempo im Namen geht vor der Schätzung, und das des Kerns gilt für alle seine Dateien.
fn listen(
    detector: &dyn TempoDetector,
    files: &[WarpTarget],
    core: &StemCore,
    beats_per_bar: u32,
) -> Vec<Heard> {
    let hear = |target: &WarpTarget| {
        let shared = core.bpm.filter(|_| core.clips.contains(&target.clip));
        let named = name_bpm(&target.path).or(shared);
        let bpm = (target.duration_seconds >= MIN_STEM_SECONDS)
            .then(|| named.or_else(|| detector.detect(&target.path).ok()))
            .flatten();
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
    // Mit eigenem Tempo bleiben nur ganze Songs unberührt, gleich lange Loops passen sich an.
    let core = stem_core(&job.targets).filter(|core| core.long || !job.own_tempo);
    let candidates = core
        .as_ref()
        .map_or_else(Vec::new, |core| core.candidates(&job.targets, bars));
    let (group, stems, found) = match &core {
        None => (Vec::new(), None, None),
        Some(_) if job.own_tempo => {
            let clips = candidates.iter().map(|t| t.clip).collect();
            let action = StemAction::OwnTempo;
            (candidates, Some(StemPlan { clips, action }), None)
        }
        Some(core) => {
            let heard = listen(detector, &candidates, core, bars);
            let (group, found) = stem_group(&heard, core, bars);
            let plan = (!group.is_empty())
                .then(|| plan_stems(detector, &group, found.as_ref(), job.project_bpm, bars));
            (group, plan, found)
        }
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
