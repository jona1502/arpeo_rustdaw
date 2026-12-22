//! Import der erkannten Akkorde in die Akkord Spur (ADR 0042, Schritt 3), ohne gpui.
//!
//! Die Erkennung liefert Abschnitte in Sekunden ab dem analysierten Bereich. Der Versatz des
//! Clips steckt schon in [`ChordRequest::src_start_sec`], hier liegt Sekunde 0 am Anfang des
//! Clips und die Tempo Karte rechnet auf Ticks um ([`blocks`]).

use rustdaw_model::{ChordEvent, ChordId, ChordSym, KeyChange, KeyMode, PPQ, Project, Tick};

use super::chord_edit::{ChordEdit, KeyEdit, place};
use crate::chords::{ChordReport, ChordRequest, blocks};
use crate::timeline::looprange::snap_tick;
use crate::timeline::viewport::Snap;

/// Raster, auf das die Grenzen der Akkorde gezogen werden.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ImportGrid {
    /// Schläge der Taktart.
    #[default]
    Beat,
    /// Taktgrenzen.
    Bar,
}

impl ImportGrid {
    fn snap(self) -> Snap {
        todo!()
    }

    /// Name für die Oberfläche.
    pub fn label(self) -> &'static str {
        todo!()
    }

    /// Das andere Raster.
    pub fn toggled(self) -> Self {
        todo!()
    }
}

/// Einstellungen des Imports.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ImportOpts {
    /// Abschnitte mit kleinerer Zuverlässigkeit bleiben Lücken.
    pub min_confidence: f32,
    /// Kürzere Abschnitte gehen im Nachbarn auf.
    pub min_length: Tick,
    /// Raster der Grenzen, `None` übernimmt die Zeiten unverändert.
    pub grid: Option<ImportGrid>,
}

impl Default for ImportOpts {
    fn default() -> Self {
        todo!()
    }
}

/// Ein importierter Akkord ohne Kennung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Imported {
    /// Beginn auf der Zeitleiste.
    pub start: Tick,
    /// Ende, exklusiv.
    pub end: Tick,
    /// Der Akkord.
    pub chord: ChordSym,
}

/// Fasst aneinander grenzende gleiche Akkorde zusammen.
fn join_equal(list: &mut Vec<Imported>) {
        todo!()
    }

/// Gibt jeden zu kurzen Abschnitt an den angrenzenden Vorgänger, sonst an den angrenzenden
/// Nachfolger. Ohne Nachbarn fällt er weg.
fn merge_short(list: &mut Vec<Imported>, min: Tick) {
        todo!()
    }

/// Die Akkorde des Berichts als Abschnitte im Bereich des Clips, ohne Überlapp und nach Beginn
/// sortiert. Unsichere Abschnitte und "kein Akkord" bleiben Lücken.
pub fn import_chords(
    report: &ChordReport,
    request: &ChordRequest,
    project: &Project,
    opts: ImportOpts,
) -> Vec<Imported> {
        todo!()
    }

/// Die Tonarten mit der erkannten Tonart im Bereich `start` bis `end`: Wechsel darin weichen,
/// dahinter gilt wieder, was vorher galt.
fn keys_with(
    keys: &[KeyChange],
    (tonic, mode): (u8, KeyMode),
    start: Tick,
    end: Tick,
) -> Vec<KeyChange> {
        todo!()
    }

/// Der Edit, der den Bereich des Clips durch die erkannten Akkorde (und die Tonart) ersetzt.
/// `None`, wenn die Erkennung nichts Brauchbares fand oder sich nichts ändert.
pub fn import_edit(
    report: &ChordReport,
    request: &ChordRequest,
    project: &Project,
    opts: ImportOpts,
) -> Option<ChordEdit> {
        todo!()
    }

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chords::ChordSpan;
    use crate::history::Edit;
    use std::path::PathBuf;

    const BAR: u64 = 3840;

    fn sym(root: u8) -> ChordSym {
        ChordSym {
            root,
            kind: 0,
            bass: None,
        }
    }

    /// Bei 120 BPM ist eine Sekunde 1920 Ticks.
    fn span(start: f64, end: f64, root: Option<u8>, confidence: f32) -> ChordSpan {
        ChordSpan {
            start_sec: start,
            end_sec: end,
            label: None,
            sym: root.map(sym),
            confidence,
        }
    }

    fn report(spans: Vec<ChordSpan>) -> ChordReport {
        ChordReport {
            key: None,
            key_sym: None,
            spans,
        }
    }

    fn request(start: u64, end: u64) -> ChordRequest {
        ChordRequest {
            path: PathBuf::from("/m/a.wav"),
            src_start_sec: 0.0,
            len_sec: (end - start) as f64 / 1920.0,
            clip_start: Tick(start),
            clip_end: Tick(end),
        }
    }

    fn triples(list: &[Imported]) -> Vec<(u64, u64, u8)> {
        list.iter()
            .map(|i| (i.start.0, i.end.0, i.chord.root))
            .collect()
    }

    fn run(spans: Vec<ChordSpan>, req: &ChordRequest, opts: ImportOpts) -> Vec<(u64, u64, u8)> {
        triples(&import_chords(
            &report(spans),
            req,
            &Project::new("t"),
            opts,
        ))
    }

    fn raw() -> ImportOpts {
        ImportOpts {
            grid: None,
            ..ImportOpts::default()
        }
    }

    #[test]
    fn seconds_start_at_the_clip_and_end_at_its_edge() {
        let got = run(
            vec![span(0.0, 1.0, Some(0), 0.9), span(1.0, 9.0, Some(7), 0.9)],
            &request(BAR, 2 * BAR),
            raw(),
        );
        assert_eq!(got, [(BAR, BAR + 1920, 0), (BAR + 1920, 2 * BAR, 7)]);
    }

    #[test]
    fn unsure_and_silent_spans_leave_gaps() {
        let got = run(
            vec![
                span(0.0, 1.0, Some(0), 0.49),
                span(1.0, 2.0, None, 0.9),
                span(2.0, 3.0, Some(5), 0.5),
            ],
            &request(0, 2 * BAR),
            raw(),
        );
        assert_eq!(got, [(3840, 5760, 5)]);
    }

    #[test]
    fn short_spans_join_a_neighbour_and_lonely_ones_vanish() {
        // 0,2 s sind 384 Ticks, weniger als ein Viertel.
        let got = run(
            vec![
                span(0.0, 1.0, Some(0), 0.9),
                span(1.0, 1.2, Some(2), 0.9),
                span(1.2, 2.0, Some(0), 0.9),
                span(3.0, 3.2, Some(4), 0.9),
                span(4.0, 4.2, Some(5), 0.9),
                span(4.2, 5.0, Some(7), 0.9),
            ],
            &request(0, 4 * BAR),
            raw(),
        );
        assert_eq!(got, [(0, 3840, 0), (7680, 9600, 7)]);
    }

    #[test]
    fn boundaries_snap_to_beats_or_bars() {
        let spans = vec![span(0.0, 2.1, Some(0), 0.9), span(2.1, 4.0, Some(7), 0.9)];
        let beat = run(spans.clone(), &request(0, 2 * BAR), ImportOpts::default());
        assert_eq!(beat, [(0, 3840, 0), (3840, 7680, 7)]);
        let bar = run(
            vec![span(0.0, 1.4, Some(0), 0.9), span(1.4, 4.0, Some(7), 0.9)],
            &request(0, 2 * BAR),
            ImportOpts {
                grid: Some(ImportGrid::Bar),
                ..ImportOpts::default()
            },
        );
        assert_eq!(bar, [(0, 3840, 0), (3840, 7680, 7)]);
    }

    #[test]
    fn the_edges_of_the_clip_are_not_snapped() {
        let got = run(
            vec![span(0.0, 2.0, Some(0), 0.9)],
            &request(100, 3000),
            ImportOpts::default(),
        );
        assert_eq!(got, [(100, 3000, 0)]);
    }

    #[test]
    fn the_tempo_map_decides_the_ticks() {
        let mut p = Project::new("t");
        p.tempo_map = rustdaw_model::TempoMap::new(60.0, rustdaw_model::TimeSig::COMMON);
        let got = import_chords(
            &report(vec![span(0.0, 2.0, Some(0), 0.9)]),
            &request(0, BAR),
            &p,
            raw(),
        );
        assert_eq!(triples(&got), [(0, 1920, 0)]);
    }

    #[test]
    fn the_edit_replaces_the_range_of_the_clip_only() {
        let mut p = Project::new("t");
        p.insert_chord(Tick(0), Tick(3 * BAR), Some(sym(9)));
        let before = p.chords.clone();
        let mut r = report(vec![span(0.0, 2.0, Some(2), 0.9)]);
        r.key_sym = Some((2, KeyMode::Major));
        let edit =
            import_edit(&r, &request(BAR, 2 * BAR), &p, ImportOpts::default()).expect("Edit");
        edit.apply_project(&mut p);
        let got: Vec<_> = p
            .chords
            .iter()
            .map(|e| (e.start.0, e.length.0, e.chord.map(|c| c.root)))
            .collect();
        assert_eq!(
            got,
            [
                (0, BAR, Some(9)),
                (BAR, BAR, Some(2)),
                (2 * BAR, BAR, Some(9))
            ]
        );
        let mut ids: Vec<_> = p.chords.iter().map(|e| e.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 3);
        assert_eq!(p.keys.len(), 1);
        assert_eq!(p.keys[0].at, Tick(BAR));
        edit.revert_project(&mut p);
        assert_eq!(p.chords, before);
        assert!(p.keys.is_empty());
    }

    #[test]
    fn the_previous_key_returns_after_the_clip() {
        let key = |at, tonic| KeyChange {
            at: Tick(at),
            tonic,
            mode: KeyMode::Major,
        };
        let got = keys_with(
            &[key(0, 0), key(150, 3)],
            (2, KeyMode::Major),
            Tick(100),
            Tick(200),
        );
        assert_eq!(got, [key(0, 0), key(100, 2), key(200, 3)]);
    }

    #[test]
    fn nothing_usable_gives_no_edit() {
        let p = Project::new("t");
        let r = report(vec![span(0.0, 1.0, None, 0.9)]);
        assert!(import_edit(&r, &request(0, BAR), &p, ImportOpts::default()).is_none());
    }
}
