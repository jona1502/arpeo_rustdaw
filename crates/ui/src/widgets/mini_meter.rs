//! Kleine Pegelanzeige mit zwei senkrechten Balken.

use gpui::{Hsla, IntoElement, ParentElement, Styled, div, px};

use crate::design::{MINI_METER_BAR_W, MINI_METER_GAP, MINI_METER_H};
use crate::theme::Theme;

/// Füllhöhe eines Balkens der Gesamthöhe `height` bei Anteil `frac` (0 bis 1). Werte außerhalb
/// werden geklemmt, nicht endliche Werte und negative Höhen ergeben 0.
pub fn fill_height(frac: f32, height: f32) -> f32 {
    if !(frac.is_finite() && height.is_finite() && height > 0.0) {
        return 0.0;
    }
    frac.clamp(0.0, 1.0) * height
}

/// Farbstufe eines Balkens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Level {
    /// Normaler Bereich.
    Ok,
    /// Nahe der Übersteuerung.
    Warn,
    /// Übersteuert.
    Clip,
}

/// Farbstufe zum Anteil: ab [`WARN_FRAC`] Warnung, ab 1,0 Übersteuerung, sonst normal.
pub fn level_of(frac: f32) -> Level {
    if frac >= 1.0 {
        Level::Clip
    } else if frac >= WARN_FRAC {
        Level::Warn
    } else {
        Level::Ok
    }
}

/// Ab diesem Anteil färbt sich der Balken als Warnung.
pub const WARN_FRAC: f32 = 0.9;

/// Zwei Balken (links, rechts) mit Anteilen 0 bis 1. Die Füllung wächst von unten und ist
/// grün, ab [`WARN_FRAC`] gelb und bei 1,0 rot.
pub fn mini_meter(left: f32, right: f32, theme: &Theme) -> impl IntoElement {
    let bar = |frac: f32| {
        let color = match level_of(frac) {
            Level::Ok => theme.meter_ok,
            Level::Warn => theme.meter_warn,
            Level::Clip => theme.meter_clip,
        };
        div()
            .flex()
            .flex_col()
            .justify_end()
            .flex_none()
            .w(px(MINI_METER_BAR_W))
            .h(px(MINI_METER_H))
            .rounded(px(MINI_METER_BAR_W / 2.0))
            .bg(Hsla::from(theme.meter_bg))
            .child(
                div()
                    .w_full()
                    .h(px(fill_height(frac, MINI_METER_H)))
                    .rounded(px(MINI_METER_BAR_W / 2.0))
                    .bg(Hsla::from(color)),
            )
    };
    div()
        .flex()
        .flex_none()
        .gap(px(MINI_METER_GAP))
        .child(bar(left))
        .child(bar(right))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fill_height_scales_and_clamps() {
        assert_eq!(fill_height(0.5, 70.0), 35.0);
        assert_eq!(fill_height(0.0, 70.0), 0.0);
        assert_eq!(fill_height(1.0, 70.0), 70.0);
        assert_eq!(fill_height(1.7, 70.0), 70.0);
        assert_eq!(fill_height(-0.3, 70.0), 0.0);
    }

    #[test]
    fn fill_height_rejects_bad_input() {
        assert_eq!(fill_height(f32::NAN, 70.0), 0.0);
        assert_eq!(fill_height(0.5, -1.0), 0.0);
        assert_eq!(fill_height(0.5, f32::NAN), 0.0);
    }

    #[test]
    fn level_stages() {
        assert_eq!(level_of(0.0), Level::Ok);
        assert_eq!(level_of(0.54), Level::Ok);
        assert_eq!(level_of(WARN_FRAC), Level::Warn);
        assert_eq!(level_of(0.99), Level::Warn);
        assert_eq!(level_of(1.0), Level::Clip);
        assert_eq!(level_of(f32::NAN), Level::Ok);
    }
}
