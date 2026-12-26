//! Loops beim Import ans Projekt Tempo anpassen (ADR 0048, Nachtrag), ohne gpui.
//!
//! Für jede importierte Datei entscheidet [`plan_for`], ob sie bleibt, gedehnt wird oder
//! übergangen wird. Das Tempo kommt aus dem Dateinamen ("_120bpm") oder aus der Schätzung, bei
//! der Schätzung zählt sie nur, wenn die Schläge bei diesem Tempo sicher sitzen. Halbes und
//! doppeltes Tempo zählen als dasselbe, es gilt das Verhältnis, das 1 am nächsten liegt. Die
//! Dehnung selbst läuft über die vorhandene Pipeline ([`crate::song::stretch`]).

use std::path::{Path, PathBuf};

use rustdaw_model::ClipId;

use crate::song::align::is_reliable;
use crate::song::stretch::{bpm_from_name, stretch_ratio};
use crate::tempo_detect::{BeatInfo, ClipBeats, TempoDetector, file_names};

/// Unterschied zum Projekt Tempo, ab dem gedehnt wird (0,5 %).
pub const TOLERANCE: f64 = 0.005;
/// Längere Dateien ohne Tempo im Namen gelten nicht als Loop und bleiben unberührt.
pub const MAX_LOOP_SECONDS: f64 = 60.0;

/// Warum eine Datei bleibt, wie sie ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SkipReason {
    /// Kein Tempo im Namen und keine Schätzung.
    NoTempo,
    /// Die Schläge der Schätzung sitzen nicht sicher.
    Unsure,
    /// Zu lang für einen Loop, ohne Tempo im Namen.
    TooLong,
    /// Das Verhältnis liegt außerhalb dessen, was die Dehnung annimmt.
    OutOfRange,
}

/// Was mit einer importierten Datei geschieht.
#[derive(Clone, Debug, PartialEq)]
pub enum WarpPlan {
    /// Das Tempo passt schon (innerhalb [`TOLERANCE`]).
    Keep,
    /// Bleibt unberührt.
    Skip(SkipReason),
    /// Wird von `source_bpm` auf das Projekt Tempo gedehnt, danach auf den Takt ausgerichtet,
    /// wenn `beats` (Schläge der Original Datei bei `source_bpm`) sicher sind.
    Stretch {
        /// Tempo der Datei, schon auf halb oder doppelt gefaltet.
        source_bpm: f64,
        /// Schläge der Original Datei.
        beats: Option<BeatInfo>,
    },
}

/// Ein importierter Clip mit seiner Datei und Dauer.
#[derive(Clone, Debug, PartialEq)]
pub struct WarpTarget {
    /// Der Clip.
    pub clip: ClipId,
    /// Pfad der Datei.
    pub path: PathBuf,
    /// Dauer der Datei in Sekunden.
    pub duration_seconds: f64,
}

/// Plan für einen Clip.
#[derive(Clone, Debug, PartialEq)]
pub struct WarpItem {
    /// Der Clip.
    pub clip: ClipId,
    /// Was mit ihm geschieht.
    pub plan: WarpPlan,
}

/// Vom Tempo `source`, `source / 2` und `source * 2` das, dessen Verhältnis zu `project` 1 am
/// nächsten liegt (im Logarithmus gemessen, 70 gegen 140 ist ebenso weit weg wie 280 gegen 140).
pub fn fold_source_bpm(source: f64, project: f64) -> f64 {
    let distance = |c: f64| (c / project).ln().abs();
    [source, source / 2.0, source * 2.0]
        .into_iter()
        .min_by(|a, b| distance(*a).total_cmp(&distance(*b)))
        .unwrap_or(source)
}

/// Rechnet die Schläge der Original Datei auf die gedehnte Datei um (`ratio` ist neue durch alte
/// Dauer, siehe [`stretch_ratio`]).
pub fn scale_beats(beats: &BeatInfo, ratio: f64) -> BeatInfo {
    BeatInfo {
        first_downbeat: beats.first_downbeat * ratio,
        first_audible: beats.first_audible * ratio,
        bar_seconds: beats.bar_seconds * ratio,
        ..*beats
    }
}

/// So viel darf ein Loop von einer ganzen Zahl von Takten abweichen, in Sekunden.
const WHOLE_BARS_SECONDS: f64 = 0.03;

/// Ob eine Datei beim Tempo `bpm` ganze Takte lang ist, auf [`WHOLE_BARS_SECONDS`] genau. Lange
/// Dateien nie, ein ganzer Song passt nur zufällig.
pub fn fills_whole_bars(seconds: f64, bpm: f64, beats_per_bar: u32) -> bool {
    let bar_seconds = 60.0 / bpm * f64::from(beats_per_bar);
    let bars = (seconds / bar_seconds).round();
    let whole = (seconds - bars * bar_seconds).abs() <= WHOLE_BARS_SECONDS;
    seconds <= MAX_LOOP_SECONDS && bars >= 1.0 && whole
}

/// Die Schläge einer Datei, die beim Tempo `bpm` ganze Takte lang ist: sie ist auf Takte
/// geschnitten, also ist ihr Anfang die Eins. Welcher Schlag darin der stärkste ist, zählt dann
/// nicht (ein Bass spielt oft nicht auf der Eins). `None` für jede andere und für lange Dateien.
pub fn whole_bars(seconds: f64, bpm: f64, beats_per_bar: u32) -> Option<BeatInfo> {
    fills_whole_bars(seconds, bpm, beats_per_bar).then(|| BeatInfo {
        first_downbeat: 0.0,
        first_audible: 0.0,
        bar_seconds: 60.0 / bpm * f64::from(beats_per_bar),
        confidence: 1.0,
        downbeat_confidence: 1.0,
        beat_count: (seconds * bpm / 60.0).round() as u32,
    })
}

/// Setzt für jeden Clip in `clips`, der beim Tempo `bpm` ganze Takte lang ist, die Eins an seinen
/// Anfang (siehe [`whole_bars`]). Ohne sichere Schläge bleibt er, wie er ist: ein One-Shot oder ein
/// Stück Gesang liegt da, wo der Nutzer es hingelegt hat.
pub fn start_whole_bars_on_one(
    clips: &mut [ClipBeats],
    targets: &[WarpTarget],
    bpm: f64,
    beats_per_bar: u32,
) {
    for clip in clips {
        let target = targets.iter().find(|t| t.clip == clip.clip);
        let whole = target.and_then(|t| whole_bars(t.duration_seconds, bpm, beats_per_bar));
        if clip.beats.as_ref().is_some_and(is_reliable) {
            clip.beats = whole.or(clip.beats);
        }
    }
}

/// Entscheidet für eine Datei, siehe [`WarpPlan`].
pub fn plan_for(
    detector: &dyn TempoDetector,
    target: &WarpTarget,
    project_bpm: f64,
    beats_per_bar: u32,
) -> WarpPlan {
    let name = file_names(std::slice::from_ref(&target.path))
        .pop()
        .and_then(|n| bpm_from_name(&n));
    if name.is_none() && target.duration_seconds > MAX_LOOP_SECONDS {
        return WarpPlan::Skip(SkipReason::TooLong);
    }
    let raw = match name {
        Some(bpm) => bpm,
        None => match detector.detect(&target.path) {
            Ok(bpm) => bpm,
            Err(_) => return WarpPlan::Skip(SkipReason::NoTempo),
        },
    };
    let source_bpm = fold_source_bpm(raw, project_bpm);
    if (source_bpm / project_bpm - 1.0).abs() <= TOLERANCE {
        return WarpPlan::Keep;
    }
    if stretch_ratio(source_bpm, project_bpm).is_none() {
        return WarpPlan::Skip(SkipReason::OutOfRange);
    }
    let beats = detector
        .beats(&target.path, source_bpm, beats_per_bar)
        .ok()
        .filter(is_reliable);
    // Ein Tempo aus dem Namen ist sicher, eine Schätzung nur mit sicheren Schlägen.
    if name.is_none() && beats.is_none() {
        return WarpPlan::Skip(SkipReason::Unsure);
    }
    let whole = whole_bars(target.duration_seconds, source_bpm, beats_per_bar);
    WarpPlan::Stretch {
        source_bpm,
        beats: beats.map(|beats| whole.unwrap_or(beats)),
    }
}

/// Plan für alle Dateien einer Ablage. Die Datei `except` (die, die das Projekt Tempo setzt)
/// bleibt ([`WarpPlan::Keep`]) und wird nicht noch einmal analysiert.
pub fn plan_drop(
    detector: &dyn TempoDetector,
    targets: &[WarpTarget],
    project_bpm: f64,
    beats_per_bar: u32,
    except: Option<&Path>,
) -> Vec<WarpItem> {
    targets
        .iter()
        .map(|target| WarpItem {
            clip: target.clip,
            plan: if except == Some(target.path.as_path()) {
                WarpPlan::Keep
            } else {
                plan_for(detector, target, project_bpm, beats_per_bar)
            },
        })
        .collect()
}

/// Die Clips mit Datei, die nicht gedehnt werden (sie richtet die normale Ausrichtung aus).
pub fn without_stretched(
    jobs: Vec<(ClipId, PathBuf)>,
    warps: &[WarpItem],
) -> Vec<(ClipId, PathBuf)> {
    jobs.into_iter()
        .filter(|(clip, _)| {
            !warps
                .iter()
                .any(|w| w.clip == *clip && matches!(w.plan, WarpPlan::Stretch { .. }))
        })
        .collect()
}

/// Text der Statusleiste, wenn `count` Loops ans Tempo gedehnt werden.
pub fn warp_message(count: usize, bpm: f64) -> String {
    let bpm = crate::transport::bpm_label(bpm as f32);
    match count {
        1 => format!("1 Loop wird auf {bpm} BPM gedehnt"),
        n => format!("{n} Loops werden auf {bpm} BPM gedehnt"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Tempo und Sicherheit je Dateiname, zählt die Aufrufe von `beats`.
    struct Fake {
        beat_calls: AtomicUsize,
        confidence: f32,
    }

    impl Fake {
        fn new(confidence: f32) -> Self {
            Self {
                beat_calls: AtomicUsize::new(0),
                confidence,
            }
        }
    }

    impl TempoDetector for Fake {
        fn detect(&self, path: &Path) -> Result<f64, String> {
            match path.file_name().and_then(|n| n.to_str()) {
                Some("a.wav") => Ok(100.0),
                Some("same.wav") => Ok(120.2),
                Some("slow.wav") => Ok(70.0),
                Some("fast.wav") => Ok(240.0),
                _ => Err("kein Tempo".to_owned()),
            }
        }

        fn beats(&self, _path: &Path, bpm: f64, beats_per_bar: u32) -> Result<BeatInfo, String> {
            self.beat_calls.fetch_add(1, Ordering::SeqCst);
            Ok(BeatInfo {
                first_downbeat: 0.1,
                first_audible: 0.05,
                bar_seconds: 60.0 / bpm * f64::from(beats_per_bar),
                confidence: self.confidence,
                downbeat_confidence: 0.9,
                beat_count: 64,
            })
        }
    }

    fn target(name: &str, seconds: f64) -> WarpTarget {
        WarpTarget {
            clip: ClipId(1),
            path: PathBuf::from("/m").join(name),
            duration_seconds: seconds,
        }
    }

    #[test]
    fn folding_picks_the_factor_closest_to_one() {
        assert_eq!(fold_source_bpm(70.0, 140.0), 140.0);
        assert_eq!(fold_source_bpm(280.0, 140.0), 140.0);
        assert_eq!(fold_source_bpm(140.0, 140.0), 140.0);
        assert_eq!(fold_source_bpm(100.0, 120.0), 100.0);
        // 85 gegen 120: 85 (0,71) liegt näher an 1 als 170 (1,42).
        assert_eq!(fold_source_bpm(85.0, 120.0), 85.0);
        assert_eq!(fold_source_bpm(95.0, 120.0), 95.0);
        assert_eq!(fold_source_bpm(160.0, 100.0), 80.0);
        assert_eq!(fold_source_bpm(180.0, 100.0), 90.0);
    }

    #[test]
    fn a_file_of_whole_bars_begins_on_the_one() {
        // Vier Takte bei 92 BPM.
        let four = 4.0 * 4.0 * 60.0 / 92.0;
        for (seconds, whole) in [
            (four, true),
            (four + 0.02, true),
            (four + 0.1, false),
            (four * 1.125, false),
            (0.01, false),
            // Ein ganzer Song kann zufällig passen.
            (four * 10.0, false),
        ] {
            assert_eq!(whole_bars(seconds, 92.0, 4).is_some(), whole, "{seconds}");
        }
    }

    #[test]
    fn beats_scale_with_the_stretch_ratio() {
        let b = BeatInfo {
            first_downbeat: 1.0,
            first_audible: 0.5,
            bar_seconds: 2.0,
            confidence: 0.8,
            downbeat_confidence: 0.7,
            beat_count: 64,
        };
        let s = scale_beats(&b, 0.5);
        assert_eq!(s.first_downbeat, 0.5);
        assert_eq!(s.first_audible, 0.25);
        assert_eq!(s.bar_seconds, 1.0);
        assert_eq!(s.confidence, 0.8);
    }

    #[test]
    fn a_tempo_in_the_name_wins_and_needs_no_confidence() {
        let d = Fake::new(0.1);
        let plan = plan_for(&d, &target("loop_90bpm.wav", 8.0), 120.0, 4);
        let WarpPlan::Stretch { source_bpm, beats } = plan else {
            panic!("{plan:?}")
        };
        assert_eq!(source_bpm, 90.0);
        assert!(beats.is_none(), "unsichere Schläge richten nicht aus");
    }

    #[test]
    fn an_estimate_stretches_when_the_beats_are_confident() {
        let d = Fake::new(0.9);
        let plan = plan_for(&d, &target("a.wav", 8.0), 120.0, 4);
        let WarpPlan::Stretch { source_bpm, beats } = plan else {
            panic!("{plan:?}")
        };
        assert_eq!(source_bpm, 100.0);
        assert!(beats.is_some());
    }

    #[test]
    fn an_unsure_estimate_is_skipped() {
        let d = Fake::new(0.2);
        assert_eq!(
            plan_for(&d, &target("a.wav", 8.0), 120.0, 4),
            WarpPlan::Skip(SkipReason::Unsure)
        );
    }

    #[test]
    fn no_tempo_and_long_files_are_skipped() {
        let d = Fake::new(0.9);
        assert_eq!(
            plan_for(&d, &target("pad.wav", 8.0), 120.0, 4),
            WarpPlan::Skip(SkipReason::NoTempo)
        );
        assert_eq!(
            plan_for(&d, &target("a.wav", 61.0), 120.0, 4),
            WarpPlan::Skip(SkipReason::TooLong)
        );
        // Mit Tempo im Namen darf die Datei lang sein.
        assert!(matches!(
            plan_for(&d, &target("song_100bpm.wav", 200.0), 120.0, 4),
            WarpPlan::Stretch { .. }
        ));
    }

    #[test]
    fn a_tempo_within_the_tolerance_is_kept_without_analysis() {
        let d = Fake::new(0.9);
        assert_eq!(
            plan_for(&d, &target("same.wav", 8.0), 120.0, 4),
            WarpPlan::Keep
        );
        assert_eq!(d.beat_calls.load(Ordering::SeqCst), 0);
        assert_eq!(
            plan_for(&d, &target("x_120bpm.wav", 8.0), 120.0, 4),
            WarpPlan::Keep
        );
    }

    #[test]
    fn half_and_double_tempo_fit_without_stretching() {
        let d = Fake::new(0.9);
        assert_eq!(
            plan_for(&d, &target("slow.wav", 8.0), 140.0, 4),
            WarpPlan::Keep
        );
        assert_eq!(
            plan_for(&d, &target("fast.wav", 8.0), 120.0, 4),
            WarpPlan::Keep
        );
        // 70 gegen 130: 140 (Faktor 1,08) statt 70 (0,54).
        let WarpPlan::Stretch { source_bpm, .. } = plan_for(&d, &target("slow.wav", 8.0), 130.0, 4)
        else {
            panic!("stretch")
        };
        assert_eq!(source_bpm, 140.0);
    }

    #[test]
    fn stretched_clips_leave_the_plain_alignment() {
        let jobs = vec![
            (ClipId(1), PathBuf::from("/a")),
            (ClipId(2), PathBuf::from("/b")),
        ];
        let warps = [
            WarpItem {
                clip: ClipId(1),
                plan: WarpPlan::Stretch {
                    source_bpm: 90.0,
                    beats: None,
                },
            },
            WarpItem {
                clip: ClipId(2),
                plan: WarpPlan::Keep,
            },
        ];
        assert_eq!(
            without_stretched(jobs, &warps),
            vec![(ClipId(2), PathBuf::from("/b"))]
        );
        assert_eq!(warp_message(1, 120.0), "1 Loop wird auf 120 BPM gedehnt");
        assert_eq!(warp_message(3, 120.0), "3 Loops werden auf 120 BPM gedehnt");
    }

    #[test]
    fn a_drop_plans_every_file_and_spares_the_tempo_setter() {
        let d = Fake::new(0.9);
        let mut t1 = target("a.wav", 8.0);
        t1.clip = ClipId(1);
        let mut t2 = target("same.wav", 8.0);
        t2.clip = ClipId(2);
        let mut t3 = target("pad.wav", 8.0);
        t3.clip = ClipId(3);
        let mut t4 = target("x_90bpm.wav", 8.0);
        t4.clip = ClipId(4);
        let first = t1.path.clone();
        let items = plan_drop(&d, &[t1, t2, t3, t4], 120.0, 4, Some(&first));
        let plans: Vec<_> = items.iter().map(|i| (i.clip, i.plan.clone())).collect();
        assert_eq!(items.len(), 4);
        assert_eq!(plans[0], (ClipId(1), WarpPlan::Keep));
        assert_eq!(plans[1], (ClipId(2), WarpPlan::Keep));
        assert_eq!(plans[2], (ClipId(3), WarpPlan::Skip(SkipReason::NoTempo)));
        assert!(matches!(plans[3].1, WarpPlan::Stretch { source_bpm, .. } if source_bpm == 90.0));
    }
}
