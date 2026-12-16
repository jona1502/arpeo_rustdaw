//! Spurliste der Song Seite: Spalten TRACK, INSERTS und SENDS.
//!
//! Dieser Teil ist reine Logik ohne gpui: welche Spuren, welche Plätze und welche Texte
//! gezeigt werden.

use std::ops::Range;

use rustdaw_model::{Project, Track};

/// Anzahl der Plätze, die eine Spalte auf einmal zeigt.
pub const VISIBLE_SLOTS: usize = 5;

/// Welche Hälfte der zehn Plätze eine Spalte zeigt: A bis E oder F bis J.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlotWindow {
    /// Plätze A bis E (Index 0 bis 4), die Voreinstellung.
    #[default]
    AE,
    /// Plätze F bis J (Index 5 bis 9).
    FJ,
}

impl SlotWindow {
    /// Beide Fenster in der Reihenfolge des Umschalters.
    pub const ALL: [SlotWindow; 2] = [SlotWindow::AE, SlotWindow::FJ];

    /// Indizes der gezeigten Plätze.
    pub const fn range(self) -> Range<usize> {
        unimplemented!()
    }

    /// Beschriftung im Umschalter, "A-E" oder "F-J".
    pub const fn label(self) -> &'static str {
        unimplemented!()
    }
}

/// Ein Send Chip: Name des Ziels und fertig formatierter Pegel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendChip {
    /// Platz des Sends in der Spur, 0 bis 9.
    pub slot: usize,
    /// Name der Zielspur, `?` wenn sie fehlt.
    pub name: String,
    /// Pegel, etwa `-14.0 dB`.
    pub level: String,
}

/// Formatiert einen Pegel für die Chips: eine Nachkommastelle und " dB", also `-14.0 dB`.
/// Minus unendlich wird `-∞ dB`, kein Wert (NaN) `- dB`, ein Wert, der auf null rundet, `0.0 dB`.
pub fn db_label(_db: f32) -> String {
    unimplemented!()
}

/// Die Spuren, die die Spurliste zeigt: alles außer Bus Spuren. Busse sind Send Ziele ohne
/// eigene Zeile im Entwurf.
pub fn list_tracks(_project: &Project) -> impl Iterator<Item = &Track> {
    std::iter::empty()
}

/// Die Insert Plätze im Fenster: der Name des Plugins oder `None` für einen freien Platz.
/// Immer [`VISIBLE_SLOTS`] Einträge.
pub fn insert_cells(_track: &Track, _window: SlotWindow) -> Vec<Option<&str>> {
    unimplemented!()
}

/// Die belegten Sends im Fenster in Platz Reihenfolge. Freie Plätze zeigt die Liste nicht,
/// am Ende steht ein einziges "+".
pub fn send_chips(_project: &Project, _track: &Track, _window: SlotWindow) -> Vec<SendChip> {
    unimplemented!()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::demo::demo_project;
    use rustdaw_model::{Rgb, Send, Slot, TrackId, TrackKind};

    #[test]
    #[ignore = "implemented in next commit"]
    fn windows_cover_slots_zero_to_five_and_five_to_ten() {
        assert_eq!(SlotWindow::AE.range(), 0..5);
        assert_eq!(SlotWindow::FJ.range(), 5..10);
        assert_eq!(SlotWindow::AE.range().len(), VISIBLE_SLOTS);
        assert_eq!(SlotWindow::FJ.range().end, rustdaw_model::INSERT_SLOTS);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn window_labels_and_default() {
        assert_eq!(SlotWindow::AE.label(), "A-E");
        assert_eq!(SlotWindow::FJ.label(), "F-J");
        assert_eq!(SlotWindow::default(), SlotWindow::AE);
        assert_eq!(SlotWindow::ALL, [SlotWindow::AE, SlotWindow::FJ]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn db_label_has_one_decimal_and_unit() {
        assert_eq!(db_label(-14.0), "-14.0 dB");
        assert_eq!(db_label(-18.0), "-18.0 dB");
        assert_eq!(db_label(-22.04), "-22.0 dB");
        assert_eq!(db_label(-22.06), "-22.1 dB");
        assert_eq!(db_label(3.0), "3.0 dB");
        assert_eq!(db_label(0.0), "0.0 dB");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn db_label_never_shows_negative_zero_and_handles_non_finite_values() {
        assert_eq!(db_label(-0.0), "0.0 dB");
        assert_eq!(db_label(-0.04), "0.0 dB");
        assert_eq!(db_label(f32::NEG_INFINITY), "-∞ dB");
        assert_eq!(db_label(f32::NAN), "- dB");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn list_tracks_hides_buses() {
        let p = demo_project();
        assert_eq!(list_tracks(&p).count(), 8);
        assert!(list_tracks(&p).all(|t| t.kind != TrackKind::Bus));
        assert_eq!(list_tracks(&Project::new("leer")).count(), 0);
    }

    fn drums(p: &Project) -> &Track {
        p.tracks
            .iter()
            .find(|t| t.name == "Drums")
            .unwrap_or_else(|| panic!("Drums fehlt"))
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn insert_cells_show_plugins_then_free_slots() {
        let p = demo_project();
        assert_eq!(
            insert_cells(drums(&p), SlotWindow::AE),
            [Some("EQ"), Some("Comp"), Some("Sat"), None, None]
        );
        assert_eq!(insert_cells(drums(&p), SlotWindow::FJ), [None; 5]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn insert_cells_follow_the_window_for_plugins_in_f_to_j() {
        let mut t = Track::new(TrackId(0), "T", Rgb(0, 0, 0), TrackKind::Audio);
        t.inserts[5] = Slot::Plugin {
            name: "Limiter".into(),
            bypass: false,
        };
        t.inserts[4] = Slot::Plugin {
            name: "Sat".into(),
            bypass: true,
        };
        assert_eq!(
            insert_cells(&t, SlotWindow::AE),
            [None, None, None, None, Some("Sat")]
        );
        assert_eq!(
            insert_cells(&t, SlotWindow::FJ),
            [Some("Limiter"), None, None, None, None]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn send_chips_name_the_bus_and_format_the_level() {
        let p = demo_project();
        let chips = send_chips(&p, drums(&p), SlotWindow::AE);
        assert_eq!(
            chips,
            [
                SendChip {
                    slot: 0,
                    name: "Room".into(),
                    level: "-14.0 dB".into()
                },
                SendChip {
                    slot: 1,
                    name: "Para".into(),
                    level: "-18.0 dB".into()
                },
            ]
        );
        assert!(send_chips(&p, drums(&p), SlotWindow::FJ).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn send_chips_skip_free_slots_and_survive_a_missing_target() {
        let p = demo_project();
        let mut t = drums(&p).clone();
        t.sends[0] = Send::default();
        t.sends[7] = Send {
            target: Some(TrackId(999)),
            level_db: -6.0,
            ..Send::default()
        };
        let ae = send_chips(&p, &t, SlotWindow::AE);
        assert_eq!(ae.len(), 1);
        assert_eq!(ae[0].slot, 1);
        let fj = send_chips(&p, &t, SlotWindow::FJ);
        assert_eq!(fj.len(), 1);
        assert_eq!((fj[0].slot, fj[0].name.as_str()), (7, "?"));
    }
}
