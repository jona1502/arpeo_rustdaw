//! Lesbarkeit der Noten in der Piano Roll: Namen auf den Noten, Velocity Schattierung und der
//! Hover Text. Reine Logik ohne gpui, gezeichnet wird in `view/paint.rs`.

use rustdaw_model::Note;

use super::notes::pitch_name;
use crate::theme::{Color, Theme};

/// Mindestbreite einer Note in Pixel, ab der ihr Name hineinpasst.
pub const LABEL_MIN_W: f32 = 28.0;
/// Mindesthöhe einer Tastenzeile in Pixel, ab der der Name lesbar ist.
pub const LABEL_MIN_H: f32 = 11.0;
/// Deckung der Notenfüllung bei Velocity 1 in Prozent, bei 127 sind es 100.
pub const MIN_STRENGTH_PERCENT: u8 = 30;

/// Ob der Name in eine Note der Breite `w` und der Zeilenhöhe `h` passt.
pub fn label_fits(w: f32, h: f32) -> bool {
    w >= LABEL_MIN_W && h >= LABEL_MIN_H
}

/// Anteil der Spurfarbe in Prozent (über dem Hintergrund) für eine Velocity von 1 bis 127.
/// Steigt gleichmäßig von [`MIN_STRENGTH_PERCENT`] auf 100.
pub fn velocity_strength(velocity: u8) -> u8 {
    let v = u32::from(velocity.clamp(1, 127)) - 1;
    let span = u32::from(100 - MIN_STRENGTH_PERCENT);
    // Gerundet, damit 127 genau 100 ergibt.
    MIN_STRENGTH_PERCENT + ((v * span + 63) / 126) as u8
}

/// Text für die Kopfleiste beim Überfahren einer Note, zum Beispiel "C4 · Velocity 100".
pub fn hover_text(note: &Note) -> String {
    format!("{} · Velocity {}", pitch_name(note.pitch), note.velocity)
}

/// Schriftfarbe mit dem besseren Kontrast auf `fill`: `dark` oder `light`.
pub fn text_on(fill: Color, dark: Color, light: Color) -> Color {
    if Theme::contrast_ratio(fill, dark) >= Theme::contrast_ratio(fill, light) {
        dark
    } else {
        light
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::Tick;

    const BLACK: Color = Color::hex(0x000000);
    const WHITE: Color = Color::hex(0xffffff);

    fn note(pitch: u8, velocity: u8) -> Note {
        Note {
            start: Tick(0),
            length: Tick(480),
            pitch,
            velocity,
        }
    }

    #[test]
    fn label_needs_width_and_height() {
        assert!(label_fits(LABEL_MIN_W, LABEL_MIN_H));
        assert!(label_fits(100.0, 16.0));
        assert!(!label_fits(LABEL_MIN_W - 1.0, 16.0));
        assert!(!label_fits(100.0, LABEL_MIN_H - 0.5));
        assert!(!label_fits(f32::NAN, 16.0));
    }

    #[test]
    fn strength_rises_with_velocity_from_min_to_full() {
        assert_eq!(velocity_strength(127), 100);
        assert_eq!(velocity_strength(1), MIN_STRENGTH_PERCENT);
        assert!((1..127).all(|v| velocity_strength(v) <= velocity_strength(v + 1)));
        assert!(velocity_strength(64) > velocity_strength(32));
    }

    #[test]
    fn strength_clamps_out_of_range_velocities() {
        assert_eq!(velocity_strength(0), MIN_STRENGTH_PERCENT);
        assert_eq!(velocity_strength(255), 100);
    }

    #[test]
    fn hover_text_names_pitch_and_velocity() {
        assert_eq!(hover_text(&note(60, 100)), "C4 · Velocity 100");
        assert_eq!(hover_text(&note(54, 7)), "F#3 · Velocity 7");
    }

    #[test]
    fn text_colour_is_the_one_with_more_contrast() {
        assert_eq!(text_on(WHITE, BLACK, WHITE), BLACK);
        assert_eq!(text_on(BLACK, BLACK, WHITE), WHITE);
        assert_eq!(text_on(Color::hex(0x2040a0), BLACK, WHITE), WHITE);
        assert_eq!(text_on(Color::hex(0xf0d060), BLACK, WHITE), BLACK);
    }
}
