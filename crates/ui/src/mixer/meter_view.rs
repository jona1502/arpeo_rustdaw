//! Die Meter eines Kanalzugs des Vollbild Mixers als eigene gpui Ansicht.
//!
//! Ein Meter Takt ändert nur die Balken. Damit er nicht den ganzen Mixer neu zeichnen lässt,
//! hält jeder Kanalzug seine Balken in einer eigenen [`MeterBars`] Entity, und nur die wird
//! benachrichtigt, und das nur bei sichtbarer Änderung.

use gpui::{Context, Hsla, IntoElement, ParentElement, Render, Styled, Window, div, px};

use crate::chrome::state::{LevelZone, level_zone};
use crate::design::{MINI_METER_BAR_W, MINI_METER_GAP};
use crate::mixer::meters::{ChannelMeter, StripMeter};
use crate::theme::Theme;
use crate::widgets::mini_meter::fill_height;

/// Deckkraft des Spitzenbalkens hinter dem RMS Balken.
const PEAK_BODY_ALPHA: f32 = 0.45;
/// Dicke der Peak Linie.
const HOLD_LINE_H: f32 = 2.0;

/// Balken eines Kanalzugs, links und rechts, mit Höhe und Farbschema.
pub struct MeterBars {
    strip: Option<StripMeter>,
    theme: Theme,
    height: f32,
    bar_w: f32,
}

impl MeterBars {
    /// Leere Balken ohne Pegel.
    pub fn new(theme: Theme, height: f32) -> Self {
        Self {
            strip: None,
            theme,
            height,
            bar_w: MINI_METER_BAR_W,
        }
    }

    /// Wie [`MeterBars::new`], aber mit eigener Balkenbreite (große Meter im Metering Panel).
    pub fn with_bar_width(theme: Theme, height: f32, bar_w: f32) -> Self {
        Self {
            bar_w,
            ..Self::new(theme, height)
        }
    }

    /// Übernimmt den Pegel. `true`, wenn sich etwas geändert hat und neu zu zeichnen ist.
    pub fn set_strip(&mut self, strip: Option<StripMeter>) -> bool {
        let changed = self.strip != strip;
        self.strip = strip;
        changed
    }

    /// Übernimmt Farbschema und Balkenhöhe. `true` bei Änderung.
    pub fn set_look(&mut self, theme: Theme, height: f32) -> bool {
        let changed = self.theme != theme || self.height != height;
        self.theme = theme;
        self.height = height;
        changed
    }

    fn zone_color(&self, db: f32) -> Hsla {
        let t = self.theme;
        Hsla::from(match level_zone(db) {
            LevelZone::Ok => t.meter_ok,
            LevelZone::Warn => t.meter_warn,
            LevelZone::Clip => t.meter_clip,
        })
    }

    fn bar(&self, channel: Option<&ChannelMeter>) -> impl IntoElement {
        let h = self.height;
        let radius = px(self.bar_w / 2.0);
        let mut bar = div()
            .relative()
            .flex_none()
            .w(px(self.bar_w))
            .h(px(h))
            .rounded(radius)
            .bg(Hsla::from(self.theme.meter_bg));
        if let Some(c) = channel {
            let fill = |frac: f32, color: Hsla| {
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .w_full()
                    .h(px(fill_height(frac, h)))
                    .rounded(radius)
                    .bg(color)
            };
            let mut peak = self.zone_color(c.peak_db());
            peak.a = PEAK_BODY_ALPHA;
            bar = bar
                .child(fill(c.peak_frac(), peak))
                .child(fill(c.rms_frac(), self.zone_color(c.rms_db())));
            if let Some(frac) = c.hold_frac() {
                bar = bar.child(
                    div()
                        .absolute()
                        .left_0()
                        .w_full()
                        .h(px(HOLD_LINE_H))
                        .bottom(px((fill_height(frac, h) - HOLD_LINE_H / 2.0).max(0.0)))
                        .bg(self.zone_color(c.hold_db())),
                );
            }
        }
        bar
    }
}

impl Render for MeterBars {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .flex_none()
            .gap(px(MINI_METER_GAP))
            .child(self.bar(self.strip.as_ref().map(|s| &s.left)))
            .child(self.bar(self.strip.as_ref().map(|s| &s.right)))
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
