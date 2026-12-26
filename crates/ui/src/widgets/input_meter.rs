//! Eingangspegel einer Spur: ein schmaler waagrechter Balken mit Übersteuerungs Anzeige. Er
//! steht an scharfen und mitgehörten Spuren in der Spurliste und in beiden Mixern.
//!
//! Jede Spur hat eine eigene Ansicht, die sich nur bei sichtbarer Änderung neu zeichnet. Alle
//! drei Orte zeigen dieselbe, so sind Pegel und Anzeige überall gleich.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    Context, Entity, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, Render,
    Styled, Window, div, px, relative,
};

use rustdaw_model::{Track, TrackId};

use crate::chrome::state::{LevelZone, level_zone};
use crate::link::InputPorts;
use crate::meter::{FLOOR_DB, MeterState};
use crate::mixer::meters::CLIP_DB;
use crate::mixer::view::NameTip;
use crate::song::track_input::{input_missing, monitor_tip};
use crate::theme::Theme;
use crate::widgets::floating::Floating;

/// Höhe des Balkens und Seitenlänge der Übersteuerungs Anzeige in Pixeln.
pub const INPUT_METER_H: f32 = 5.0;
/// Breite der Übersteuerungs Anzeige.
const CLIP_W: f32 = 8.0;
/// Kleinere Schritte des Balkens zeichnen nicht neu.
const STEP: f32 = 1.0 / 200.0;

/// Was die Ansichten über Eingänge zeigen: die Eingänge des Geräts und je Spur, die gerade einen
/// braucht, ihr Pegel. Die Shell gibt allen denselben Stand.
#[derive(Clone, Default)]
pub struct InputShow {
    /// Eingänge des Geräts, `None`, solange sie nicht bekannt sind.
    pub ports: Option<Rc<InputPorts>>,
    /// Pegel je scharfer oder mitgehörter Spur.
    pub meters: Rc<HashMap<TrackId, Entity<InputMeter>>>,
}

impl InputShow {
    /// Der Pegel der Spur, `None`, wenn ihr Eingang gerade nicht gebraucht wird.
    pub fn meter(&self, track: TrackId) -> Option<Entity<InputMeter>> {
        self.meters.get(&track).cloned()
    }

    /// Hinweis am Knopf "I".
    pub fn tip(&self, track: &Track) -> String {
        monitor_tip(track.input, self.ports.as_deref())
    }

    /// Ob die Wahl der Spur am Gerät fehlt und deshalb die globale gilt.
    pub fn missing(&self, track: &Track) -> bool {
        input_missing(track.input, self.ports.as_deref())
    }
}

/// Pegel und Übersteuerung eines Eingangs, ohne gpui prüfbar.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct InputLevel {
    meter: MeterState,
    clipped: bool,
}

impl InputLevel {
    /// Lässt den Balken um `dt` Sekunden fallen und nimmt die Spitze seit dem letzten Mal auf.
    /// Einmal übersteuert bleibt stehen, bis jemand darauf klickt oder neu aufnimmt.
    pub fn tick(&mut self, dt: f32, peak: f32) {
        self.meter.tick(dt);
        self.meter.push_peaks(peak, peak);
        self.clipped |= self.db() >= CLIP_DB;
    }

    /// Pegel in dBFS.
    pub fn db(&self) -> f32 {
        self.meter.left_db()
    }

    /// Länge des Balkens, 0 bis 1.
    pub fn bar(&self) -> f32 {
        self.meter.left_bar()
    }

    /// Ob der Eingang übersteuert war.
    pub fn clipped(&self) -> bool {
        self.clipped
    }

    /// Nimmt die Übersteuerungs Anzeige zurück.
    pub fn reset_clip(&mut self) {
        self.clipped = false;
        // Der noch fallende Balken darf sie nicht gleich wieder setzen.
        self.meter = MeterState::default();
    }

    /// Text beim Überfahren.
    fn tip(&self) -> &'static str {
        if self.clipped {
            "Eingang übersteuert, am Gerät leiser drehen (Klick setzt zurück)"
        } else if self.db() <= FLOOR_DB {
            "Eingangspegel: kein Signal"
        } else {
            "Eingangspegel"
        }
    }
}

/// Die Ansicht dazu.
pub struct InputMeter {
    level: InputLevel,
    shown: f32,
    theme: Theme,
}

impl InputMeter {
    /// Leerer Balken.
    pub fn new(theme: Theme) -> Self {
        Self {
            level: InputLevel::default(),
            shown: 0.0,
            theme,
        }
    }

    /// Der Stand.
    pub fn level(&self) -> &InputLevel {
        &self.level
    }

    /// Ein Takt der Shell, siehe [`InputLevel::tick`].
    pub fn tick(&mut self, dt: f32, peak: f32, theme: Theme, cx: &mut Context<Self>) {
        let clipped = self.level.clipped;
        self.level.tick(dt, peak);
        let bar = self.level.bar();
        let moved = (bar - self.shown).abs() >= STEP || (bar == 0.0) != (self.shown == 0.0);
        if moved || clipped != self.level.clipped || self.theme != theme {
            self.shown = bar;
            self.theme = theme;
            cx.notify();
        }
    }

    /// Nimmt die Übersteuerungs Anzeige zurück.
    pub fn reset_clip(&mut self, cx: &mut Context<Self>) {
        self.level.reset_clip();
        cx.notify();
    }
}

impl Render for InputMeter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let color = Hsla::from(match level_zone(self.level.db()) {
            LevelZone::Ok => t.meter_ok,
            LevelZone::Warn => t.meter_warn,
            LevelZone::Clip => t.meter_clip,
        });
        let clip = if self.level.clipped {
            t.meter_clip
        } else {
            t.meter_bg
        };
        let tip = self.level.tip();
        div()
            .id("input-meter")
            .debug_selector(|| "input-meter".into())
            .flex()
            .gap(px(2.0))
            .w_full()
            .h(px(INPUT_METER_H))
            .hint(move || NameTip(tip.into(), t))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    cx.stop_propagation();
                    this.reset_clip(cx);
                }),
            )
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .rounded(px(INPUT_METER_H / 2.0))
                    .bg(Hsla::from(t.meter_bg))
                    .child(
                        div()
                            .w(relative(self.shown))
                            .h_full()
                            .rounded(px(INPUT_METER_H / 2.0))
                            .bg(color),
                    ),
            )
            .child(
                div()
                    .flex_none()
                    .w(px(CLIP_W))
                    .h_full()
                    .rounded(px(INPUT_METER_H / 2.0))
                    .bg(Hsla::from(clip)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_follows_the_peak_and_falls() {
        let mut l = InputLevel::default();
        assert_eq!(l.bar(), 0.0);
        l.tick(0.0, 0.5);
        assert!((l.db() + 6.02).abs() < 0.01 && !l.clipped());
        let before = l.bar();
        l.tick(0.5, 0.0);
        assert!(l.bar() < before && l.bar() > 0.0);
        l.tick(60.0, 0.0);
        assert_eq!(l.bar(), 0.0);
    }

    #[test]
    fn an_overload_stays_until_it_is_reset() {
        let mut l = InputLevel::default();
        l.tick(0.0, 1.0);
        assert!(l.clipped());
        l.tick(60.0, 0.0);
        assert!(l.clipped(), "bleibt stehen");
        l.tick(0.0, 1.2);
        l.reset_clip();
        l.tick(0.01, 0.1);
        assert!(!l.clipped());
        assert!(l.tip().starts_with("Eingangspegel"));
    }
}
