//! Die Meter eines Kanalzugs des Vollbild Mixers als eigene gpui Ansicht.
//!
//! Ein Meter Takt ändert nur die Balken. Damit er nicht den ganzen Mixer neu zeichnen lässt,
//! hält jeder Kanalzug seine Balken in einer eigenen [`MeterBars`] Entity, und nur die wird
//! benachrichtigt, und das nur bei sichtbarer Änderung.

use crate::mixer::meters::StripMeter;
use crate::theme::Theme;

/// Balken eines Kanalzugs, links und rechts, mit Höhe und Farbschema.
pub struct MeterBars {
    strip: Option<StripMeter>,
    theme: Theme,
    height: f32,
}

impl MeterBars {
    /// Leere Balken ohne Pegel.
    pub fn new(theme: Theme, height: f32) -> Self {
        Self {
            strip: None,
            theme,
            height,
        }
    }

    /// Übernimmt den Pegel. `true`, wenn sich etwas geändert hat und neu zu zeichnen ist.
    pub fn set_strip(&mut self, _strip: Option<StripMeter>) -> bool {
        false
    }

    /// Übernimmt Farbschema und Balkenhöhe. `true` bei Änderung.
    pub fn set_look(&mut self, _theme: Theme, _height: f32) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_protocol::Level;

    fn loud() -> StripMeter {
        let mut s = StripMeter::new();
        s.push(Level {
            peak_l: 0.5,
            peak_r: 0.5,
            rms_l: 0.2,
            rms_r: 0.2,
        });
        s
    }

    #[test]
    fn same_strip_does_not_redraw() {
        let mut m = MeterBars::new(Theme::dark(), 100.0);
        assert!(m.set_strip(Some(loud())));
        assert!(!m.set_strip(Some(loud())));
    }

    #[test]
    fn changed_strip_redraws() {
        let mut m = MeterBars::new(Theme::dark(), 100.0);
        assert!(m.set_strip(Some(loud())));
        let mut aged = loud();
        aged.tick(0.5);
        assert!(m.set_strip(Some(aged)));
        assert!(m.set_strip(None));
        assert!(!m.set_strip(None));
    }

    #[test]
    fn same_look_does_not_redraw() {
        let mut m = MeterBars::new(Theme::dark(), 100.0);
        assert!(!m.set_look(Theme::dark(), 100.0));
        assert!(m.set_look(Theme::dark(), 120.0));
        assert!(m.set_look(Theme::light(), 120.0));
    }
}
