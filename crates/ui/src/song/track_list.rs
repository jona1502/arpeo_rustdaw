//! Spurliste der Song Seite: Spalten TRACK, INSERTS und SENDS.
//!
//! Dieser Teil ist reine Logik ohne gpui: welche Spuren, welche Plätze und welche Texte
//! gezeigt werden.

use std::ops::Range;

use rustdaw_model::{Project, Slot, Track, TrackId, TrackKind};

use crate::history::{TrackFlag, TrackFlagEdit};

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
        match self {
            Self::AE => 0..VISIBLE_SLOTS,
            Self::FJ => VISIBLE_SLOTS..2 * VISIBLE_SLOTS,
        }
    }

    /// Beschriftung im Umschalter, "A-E" oder "F-J".
    pub const fn label(self) -> &'static str {
        match self {
            Self::AE => "A-E",
            Self::FJ => "F-J",
        }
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
pub fn db_label(db: f32) -> String {
    if db == f32::NEG_INFINITY {
        return "-∞ dB".to_string();
    }
    if db.is_nan() {
        return "- dB".to_string();
    }
    let text = format!("{db:.1}");
    // Kleine negative Werte runden auf "-0.0", das ist kein sinnvoller Anblick.
    let text = if text == "-0.0" { "0.0" } else { &text };
    format!("{text} dB")
}

/// Die Spuren, die die Spurliste zeigt: alles außer Bus Spuren. Busse sind Send Ziele ohne
/// eigene Zeile im Entwurf.
pub fn list_tracks(project: &Project) -> impl Iterator<Item = &Track> {
    project.tracks.iter().filter(|t| t.kind != TrackKind::Bus)
}

/// Die Insert Plätze im Fenster: der Name des Plugins oder `None` für einen freien Platz.
/// Immer [`VISIBLE_SLOTS`] Einträge.
pub fn insert_cells(track: &Track, window: SlotWindow) -> Vec<Option<&str>> {
    window
        .range()
        .map(|i| match track.inserts.get(i) {
            Some(Slot::Plugin { name, .. }) => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

/// Die belegten Sends im Fenster in Platz Reihenfolge. Freie Plätze zeigt die Liste nicht,
/// am Ende steht ein einziges "+".
pub fn send_chips(project: &Project, track: &Track, window: SlotWindow) -> Vec<SendChip> {
    window
        .range()
        .filter_map(|slot| {
            let send = track.sends.get(slot)?;
            let target = send.target?;
            Some(SendChip {
                slot,
                name: project
                    .track(target)
                    .map_or_else(|| "?".to_string(), |t| t.name.clone()),
                level: db_label(send.level_db),
            })
        })
        .collect()
}

/// Ob der Schalter der Spur gerade gesetzt ist.
pub fn flag_value(track: &Track, flag: TrackFlag) -> bool {
    match flag {
        TrackFlag::Mute => track.mute,
        TrackFlag::Solo => track.solo,
        TrackFlag::RecArm => track.rec_arm,
    }
}

/// Der Edit, der den Schalter der Spur umlegt, `None` wenn es die Spur nicht gibt.
pub fn toggle_edit(project: &Project, track: TrackId, flag: TrackFlag) -> Option<TrackFlagEdit> {
    let t = project.track(track)?;
    Some(TrackFlagEdit {
        track,
        name: t.name.clone(),
        flag,
        value: !flag_value(t, flag),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::demo::demo_project;
    use rustdaw_model::{Rgb, Send, Slot, TrackId, TrackKind};

    #[test]
    fn windows_cover_slots_zero_to_five_and_five_to_ten() {
        assert_eq!(SlotWindow::AE.range(), 0..5);
        assert_eq!(SlotWindow::FJ.range(), 5..10);
        assert_eq!(SlotWindow::AE.range().len(), VISIBLE_SLOTS);
        assert_eq!(SlotWindow::FJ.range().end, rustdaw_model::INSERT_SLOTS);
    }

    #[test]
    fn window_labels_and_default() {
        assert_eq!(SlotWindow::AE.label(), "A-E");
        assert_eq!(SlotWindow::FJ.label(), "F-J");
        assert_eq!(SlotWindow::default(), SlotWindow::AE);
        assert_eq!(SlotWindow::ALL, [SlotWindow::AE, SlotWindow::FJ]);
    }

    #[test]
    fn db_label_has_one_decimal_and_unit() {
        assert_eq!(db_label(-14.0), "-14.0 dB");
        assert_eq!(db_label(-18.0), "-18.0 dB");
        assert_eq!(db_label(-22.04), "-22.0 dB");
        assert_eq!(db_label(-22.06), "-22.1 dB");
        assert_eq!(db_label(3.0), "3.0 dB");
        assert_eq!(db_label(0.0), "0.0 dB");
    }

    #[test]
    fn db_label_never_shows_negative_zero_and_handles_non_finite_values() {
        assert_eq!(db_label(-0.0), "0.0 dB");
        assert_eq!(db_label(-0.04), "0.0 dB");
        assert_eq!(db_label(f32::NEG_INFINITY), "-∞ dB");
        assert_eq!(db_label(f32::NAN), "- dB");
    }

    #[test]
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
    fn insert_cells_show_plugins_then_free_slots() {
        let p = demo_project();
        assert_eq!(
            insert_cells(drums(&p), SlotWindow::AE),
            [Some("EQ"), Some("Comp"), Some("Sat"), None, None]
        );
        assert_eq!(insert_cells(drums(&p), SlotWindow::FJ), [None; 5]);
    }

    #[test]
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

    #[test]
    fn flag_value_reads_the_matching_field() {
        let p = demo_project();
        let vocal = p.tracks.iter().find(|t| t.name == "Lead Vocal");
        let Some(vocal) = vocal else {
            panic!("Lead Vocal fehlt")
        };
        assert!(flag_value(vocal, TrackFlag::RecArm));
        assert!(!flag_value(vocal, TrackFlag::Mute));
        assert!(!flag_value(vocal, TrackFlag::Solo));
    }

    #[test]
    fn toggle_edit_sets_the_opposite_value_and_names_the_track() {
        let p = demo_project();
        let drums = drums(&p).id;
        let edit = toggle_edit(&p, drums, TrackFlag::Mute);
        assert_eq!(
            edit,
            Some(TrackFlagEdit {
                track: drums,
                name: "Drums".into(),
                flag: TrackFlag::Mute,
                value: true,
            })
        );
        let vocal = p.tracks.iter().find(|t| t.rec_arm).map(|t| t.id);
        let Some(vocal) = vocal else {
            panic!("keine scharfe Spur")
        };
        let off = toggle_edit(&p, vocal, TrackFlag::RecArm);
        assert_eq!(off.map(|e| e.value), Some(false));
    }

    #[test]
    fn toggle_edit_for_a_missing_track_is_none() {
        let p = demo_project();
        assert_eq!(toggle_edit(&p, TrackId(999), TrackFlag::Solo), None);
    }
}
