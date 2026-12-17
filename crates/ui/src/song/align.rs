//! Clips auf den Takt ausrichten, ohne gpui.
//!
//! Die Beat Erkennung ([`crate::tempo_detect::BeatInfo`]) liefert die Zeit des ersten Taktanfangs
//! in der Datei. Hier wird daraus ein Edit: der erste Taktanfang des Clips soll auf einer
//! Taktlinie liegen. Rechnung siehe
//! [0047-takt-ausrichtung.md](../../../../docs/decisions/0047-takt-ausrichtung.md).

use rustdaw_model::{ClipId, Project, TempoMap, Tick, TimeSig};

use crate::history::{Commands, Edit, SetTempoEdit};
use crate::song::import::AssetInfo;
use crate::tempo_detect::BeatInfo;
use crate::timeline::edit::ReplaceClipEdit;
use crate::timeline::group::GroupClipEdit;

/// Liegt der Taktanfang näher als so viele Sekunden an der Taktlinie, ist nichts zu tun.
pub const SKIP_SECONDS: f64 = 0.005;
/// Hörbares Material vor dem Taktanfang, das mindestens so lang ist, gilt als Auftakt und bleibt.
pub const PICKUP_SECONDS: f64 = 0.03;
/// Darunter gilt die Erkennung der Schläge als unsicher, der Clip bleibt.
pub const MIN_CONFIDENCE: f32 = 0.5;

/// Ob die Schläge sicher genug sitzen, um einen Clip danach auszurichten.
pub fn is_reliable(beats: &BeatInfo) -> bool {
    beats.confidence >= MIN_CONFIDENCE
}

/// Schläge je Takt (Viertel, mindestens 1) der Taktart, das Tempo zählt in Vierteln.
pub fn beats_per_bar(sig: TimeSig) -> u32 {
    let _ = sig;
    0
}

/// Die Tempo Karte des Projekts mit dem Tempo `bpm` der Transportleiste ab Tick 0. Die Karte
/// des Projekts pflegt die Oberfläche nicht mit (siehe `song::publish::build_snapshot`).
pub fn tempo_map_at(project: &Project, bpm: f64) -> TempoMap {
    let _ = (project, bpm);
    TempoMap::default()
}

/// Sekunden im Material der Datei als `offset` eines Clips.
pub fn seconds_to_offset(asset: &AssetInfo, seconds: f64) -> Tick {
    let _ = (asset, seconds);
    Tick::ZERO
}

/// `offset` eines Clips als Sekunden im Material der Datei.
pub fn offset_to_seconds(asset: &AssetInfo, offset: Tick) -> f64 {
    let _ = (asset, offset);
    0.0
}

/// Die Taktlinie, die `tick` am nächsten liegt (bei Gleichstand die frühere).
pub fn nearest_bar_tick(map: &TempoMap, tick: Tick) -> Tick {
    let _ = (map, tick);
    Tick::ZERO
}

/// Edit, der den ersten Taktanfang von `clip` auf eine Taktlinie legt: Beginn, Offset und Länge
/// ändern sich, das Ende des Materials bleibt. `None` bei MIDI, unbekanntem Clip, schon
/// ausgerichtetem Clip oder wenn nichts zu retten ist.
pub fn align_edit(
    project: &Project,
    map: &TempoMap,
    asset: &AssetInfo,
    clip: ClipId,
    beats: &BeatInfo,
) -> Option<ReplaceClipEdit> {
    let _ = (project, map, asset, clip, beats);
    None
}

/// Tempo und Ausrichtung als ein Schritt der Historie.
#[derive(Clone, Debug, PartialEq)]
pub struct TempoAlignEdit {
    /// Die Tempo Änderung.
    pub tempo: SetTempoEdit,
    /// Die Ausrichtung der Clips.
    pub clips: GroupClipEdit,
}

impl Edit for TempoAlignEdit {
    fn apply(&self, out: &mut Commands) {
        let _ = out;
    }

    fn revert(&self, out: &mut Commands) {
        let _ = out;
    }

    fn label(&self) -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::edit::ClipEditKind;
    use rustdaw_model::{AssetId, Clip, ClipContent, Fades, PPQ, Rgb, Track, TrackId, TrackKind};
    use rustdaw_protocol::Command;
    use std::path::PathBuf;

    /// 120 BPM in 4/4: ein Takt hat 3840 Ticks und dauert 2 Sekunden, 1920 Ticks je Sekunde.
    const BAR: u64 = 4 * PPQ;

    fn asset() -> AssetInfo {
        AssetInfo {
            path: PathBuf::from("/a/loop.wav"),
            duration_seconds: 10.0,
            nominal_ticks: Tick(19_200),
            peaks: vec![0.5],
            detail: None,
        }
    }

    fn project(start: u64, offset: u64, length: u64) -> Project {
        let mut p = Project::new("T");
        let mut t = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        t.clips = vec![Clip {
            id: ClipId(1),
            start: Tick(start),
            length: Tick(length),
            offset: Tick(offset),
            name: "Loop".to_owned(),
            color: None,
            content: ClipContent::Audio {
                asset: AssetId(1),
                gain_db: 0.0,
                fades: Fades::NONE,
            },
        }];
        p.tracks = vec![t];
        p
    }

    fn beats(first_downbeat: f64, first_audible: f64) -> BeatInfo {
        BeatInfo {
            first_downbeat,
            first_audible,
            bar_seconds: 2.0,
            confidence: 0.9,
            downbeat_confidence: 0.8,
        }
    }

    fn map() -> TempoMap {
        tempo_map_at(&Project::new("T"), 120.0)
    }

    fn aligned(p: &Project, b: &BeatInfo) -> Option<Clip> {
        let edit = align_edit(p, &map(), &asset(), ClipId(1), b)?;
        assert_eq!(edit.kind, ClipEditKind::Align);
        Some(edit.after.expect("after").clip)
    }

    #[test]
    fn the_tempo_map_takes_the_transport_tempo() {
        let m = tempo_map_at(&Project::new("T"), 90.0);
        assert!((m.tempo_at(Tick::ZERO) - 90.0).abs() < 1e-9);
        assert!((map().tick_to_seconds(Tick(1920)) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn beats_per_bar_counts_quarters() {
        assert_eq!(beats_per_bar(TimeSig::COMMON), 4);
        assert_eq!(beats_per_bar(TimeSig::new(3, 4).unwrap()), 3);
        assert_eq!(beats_per_bar(TimeSig::new(6, 8).unwrap()), 3);
    }

    #[test]
    fn seconds_and_offset_convert_through_the_file_duration() {
        let a = asset();
        assert_eq!(seconds_to_offset(&a, 0.5), Tick(960));
        assert!((offset_to_seconds(&a, Tick(960)) - 0.5).abs() < 1e-9);
        assert_eq!(seconds_to_offset(&a, 0.0), Tick::ZERO);
        assert_eq!(seconds_to_offset(&a, -1.0), Tick::ZERO);
    }

    #[test]
    fn the_nearest_bar_line_wins_and_ties_go_early() {
        let m = map();
        assert_eq!(nearest_bar_tick(&m, Tick(1000)), Tick(0));
        assert_eq!(nearest_bar_tick(&m, Tick(2000)), Tick(BAR));
        assert_eq!(nearest_bar_tick(&m, Tick(BAR)), Tick(BAR));
        assert_eq!(nearest_bar_tick(&m, Tick(BAR / 2)), Tick(0));
    }

    #[test]
    fn lead_in_silence_is_trimmed_and_the_clip_keeps_its_bar() {
        let p = project(0, 0, 19_200);
        let c = aligned(&p, &beats(0.4, 0.4)).expect("edit");
        assert_eq!(c.start, Tick(0));
        assert_eq!(c.offset, Tick(768));
        assert_eq!(
            c.length,
            Tick(19_200 - 768),
            "the end of the material stays"
        );
    }

    #[test]
    fn a_clip_on_a_bar_keeps_that_bar_even_for_a_late_downbeat() {
        let p = project(BAR, 0, 19_200);
        let c = aligned(&p, &beats(1.7, 1.7)).expect("edit");
        assert_eq!(c.start, Tick(BAR));
        assert_eq!(c.offset, Tick(3264));
    }

    #[test]
    fn a_downbeat_within_five_milliseconds_does_nothing() {
        let p = project(0, 0, 19_200);
        assert_eq!(aligned(&p, &beats(0.003, 0.003)), None);
        assert_eq!(aligned(&p, &beats(0.0, 0.0)), None);
    }

    #[test]
    fn aligning_twice_changes_nothing_the_second_time() {
        let mut p = project(0, 0, 19_200);
        let info = beats(0.4, 0.4);
        let edit = align_edit(&p, &map(), &asset(), ClipId(1), &info).expect("edit");
        edit.apply_project(&mut p);
        assert_eq!(align_edit(&p, &map(), &asset(), ClipId(1), &info), None);
    }

    #[test]
    fn a_pickup_plays_before_the_bar() {
        // Clip auf Takt 2, Material ab 0,1 s hörbar, Taktanfang bei 0,5 s.
        let p = project(BAR, 0, 19_200);
        let c = aligned(&p, &beats(0.5, 0.1)).expect("edit");
        assert_eq!(c.offset, Tick(192), "the pickup stays in the clip");
        assert_eq!(c.start, Tick(3072));
        // Der Taktanfang (Offset 960) liegt jetzt genau auf Takt 2.
        assert_eq!(c.start.0 + (960 - c.offset.0), BAR);
    }

    #[test]
    fn a_pickup_before_bar_one_is_trimmed() {
        let p = project(0, 0, 19_200);
        let c = aligned(&p, &beats(0.5, 0.1)).expect("edit");
        assert_eq!(c.start, Tick(0));
        assert_eq!(c.offset, Tick(960));
    }

    #[test]
    fn audio_within_thirty_milliseconds_before_the_downbeat_is_no_pickup() {
        let p = project(BAR, 0, 19_200);
        let c = aligned(&p, &beats(0.5, 0.48)).expect("edit");
        assert_eq!(c.start, Tick(BAR));
        assert_eq!(c.offset, Tick(960));
    }

    #[test]
    fn a_clip_off_the_grid_moves_to_the_nearest_bar() {
        // Beginn bei 5000 Ticks, Taktanfang 0,2 s später bei 5384: Takt 2 (3840) ist am nächsten.
        let p = project(5000, 0, 10_000);
        let c = aligned(&p, &beats(0.2, 0.2)).expect("edit");
        assert_eq!(c.start, Tick(BAR));
        assert_eq!(c.offset, Tick(384));
    }

    #[test]
    fn the_first_downbeat_inside_the_clip_is_used_after_a_cut() {
        // Beginn des Clips bei 1,0 s im Material (Offset 1920): der erste Taktanfang im Clip ist
        // 0,4 s + 2,0 s = 2,4 s, er liegt 1,4 s hinter dem Beginn bei 3,4 s auf der Zeitleiste,
        // Takt 3 (7680) ist am nächsten. Das hörbare Material davor bleibt als Auftakt.
        let p = project(BAR, 1920, 10_000);
        let c = aligned(&p, &beats(0.4, 0.4)).expect("edit");
        assert_eq!(c.offset, Tick(1920));
        assert_eq!(
            c.start.0 + (seconds_to_offset(&asset(), 2.4).0 - c.offset.0),
            2 * BAR
        );
    }

    #[test]
    fn no_audio_clip_or_unknown_clip_gives_none() {
        let p = project(0, 0, 19_200);
        assert_eq!(
            align_edit(&p, &map(), &asset(), ClipId(9), &beats(0.4, 0.4)),
            None
        );
        let mut midi = p.clone();
        midi.tracks[0].clips[0].content = ClipContent::Midi { notes: Vec::new() };
        assert_eq!(
            align_edit(&midi, &map(), &asset(), ClipId(1), &beats(0.4, 0.4)),
            None
        );
    }

    #[test]
    fn a_downbeat_behind_the_end_gives_none() {
        let p = project(0, 0, 960);
        assert_eq!(aligned(&p, &beats(5.0, 5.0)), None);
    }

    #[test]
    fn unsure_beats_are_not_reliable() {
        assert!(is_reliable(&beats(0.4, 0.4)));
        let mut weak = beats(0.4, 0.4);
        weak.confidence = 0.3;
        assert!(!is_reliable(&weak));
    }

    #[test]
    fn tempo_and_alignment_are_one_undo_step() {
        let mut p = project(0, 0, 19_200);
        let original = p.tracks[0].clips[0].clone();
        let one = align_edit(&p, &map(), &asset(), ClipId(1), &beats(0.4, 0.4)).expect("edit");
        let edit = TempoAlignEdit {
            tempo: SetTempoEdit {
                from: 120.0,
                to: 128.0,
            },
            clips: GroupClipEdit {
                kind: ClipEditKind::Align,
                edits: vec![one],
            },
        };
        edit.apply_project(&mut p);
        assert_ne!(p.tracks[0].clips[0], original);
        edit.revert_project(&mut p);
        assert_eq!(p.tracks[0].clips[0], original);
        let (mut apply, mut revert) = (Vec::new(), Vec::new());
        edit.apply(&mut apply);
        edit.revert(&mut revert);
        assert_eq!(apply, vec![Command::SetTempo { bpm: 128.0 }]);
        assert_eq!(revert, vec![Command::SetTempo { bpm: 120.0 }]);
        let label = edit.label();
        assert!(
            label.contains("128") && label.contains("ausrichten"),
            "{label}"
        );
    }
}
