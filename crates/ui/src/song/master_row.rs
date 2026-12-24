//! Master Zeile ganz oben in der Spurliste, Logik ohne gpui.
//!
//! Die Zeile ist eine Ansicht auf den Master: Lautstärke (Shell, wie der Fader im Mixer und der
//! Regler der Titelleiste), die zehn Insert Plätze (`Project::master_inserts`) und sonst nichts.
//! Es gibt kein Stumm im Modell, also keinen Knopf. Sie ist keine Spur: nicht umbenennbar, nicht
//! löschbar, nicht verschiebbar, ohne Clips. Ein- und Ausschalten ist Sitzungszustand der Seite,
//! kein Projektinhalt.
//!
//! Die Zeile ist immer sichtbar, steht fest unter der Kopfzeile TRACK / INSERTS / SENDS und
//! scrollt nicht mit. Die
//! Zeitleiste reserviert dafür eine leere Spur gleicher Höhe am Ende ihres Kopfbereichs
//! ([`crate::timeline::chordlane::header_height`]), so bleiben alle Zeilen bündig.
//! Plätze ändern sich über dieselben Edits wie im Mixer ([`SetMasterSlotEdit`]), je ein
//! Undo Schritt.

use rustdaw_model::{Project, Slot};

use crate::design::{RULER_H, TRACK_HEADER_H, TRACK_ROW_H};
use crate::mixer::master::{self, SetMasterSlotEdit};
use crate::mixer::{InsertChoice, choice_label};
use crate::song::plugin_choice::{choice, choices};
use crate::song::track_list::{SlotWindow, VISIBLE_SLOTS};

/// Höhe der Master Zeile, so hoch wie eine Spurzeile.
pub const MASTER_ROW_H: f32 = TRACK_ROW_H;
/// Name der Zeile.
pub const MASTER_LABEL: &str = "Master";

/// Höhe der Master Spur: immer eine Zeile, die Zeile ist stets sichtbar.
pub const fn lane_h() -> f32 {
    MASTER_ROW_H
}

/// Obere Kante der ersten scrollenden Spurzeile in der Spurliste, von der Oberkante der Spalte
/// gemessen: Platz neben dem Lineal, Kopfzeile (mit Akkord Spur) und die Master Zeile.
pub fn list_rows_top(chord_on: bool, tempo_on: bool) -> f32 {
    RULER_H + list_header_h(chord_on, tempo_on) + lane_h()
}

/// Höhe der Kopfzeile TRACK / INSERTS / SENDS, bei eingeschalteter Akkord Spur und Tempo Spur um
/// sie höher.
pub fn list_header_h(chord_on: bool, tempo_on: bool) -> f32 {
    TRACK_HEADER_H
        + if chord_on {
            crate::design::CHORD_LANE_H
        } else {
            0.0
        }
        + if tempo_on {
            crate::design::TEMPO_LANE_H
        } else {
            0.0
        }
}

/// Ein Eintrag im Menü eines Master Platzes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    /// Der Effekt mit diesem Index in [`crate::song::plugin_choice`] in den freien Platz.
    Effect(usize),
    /// Bypass des belegten Platzes umlegen.
    Bypass,
    /// Das Plugin aus dem Platz nehmen.
    Remove,
}

/// Die Einträge des Menüs für den Master Platz `slot`: bei freiem Platz alle Effekte, bei
/// belegtem Bypass und Entfernen. Leer außerhalb der zehn Plätze.
pub fn menu_items(project: &Project, slot: usize) -> Vec<MenuItem> {
    match project.master_inserts.get(slot) {
        None => Vec::new(),
        Some(Slot::Empty) => choices(false).into_iter().map(MenuItem::Effect).collect(),
        Some(Slot::Plugin { .. }) => vec![MenuItem::Bypass, MenuItem::Remove],
    }
}

/// Beschriftung eines Eintrags. Bei Bypass sagt sie, was der Klick tut.
pub fn menu_label(project: &Project, slot: usize, item: MenuItem) -> String {
    match item {
        MenuItem::Effect(i) => choice_label(InsertChoice::Effect(i)),
        MenuItem::Remove => choice_label(InsertChoice::Remove),
        MenuItem::Bypass => match project.master_inserts.get(slot) {
            Some(Slot::Plugin { bypass: true, .. }) => "Nicht umgehen".to_string(),
            _ => "Umgehen (Bypass)".to_string(),
        },
    }
}

/// Langer Name eines Effekts oder Hersteller eines Plugins als Nebentext im Menü, leer bei
/// anderen Einträgen.
pub fn menu_detail(item: MenuItem) -> String {
    match item {
        MenuItem::Effect(i) => choice(i).map_or(String::new(), |c| c.detail()),
        _ => String::new(),
    }
}

/// Was ein Menüeintrag bewirkt: der Edit, den die Shell als Undo Schritt aufzeichnet. `None`,
/// wenn Platz oder Zustand nicht mehr passen.
pub fn menu_edit(project: &Project, slot: usize, item: MenuItem) -> Option<SetMasterSlotEdit> {
    match item {
        MenuItem::Effect(i) => master::master_insert_edit(project, slot, choice(i)?.slot()),
        MenuItem::Bypass => master::master_bypass_edit(project, slot),
        MenuItem::Remove => master::master_remove_edit(project, slot),
    }
}

/// Ein Insert Platz in der Zeile.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MasterCell<'a> {
    /// Platz im Master, 0 bis 9.
    pub slot: usize,
    /// Name des Plugins, `None` bei freiem Platz.
    pub name: Option<&'a str>,
    /// Ob das Plugin umgangen wird.
    pub bypassed: bool,
}

/// Die [`VISIBLE_SLOTS`] Plätze im Fenster, wie `track_list::insert_cells` für Spuren.
pub fn cells(project: &Project, window: SlotWindow) -> Vec<MasterCell<'_>> {
    window
        .range()
        .take(VISIBLE_SLOTS)
        .map(|slot| match project.master_inserts.get(slot) {
            Some(Slot::Plugin { name, bypass, .. }) => MasterCell {
                slot,
                name: Some(name.as_str()),
                bypassed: *bypass,
            },
            _ => MasterCell {
                slot,
                name: None,
                bypassed: false,
            },
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{CHORD_LANE_H, HEADER_H};
    use crate::history::{Edit, History};
    use crate::song::inserts::EFFECTS;
    use crate::song::track_layout::{COLLAPSED_ROW_H, Collapsed, row_layout};
    use crate::song::wiring::{LIST_ROWS_TOP, list_row_top};
    use crate::timeline::chordlane::header_height;
    use crate::timeline::geometry::row_top;
    use crate::timeline::rows::RowHeights;
    use rustdaw_model::{Rgb, Track, TrackKind};

    fn project() -> Project {
        let mut p = Project::new("t");
        for name in ["A", "B", "C"] {
            let id = p.next_track_id();
            p.tracks
                .push(Track::new(id, name, Rgb(1, 2, 3), TrackKind::Audio));
        }
        p
    }

    fn plugin(name: &str, bypass: bool) -> Slot {
        Slot::Plugin {
            name: name.into(),
            bypass,
            external: None,
        }
    }

    #[test]
    fn the_master_lane_is_always_one_track_row_high() {
        assert_eq!(lane_h(), TRACK_ROW_H);
        assert_eq!(MASTER_ROW_H, TRACK_ROW_H);
    }

    #[test]
    fn list_and_timeline_rows_start_at_the_same_height_with_and_without_chord_lane() {
        for chord in [false, true] {
            for tempo in [false, true] {
                assert_eq!(
                    list_rows_top(chord, tempo),
                    header_height(chord, tempo, lane_h()),
                    "Akkord {chord}, Tempo {tempo}"
                );
            }
        }
        // Die Master Zeile sitzt immer unter Kopfzeile und Akkord Spur.
        assert_eq!(list_rows_top(false, false), LIST_ROWS_TOP + TRACK_ROW_H);
        assert_eq!(list_rows_top(false, false), HEADER_H + TRACK_ROW_H);
        assert_eq!(
            list_rows_top(true, false),
            HEADER_H + CHORD_LANE_H + TRACK_ROW_H
        );
    }

    #[test]
    fn rows_below_the_master_row_stay_flush_with_the_timeline() {
        let p = project();
        let mut collapsed = Collapsed::default();
        collapsed.toggle(p.tracks[1].id);
        let layout = row_layout(&p, &collapsed, &Default::default());
        for chord in [false, true] {
            for tempo in [false, true] {
                for scroll in [0.0, 13.0, 90.0] {
                    for i in 0..4 {
                        let top = (&layout).top(i);
                        let list = list_rows_top(chord, tempo) + top - scroll;
                        // Zeitleiste: Kopf mit Master Spur plus Zeilenoberkante.
                        let timeline =
                            header_height(chord, tempo, lane_h()) + row_top(i, &layout, scroll);
                        assert_eq!(list, timeline, "Zeile {i}, Scroll {scroll}");
                    }
                }
            }
        }
        assert_eq!((&layout).top(2) - (&layout).top(1), COLLAPSED_ROW_H);
        // Die Zeile unter der Kopfzeile ist um genau die Master Zeile nach unten gerückt.
        assert_eq!(
            list_row_top(2, &layout, 7.0) + TRACK_ROW_H,
            list_rows_top(false, false) + (&layout).top(2) - 7.0
        );
    }

    #[test]
    fn an_empty_master_has_five_free_cells_per_window() {
        let p = project();
        let a = cells(&p, SlotWindow::AE);
        assert_eq!(a.len(), VISIBLE_SLOTS);
        assert!(a.iter().all(|c| c.name.is_none() && !c.bypassed));
        assert_eq!(a[0].slot, 0);
        let b = cells(&p, SlotWindow::FJ);
        assert_eq!(b[0].slot, 5);
        assert_eq!(b[4].slot, 9);
    }

    #[test]
    fn cells_show_master_plugins_and_bypass() {
        let mut p = project();
        p.master_inserts[1] = plugin("EQ", false);
        p.master_inserts[6] = plugin("Comp", true);
        let a = cells(&p, SlotWindow::AE);
        assert_eq!(a[1].name, Some("EQ"));
        assert!(!a[1].bypassed);
        let b = cells(&p, SlotWindow::FJ);
        assert_eq!(b[1].name, Some("Comp"));
        assert!(b[1].bypassed);
    }

    #[test]
    fn a_free_slot_offers_all_effects_and_a_filled_one_bypass_and_remove() {
        let mut p = project();
        let free = menu_items(&p, 2);
        assert_eq!(free.len(), EFFECTS.len());
        assert_eq!(free[0], MenuItem::Effect(0));
        p.master_inserts[2] = plugin("EQ", false);
        assert_eq!(menu_items(&p, 2), [MenuItem::Bypass, MenuItem::Remove]);
        assert!(menu_items(&p, 10).is_empty());
        assert_eq!(menu_label(&p, 2, MenuItem::Bypass), "Umgehen (Bypass)");
        p.master_inserts[2] = plugin("EQ", true);
        assert_eq!(menu_label(&p, 2, MenuItem::Bypass), "Nicht umgehen");
        assert_eq!(menu_label(&p, 2, MenuItem::Remove), "Entfernen");
    }

    #[test]
    fn menu_edits_insert_bypass_and_remove_with_one_undo_step_each() {
        let mut p = project();
        let mut history = History::new();
        let before = p.master_inserts.clone();
        for (slot, item) in [
            (3, MenuItem::Effect(0)),
            (3, MenuItem::Bypass),
            (3, MenuItem::Remove),
        ] {
            let edit = menu_edit(&p, slot, item).expect("edit");
            edit.apply_project(&mut p);
            history.push(edit);
        }
        assert_eq!(p.master_inserts, before, "entfernt");
        assert_eq!(history.undo_len(), 3, "ein Schritt je Edit");
        // Rückgängig stellt jeden Schritt einzeln her.
        history.undo_in(&mut p);
        assert!(matches!(p.master_inserts[3], Slot::Plugin { .. }));
        history.undo_in(&mut p);
        assert!(matches!(
            p.master_inserts[3],
            Slot::Plugin { bypass: false, .. }
        ));
        history.undo_in(&mut p);
        assert_eq!(p.master_inserts, before);
    }

    #[test]
    fn menu_edits_are_the_ones_of_the_mixer_strip() {
        use crate::mixer::view::MixerEvent;
        use crate::mixer::wiring::MixerEdit;
        let mut p = project();
        let ours = menu_edit(&p, 4, MenuItem::Effect(1)).expect("ours");
        let theirs = MixerEdit::from_event(
            &p,
            &MixerEvent::MasterInsert {
                slot: 4,
                choice: InsertChoice::Effect(1),
            },
        )
        .expect("mixer");
        assert!(matches!(theirs, MixerEdit::Master(ref e) if *e == ours));
        ours.apply_project(&mut p);
        assert!(menu_edit(&p, 4, MenuItem::Effect(1)).is_none(), "belegt");
        assert!(menu_edit(&p, 11, MenuItem::Remove).is_none());
        assert!(menu_edit(&p, 0, MenuItem::Bypass).is_none(), "leer");
    }
}
