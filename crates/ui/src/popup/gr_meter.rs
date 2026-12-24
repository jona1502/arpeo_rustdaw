//! Balken der Absenkung im Effektfenster (ADR 0067).
//!
//! Die Shell reicht bei jedem Takt den Wert der Engine herein ([`GrMeter::tick`]). Der Balken
//! wächst von rechts nach links, springt sofort auf eine größere Absenkung und fällt weich zurück,
//! damit kurze Spitzen sichtbar bleiben. Steht der Wert, zeichnet nichts neu.

use gpui::{
    Context, FontWeight, Hsla, IntoElement, ParentElement, Render, Styled, Window, div, px,
    relative,
};

use crate::design::{FONT_SMALL, POPUP_RADIUS};
use crate::theme::Theme;

/// Zeitkonstante des Rückgangs in Sekunden.
const RELEASE: f32 = 0.12;
/// Näher am Ziel als das (dB) steht die Anzeige auf ihm.
const SNAP_DB: f32 = 0.05;
/// Höhe des Balkens in Pixeln.
const BAR_H: f32 = 12.0;

/// Der gezeigte Wert, ohne gpui.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    db: f32,
}

impl Reading {
    /// Der gezeigte Wert in dB, nie negativ.
    pub fn db(&self) -> f32 {
        self.db
    }

    /// Nimmt den Wert der Engine nach `dt` Sekunden auf. `true`, wenn sich die Anzeige ändert.
    pub fn tick(&mut self, db: f32, dt: f32) -> bool {
        let target = if db.is_finite() { db.max(0.0) } else { 0.0 };
        let dt = if dt.is_finite() { dt.max(0.0) } else { 0.0 };
        let old = self.db;
        self.db = if target >= old {
            target
        } else {
            let next = target + (old - target) * (-dt / RELEASE).exp();
            if next - target < SNAP_DB {
                target
            } else {
                next
            }
        };
        self.db != old
    }

    /// Der Wert als Text, etwa "-6,0 dB".
    pub fn text(&self) -> String {
        let shown = (self.db * 10.0).round() / 10.0;
        let sign = if shown > 0.0 { "-" } else { "" };
        format!("{sign}{shown:.1} dB").replace('.', ",")
    }

    /// Gefüllter Anteil des Balkens bei vollem Ausschlag `range` in dB.
    pub fn fraction(&self, range: f32) -> f32 {
        if range > 0.0 {
            (self.db / range).clamp(0.0, 1.0)
        } else {
            0.0
        }
    }
}

/// Die Anzeige eines Effektfensters: Beschriftung, Wert, Balken und Skala.
pub struct GrMeter {
    reading: Reading,
    /// Voller Ausschlag in dB.
    range: f32,
    theme: Theme,
}

impl GrMeter {
    /// Neue Anzeige mit dem vollen Ausschlag `range` in dB.
    pub fn new(range: f32, theme: Theme) -> Self {
        Self {
            reading: Reading::default(),
            range,
            theme,
        }
    }

    /// Setzt die Farben.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Der gezeigte Wert.
    pub fn reading(&self) -> Reading {
        self.reading
    }

    /// Nimmt den Wert der Engine auf und zeichnet nur neu, wenn sich etwas ändert.
    pub fn tick(&mut self, db: f32, dt: f32, cx: &mut Context<Self>) {
        if self.reading.tick(db, dt) {
            cx.notify();
        }
    }
}

impl Render for GrMeter {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = &self.theme;
        let muted = Hsla::from(t.text_muted);
        let line = |left: String, right: String| {
            div()
                .flex()
                .justify_between()
                .text_size(px(FONT_SMALL))
                .text_color(muted)
                .child(left)
                .child(right)
        };
        div()
            .flex()
            .flex_col()
            .w_full()
            .gap(px(4.0))
            .child(
                line("Absenkung".to_owned(), self.reading.text()).font_weight(FontWeight::MEDIUM),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .w_full()
                    .h(px(BAR_H))
                    .rounded(px(POPUP_RADIUS / 3.0))
                    .overflow_hidden()
                    .bg(Hsla::from(t.meter_bg))
                    .child(
                        div()
                            .h_full()
                            .rounded(px(POPUP_RADIUS / 3.0))
                            .w(relative(self.reading.fraction(self.range)))
                            .bg(Hsla::from(t.accent)),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(FONT_SMALL))
                    .text_color(muted)
                    .child(format!("-{:.0}", self.range))
                    .child(format!("-{:.0}", self.range / 2.0))
                    .child("0"),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn more_reduction_shows_at_once_and_less_falls_smoothly_to_zero() {
        let mut r = Reading::default();
        assert!(r.tick(12.0, 0.016));
        assert_eq!(r.db(), 12.0);
        assert!(r.tick(0.0, 0.016));
        assert!(r.db() > 8.0 && r.db() < 12.0, "{}", r.db());
        for _ in 0..60 {
            r.tick(0.0, 0.016);
        }
        assert_eq!(r.db(), 0.0, "nach einer Sekunde ganz unten");
        assert!(!r.tick(0.0, 0.016), "ruht, nichts zu zeichnen");
    }

    #[test]
    fn a_steady_value_is_shown_exactly_and_not_redrawn() {
        let mut r = Reading::default();
        r.tick(8.0, 0.016);
        for _ in 0..60 {
            r.tick(6.0, 0.016);
        }
        assert_eq!(r.db(), 6.0);
        assert!(!r.tick(6.0, 0.016));
    }

    #[test]
    fn broken_values_count_as_zero() {
        let mut r = Reading::default();
        for db in [f32::NAN, f32::INFINITY, -3.0] {
            assert!(!r.tick(db, 0.016), "{db}");
        }
        r.tick(6.0, f32::NAN);
        assert_eq!(r.db(), 6.0);
    }

    #[test]
    fn the_text_is_german_and_has_no_negative_zero() {
        let mut r = Reading::default();
        assert_eq!(r.text(), "0,0 dB");
        r.tick(0.04, 0.016);
        assert_eq!(r.text(), "0,0 dB");
        r.tick(6.26, 0.016);
        assert_eq!(r.text(), "-6,3 dB");
    }
}
