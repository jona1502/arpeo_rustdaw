//! Maße und Umrechnungen der Mixer Ansicht ohne gpui.

/// Breite eines Kanalzugs in Pixeln.
pub const STRIP_W: f32 = 92.0;

/// Höhe der Fader Bahn in Pixeln.
pub const FADER_H: f32 = 180.0;

/// Höhe einer Insert Zeile in Pixeln.
pub const SLOT_H: f32 = 18.0;

/// Deckkraft eines nicht hörbaren Kanalzugs.
pub const DIM_OPACITY: f32 = 0.45;

/// Pixel entlang der Fader Bahn für die Mausposition `local_y` (Pixel ab Oberkante der Bahn).
///
/// Der Regler zählt von unten, die Bildschirmachse von oben, deshalb wird gespiegelt. Außerhalb
/// der Bahn bleibt der Wert außerhalb (der Regler klemmt selbst), nicht endliche Eingaben
/// ergeben NaN.
pub fn fader_pixel(local_y: f32, height: f32) -> f32 {
    let _ = (local_y, height);
    0.0
}

/// Oberkante des Fader Griffs (Höhe `thumb`) für den Anteil `frac` (0 unten, 1 oben), geklemmt
/// auf 0 bis 1. Die Griffmitte sitzt auf der Position, nicht endliche Anteile zählen als 0.
pub fn thumb_top(frac: f32, height: f32, thumb: f32) -> f32 {
    let _ = (frac, height, thumb);
    0.0
}

/// Meter Anteil 0 bis 1 für einen linearen Spitzenwert (1,0 gleich 0 dB). Nutzt die Kennlinie
/// des Faders, damit Meter und Fader zusammenpassen. Negative, nicht endliche und NaN Werte
/// ergeben 0.
pub fn meter_frac(peak: f32) -> f32 {
    let _ = peak;
    1.0
}

/// Deckkraft eines Kanalzugs: voll für hörbar, [`DIM_OPACITY`] sonst.
pub fn strip_opacity(audible: bool) -> f32 {
    let _ = audible;
    0.0
}

/// Buchstabe des Insert Platzes: 0 ist A, 9 ist J, darüber hinaus "?".
pub fn slot_letter(index: usize) -> char {
    let _ = index;
    ' '
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn fader_pixel_flips_the_axis() {
        assert_eq!(fader_pixel(0.0, 180.0), 180.0);
        assert_eq!(fader_pixel(180.0, 180.0), 0.0);
        assert_eq!(fader_pixel(45.0, 180.0), 135.0);
        assert_eq!(fader_pixel(-10.0, 180.0), 190.0);
        assert!(fader_pixel(f32::NAN, 180.0).is_nan());
        assert!(fader_pixel(f32::INFINITY, 180.0).is_nan());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn thumb_is_centered_on_the_position() {
        assert_eq!(thumb_top(1.0, 180.0, 10.0), -5.0);
        assert_eq!(thumb_top(0.0, 180.0, 10.0), 175.0);
        assert_eq!(thumb_top(0.5, 180.0, 10.0), 85.0);
        assert_eq!(thumb_top(7.0, 180.0, 10.0), -5.0);
        assert_eq!(thumb_top(f32::NAN, 180.0, 10.0), 175.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn meter_follows_the_fader_curve() {
        assert_eq!(meter_frac(0.0), 0.0);
        assert!((meter_frac(1.0) - 0.75).abs() < 1e-5);
        assert!((meter_frac(0.5) - crate::mixer::db_to_position(-6.0206)).abs() < 1e-4);
        assert_eq!(meter_frac(100.0), 1.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn meter_survives_odd_input() {
        assert_eq!(meter_frac(-1.0), 0.0);
        assert_eq!(meter_frac(f32::NAN), 0.0);
        assert_eq!(meter_frac(f32::INFINITY), 0.0);
        assert_eq!(meter_frac(f32::NEG_INFINITY), 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn inaudible_strips_are_dimmed() {
        assert_eq!(strip_opacity(true), 1.0);
        assert_eq!(strip_opacity(false), DIM_OPACITY);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn slot_letters_run_a_to_j() {
        assert_eq!(slot_letter(0), 'A');
        assert_eq!(slot_letter(9), 'J');
        assert_eq!(slot_letter(10), '?');
        assert_eq!(slot_letter(usize::MAX), '?');
    }
}
