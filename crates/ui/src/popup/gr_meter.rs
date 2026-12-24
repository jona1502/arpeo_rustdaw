//! Balken der Absenkung im Effektfenster (ADR 0067).
//!
//! Die Shell reicht bei jedem Takt den Wert der Engine herein ([`GrMeter::tick`]). Der Balken
//! wächst von rechts nach links, springt sofort auf eine größere Absenkung und fällt weich zurück,
//! damit kurze Spitzen sichtbar bleiben.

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
    pub fn tick(&mut self, _db: f32, _dt: f32) -> bool {
        false
    }

    /// Der Wert als Text, etwa "-6,0 dB".
    pub fn text(&self) -> String {
        String::new()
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
