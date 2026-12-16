//! Maße der Spurliste als Sitzungszustand ohne gpui: eingeklappte Spuren und Spaltenbreiten.
//!
//! Beides gehört der Ansicht, nicht dem Modell: es wird nicht gespeichert und hat keine
//! Undo Schritte. Die Zeilenhöhen ([`row_layout`]) baut die Seite aus dieser einen Quelle für
//! Spurliste und Zeitleiste.

use std::collections::HashSet;

use rustdaw_model::{Project, TrackId};

use crate::design::{INSERTS_W, SENDS_W, TRACK_NAME_W};
use crate::timeline::rows::RowLayout;

/// Höhe einer eingeklappten Spurzeile: Pfeil, Farbe, Name und M, S, Rec bleiben sichtbar.
pub const COLLAPSED_ROW_H: f32 = 28.0;
/// Kleinste Breite der Spalte TRACK: Pfeil, Farbe, ein Rest Name und die Knöpfe M, S, Rec.
pub const MIN_TRACK_W: f32 = 170.0;
/// Kleinste Breite der Spalte INSERTS.
pub const MIN_INSERTS_W: f32 = 90.0;
/// Kleinste Breite der Spalte SENDS.
pub const MIN_SENDS_W: f32 = 90.0;
/// Mindestbreite, die der Zeitleiste neben der Spurliste bleibt.
pub const MIN_TIMELINE_W: f32 = 200.0;
/// Breite der Greifzone auf einer Spaltengrenze.
pub const BORDER_HIT_W: f32 = 6.0;

/// Die eingeklappten Spuren der Sitzung.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Collapsed(HashSet<TrackId>);

impl Collapsed {
    /// Ob die Spur eingeklappt ist.
    pub fn contains(&self, _track: TrackId) -> bool {
        false
    }

    /// Klappt die Spur ein oder aus. Gibt zurück, ob sie danach eingeklappt ist.
    pub fn toggle(&mut self, _track: TrackId) -> bool {
        false
    }

    /// Klappt alle Spuren des Projekts ein (`true`) oder aus (`false`).
    pub fn set_all(&mut self, _project: &Project, _collapsed: bool) {}

    /// Vergisst Spuren, die es im Projekt nicht mehr gibt.
    pub fn retain_existing(&mut self, _project: &Project) {}

    /// Anzahl der eingeklappten Spuren.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Ob keine Spur eingeklappt ist.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Die Zeilenhöhen von Spurliste und Zeitleiste in der Reihenfolge der Spurliste: die
/// normalen Spuren, "+ Spur", die Bus Spuren und "+ Send Spur". Eingeklappte Spuren sind
/// [`COLLAPSED_ROW_H`] hoch, alles andere `TRACK_ROW_H`.
pub fn row_layout(_project: &Project, _collapsed: &Collapsed) -> RowLayout {
    RowLayout::default()
}

/// Eine Grenze, die man ziehen kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Border {
    /// Zwischen TRACK und INSERTS.
    TrackInserts,
    /// Zwischen INSERTS und SENDS.
    InsertsSends,
    /// Rechter Rand der Spurliste, zur Zeitleiste hin.
    ListEnd,
}

/// Breiten der drei Spalten.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ColumnWidths {
    /// Spalte TRACK.
    pub track: f32,
    /// Spalte INSERTS.
    pub inserts: f32,
    /// Spalte SENDS.
    pub sends: f32,
}

impl Default for ColumnWidths {
    fn default() -> Self {
        Self {
            track: TRACK_NAME_W,
            inserts: INSERTS_W,
            sends: SENDS_W,
        }
    }
}

impl ColumnWidths {
    /// Breite der ganzen Spurliste.
    pub fn total(&self) -> f32 {
        0.0
    }

    /// Hält jede Spalte über ihrer Mindestbreite und der Zeitleiste [`MIN_TIMELINE_W`], wenn
    /// das Fenster `avail` breit ist. Passt beides nicht, gewinnen die Mindestbreiten. Ein
    /// unbekanntes Fenster (`avail` nicht positiv oder ungültig) klemmt nur nach unten.
    pub fn clamped(self, _avail: f32) -> Self {
        self
    }

    /// Setzt die Spalte links der Grenze auf die Breite, bei der die Grenze `x` Pixel vom
    /// linken Rand der Spurliste steht, und klemmt (siehe [`ColumnWidths::clamped`]). Bei
    /// [`Border::ListEnd`] ändert sich die letzte Spalte, die Spalten davor bleiben stehen.
    pub fn with_border_at(self, _border: Border, _x: f32, _avail: f32) -> Self {
        self
    }

    /// Setzt die Spalte der Grenze auf ihre Standardbreite zurück.
    pub fn reset(self, _border: Border) -> Self {
        self
    }

    /// Abstand der Grenze vom linken Rand der Spurliste.
    pub fn border_x(&self, _border: Border) -> f32 {
        0.0
    }
}

/// Ein laufendes Ziehen einer Grenze.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BorderDrag {
    /// Die gezogene Grenze.
    pub border: Border,
    start_mouse_x: f32,
    start: ColumnWidths,
}

impl BorderDrag {
    /// Beginnt das Ziehen bei Mausposition `mouse_x` mit den aktuellen Breiten.
    pub fn new(border: Border, mouse_x: f32, start: ColumnWidths) -> Self {
        Self {
            border,
            start_mouse_x: mouse_x,
            start,
        }
    }

    /// Die Breiten, wenn die Maus bei `mouse_x` steht (Fensterbreite `avail`).
    pub fn widths_at(&self, _mouse_x: f32, _avail: f32) -> ColumnWidths {
        self.start
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::TRACK_ROW_H;
    use crate::timeline::rows::RowHeights;
    use rustdaw_model::{Rgb, Track, TrackKind};

    fn project(kinds: &[TrackKind]) -> Project {
        let mut p = Project::new("t");
        for (i, kind) in kinds.iter().enumerate() {
            let id = p.next_track_id();
            p.tracks
                .push(Track::new(id, format!("T{i}"), Rgb(1, 2, 3), *kind));
        }
        p
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn toggle_flips_one_track_and_reports_the_new_state() {
        let mut c = Collapsed::default();
        assert!(!c.contains(TrackId(1)));
        assert!(c.toggle(TrackId(1)));
        assert!(c.contains(TrackId(1)));
        assert!(!c.contains(TrackId(2)));
        assert!(!c.toggle(TrackId(1)));
        assert!(c.is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn set_all_collapses_and_expands_every_track() {
        let p = project(&[TrackKind::Audio, TrackKind::Midi, TrackKind::Bus]);
        let mut c = Collapsed::default();
        c.set_all(&p, true);
        assert_eq!(c.len(), 3);
        c.set_all(&p, false);
        assert!(c.is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn deleted_tracks_are_forgotten() {
        let mut p = project(&[TrackKind::Audio, TrackKind::Midi]);
        let mut c = Collapsed::default();
        c.set_all(&p, true);
        let gone = p.tracks.remove(0).id;
        c.retain_existing(&p);
        assert!(!c.contains(gone));
        assert_eq!(c.len(), 1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn row_layout_follows_list_order_and_collapse() {
        // Liste: Audio, Midi, "+ Spur", Bus, "+ Send Spur".
        let p = project(&[TrackKind::Audio, TrackKind::Bus, TrackKind::Midi]);
        let mut c = Collapsed::default();
        c.toggle(p.tracks[2].id);
        c.toggle(p.tracks[1].id);
        let l = row_layout(&p, &c);
        assert_eq!(l.len(), 5);
        let h: Vec<f32> = (0..5).map(|i| (&l).height(i)).collect();
        assert_eq!(
            h,
            vec![
                TRACK_ROW_H,
                COLLAPSED_ROW_H,
                TRACK_ROW_H,
                COLLAPSED_ROW_H,
                TRACK_ROW_H
            ]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nothing_collapsed_gives_uniform_rows() {
        let p = project(&[TrackKind::Audio, TrackKind::Audio]);
        let l = row_layout(&p, &Collapsed::default());
        assert_eq!(l, RowLayout::uniform(4, TRACK_ROW_H));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn default_widths_match_the_design() {
        let w = ColumnWidths::default();
        assert_eq!(w.total(), TRACK_NAME_W + INSERTS_W + SENDS_W);
        assert_eq!(w.border_x(Border::TrackInserts), TRACK_NAME_W);
        assert_eq!(w.border_x(Border::InsertsSends), TRACK_NAME_W + INSERTS_W);
        assert_eq!(w.border_x(Border::ListEnd), w.total());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dragging_a_column_border_changes_only_the_left_column() {
        let w = ColumnWidths::default().with_border_at(Border::TrackInserts, 300.0, 2000.0);
        assert_eq!(w.track, 300.0);
        assert_eq!(w.inserts, INSERTS_W);
        assert_eq!(w.sends, SENDS_W);
        let w = ColumnWidths::default().with_border_at(Border::InsertsSends, 300.0 + 150.0, 2000.0);
        assert_eq!(w.track, TRACK_NAME_W);
        assert_eq!(w.inserts, 150.0 + 300.0 - TRACK_NAME_W);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dragging_the_list_end_changes_the_last_column() {
        let w = ColumnWidths::default().with_border_at(Border::ListEnd, 800.0, 2000.0);
        assert_eq!(w.total(), 800.0);
        assert_eq!(w.track, TRACK_NAME_W);
        assert_eq!(w.inserts, INSERTS_W);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn columns_never_get_narrower_than_their_minimum() {
        let w = ColumnWidths::default().with_border_at(Border::TrackInserts, 5.0, 2000.0);
        assert_eq!(w.track, MIN_TRACK_W);
        let w = ColumnWidths::default().with_border_at(Border::InsertsSends, 0.0, 2000.0);
        assert_eq!(w.inserts, MIN_INSERTS_W);
        let w = ColumnWidths::default().with_border_at(Border::ListEnd, 0.0, 2000.0);
        assert_eq!(w.sends, MIN_SENDS_W);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_timeline_keeps_its_minimum_width() {
        let avail = 1000.0;
        let w = ColumnWidths::default().with_border_at(Border::ListEnd, 5000.0, avail);
        assert_eq!(w.total(), avail - MIN_TIMELINE_W);
        let w = ColumnWidths::default().with_border_at(Border::TrackInserts, 5000.0, avail);
        assert_eq!(w.total(), avail - MIN_TIMELINE_W);
        assert!(w.track > TRACK_NAME_W);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_small_window_lets_the_minimum_widths_win() {
        let w = ColumnWidths::default().clamped(100.0);
        assert_eq!(w.track, MIN_TRACK_W);
        assert_eq!(w.inserts, MIN_INSERTS_W);
        assert_eq!(w.sends, MIN_SENDS_W);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn shrinking_the_window_takes_the_width_from_the_right_first() {
        let wide = ColumnWidths {
            track: 300.0,
            inserts: 300.0,
            sends: 300.0,
        };
        let w = wide.clamped(1000.0);
        assert_eq!(w.total(), 800.0);
        assert_eq!(w.track, 300.0);
        assert_eq!(w.inserts, 300.0);
        assert_eq!(w.sends, 200.0);
        // Weiter schrumpfen: erst SENDS, dann INSERTS, TRACK zuletzt.
        let w = wide.clamped(700.0);
        assert_eq!(w.sends, MIN_SENDS_W);
        assert_eq!(w.total(), 500.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn an_unknown_window_only_clamps_downwards() {
        let w = ColumnWidths {
            track: 10.0,
            inserts: 900.0,
            sends: 50.0,
        };
        for avail in [0.0, -1.0, f32::NAN] {
            let c = w.clamped(avail);
            assert_eq!(c.track, MIN_TRACK_W);
            assert_eq!(c.inserts, 900.0);
            assert_eq!(c.sends, MIN_SENDS_W);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_restores_the_default_of_that_column() {
        let w = ColumnWidths {
            track: 300.0,
            inserts: 150.0,
            sends: 400.0,
        };
        let r = w.reset(Border::TrackInserts);
        assert_eq!((r.track, r.inserts, r.sends), (TRACK_NAME_W, 150.0, 400.0));
        let r = w.reset(Border::InsertsSends);
        assert_eq!((r.track, r.inserts, r.sends), (300.0, INSERTS_W, 400.0));
        let r = w.reset(Border::ListEnd);
        assert_eq!((r.track, r.inserts, r.sends), (300.0, 150.0, SENDS_W));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_drag_follows_the_mouse_relative_to_where_it_started() {
        let start = ColumnWidths::default();
        let drag = BorderDrag::new(Border::TrackInserts, 500.0, start);
        assert_eq!(drag.widths_at(500.0, 2000.0), start);
        assert_eq!(drag.widths_at(540.0, 2000.0).track, TRACK_NAME_W + 40.0);
        assert_eq!(drag.widths_at(0.0, 2000.0).track, MIN_TRACK_W);
        // Nicht endliche Mausposition ändert nichts.
        assert_eq!(drag.widths_at(f32::NAN, 2000.0), start);
    }
}
