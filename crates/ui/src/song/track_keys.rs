//! Tastatursteuerung der Spurliste ohne gpui: welche Spur als nächste gewählt wird, wohin eine
//! Spur beim Verschieben rückt, wie weit die Liste scrollen muss und ob ein Pfeil eine Spur
//! ein- oder ausklappt.
//!
//! Die Reihenfolge ist die der Spurliste ([`display_order`]): erst die normalen Spuren, dann die
//! Send Spuren. Eingeklappte Spuren bleiben in der Liste, sie sind nur niedriger. Die Ansicht
//! (`SongPage`) ruft nur diese Funktionen und wendet das Ergebnis an.

use rustdaw_model::{Project, TrackId};

use crate::song::lane_rows::LanesShown;
use crate::song::track_list::{ListRow, list_rows_with};
use crate::song::track_ops::{MoveTrackEdit, display_order, move_edit};
use crate::timeline::rows::{RowHeights, RowLayout};

/// Wohin die Auswahl springt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Eine Spur nach oben (Pfeil hoch).
    Prev,
    /// Eine Spur nach unten (Pfeil runter).
    Next,
    /// Zur ersten Spur (Pos1).
    First,
    /// Zur letzten Spur (Ende).
    Last,
}

/// In welche Richtung eine Spur verschoben wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveDir {
    /// Eine Zeile nach oben.
    Up,
    /// Eine Zeile nach unten.
    Down,
}

/// Pfeil links oder rechts auf der Spurliste.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Fold {
    /// Pfeil links: einklappen.
    Collapse,
    /// Pfeil rechts: ausklappen.
    Expand,
}

/// Die Spur, die nach dem Schritt gewählt ist. An den Enden bleibt die Auswahl stehen. Ohne
/// Auswahl (oder mit einer Spur, die es nicht gibt) wählen `Next` und `First` die erste Spur,
/// `Prev` und `Last` die letzte. `None` nur bei leerer Liste.
pub fn step_selection(order: &[TrackId], current: Option<TrackId>, step: Step) -> Option<TrackId> {
    let pos = current.and_then(|c| order.iter().position(|id| *id == c));
    let last = order.len().checked_sub(1)?;
    let index = match (step, pos) {
        (Step::First, _) | (Step::Next, None) => 0,
        (Step::Last, _) | (Step::Prev, None) => last,
        (Step::Next, Some(p)) => (p + 1).min(last),
        (Step::Prev, Some(p)) => p.saturating_sub(1),
    };
    order.get(index).copied()
}

/// Der Edit, der die Spur um eine Zeile verschiebt. `None` am Rand ihrer Gruppe (normale Spuren
/// und Send Spuren bleiben getrennt) und für eine Spur, die es nicht gibt.
pub fn move_step(project: &Project, track: TrackId, dir: MoveDir) -> Option<MoveTrackEdit> {
    let pos = display_order(project).iter().position(|id| *id == track)?;
    // Die Lücke zählt die Zeilen vor dem Einfügen: eine Zeile hoch heißt Lücke davor, eine
    // Zeile runter heißt Lücke hinter dem Nachbarn.
    let gap = match dir {
        MoveDir::Up => pos.checked_sub(1)?,
        // Eine Hauptspur überspringt den ganzen Block ihrer Familie.
        MoveDir::Down => pos + 2 + project.layers(track).count(),
    };
    move_edit(project, track, gap)
}

/// Die Zeile der Spur in der Spurliste samt "+ Spur" Zeile, also der Index in
/// [`crate::song::track_layout::row_layout`]. `None` ohne die Spur.
pub fn row_index(project: &Project, shown: &LanesShown, track: TrackId) -> Option<usize> {
    list_rows_with(project, shown)
        .iter()
        .position(|row| matches!(row, ListRow::Track(t) if t.id == track))
}

/// Die kleinste Scroll Änderung, die die Zeile `index` ganz sichtbar macht. Ist die Zeile
/// sichtbar, bleibt `scroll_y` unverändert. Ist sie höher als der Ausschnitt, zählt ihre
/// Oberkante.
pub fn reveal_scroll(rows: &RowLayout, index: usize, scroll_y: f32, view_h: f32) -> f32 {
    if !scroll_y.is_finite() {
        return 0.0;
    }
    if !view_h.is_finite() || view_h <= 0.0 {
        return scroll_y;
    }
    let top = rows.top(index);
    let bottom = top + rows.height(index);
    if top < scroll_y || bottom - top > view_h {
        top
    } else if bottom > scroll_y + view_h {
        bottom - view_h
    } else {
        scroll_y
    }
}

/// Der neue Zustand "eingeklappt" nach dem Pfeil, `None` wenn nichts zu tun ist (schon
/// eingeklappt beim Einklappen, schon ausgeklappt beim Ausklappen).
pub fn fold_change(collapsed: bool, fold: Fold) -> Option<bool> {
    let target = fold == Fold::Collapse;
    (collapsed != target).then_some(target)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use crate::song::track_layout::{COLLAPSED_ROW_H, Collapsed, row_layout};
    use rustdaw_model::{Rgb, Track, TrackKind};

    fn project(spec: &[(&str, TrackKind)]) -> Project {
        let mut p = Project::new("t");
        for (name, kind) in spec {
            let id = p.next_track_id();
            p.tracks.push(Track::new(id, *name, Rgb(0, 0, 0), *kind));
        }
        p
    }

    /// Drums, Bass, Piano, dann die Send Spuren Room und Delay.
    fn mixed() -> Project {
        project(&[
            ("Drums", TrackKind::Audio),
            ("Bass", TrackKind::Audio),
            ("Piano", TrackKind::Midi),
            ("Room", TrackKind::Bus),
            ("Delay", TrackKind::Bus),
        ])
    }

    /// Gleiche Mischung, aber die Send Spur steht in `Project::tracks` mitten unter den
    /// normalen Spuren.
    fn interleaved() -> Project {
        project(&[
            ("Drums", TrackKind::Audio),
            ("Room", TrackKind::Bus),
            ("Bass", TrackKind::Audio),
            ("Delay", TrackKind::Bus),
        ])
    }

    fn names(p: &Project) -> Vec<String> {
        p.tracks.iter().map(|t| t.name.clone()).collect()
    }

    fn id_of(p: &Project, name: &str) -> TrackId {
        p.tracks
            .iter()
            .find(|t| t.name == name)
            .map(|t| t.id)
            .unwrap()
    }

    #[test]
    fn step_moves_one_track_in_list_order() {
        let p = mixed();
        let order = display_order(&p);
        let bass = id_of(&p, "Bass");
        assert_eq!(
            step_selection(&order, Some(bass), Step::Next),
            Some(id_of(&p, "Piano"))
        );
        assert_eq!(
            step_selection(&order, Some(bass), Step::Prev),
            Some(id_of(&p, "Drums"))
        );
    }

    #[test]
    fn step_crosses_from_normal_tracks_into_buses() {
        let p = interleaved();
        let order = display_order(&p);
        // Anzeige: Drums, Bass, Room, Delay.
        assert_eq!(
            step_selection(&order, Some(id_of(&p, "Bass")), Step::Next),
            Some(id_of(&p, "Room"))
        );
        assert_eq!(
            step_selection(&order, Some(id_of(&p, "Room")), Step::Prev),
            Some(id_of(&p, "Bass"))
        );
    }

    #[test]
    fn step_stops_at_both_ends() {
        let p = mixed();
        let order = display_order(&p);
        let first = id_of(&p, "Drums");
        let last = id_of(&p, "Delay");
        assert_eq!(step_selection(&order, Some(first), Step::Prev), Some(first));
        assert_eq!(step_selection(&order, Some(last), Step::Next), Some(last));
    }

    #[test]
    fn step_first_and_last_jump_to_the_ends() {
        let p = mixed();
        let order = display_order(&p);
        let bass = Some(id_of(&p, "Bass"));
        assert_eq!(
            step_selection(&order, bass, Step::First),
            Some(id_of(&p, "Drums"))
        );
        assert_eq!(
            step_selection(&order, bass, Step::Last),
            Some(id_of(&p, "Delay"))
        );
    }

    #[test]
    fn step_without_selection_starts_at_the_matching_end() {
        let p = mixed();
        let order = display_order(&p);
        let first = Some(id_of(&p, "Drums"));
        let last = Some(id_of(&p, "Delay"));
        assert_eq!(step_selection(&order, None, Step::Next), first);
        assert_eq!(step_selection(&order, None, Step::First), first);
        assert_eq!(step_selection(&order, None, Step::Prev), last);
        assert_eq!(step_selection(&order, None, Step::Last), last);
        // Eine Spur, die es nicht gibt (etwa nach Undo), zählt wie keine Auswahl.
        assert_eq!(
            step_selection(&order, Some(TrackId(999)), Step::Next),
            first
        );
    }

    #[test]
    fn step_on_an_empty_list_selects_nothing() {
        for step in [Step::Prev, Step::Next, Step::First, Step::Last] {
            assert_eq!(step_selection(&[], None, step), None);
        }
    }

    #[test]
    fn move_step_swaps_with_the_neighbour() {
        let p = mixed();
        let bass = id_of(&p, "Bass");
        assert_eq!(
            move_step(&p, bass, MoveDir::Up),
            Some(MoveTrackEdit {
                from: 1,
                to: 0,
                rows: Vec::new()
            })
        );
        assert_eq!(
            move_step(&p, bass, MoveDir::Down),
            Some(MoveTrackEdit {
                from: 1,
                to: 2,
                rows: Vec::new()
            })
        );
    }

    #[test]
    fn move_step_stops_at_the_group_boundaries() {
        let p = mixed();
        // Oberste Spur nicht höher, unterste normale Spur nicht in die Send Spuren.
        assert_eq!(move_step(&p, id_of(&p, "Drums"), MoveDir::Up), None);
        assert_eq!(move_step(&p, id_of(&p, "Piano"), MoveDir::Down), None);
        // Erste Send Spur nicht zwischen die normalen Spuren, letzte nicht tiefer.
        assert_eq!(move_step(&p, id_of(&p, "Room"), MoveDir::Up), None);
        assert_eq!(move_step(&p, id_of(&p, "Delay"), MoveDir::Down), None);
        assert_eq!(
            move_step(&p, id_of(&p, "Delay"), MoveDir::Up),
            Some(MoveTrackEdit {
                from: 4,
                to: 3,
                rows: Vec::new()
            })
        );
    }

    #[test]
    fn move_step_applied_swaps_inside_an_interleaved_list() {
        let mut p = interleaved();
        let bass = id_of(&p, "Bass");
        let edit = move_step(&p, bass, MoveDir::Up).unwrap();
        edit.apply_project(&mut p);
        // In der Anzeige steht Bass jetzt über Drums, die Send Spuren bleiben unten.
        let shown: Vec<_> = display_order(&p)
            .iter()
            .map(|id| p.track(*id).unwrap().name.clone())
            .collect();
        assert_eq!(shown, ["Bass", "Drums", "Room", "Delay"]);
        // Rückgängig stellt die alte Reihenfolge her.
        edit.revert_project(&mut p);
        assert_eq!(names(&p), ["Drums", "Room", "Bass", "Delay"]);
    }

    #[test]
    fn move_step_of_an_unknown_track_is_none() {
        let p = mixed();
        assert_eq!(move_step(&p, TrackId(999), MoveDir::Up), None);
        assert_eq!(move_step(&p, TrackId(999), MoveDir::Down), None);
    }

    #[test]
    fn row_index_counts_the_add_track_row_before_buses() {
        let p = mixed();
        assert_eq!(
            row_index(&p, &Default::default(), id_of(&p, "Drums")),
            Some(0)
        );
        assert_eq!(
            row_index(&p, &Default::default(), id_of(&p, "Piano")),
            Some(2)
        );
        // Zeile 3 ist "+ Spur", die Send Spuren folgen danach.
        assert_eq!(
            row_index(&p, &Default::default(), id_of(&p, "Room")),
            Some(4)
        );
        assert_eq!(
            row_index(&p, &Default::default(), id_of(&p, "Delay")),
            Some(5)
        );
        assert_eq!(row_index(&p, &Default::default(), TrackId(999)), None);
    }

    #[test]
    fn reveal_keeps_a_visible_row_where_it_is() {
        let rows = RowLayout::uniform(10, 50.0);
        // Zeile 3 liegt bei 150..200, der Ausschnitt zeigt 100..300.
        assert_eq!(reveal_scroll(&rows, 3, 100.0, 200.0), 100.0);
    }

    #[test]
    fn reveal_scrolls_up_to_the_top_edge() {
        let rows = RowLayout::uniform(10, 50.0);
        assert_eq!(reveal_scroll(&rows, 1, 100.0, 200.0), 50.0);
    }

    #[test]
    fn reveal_scrolls_down_to_the_bottom_edge() {
        let rows = RowLayout::uniform(10, 50.0);
        // Zeile 7 reicht bis 400, der Ausschnitt 100..300 muss auf 200..400.
        assert_eq!(reveal_scroll(&rows, 7, 100.0, 200.0), 200.0);
    }

    #[test]
    fn reveal_respects_collapsed_row_heights() {
        let p = mixed();
        let mut collapsed = Collapsed::default();
        collapsed.toggle(id_of(&p, "Drums"));
        let rows = row_layout(&p, &collapsed, &Default::default());
        let index = row_index(&p, &Default::default(), id_of(&p, "Bass")).unwrap();
        // Bass beginnt nach der eingeklappten Zeile und ist normal hoch.
        let top = COLLAPSED_ROW_H;
        let h = rows.height(index);
        assert_eq!(reveal_scroll(&rows, index, 500.0, 300.0), top);
        assert_eq!(reveal_scroll(&rows, index, 0.0, h), top);
    }

    #[test]
    fn reveal_of_a_row_taller_than_the_view_shows_its_top() {
        let rows = RowLayout::uniform(10, 50.0);
        assert_eq!(reveal_scroll(&rows, 4, 0.0, 30.0), 200.0);
    }

    #[test]
    fn reveal_ignores_bad_numbers() {
        let rows = RowLayout::uniform(10, 50.0);
        assert_eq!(reveal_scroll(&rows, 3, f32::NAN, 200.0), 0.0);
        assert_eq!(reveal_scroll(&rows, 3, 40.0, f32::NAN), 40.0);
    }

    #[test]
    fn fold_change_only_acts_when_the_state_differs() {
        assert_eq!(fold_change(false, Fold::Collapse), Some(true));
        assert_eq!(fold_change(true, Fold::Collapse), None);
        assert_eq!(fold_change(true, Fold::Expand), Some(false));
        assert_eq!(fold_change(false, Fold::Expand), None);
    }
}
