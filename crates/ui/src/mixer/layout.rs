//! Maße und Umrechnungen der Mixer Ansicht ohne gpui.

use rustdaw_model::{Slot, Track};

use crate::mixer::db_to_position;
use crate::song::track_list::SlotWindow;

/// Breite eines Kanalzugs in Pixeln.
pub const STRIP_W: f32 = 92.0;

/// Höhe der Fader Bahn in Pixeln.
pub const FADER_H: f32 = 180.0;

/// Höhe einer Insert Zeile in Pixeln. Fünf Zeilen (ein Fenster A bis E oder F bis J) statt
/// zehn, damit der Kanalzug im 320 Pixel hohen Dock nicht noch länger wird als nötig: zehn
/// Zeilen wären rund 110 Pixel mehr, das Dock scrollt ohnehin senkrecht.
pub const SLOT_H: f32 = 16.0;

/// Deckkraft eines nicht hörbaren Kanalzugs.
pub const DIM_OPACITY: f32 = 0.45;

/// Pixel entlang der Fader Bahn für die Mausposition `local_y` (Pixel ab Oberkante der Bahn).
///
/// Der Regler zählt von unten, die Bildschirmachse von oben, deshalb wird gespiegelt. Außerhalb
/// der Bahn bleibt der Wert außerhalb (der Regler klemmt selbst), nicht endliche Eingaben
/// ergeben NaN.
pub fn fader_pixel(local_y: f32, height: f32) -> f32 {
    if local_y.is_finite() && height.is_finite() {
        height - local_y
    } else {
        f32::NAN
    }
}

/// Oberkante des Fader Griffs (Höhe `thumb`) für den Anteil `frac` (0 unten, 1 oben), geklemmt
/// auf 0 bis 1. Die Griffmitte sitzt auf der Position, nicht endliche Anteile zählen als 0.
pub fn thumb_top(frac: f32, height: f32, thumb: f32) -> f32 {
    let frac = if frac.is_finite() {
        frac.clamp(0.0, 1.0)
    } else {
        0.0
    };
    (1.0 - frac) * height - thumb / 2.0
}

/// Meter Anteil 0 bis 1 für einen linearen Spitzenwert (1,0 gleich 0 dB). Nutzt die Kennlinie
/// des Faders, damit Meter und Fader zusammenpassen. Negative, nicht endliche und NaN Werte
/// ergeben 0.
pub fn meter_frac(peak: f32) -> f32 {
    if !peak.is_finite() || peak <= 0.0 {
        return 0.0;
    }
    db_to_position(20.0 * peak.log10())
}

/// Deckkraft eines Kanalzugs: voll für hörbar, [`DIM_OPACITY`] sonst.
pub fn strip_opacity(audible: bool) -> f32 {
    if audible { 1.0 } else { DIM_OPACITY }
}

/// Buchstabe des Insert Platzes: 0 ist A, 9 ist J, darüber hinaus "?".
pub fn slot_letter(index: usize) -> char {
    match u8::try_from(index) {
        Ok(i) if i < 10 => char::from(b'A' + i),
        _ => '?',
    }
}

/// Eine Zeile der Insert Spalte eines Kanalzugs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SlotRow {
    /// Platz in der Spur, 0 bis 9.
    pub slot: usize,
    /// Buchstabe des Platzes, A bis J.
    pub letter: char,
    /// Name des Plugins, `None` bei freiem Platz.
    pub plugin: Option<String>,
    /// Ob das Plugin umgangen wird, bei freiem Platz `false`.
    pub bypass: bool,
}

/// Die Zeilen der Insert Spalte für das Fenster `window`, immer fünf, von oben nach unten.
pub fn slot_rows(track: &Track, window: SlotWindow) -> Vec<SlotRow> {
    slot_rows_of(&track.inserts, window)
}

/// Wie [`slot_rows`], für beliebige Plätze (etwa die des Masters).
pub fn slot_rows_of(slots: &[Slot], window: SlotWindow) -> Vec<SlotRow> {
    window
        .range()
        .map(|slot| {
            let (plugin, bypass) = match slots.get(slot) {
                Some(Slot::Plugin { name, bypass, .. }) => (Some(name.clone()), *bypass),
                _ => (None, false),
            };
            SlotRow {
                slot,
                letter: slot_letter(slot),
                plugin,
                bypass,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fader_pixel_flips_the_axis() {
        assert_eq!(fader_pixel(0.0, 180.0), 180.0);
        assert_eq!(fader_pixel(180.0, 180.0), 0.0);
        assert_eq!(fader_pixel(45.0, 180.0), 135.0);
        assert_eq!(fader_pixel(-10.0, 180.0), 190.0);
        assert!(fader_pixel(f32::NAN, 180.0).is_nan());
        assert!(fader_pixel(f32::INFINITY, 180.0).is_nan());
    }

    #[test]
    fn thumb_is_centered_on_the_position() {
        assert_eq!(thumb_top(1.0, 180.0, 10.0), -5.0);
        assert_eq!(thumb_top(0.0, 180.0, 10.0), 175.0);
        assert_eq!(thumb_top(0.5, 180.0, 10.0), 85.0);
        assert_eq!(thumb_top(7.0, 180.0, 10.0), -5.0);
        assert_eq!(thumb_top(f32::NAN, 180.0, 10.0), 175.0);
    }

    #[test]
    fn meter_follows_the_fader_curve() {
        assert_eq!(meter_frac(0.0), 0.0);
        assert!((meter_frac(1.0) - 0.75).abs() < 1e-5);
        assert!((meter_frac(0.5) - crate::mixer::db_to_position(-6.0206)).abs() < 1e-4);
        assert_eq!(meter_frac(100.0), 1.0);
    }

    #[test]
    fn meter_survives_odd_input() {
        assert_eq!(meter_frac(-1.0), 0.0);
        assert_eq!(meter_frac(f32::NAN), 0.0);
        assert_eq!(meter_frac(f32::INFINITY), 0.0);
        assert_eq!(meter_frac(f32::NEG_INFINITY), 0.0);
    }

    #[test]
    fn inaudible_strips_are_dimmed() {
        assert_eq!(strip_opacity(true), 1.0);
        assert_eq!(strip_opacity(false), DIM_OPACITY);
    }

    #[test]
    fn slot_letters_run_a_to_j() {
        assert_eq!(slot_letter(0), 'A');
        assert_eq!(slot_letter(9), 'J');
        assert_eq!(slot_letter(10), '?');
        assert_eq!(slot_letter(usize::MAX), '?');
    }

    fn track_with(plugins: &[(usize, &str, bool)]) -> Track {
        let mut t = Track::new(
            rustdaw_model::TrackId(0),
            "Drums",
            rustdaw_model::Rgb(1, 2, 3),
            rustdaw_model::TrackKind::Audio,
        );
        for &(i, name, bypass) in plugins {
            t.inserts[i] = rustdaw_model::Slot::Plugin {
                name: name.to_string(),
                bypass,
                external: None,
                sidechain: None,
            };
        }
        t
    }

    #[test]
    fn slot_rows_cover_the_window_with_letters() {
        let t = track_with(&[(1, "EQ", false), (6, "Comp", true)]);
        let ae = slot_rows(&t, SlotWindow::AE);
        assert_eq!(ae.len(), 5);
        assert_eq!(ae[0].letter, 'A');
        assert_eq!(ae[0].plugin, None);
        assert_eq!(ae[1].slot, 1);
        assert_eq!(ae[1].plugin.as_deref(), Some("EQ"));
        assert!(!ae[1].bypass);
        let fj = slot_rows(&t, SlotWindow::FJ);
        assert_eq!(fj.len(), 5);
        assert_eq!((fj[0].slot, fj[0].letter), (5, 'F'));
        assert_eq!(fj[1].plugin.as_deref(), Some("Comp"));
        assert!(fj[1].bypass);
        assert_eq!(fj[4].letter, 'J');
    }
}
