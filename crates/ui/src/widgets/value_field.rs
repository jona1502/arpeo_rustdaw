//! Wertfeld: Textanzeige von Pegel und Panorama.

use gpui::{Hsla, IntoElement, ParentElement, SharedString, Styled, div, px};

use super::field_bg;
use super::slider::MIN_DB;
use crate::design::{FIELD_RADIUS, FONT_VALUE, VALUE_FIELD_H, VALUE_FIELD_W};
use crate::theme::Theme;

/// Pegel als Text mit einer Nachkommastelle: "-12.0 dB", "+3.0 dB", "0.0 dB", "-inf dB".
///
/// Minus unendlich, Werte unter dem Regelbereich und nicht endliche Werte erscheinen als
/// "-inf dB". Ein Wert, der auf 0,0 rundet, hat kein Vorzeichen.
pub fn format_db(db: f32) -> String {
    if db.is_nan() || db <= MIN_DB {
        return "-inf dB".to_string();
    }
    let tenths = (db * 10.0).round() / 10.0;
    if tenths == 0.0 {
        "0.0 dB".to_string()
    } else if tenths > 0.0 {
        format!("+{tenths:.1} dB")
    } else {
        format!("{tenths:.1} dB")
    }
}

/// Panorama von -1 bis 1 als Text: "C" in der Mitte, sonst "L 20" bzw. "R 35" in Prozent.
/// Werte außerhalb werden geklemmt, nicht endliche Werte gelten als Mitte.
pub fn format_pan(pan: f32) -> String {
    if pan.is_nan() {
        return "C".to_string();
    }
    let percent = (pan.clamp(-1.0, 1.0).abs() * 100.0).round() as u32;
    match percent {
        0 => "C".to_string(),
        p if pan < 0.0 => format!("L {p}"),
        p => format!("R {p}"),
    }
}

/// Feld mit zentriertem Text, etwa "-12.0 dB" oder "C".
pub fn value_field(text: impl Into<SharedString>, theme: &Theme) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(VALUE_FIELD_W))
        .h(px(VALUE_FIELD_H))
        .rounded(px(FIELD_RADIUS))
        .border_1()
        .border_color(Hsla::from(theme.border))
        .bg(field_bg(theme))
        .text_size(px(FONT_VALUE))
        .text_color(Hsla::from(theme.text))
        .child(text.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn db_text() {
        assert_eq!(format_db(-12.0), "-12.0 dB");
        assert_eq!(format_db(3.0), "+3.0 dB");
        assert_eq!(format_db(0.0), "0.0 dB");
        assert_eq!(format_db(-0.04), "0.0 dB");
        assert_eq!(format_db(6.0), "+6.0 dB");
        assert_eq!(format_db(-71.9), "-71.9 dB");
        assert_eq!(format_db(-12.25), "-12.3 dB");
    }

    #[test]
    fn db_minus_infinity() {
        assert_eq!(format_db(f32::NEG_INFINITY), "-inf dB");
        assert_eq!(format_db(-72.0), "-inf dB");
        assert_eq!(format_db(-100.0), "-inf dB");
        assert_eq!(format_db(f32::NAN), "-inf dB");
    }

    #[test]
    fn pan_text() {
        assert_eq!(format_pan(0.0), "C");
        assert_eq!(format_pan(-0.2), "L 20");
        assert_eq!(format_pan(0.35), "R 35");
        assert_eq!(format_pan(-1.0), "L 100");
        assert_eq!(format_pan(1.0), "R 100");
        assert_eq!(format_pan(0.5), "R 50");
        assert_eq!(format_pan(-0.5), "L 50");
    }

    #[test]
    fn pan_edge_cases() {
        assert_eq!(format_pan(0.004), "C");
        assert_eq!(format_pan(-0.004), "C");
        assert_eq!(format_pan(0.006), "R 1");
        assert_eq!(format_pan(5.0), "R 100");
        assert_eq!(format_pan(-5.0), "L 100");
        assert_eq!(format_pan(f32::NAN), "C");
    }
}
