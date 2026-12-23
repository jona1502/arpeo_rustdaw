//! Akkord Spur der Zeitleiste ohne gpui: die Bezugsspur, die Abbildung der erkannten Abschnitte
//! mehrerer Clips auf die Zeitleiste, das Zusammenfassen gleicher Akkorde und die Treffertests
//! (siehe ADR 0035, Späterer Einsatz).
//!
//! Die Spur ist abgeleitet: sie wird aus der Erkennung gerechnet und nie im Projekt gespeichert.

use std::sync::Arc;

use rustdaw_model::{Project, TempoMap, Tick, TrackId, TrackKind};

use super::looprange::LoopRange;
use crate::chords::{ChordBlock, ChordReport, ChordRequest, blocks};
use crate::design::{CHORD_LANE_H, HEADER_H, TEMPO_LANE_H};

/// Alle Audio Spuren in Spurreihenfolge, als Auswahl für die Bezugsspur.
pub fn audio_tracks(project: &Project) -> Vec<(TrackId, String)> {
    project
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio)
        .map(|t| (t.id, t.name.clone()))
        .collect()
}

/// Die Bezugsspur der Akkord Spur: die gewählte, solange es sie noch als Audio Spur gibt, sonst
/// die erste Audio Spur, sonst `None`.
pub fn reference_track(project: &Project, choice: Option<TrackId>) -> Option<TrackId> {
    let is_audio = |id: TrackId| {
        project
            .track(id)
            .is_some_and(|t| t.kind == TrackKind::Audio)
    };
    choice.filter(|id| is_audio(*id)).or_else(|| {
        project
            .tracks
            .iter()
            .find(|t| t.kind == TrackKind::Audio)
            .map(|t| t.id)
    })
}

/// Fasst aneinander grenzende Blöcke mit gleichem Namen zusammen. Die Zuverlässigkeit des
/// Ergebnisses ist der nach Länge gewichtete Mittelwert. Erwartet nach Beginn sortierte,
/// überlappungsfreie Blöcke.
pub fn merge_blocks(blocks: Vec<ChordBlock>) -> Vec<ChordBlock> {
    // Gewichtete Summe der Zuverlässigkeit des laufenden Blocks.
    let mut weighted = 0.0f64;
    let mut out: Vec<ChordBlock> = Vec::with_capacity(blocks.len());
    for block in blocks {
        let len = (block.end.0 - block.start.0) as f64;
        match out.last_mut() {
            Some(last) if last.end == block.start && last.label == block.label => {
                weighted += f64::from(block.confidence) * len;
                last.end = block.end;
                let total = (last.end.0 - last.start.0) as f64;
                last.confidence = (weighted / total) as f32;
            }
            _ => {
                weighted = f64::from(block.confidence) * len;
                out.push(block);
            }
        }
    }
    out
}

/// Die Blöcke der Spur aus den Ergebnissen aller Clips der Bezugsspur: jeder Clip legt seine
/// Abschnitte über `tempo` auf die Zeitleiste (an Clip Grenzen abgeschnitten), überlappende Clips
/// geben dem späteren den Vorrang, gleiche Nachbarn werden zusammengefasst, "kein Akkord" fällt
/// weg.
pub fn lane_blocks(
    parts: &[(ChordRequest, Arc<ChordReport>)],
    tempo: &TempoMap,
) -> Vec<ChordBlock> {
    let mut all: Vec<ChordBlock> = parts
        .iter()
        .flat_map(|(request, report)| blocks(report, request, tempo))
        .collect();
    all.sort_by_key(|b| (b.start, b.end));
    // Der spätere Block gewinnt: der frühere endet, wo der spätere beginnt.
    for i in 1..all.len() {
        let start = all[i].start;
        if all[i - 1].end > start {
            all[i - 1].end = start;
        }
    }
    all.retain(|b| b.end > b.start);
    let mut merged = merge_blocks(all);
    merged.retain(|b| b.label.is_some());
    merged
}

/// Der Block, der `tick` überdeckt (Beginn inklusive, Ende exklusiv).
pub fn block_at(blocks: &[ChordBlock], tick: Tick) -> Option<&ChordBlock> {
    blocks.iter().find(|b| b.start <= tick && tick < b.end)
}

/// Der Zeitbereich eines Blocks als Schleifenbereich.
pub fn block_range(block: &ChordBlock) -> Option<LoopRange> {
    LoopRange::new(block.start, block.end)
}

/// Ob die Höhe `y` (lokal zur Zeitleiste) in der Akkord Spur liegt. `header_h` ist die Höhe des
/// ganzen Kopfbereichs mit Spur, `lane_h` die der Spur an dessen Ende.
pub fn in_lane(y: f32, header_h: f32, lane_h: f32) -> bool {
    lane_h > 0.0 && y >= header_h - lane_h && y < header_h
}

/// Höhe des Kopfbereichs über den Spurzeilen: Lineal und Sektionen, bei eingeschalteter
/// Akkord Spur diese, bei eingeschalteter Tempo Spur diese darunter, bei eingeschalteter Master
/// Spur darunter eine Spurzeile (`master_lane_h`, sonst 0). Die Spurliste legt ihre Zeilen auf
/// dieselbe Höhe (siehe `song::master_row`).
pub fn header_height(chord_on: bool, tempo_on: bool, master_lane_h: f32) -> f32 {
    HEADER_H
        + if chord_on { CHORD_LANE_H } else { 0.0 }
        + if tempo_on { TEMPO_LANE_H } else { 0.0 }
        + master_lane_h.max(0.0)
}

/// Zuverlässigkeit als Text, etwa "85 %".
pub fn confidence_text(confidence: f32) -> String {
    let c = if confidence.is_nan() { 0.0 } else { confidence };
    format!("{} %", (c.clamp(0.0, 1.0) * 100.0).round() as u32)
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_header_grows_by_the_chord_lane_and_the_master_lane() {
        use crate::design::TRACK_ROW_H;
        assert_eq!(header_height(false, false, 0.0), HEADER_H);
        assert_eq!(header_height(true, false, 0.0), HEADER_H + CHORD_LANE_H);
        assert_eq!(
            header_height(false, false, TRACK_ROW_H),
            HEADER_H + TRACK_ROW_H
        );
        assert_eq!(
            header_height(true, false, TRACK_ROW_H),
            HEADER_H + CHORD_LANE_H + TRACK_ROW_H
        );
        assert_eq!(
            header_height(false, false, -3.0),
            HEADER_H,
            "negativ zählt nicht"
        );
    }

    #[test]
    fn the_tempo_lane_adds_its_height_below_the_chord_lane() {
        use crate::design::{TEMPO_LANE_H, TRACK_ROW_H};
        assert_eq!(header_height(false, true, 0.0), HEADER_H + TEMPO_LANE_H);
        assert_eq!(
            header_height(true, true, TRACK_ROW_H),
            HEADER_H + CHORD_LANE_H + TEMPO_LANE_H + TRACK_ROW_H
        );
    }

    #[test]
    fn the_chord_lane_sits_above_the_master_lane() {
        use crate::design::TRACK_ROW_H;
        let h = header_height(true, false, TRACK_ROW_H);
        let chord_bottom = h - TRACK_ROW_H;
        assert!(in_lane(chord_bottom - 1.0, chord_bottom, CHORD_LANE_H));
        assert!(!in_lane(chord_bottom, chord_bottom, CHORD_LANE_H));
        assert!(in_lane(chord_bottom, h, TRACK_ROW_H));
        assert!(!in_lane(h, h, TRACK_ROW_H));
    }

    use super::*;
    use crate::chords::ChordSpan;
    use rustdaw_model::{Rgb, Track};
    use std::path::PathBuf;

    fn block(start: u64, end: u64, label: Option<&str>, confidence: f32) -> ChordBlock {
        ChordBlock {
            start: Tick(start),
            end: Tick(end),
            label: label.map(str::to_string),
            sym: None,
            confidence,
        }
    }

    fn span(start: f64, end: f64, label: Option<&str>) -> ChordSpan {
        ChordSpan {
            start_sec: start,
            end_sec: end,
            label: label.map(str::to_string),
            sym: None,
            confidence: 0.8,
        }
    }

    /// Ergebnis und Anfrage für einen Clip von `start` bis `end` Ticks.
    fn part(start: u64, end: u64, spans: Vec<ChordSpan>) -> (ChordRequest, Arc<ChordReport>) {
        (
            ChordRequest {
                path: PathBuf::from("/m/a.wav"),
                src_start_sec: 0.0,
                len_sec: (end - start) as f64 / 1920.0,
                clip_start: Tick(start),
                clip_end: Tick(end),
            },
            Arc::new(ChordReport {
                key: None,
                key_sym: None,
                spans,
            }),
        )
    }

    fn labels(blocks: &[ChordBlock]) -> Vec<(u64, u64, &str)> {
        blocks
            .iter()
            .map(|b| (b.start.0, b.end.0, b.label.as_deref().unwrap_or("-")))
            .collect()
    }

    // 120 BPM: eine Sekunde sind 1920 Ticks.
    fn tempo() -> TempoMap {
        TempoMap::default()
    }

    #[test]
    fn segments_of_several_clips_land_at_their_clip_starts() {
        let parts = [
            part(
                0,
                3840,
                vec![span(0.0, 1.0, Some("C")), span(1.0, 2.0, Some("G"))],
            ),
            part(7680, 11_520, vec![span(0.0, 2.0, Some("F"))]),
        ];
        let blocks = lane_blocks(&parts, &tempo());
        assert_eq!(
            labels(&blocks),
            vec![(0, 1920, "C"), (1920, 3840, "G"), (7680, 11_520, "F")]
        );
    }

    #[test]
    fn a_tempo_change_stretches_the_blocks_over_the_tempo_map() {
        let mut map = tempo();
        map.set_tempo(Tick(0), 60.0);
        // 60 BPM: eine Sekunde sind 960 Ticks.
        let parts = [part(
            0,
            1920,
            vec![span(0.0, 1.0, Some("C")), span(1.0, 2.0, Some("D"))],
        )];
        let blocks = lane_blocks(&parts, &map);
        assert_eq!(labels(&blocks), vec![(0, 960, "C"), (960, 1920, "D")]);
    }

    #[test]
    fn clip_boundaries_cut_chords() {
        // Der Akkord läuft in der Analyse länger als der Clip.
        let parts = [part(1920, 3840, vec![span(0.0, 5.0, Some("Am"))])];
        let blocks = lane_blocks(&parts, &tempo());
        assert_eq!(labels(&blocks), vec![(1920, 3840, "Am")]);
    }

    #[test]
    fn a_gap_between_clips_stays_empty_and_blocks_do_not_merge_over_it() {
        let parts = [
            part(0, 1920, vec![span(0.0, 1.0, Some("C"))]),
            part(3840, 5760, vec![span(0.0, 1.0, Some("C"))]),
        ];
        let blocks = lane_blocks(&parts, &tempo());
        assert_eq!(labels(&blocks), vec![(0, 1920, "C"), (3840, 5760, "C")]);
    }

    #[test]
    fn the_same_chord_across_touching_clips_is_one_block() {
        let parts = [
            part(0, 1920, vec![span(0.0, 1.0, Some("C"))]),
            part(1920, 3840, vec![span(0.0, 1.0, Some("C"))]),
        ];
        let blocks = lane_blocks(&parts, &tempo());
        assert_eq!(labels(&blocks), vec![(0, 3840, "C")]);
    }

    #[test]
    fn adjacent_identical_chords_merge_with_weighted_confidence() {
        let merged = merge_blocks(vec![
            block(0, 1000, Some("C"), 1.0),
            block(1000, 4000, Some("C"), 0.4),
            block(4000, 5000, Some("G"), 0.5),
            block(5000, 6000, Some("C"), 0.5),
        ]);
        assert_eq!(
            labels(&merged),
            vec![(0, 4000, "C"), (4000, 5000, "G"), (5000, 6000, "C")]
        );
        assert!((merged[0].confidence - 0.55).abs() < 1e-6);
    }

    #[test]
    fn blocks_with_a_gap_do_not_merge() {
        let merged = merge_blocks(vec![
            block(0, 1000, Some("C"), 0.5),
            block(1001, 2000, Some("C"), 0.5),
        ]);
        assert_eq!(merged.len(), 2);
    }

    #[test]
    fn no_chord_segments_leave_no_block_and_split_equal_neighbours() {
        let parts = [part(
            0,
            5760,
            vec![
                span(0.0, 1.0, Some("C")),
                span(1.0, 2.0, None),
                span(2.0, 3.0, Some("C")),
            ],
        )];
        let blocks = lane_blocks(&parts, &tempo());
        assert_eq!(labels(&blocks), vec![(0, 1920, "C"), (3840, 5760, "C")]);
    }

    #[test]
    fn overlapping_clips_give_the_later_one_priority() {
        let parts = [
            part(0, 3840, vec![span(0.0, 2.0, Some("C"))]),
            part(1920, 5760, vec![span(0.0, 2.0, Some("G"))]),
        ];
        let blocks = lane_blocks(&parts, &tempo());
        assert_eq!(labels(&blocks), vec![(0, 1920, "C"), (1920, 5760, "G")]);
    }

    #[test]
    fn parts_in_any_order_give_sorted_blocks() {
        let parts = [
            part(3840, 5760, vec![span(0.0, 1.0, Some("G"))]),
            part(0, 1920, vec![span(0.0, 1.0, Some("C"))]),
        ];
        let blocks = lane_blocks(&parts, &tempo());
        assert_eq!(labels(&blocks), vec![(0, 1920, "C"), (3840, 5760, "G")]);
    }

    #[test]
    fn no_parts_give_no_blocks() {
        assert!(lane_blocks(&[], &tempo()).is_empty());
    }

    #[test]
    fn block_lookup_includes_the_start_and_excludes_the_end() {
        let blocks = vec![
            block(100, 200, Some("C"), 0.5),
            block(200, 300, Some("G"), 0.5),
        ];
        assert_eq!(block_at(&blocks, Tick(99)), None);
        assert_eq!(block_at(&blocks, Tick(100)), Some(&blocks[0]));
        assert_eq!(block_at(&blocks, Tick(199)), Some(&blocks[0]));
        assert_eq!(block_at(&blocks, Tick(200)), Some(&blocks[1]));
        assert_eq!(block_at(&blocks, Tick(300)), None);
    }

    #[test]
    fn a_block_is_a_loop_range_over_its_time() {
        let range = block_range(&block(100, 250, Some("C"), 0.5)).expect("Bereich");
        assert_eq!((range.start, range.end), (Tick(100), Tick(250)));
        assert_eq!(block_range(&block(100, 100, Some("C"), 0.5)), None);
    }

    #[test]
    fn the_lane_is_the_strip_at_the_end_of_the_header() {
        // Kopf 100 hoch, davon die Spur die untersten 18.
        assert!(in_lane(82.0, 100.0, 18.0));
        assert!(in_lane(99.9, 100.0, 18.0));
        assert!(!in_lane(81.9, 100.0, 18.0));
        assert!(!in_lane(100.0, 100.0, 18.0));
        // Ohne Spur (Höhe 0) gibt es keinen Treffer.
        assert!(!in_lane(99.0, 100.0, 0.0));
    }

    #[test]
    fn confidence_reads_as_a_percentage() {
        assert_eq!(confidence_text(0.854), "85 %");
        assert_eq!(confidence_text(1.0), "100 %");
        assert_eq!(confidence_text(-0.2), "0 %");
        assert_eq!(confidence_text(f32::NAN), "0 %");
    }

    fn project_with(kinds: &[(u32, TrackKind)]) -> Project {
        let mut p = Project::new("T");
        p.tracks = kinds
            .iter()
            .map(|(id, kind)| Track::new(TrackId(*id), format!("T{id}"), Rgb(1, 2, 3), *kind))
            .collect();
        p
    }

    #[test]
    fn only_audio_tracks_are_offered_as_reference() {
        let p = project_with(&[
            (1, TrackKind::Midi),
            (2, TrackKind::Audio),
            (3, TrackKind::Bus),
            (4, TrackKind::Audio),
        ]);
        let tracks = audio_tracks(&p);
        assert_eq!(
            tracks,
            vec![
                (TrackId(2), "T2".to_string()),
                (TrackId(4), "T4".to_string())
            ]
        );
    }

    #[test]
    fn the_reference_defaults_to_the_first_audio_track() {
        let p = project_with(&[
            (1, TrackKind::Midi),
            (2, TrackKind::Audio),
            (4, TrackKind::Audio),
        ]);
        assert_eq!(reference_track(&p, None), Some(TrackId(2)));
    }

    #[test]
    fn a_chosen_audio_track_is_the_reference() {
        let p = project_with(&[(2, TrackKind::Audio), (4, TrackKind::Audio)]);
        assert_eq!(reference_track(&p, Some(TrackId(4))), Some(TrackId(4)));
    }

    #[test]
    fn a_deleted_or_non_audio_choice_falls_back_to_the_first_audio_track() {
        let p = project_with(&[(1, TrackKind::Midi), (2, TrackKind::Audio)]);
        assert_eq!(reference_track(&p, Some(TrackId(9))), Some(TrackId(2)));
        assert_eq!(reference_track(&p, Some(TrackId(1))), Some(TrackId(2)));
    }

    #[test]
    fn without_audio_tracks_there_is_no_reference() {
        let p = project_with(&[(1, TrackKind::Midi), (3, TrackKind::Bus)]);
        assert_eq!(reference_track(&p, Some(TrackId(1))), None);
        assert_eq!(reference_track(&Project::new("T"), None), None);
    }
}
