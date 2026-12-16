//! Regler: Umrechnung zwischen Wert, Anteil und Pixel, Ziehen mit Feinmodus.
//!
//! Die Logik in [`Scale`] und [`SliderState`] kennt kein gpui. Alle Längen sind Pixel entlang
//! der Reglerbahn, der Griff sitzt auf `Anteil mal Bahnlänge`.

use std::{cell::Cell, rc::Rc};

use gpui::{
    Bounds, Context, DispatchPhase, EventEmitter, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render,
    Styled, Window, canvas, div, px,
};

use crate::design::{SLIDER_THUMB, SLIDER_THUMB_RING, SLIDER_TRACK_H, SLIDER_W};
use crate::theme::Theme;

/// Untergrenze des Pegel Reglers in dB. Dieser Wert und alles darunter gilt als minus unendlich.
pub const MIN_DB: f32 = -72.0;
/// Obergrenze des Pegel Reglers in dB.
pub const MAX_DB: f32 = 6.0;
/// Verhältnis von Mausweg zu Wertänderung im Feinmodus (Umschalt gedrückt).
pub const FINE_FACTOR: f32 = 0.1;

/// Stützpunkte der Pegel Kennlinie als (Anteil der Bahn, dB), dazwischen linear.
///
/// Begründung: Im Arbeitsbereich zwischen -12 und +6 dB braucht der Regler Feinheit, darunter
/// zählt nur noch "leiser". Deshalb liegt 0 dB bei drei Vierteln der Bahn (48 dB je Bahnlänge
/// zwischen -12 und 0 dB, 24 dB darüber bis +6 dB), und die Kennlinie wird nach unten
/// steiler (96 dB je Bahnlänge bis -36 dB, 144 dB bis [`MIN_DB`]). Der Entwurf zeigt -12 dB
/// genau in der Mitte der Bahn, was diese Kennlinie trifft. Anteil 0 ist minus unendlich.
const LEVEL_POINTS: [(f32, f32); 5] = [
    (0.0, MIN_DB),
    (0.25, -36.0),
    (0.5, -12.0),
    (0.75, 0.0),
    (1.0, MAX_DB),
];

/// Kennlinie eines Reglers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scale {
    /// Pegel in dB, stückweise linear: 0 dB liegt bei drei Vierteln der Bahn.
    Level,
    /// Panorama von -1 (links) bis 1 (rechts), linear, Mitte bei der Hälfte.
    Pan,
}

impl Scale {
    /// Der Standardwert, auf den ein Doppelklick zurücksetzt: 0 dB bzw. Mitte.
    pub fn default_value(self) -> f32 {
        0.0
    }

    /// Bildet einen Wert auf den Anteil 0 bis 1 der Bahn ab. Werte außerhalb werden geklemmt,
    /// nicht endliche Werte ergeben 0.
    pub fn to_frac(self, value: f32) -> f32 {
        if value.is_nan() {
            return 0.0;
        }
        match self {
            Scale::Pan => ((value.clamp(-1.0, 1.0) + 1.0) / 2.0).clamp(0.0, 1.0),
            Scale::Level => {
                if value <= LEVEL_POINTS[0].1 {
                    return 0.0;
                }
                if value >= MAX_DB {
                    return 1.0;
                }
                for pair in LEVEL_POINTS.windows(2) {
                    let ((f0, d0), (f1, d1)) = (pair[0], pair[1]);
                    if value <= d1 {
                        return f0 + (value - d0) / (d1 - d0) * (f1 - f0);
                    }
                }
                1.0
            }
        }
    }

    /// Bildet einen Anteil 0 bis 1 auf den Wert ab. Anteile außerhalb werden geklemmt. Beim
    /// Pegel ergibt der Anteil 0 minus unendlich.
    pub fn from_frac(self, frac: f32) -> f32 {
        match self {
            Scale::Pan => {
                if frac.is_nan() {
                    return 0.0;
                }
                frac.clamp(0.0, 1.0) * 2.0 - 1.0
            }
            Scale::Level => {
                if frac.is_nan() || frac <= 0.0 {
                    return f32::NEG_INFINITY;
                }
                if frac >= 1.0 {
                    return MAX_DB;
                }
                for pair in LEVEL_POINTS.windows(2) {
                    let ((f0, d0), (f1, d1)) = (pair[0], pair[1]);
                    if frac <= f1 {
                        return d0 + (frac - f0) / (f1 - f0) * (d1 - d0);
                    }
                }
                MAX_DB
            }
        }
    }

    /// Klemmt in den Bereich und rundet auf die Raster: 0,1 dB beim Pegel (alles bis
    /// [`MIN_DB`] wird minus unendlich), 0,01 beim Panorama.
    pub fn snap(self, value: f32) -> f32 {
        match self {
            Scale::Pan => {
                if value.is_nan() {
                    return 0.0;
                }
                (value.clamp(-1.0, 1.0) * 100.0).round() / 100.0
            }
            Scale::Level => {
                if value.is_nan() {
                    return f32::NEG_INFINITY;
                }
                let rounded = (value.min(MAX_DB) * 10.0).round() / 10.0;
                if rounded <= MIN_DB {
                    f32::NEG_INFINITY
                } else {
                    rounded
                }
            }
        }
    }
}

/// Wert eines Reglers und laufende Ziehbewegung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SliderState {
    scale: Scale,
    value: f32,
    default: f32,
    drag: Option<Drag>,
}

/// Bezugspunkt einer Ziehbewegung.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    anchor_x: f32,
    anchor_frac: f32,
    last_x: f32,
    fine: bool,
}

impl SliderState {
    /// Neuer Regler mit Startwert (geklemmt und gerastet) und dem Standard der Kennlinie.
    pub fn new(scale: Scale, value: f32) -> Self {
        Self {
            scale,
            value: scale.snap(value),
            default: scale.default_value(),
            drag: None,
        }
    }

    /// Wie [`SliderState::new`], aber mit eigenem Standardwert für den Doppelklick.
    pub fn with_default(mut self, default: f32) -> Self {
        self.default = self.scale.snap(default);
        self
    }

    /// Der aktuelle Wert.
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Anteil 0 bis 1 des aktuellen Werts.
    pub fn frac(&self) -> f32 {
        self.scale.to_frac(self.value)
    }

    /// Die Kennlinie.
    pub fn scale(&self) -> Scale {
        self.scale
    }

    /// Setzt den Wert von außen (geklemmt, gerastet). Liefert `true`, wenn er sich ändert.
    /// Während des Ziehens bleibt der Wert unverändert.
    pub fn set_value(&mut self, value: f32) -> bool {
        if self.drag.is_some() {
            return false;
        }
        self.store(value)
    }

    /// Übernimmt `value` (geklemmt, gerastet) und meldet, ob sich etwas geändert hat.
    fn store(&mut self, value: f32) -> bool {
        let value = self.scale.snap(value);
        let changed = value != self.value;
        self.value = value;
        changed
    }

    /// Setzt auf den Standardwert zurück. Liefert `true` bei Änderung.
    pub fn reset(&mut self) -> bool {
        self.store(self.default)
    }

    /// Beginnt eine Ziehbewegung bei `x` (Pixel ab Bahnanfang, `width` ist die Bahnlänge).
    /// Ohne `fine` springt der Griff unter die Maus, mit `fine` bleibt der Wert. Liefert `true`
    /// bei Änderung. Bei einer Bahnlänge von 0 oder weniger passiert nichts.
    pub fn begin_drag(&mut self, x: f32, width: f32, fine: bool) -> bool {
        if !valid_track(x, width) {
            return false;
        }
        let frac_x = (x / width).clamp(0.0, 1.0);
        let (anchor_frac, changed) = if fine {
            (self.frac(), false)
        } else {
            (frac_x, self.store(self.scale.from_frac(frac_x)))
        };
        self.drag = Some(Drag {
            anchor_x: x,
            anchor_frac,
            last_x: x,
            fine,
        });
        changed
    }

    /// Setzt die Ziehbewegung bei `x` fort. Wechselt `fine` mitten im Ziehen, wird neu
    /// angesetzt, damit der Griff nicht springt. Liefert `true` bei Änderung.
    pub fn drag_to(&mut self, x: f32, width: f32, fine: bool) -> bool {
        let Some(mut drag) = self.drag else {
            return false;
        };
        if !valid_track(x, width) {
            return false;
        }
        if drag.fine != fine {
            drag.anchor_x = drag.last_x;
            drag.anchor_frac = self.frac();
            drag.fine = fine;
        }
        drag.last_x = x;
        let factor = if fine { FINE_FACTOR } else { 1.0 };
        let frac = (drag.anchor_frac + (x - drag.anchor_x) / width * factor).clamp(0.0, 1.0);
        self.drag = Some(drag);
        self.store(self.scale.from_frac(frac))
    }

    /// Beendet die Ziehbewegung.
    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    /// Läuft gerade eine Ziehbewegung.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }
}

/// Pixel `x` auf der Bahn der Länge `width` als Wert. Außerhalb der Bahn wird geklemmt, bei
/// Länge 0 oder weniger und nicht endlichen Eingaben ist das Ergebnis der Standardwert.
pub fn x_to_value(scale: Scale, x: f32, width: f32) -> f32 {
    if !valid_track(x, width) {
        return scale.default_value();
    }
    scale.from_frac((x / width).clamp(0.0, 1.0))
}

/// Pixel der Griffmitte für `value` auf der Bahn der Länge `width`.
pub fn value_to_x(scale: Scale, value: f32, width: f32) -> f32 {
    if !(width.is_finite() && width > 0.0) {
        return 0.0;
    }
    scale.to_frac(value) * width
}

/// Eine Bahn der Länge `width` und ein Pixel `x` sind brauchbar.
fn valid_track(x: f32, width: f32) -> bool {
    x.is_finite() && width.is_finite() && width > 0.0
}

/// Ereignis eines [`Slider`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum SliderEvent {
    /// Der Wert hat sich durch Ziehen, Klicken oder Doppelklick geändert.
    Changed(f32),
}

/// Waagerechter Regler als gpui Ansicht.
///
/// Ziehen mit der linken Maustaste, Umschalt gedrückt für Feinmodus, Doppelklick setzt den
/// Standard. Bei [`Scale::Level`] ist die Bahn links vom Griff mit dem Akzent gefüllt, bei
/// [`Scale::Pan`] bleibt sie ohne Füllung. Änderungen kommen als [`SliderEvent`].
pub struct Slider {
    state: SliderState,
    width: f32,
    theme: Theme,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl Slider {
    /// Neuer Regler mit Startwert und Standardbreite [`SLIDER_W`].
    pub fn new(scale: Scale, value: f32, theme: Theme) -> Self {
        Self {
            state: SliderState::new(scale, value),
            width: SLIDER_W,
            theme,
            bounds: Rc::default(),
        }
    }

    /// Setzt die Länge der Bahn in Pixeln.
    pub fn with_width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    /// Der aktuelle Wert.
    pub fn value(&self) -> f32 {
        self.state.value()
    }

    /// Setzt den Wert von außen und zeichnet bei Änderung neu. Meldet kein Ereignis.
    pub fn set_value(&mut self, value: f32, cx: &mut Context<Self>) {
        if self.state.set_value(value) {
            cx.notify();
        }
    }

    /// Wechselt das Theme.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    fn report(&self, changed: bool, cx: &mut Context<Self>) {
        if changed {
            cx.emit(SliderEvent::Changed(self.state.value()));
        }
        cx.notify();
    }

    fn local_x(&self, x: Pixels) -> f32 {
        f32::from(x - self.bounds.get().origin.x)
    }

    fn on_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let changed = if event.click_count >= 2 {
            self.state.end_drag();
            self.state.reset()
        } else {
            let x = self.local_x(event.position.x);
            self.state.begin_drag(x, self.width, event.modifiers.shift)
        };
        self.report(changed, cx);
    }

    fn on_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.state.is_dragging() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde außerhalb des Fensters losgelassen.
            self.state.end_drag();
            cx.notify();
            return;
        }
        let x = self.local_x(event.position.x);
        let changed = self.state.drag_to(x, self.width, event.modifiers.shift);
        self.report(changed, cx);
    }

    fn on_up(&mut self, cx: &mut Context<Self>) {
        if self.state.is_dragging() {
            self.state.end_drag();
            cx.notify();
        }
    }
}

impl EventEmitter<SliderEvent> for Slider {}

impl Render for Slider {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let x = self.state.frac() * self.width;
        let dragging = self.state.is_dragging();
        let entity = cx.entity();
        let bounds = self.bounds.clone();
        let track_top = (SLIDER_THUMB - SLIDER_TRACK_H) / 2.0;
        let mut root = div()
            .relative()
            .flex_none()
            .w(px(self.width))
            .h(px(SLIDER_THUMB))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| this.on_down(event, cx)),
            )
            .child(
                div()
                    .absolute()
                    .top(px(track_top))
                    .left_0()
                    .w_full()
                    .h(px(SLIDER_TRACK_H))
                    .rounded_full()
                    .bg(Hsla::from(t.meter_bg)),
            );
        if self.state.scale() == Scale::Level {
            root = root.child(
                div()
                    .absolute()
                    .top(px(track_top))
                    .left_0()
                    .w(px(x))
                    .h(px(SLIDER_TRACK_H))
                    .rounded_full()
                    .bg(Hsla::from(t.accent)),
            );
        }
        root.child(
            div()
                .absolute()
                .top_0()
                .left(px(x - SLIDER_THUMB / 2.0))
                .size(px(SLIDER_THUMB))
                .rounded_full()
                .border(px(SLIDER_THUMB_RING))
                .border_color(Hsla::from(t.text))
                .bg(Hsla::from(t.panel)),
        )
        .child(
            // Misst die Bahn und hört, solange gezogen wird, Bewegung und Loslassen im ganzen
            // Fenster ab, damit das Ziehen auch außerhalb der Bahn weiterläuft.
            canvas(
                move |b, _, _| bounds.set(b),
                move |_, (), window, _| {
                    if !dragging {
                        return;
                    }
                    let moved = entity.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            moved.update(cx, |this, cx| this.on_move(event, cx));
                        }
                    });
                    let released = entity.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            released.update(cx, |this, cx| this.on_up(cx));
                        }
                    });
                },
            )
            .absolute()
            .size_full(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3
    }

    #[test]
    fn level_anchor_points() {
        let s = Scale::Level;
        assert!(close(s.from_frac(1.0), 6.0));
        assert!(close(s.from_frac(0.75), 0.0));
        assert!(close(s.from_frac(0.5), -12.0));
        assert!(close(s.from_frac(0.25), -36.0));
        assert_eq!(s.from_frac(0.0), f32::NEG_INFINITY);
        assert!(close(s.to_frac(6.0), 1.0));
        assert!(close(s.to_frac(0.0), 0.75));
        assert!(close(s.to_frac(-12.0), 0.5));
        assert!(close(s.to_frac(-36.0), 0.25));
        assert!(close(s.to_frac(MIN_DB), 0.0));
    }

    #[test]
    fn level_round_trip() {
        let s = Scale::Level;
        for db in [-70.0, -48.0, -24.0, -12.0, -3.0, 0.0, 2.5, 6.0] {
            assert!(close(s.from_frac(s.to_frac(db)), db), "{db}");
        }
        for i in 1..=100 {
            let f = i as f32 / 100.0;
            assert!(close(s.to_frac(s.from_frac(f)), f), "{f}");
        }
    }

    #[test]
    fn level_is_monotonic() {
        let s = Scale::Level;
        let mut last = s.from_frac(0.0);
        for i in 1..=1000 {
            let v = s.from_frac(i as f32 / 1000.0);
            assert!(v > last, "{i}");
            last = v;
        }
    }

    #[test]
    fn level_clamps() {
        let s = Scale::Level;
        assert!(close(s.from_frac(2.0), 6.0));
        assert_eq!(s.from_frac(-1.0), f32::NEG_INFINITY);
        assert!(close(s.to_frac(20.0), 1.0));
        assert_eq!(s.to_frac(f32::NEG_INFINITY), 0.0);
        assert_eq!(s.to_frac(f32::NAN), 0.0);
        assert_eq!(s.from_frac(f32::NAN), f32::NEG_INFINITY);
        assert!(close(s.snap(9.0), 6.0));
        assert_eq!(s.snap(-80.0), f32::NEG_INFINITY);
        assert_eq!(s.snap(MIN_DB), f32::NEG_INFINITY);
    }

    #[test]
    fn level_snaps_to_tenths() {
        assert!(close(Scale::Level.snap(-12.04), -12.0));
        assert!(close(Scale::Level.snap(-12.06), -12.1));
        assert!(close(Scale::Level.snap(0.0), 0.0));
    }

    #[test]
    fn pan_is_linear_with_center() {
        let s = Scale::Pan;
        assert!(close(s.to_frac(0.0), 0.5));
        assert!(close(s.to_frac(-1.0), 0.0));
        assert!(close(s.to_frac(1.0), 1.0));
        assert!(close(s.from_frac(0.5), 0.0));
        assert!(close(s.from_frac(0.75), 0.5));
        assert!(close(s.snap(0.2049), 0.2));
        assert!(close(s.snap(3.0), 1.0));
        assert!(close(s.snap(-3.0), -1.0));
        assert_eq!(s.snap(f32::NAN), 0.0);
    }

    #[test]
    fn defaults() {
        assert_eq!(Scale::Level.default_value(), 0.0);
        assert_eq!(Scale::Pan.default_value(), 0.0);
    }

    #[test]
    fn x_and_value_convert_back_and_forth() {
        for scale in [Scale::Level, Scale::Pan] {
            for x in [20.0, 49.0, 98.0, 147.0, 190.0] {
                let v = x_to_value(scale, x, 196.0);
                assert!(close(value_to_x(scale, v, 196.0), x), "{scale:?} {x}");
            }
        }
        assert!(close(value_to_x(Scale::Level, 0.0, 200.0), 150.0));
        assert!(close(value_to_x(Scale::Pan, 0.0, 200.0), 100.0));
    }

    #[test]
    fn x_clamps_to_track() {
        assert_eq!(x_to_value(Scale::Level, -10.0, 100.0), f32::NEG_INFINITY);
        assert!(close(x_to_value(Scale::Level, 500.0, 100.0), 6.0));
        assert!(close(x_to_value(Scale::Pan, -5.0, 100.0), -1.0));
        assert_eq!(x_to_value(Scale::Pan, 10.0, 0.0), 0.0);
        assert_eq!(x_to_value(Scale::Pan, f32::NAN, 100.0), 0.0);
        assert_eq!(value_to_x(Scale::Pan, 0.5, -3.0), 0.0);
    }

    #[test]
    fn set_value_clamps_and_reports_change() {
        let mut s = SliderState::new(Scale::Level, -12.0);
        assert!(close(s.value(), -12.0));
        assert!(!s.set_value(-12.0));
        assert!(s.set_value(-6.0));
        assert!(s.set_value(30.0));
        assert!(close(s.value(), 6.0));
        assert!(close(s.frac(), 1.0));
    }

    #[test]
    fn reset_goes_to_default() {
        let mut s = SliderState::new(Scale::Level, -12.0);
        assert!(s.reset());
        assert_eq!(s.value(), 0.0);
        assert!(!s.reset());
        let mut p = SliderState::new(Scale::Pan, 0.5).with_default(-0.25);
        assert!(p.reset());
        assert!(close(p.value(), -0.25));
    }

    #[test]
    fn press_jumps_to_mouse() {
        let mut s = SliderState::new(Scale::Pan, 0.0);
        assert!(s.begin_drag(75.0, 100.0, false));
        assert!(close(s.value(), 0.5));
        assert!(s.is_dragging());
        assert!(s.drag_to(100.0, 100.0, false));
        assert!(close(s.value(), 1.0));
        assert!(!s.drag_to(150.0, 100.0, false));
        assert!(!s.drag_to(200.0, 100.0, false));
        assert!(close(s.value(), 1.0));
        s.end_drag();
        assert!(!s.is_dragging());
    }

    #[test]
    fn drag_follows_mouse_after_leaving_the_track() {
        let mut s = SliderState::new(Scale::Pan, 0.0);
        s.begin_drag(50.0, 100.0, false);
        s.drag_to(180.0, 100.0, false);
        assert!(close(s.value(), 1.0));
        s.drag_to(25.0, 100.0, false);
        assert!(close(s.value(), -0.5));
    }

    #[test]
    fn fine_drag_does_not_jump_and_moves_a_tenth() {
        let mut s = SliderState::new(Scale::Pan, 0.0);
        assert!(!s.begin_drag(90.0, 100.0, true));
        assert!(close(s.value(), 0.0));
        s.drag_to(100.0, 100.0, true);
        // 10 Pixel von 100 sind 0,1 der Bahn, davon ein Zehntel: 0,01 Anteil, 0,02 Panorama.
        assert!(close(s.value(), 0.02));
    }

    #[test]
    fn switching_fine_mode_midway_does_not_jump() {
        let mut s = SliderState::new(Scale::Pan, 0.0);
        s.begin_drag(50.0, 100.0, false);
        s.drag_to(70.0, 100.0, false);
        let before = s.value();
        assert!(!s.drag_to(70.0, 100.0, true));
        assert!(close(s.value(), before));
        s.drag_to(80.0, 100.0, true);
        assert!(close(s.value(), before + 0.02));
    }

    #[test]
    fn zero_width_ignores_input() {
        let mut s = SliderState::new(Scale::Pan, 0.25);
        assert!(!s.begin_drag(10.0, 0.0, false));
        assert!(!s.is_dragging());
        assert!(!s.drag_to(10.0, 0.0, false));
        assert!(close(s.value(), 0.25));
    }

    #[test]
    fn set_value_is_ignored_while_dragging() {
        let mut s = SliderState::new(Scale::Pan, 0.0);
        s.begin_drag(50.0, 100.0, false);
        assert!(!s.set_value(0.9));
        assert!(close(s.value(), 0.0));
    }
}
