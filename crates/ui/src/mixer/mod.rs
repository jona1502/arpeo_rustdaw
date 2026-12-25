//! Mixer Version 1 ohne gpui: Fader Kennlinie, Anzeigeformate, Edits und Hörbarkeit.
//!
//! Die Ansicht kommt später. Hier liegt nur die Logik, die sich ohne Fenster testen lässt.

pub mod full;
pub mod layout;
pub mod master;
pub mod menu;
pub mod meter_view;
pub mod meters;
pub mod move_effect;
pub mod output;
pub mod strip;
pub mod view;
pub mod wiring;

use crate::fxdrop::FxOwner;
use crate::song::plugin_choice::choice;
use crate::widgets::slider::{MAX_DB, Scale};

/// Wert, auf den ein Doppelklick den Fader zurücksetzt: 0 dB.
pub const FADER_RESET_DB: f32 = 0.0;

/// Wert, auf den ein Doppelklick den Pan Regler zurücksetzt: Mitte.
pub const PAN_RESET: f32 = 0.0;

/// Was der Nutzer im Menü eines Insert Platzes gewählt hat.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InsertChoice {
    /// Der Effekt mit diesem Index in [`crate::song::plugin_choice`] in den freien Platz.
    Effect(usize),
    /// Eine Kopie des belegten Platzes in den freien Platz.
    Copy(FxOwner, usize),
    /// Das Plugin aus dem Platz nehmen.
    Remove,
}

/// Was das Menü eines Insert Platzes zeigt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotMenu {
    /// Freier Platz: die Auswahl der Effekte ([`crate::song::effect_menu`]).
    Free {
        /// Ob Plugins dabei sind, die Noten brauchen.
        instruments: bool,
    },
    /// Belegter Platz: seine Aktionen.
    Taken,
}

/// Das Menü für den Platz `slot` der Spur, `None`, wenn es den Platz nicht gibt.
pub fn slot_menu(track: &rustdaw_model::Track, slot: usize) -> Option<SlotMenu> {
    let instruments = track.kind == rustdaw_model::TrackKind::Midi;
    slot_menu_with(&track.inserts, slot, instruments)
}

/// Wie [`slot_menu`], für Plätze ohne Noten (etwa die des Masters).
pub fn slot_menu_of(slots: &[rustdaw_model::Slot], slot: usize) -> Option<SlotMenu> {
    slot_menu_with(slots, slot, false)
}

fn slot_menu_with(
    slots: &[rustdaw_model::Slot],
    slot: usize,
    instruments: bool,
) -> Option<SlotMenu> {
    Some(match slots.get(slot)? {
        rustdaw_model::Slot::Empty => SlotMenu::Free { instruments },
        rustdaw_model::Slot::Plugin { .. } => SlotMenu::Taken,
    })
}

/// Beschriftung eines Menü Eintrags: Kurzname des Effekts oder "Entfernen".
pub fn choice_label(picked: InsertChoice) -> String {
    match picked {
        InsertChoice::Effect(i) => choice(i).map_or(String::new(), |c| c.short()),
        InsertChoice::Copy(..) => "Kopie".to_string(),
        InsertChoice::Remove => "Entfernen".to_string(),
    }
}

/// Fader Position 0 bis 1 für einen Pegel in dB.
///
/// Nutzt die Kennlinie des Reglers ([`Scale::Level`]): abschnittsweise linear, 0 dB bei 0,75,
/// +6 dB bei 1. Alles ab dem unteren Ende der Kennlinie sowie minus unendlich ergibt 0, nicht
/// endliche Eingaben (NaN) ebenfalls.
pub fn db_to_position(db: f32) -> f32 {
    Scale::Level.to_frac(db)
}

/// Pegel in dB für eine Fader Position. Position 0 ist minus unendlich, 1 ist +6 dB, Werte
/// außerhalb werden geklemmt, NaN ergibt minus unendlich.
pub fn position_to_db(position: f32) -> f32 {
    Scale::Level.from_frac(position)
}

/// Pegel als Text mit einer Nachkommastelle: "-inf", "-12.0", "0.0", "+3.0". Werte über +6 dB
/// werden auf +6 geklemmt, NaN gilt als minus unendlich.
pub fn format_db(db: f32) -> String {
    if db.is_nan() {
        return "-inf".to_string();
    }
    let snapped = Scale::Level.snap(db.min(MAX_DB));
    if !snapped.is_finite() {
        return "-inf".to_string();
    }
    // `+ 0.0` macht aus -0,0 eine 0, damit nie "-0.0" erscheint.
    let snapped = snapped + 0.0;
    if snapped > 0.0 {
        format!("+{snapped:.1}")
    } else {
        format!("{snapped:.1}")
    }
}

/// Panorama als Text: "C" für die Mitte, "L35" für 35 Prozent links, "R100" für ganz rechts.
/// Der Wert wird auf -1 bis 1 geklemmt und auf ganze Prozent gerundet, NaN ergibt "C".
pub fn format_pan(pan: f32) -> String {
    // Auf ganze Prozent runden, der Wert ist durch die Klemmung höchstens 100.
    let percent = (clamp_pan(pan).abs() * 100.0).round() as u32;
    match (percent, pan < 0.0) {
        (0, _) => "C".to_string(),
        (n, true) => format!("L{n}"),
        (n, false) => format!("R{n}"),
    }
}

/// Klemmt einen Spurpegel auf höchstens +6 dB, NaN ergibt minus unendlich (stumm).
pub fn clamp_db(db: f32) -> f32 {
    if db.is_nan() {
        f32::NEG_INFINITY
    } else {
        db.min(MAX_DB)
    }
}

/// Klemmt ein Panorama auf -1 bis 1, NaN ergibt 0 (Mitte).
pub fn clamp_pan(pan: f32) -> f32 {
    if pan.is_nan() {
        0.0
    } else {
        pan.clamp(-1.0, 1.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn position_endpoints_and_unity() {
        assert_eq!(db_to_position(f32::NEG_INFINITY), 0.0);
        assert_eq!(db_to_position(6.0), 1.0);
        assert!((db_to_position(FADER_RESET_DB) - 0.75).abs() < 1e-6);
        assert_eq!(position_to_db(0.0), f32::NEG_INFINITY);
        assert_eq!(position_to_db(1.0), 6.0);
    }

    #[test]
    fn curve_is_monotonic() {
        let mut last = -1.0;
        for i in 0..=600 {
            let db = -80.0 + i as f32 * 0.15;
            let pos = db_to_position(db);
            assert!(pos >= last, "{db} dB");
            last = pos;
        }
    }

    #[test]
    fn curve_round_trips() {
        for i in 1..=100 {
            let pos = i as f32 / 100.0;
            let back = db_to_position(position_to_db(pos));
            assert!((back - pos).abs() < 1e-5, "{pos} -> {back}");
        }
        for db in [-60.0, -24.0, -12.0, -3.0, 0.0, 3.0, 6.0] {
            let back = position_to_db(db_to_position(db));
            assert!((back - db).abs() < 1e-3, "{db} -> {back}");
        }
    }

    #[test]
    fn curve_survives_odd_input() {
        assert_eq!(db_to_position(f32::NAN), 0.0);
        assert_eq!(db_to_position(f32::INFINITY), 1.0);
        assert_eq!(db_to_position(1000.0), 1.0);
        assert_eq!(position_to_db(f32::NAN), f32::NEG_INFINITY);
        assert_eq!(position_to_db(-1.0), f32::NEG_INFINITY);
        assert_eq!(position_to_db(2.0), 6.0);
        assert_eq!(position_to_db(f32::INFINITY), 6.0);
    }

    #[test]
    fn db_text() {
        assert_eq!(format_db(f32::NEG_INFINITY), "-inf");
        assert_eq!(format_db(-100.0), "-inf");
        assert_eq!(format_db(f32::NAN), "-inf");
        assert_eq!(format_db(-12.0), "-12.0");
        assert_eq!(format_db(3.0), "+3.0");
        assert_eq!(format_db(0.0), "0.0");
        assert_eq!(format_db(-0.04), "0.0");
        assert_eq!(format_db(f32::INFINITY), "+6.0");
    }

    #[test]
    fn pan_text() {
        assert_eq!(format_pan(0.0), "C");
        assert_eq!(format_pan(-0.35), "L35");
        assert_eq!(format_pan(1.0), "R100");
        assert_eq!(format_pan(-7.0), "L100");
        assert_eq!(format_pan(0.004), "C");
        assert_eq!(format_pan(f32::NAN), "C");
    }

    #[test]
    fn pan_clamps() {
        assert_eq!(clamp_pan(2.0), 1.0);
        assert_eq!(clamp_pan(-2.0), -1.0);
        assert_eq!(clamp_pan(0.3), 0.3);
        assert_eq!(clamp_pan(f32::NAN), 0.0);
        assert_eq!(PAN_RESET, 0.0);
    }

    #[test]
    fn menu_offers_effects_for_free_and_remove_for_filled_slots() {
        use rustdaw_model::{Rgb, Slot, Track, TrackId, TrackKind};
        let mut t = Track::new(TrackId(0), "T", Rgb(1, 2, 3), TrackKind::Audio);
        let free = |instruments| Some(SlotMenu::Free { instruments });
        assert_eq!(slot_menu(&t, 0), free(false));
        t.kind = TrackKind::Midi;
        assert_eq!(slot_menu(&t, 0), free(true));
        t.inserts[3] = Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: None,
            sidechain: None,
        };
        assert_eq!(slot_menu(&t, 3), Some(SlotMenu::Taken));
        assert_eq!(slot_menu(&t, 10), None);
    }

    #[test]
    fn choice_labels_use_short_names_and_german_remove() {
        assert_eq!(choice_label(InsertChoice::Effect(0)), "EQ");
        assert_eq!(choice_label(InsertChoice::Remove), "Entfernen");
        assert_eq!(choice_label(InsertChoice::Effect(99)), "");
    }
}
