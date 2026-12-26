//! Drehregler: Umrechnung zwischen Wert und Anteil, Ziehen mit Feinmodus, Mausrad, Text.
//!
//! Die Logik in [`KnobSpec`] und [`KnobState`] kennt kein gpui. Der Regler wird senkrecht
//! gezogen: nach oben wird der Wert größer. Der Wert liegt immer in seiner natürlichen
//! Einheit (Hz, dB, ms, Anteil 0 bis 1), die Kennlinie bestimmt nur, wie er auf den Weg
//! des Reglers verteilt wird. [`Knob`] ist die gpui Ansicht dazu.

use gpui::{
    Context, DispatchPhase, EventEmitter, FontWeight, Hsla, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Point, Render,
    ScrollDelta, SharedString, Styled, Window, canvas, div, point, px,
};

use crate::design::{FONT_CHIP, FONT_SMALL};
use crate::theme::Theme;

/// Kennlinie vom Wert auf den Weg des Reglers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mapping {
    /// Gleiche Wertänderung je Weg. Passt zu dB und zu Anteilen.
    Linear,
    /// Gleiches Verhältnis je Weg. Passt zu Hz und ms. Liegt das Minimum bei 0 oder darunter,
    /// wird um den Betrag so verschoben, dass das Minimum bei 1 liegt.
    Log,
}

/// Einheit des Werts, sie bestimmt die Beschriftung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unit {
    /// Zahl ohne Einheit, etwa die Güte Q.
    None,
    /// Hertz, ab 1000 als kHz.
    Hz,
    /// Dezibel mit Vorzeichen.
    Db,
    /// Millisekunden, ab 1000 als Sekunden.
    Ms,
    /// Anteil 0 bis 1, angezeigt als Prozent.
    Percent,
    /// Cent, angezeigt als "ct" ohne Nachkommastellen.
    Cent,
    /// Halbtöne mit Vorzeichen, angezeigt als "HT".
    Semitones,
    /// Ganze Stufen mit Vorzeichen ohne Einheit.
    Steps,
    /// Lautheit in LUFS.
    Lufs,
    /// True Peak in dBTP.
    Dbtp,
}

/// Wegstrecke in Pixeln für den ganzen Bereich beim Ziehen.
pub const DRAG_PIXELS: f32 = 160.0;
/// Verhältnis von Mausweg zu Wertänderung im Feinmodus (Umschalt gedrückt).
pub const FINE_FACTOR: f32 = 0.1;
/// Anteil des Bereichs je Rastschritt des Mausrads.
pub const WHEEL_STEP: f32 = 0.02;

/// Bereich, Standard, Kennlinie und Einheit eines Reglers.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnobSpec {
    /// Kleinster Wert.
    pub min: f32,
    /// Größter Wert.
    pub max: f32,
    /// Wert nach Doppelklick und Zurücksetzen.
    pub default: f32,
    /// Kennlinie.
    pub mapping: Mapping,
    /// Einheit für die Beschriftung.
    pub unit: Unit,
}

impl KnobSpec {
    /// Neue Beschreibung. `min` muss unter `max` liegen.
    pub const fn new(min: f32, max: f32, default: f32, mapping: Mapping, unit: Unit) -> Self {
        Self {
            min,
            max,
            default,
            mapping,
            unit,
        }
    }

    /// Klemmt in den Bereich. NaN ergibt den Standard.
    pub fn clamp(&self, value: f32) -> f32 {
        if value.is_nan() {
            self.default
        } else {
            value.clamp(self.min, self.max)
        }
    }

    /// Verschiebung für die logarithmische Kennlinie, damit das Minimum bei 1 oder darüber liegt.
    fn log_shift(&self) -> f32 {
        if self.min > 0.0 { 0.0 } else { 1.0 - self.min }
    }

    /// Anteil 0 bis 1 des Werts auf dem Weg. Außerhalb wird geklemmt, NaN ergibt den Anteil
    /// des Standards.
    pub fn to_frac(&self, value: f32) -> f32 {
        let value = self.clamp(value);
        let span = self.max - self.min;
        if span.is_nan() || span <= 0.0 {
            return 0.0;
        }
        let frac = match self.mapping {
            Mapping::Linear => (value - self.min) / span,
            Mapping::Log => {
                let s = self.log_shift();
                let lo = (self.min + s).ln();
                let hi = (self.max + s).ln();
                ((value + s).ln() - lo) / (hi - lo)
            }
        };
        frac.clamp(0.0, 1.0)
    }

    /// Wert zum Anteil 0 bis 1. Anteile außerhalb werden geklemmt, NaN ergibt den Standard.
    pub fn from_frac(&self, frac: f32) -> f32 {
        if frac.is_nan() {
            return self.default;
        }
        let frac = frac.clamp(0.0, 1.0);
        let value = match self.mapping {
            Mapping::Linear => self.min + frac * (self.max - self.min),
            Mapping::Log => {
                let s = self.log_shift();
                let lo = (self.min + s).ln();
                let hi = (self.max + s).ln();
                (lo + frac * (hi - lo)).exp() - s
            }
        };
        self.clamp(value)
    }

    /// Anfang und Ende des farbigen Bogens als Anteile. Halbtöne und Stufen um die Null beginnen an
    /// ihr, alles andere am Anschlag.
    pub fn arc(&self, value: f32) -> (f32, f32) {
        let around_zero = self.min < 0.0 && self.max > 0.0;
        let start = match self.unit {
            Unit::Semitones | Unit::Steps if around_zero => self.to_frac(0.0),
            _ => 0.0,
        };
        let at = self.to_frac(value);
        (start.min(at), start.max(at))
    }

    /// Text zum Wert mit Einheit, etwa "1,5 kHz", "-3,0 dB", "250 ms", "35 %".
    pub fn format(&self, value: f32) -> String {
        let v = self.clamp(value);
        match self.unit {
            Unit::Hz if v > 0.0 && v < 10.0 => format!("{} Hz", decimal(v, 2, false)),
            Unit::Hz if v >= 1000.0 => format!("{} kHz", decimal(v / 1000.0, 1, true)),
            Unit::Hz => format!("{} Hz", decimal(v, 0, false)),
            Unit::Db => {
                let r = (v * 10.0).round() / 10.0;
                if r == 0.0 {
                    "0,0 dB".to_string()
                } else if self.min >= 0.0 {
                    // Ein Betrag, etwa eine Absenkung, hat kein Vorzeichen.
                    format!("{} dB", comma(&format!("{r:.1}")))
                } else {
                    format!("{} dB", comma(&format!("{r:+.1}")))
                }
            }
            Unit::Ms if v >= 1000.0 => format!("{} s", decimal(v / 1000.0, 1, false)),
            Unit::Ms if v >= 100.0 => format!("{} ms", decimal(v, 0, false)),
            Unit::Ms => format!("{} ms", decimal(v, 1, true)),
            Unit::Percent => format!("{} %", decimal(v * 100.0, 0, false)),
            Unit::Cent => format!("{} ct", decimal(v.round() + 0.0, 0, false)),
            Unit::Semitones => format!("{} HT", signed((v * 10.0).round() / 10.0)),
            Unit::Steps => signed(v.round()),
            Unit::Lufs => format!("{} LUFS", decimal(v + 0.0, 1, false)),
            Unit::Dbtp => format!("{} dBTP", decimal(v + 0.0, 1, false)),
            Unit::None if v.abs() >= 10.0 => decimal(v, 1, false),
            Unit::None => decimal(v, 2, false),
        }
    }
}

/// Zahl mit deutschem Komma. Mit `trim` entfällt eine Nachkommastelle 0 ("20,0" wird "20").
fn decimal(v: f32, places: usize, trim: bool) -> String {
    let text = comma(&format!("{v:.places$}"));
    if trim {
        text.strip_suffix(",0").map_or(text.clone(), str::to_string)
    } else {
        text
    }
}

/// Zahl mit Vorzeichen außer bei 0, eine Nachkommastelle nur, wenn sie nicht 0 ist.
fn signed(v: f32) -> String {
    let sign = if v > 0.0 { "+" } else { "" };
    // Die Addition macht aus -0 eine 0.
    format!("{sign}{}", decimal(v + 0.0, 1, true))
}

/// Ersetzt den Dezimalpunkt durch ein Komma.
fn comma(text: &str) -> String {
    text.replace('.', ",")
}

/// Wert eines Reglers und laufende Ziehbewegung.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct KnobState {
    spec: KnobSpec,
    value: f32,
    drag: Option<Drag>,
}

/// Bezugspunkt einer Ziehbewegung.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Drag {
    anchor_y: f32,
    anchor_frac: f32,
    last_y: f32,
    fine: bool,
}

impl KnobState {
    /// Neuer Regler auf dem Standardwert.
    pub fn new(spec: KnobSpec) -> Self {
        Self {
            spec,
            value: spec.clamp(spec.default),
            drag: None,
        }
    }

    /// Die Beschreibung.
    pub fn spec(&self) -> &KnobSpec {
        &self.spec
    }

    /// Der aktuelle Wert.
    pub fn value(&self) -> f32 {
        self.value
    }

    /// Anteil 0 bis 1 des aktuellen Werts.
    pub fn frac(&self) -> f32 {
        self.spec.to_frac(self.value)
    }

    /// Setzt den Wert von außen (geklemmt). Während des Ziehens bleibt er unverändert.
    /// Liefert `true` bei Änderung.
    pub fn set_value(&mut self, value: f32) -> bool {
        if self.drag.is_some() {
            return false;
        }
        self.store(value)
    }

    /// Übernimmt `value` (geklemmt) und meldet, ob sich etwas geändert hat.
    fn store(&mut self, value: f32) -> bool {
        let value = self.spec.clamp(value);
        let changed = value != self.value;
        self.value = value;
        changed
    }

    /// Setzt auf den Standard zurück und beendet ein Ziehen. Liefert `true` bei Änderung.
    pub fn reset(&mut self) -> bool {
        self.drag = None;
        self.store(self.spec.default)
    }

    /// Beginnt ein Ziehen bei `y` (Pixel, nach unten wachsend). Der Wert springt nicht.
    pub fn begin_drag(&mut self, y: f32, fine: bool) {
        if !y.is_finite() {
            return;
        }
        self.drag = Some(Drag {
            anchor_y: y,
            anchor_frac: self.frac(),
            last_y: y,
            fine,
        });
    }

    /// Setzt das Ziehen bei `y` fort. Wechselt `fine` mitten im Ziehen, wird neu angesetzt,
    /// damit der Wert nicht springt. Liefert `true` bei Änderung.
    pub fn drag_to(&mut self, y: f32, fine: bool) -> bool {
        let Some(mut drag) = self.drag else {
            return false;
        };
        if !y.is_finite() {
            return false;
        }
        if drag.fine != fine {
            drag.anchor_y = drag.last_y;
            drag.anchor_frac = self.frac();
            drag.fine = fine;
        }
        drag.last_y = y;
        let factor = if fine { FINE_FACTOR } else { 1.0 };
        let frac = (drag.anchor_frac + (drag.anchor_y - y) / DRAG_PIXELS * factor).clamp(0.0, 1.0);
        self.drag = Some(drag);
        self.store(self.spec.from_frac(frac))
    }

    /// Beendet das Ziehen.
    pub fn end_drag(&mut self) {
        self.drag = None;
    }

    /// Läuft gerade ein Ziehen.
    pub fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Mausrad: `notches` Rastschritte, positiv erhöht den Wert. Mit `fine` ein Zehntel.
    /// Liefert `true` bei Änderung.
    pub fn wheel(&mut self, notches: f32, fine: bool) -> bool {
        if !notches.is_finite() || self.drag.is_some() {
            return false;
        }
        let factor = if fine { FINE_FACTOR } else { 1.0 };
        let frac = (self.frac() + notches * WHEEL_STEP * factor).clamp(0.0, 1.0);
        self.store(self.spec.from_frac(frac))
    }
}

/// Durchmesser des Reglers in Pixeln.
pub const KNOB_SIZE: f32 = 38.0;
/// Durchmesser eines Hauptreglers in Pixeln, siehe [`Knob::dress`].
pub const KNOB_LARGE: f32 = 54.0;
/// Durchmesser der wenigen Regler einer einfachen Ansicht in Pixeln.
pub const KNOB_STAR: f32 = 88.0;
/// Zeilenhöhe von Wert und Name und der Abstand darüber.
const VALUE_H: f32 = 17.0;
const LABEL_H: f32 = 15.0;
const TEXT_GAP: f32 = 2.0;
/// Höhe von Wert und Name unter der Scheibe.
pub const KNOB_TEXT_H: f32 = VALUE_H + LABEL_H + 2.0 * TEXT_GAP;
/// Höhe eines Reglers samt Wert und Name.
pub const KNOB_H: f32 = KNOB_SIZE + KNOB_TEXT_H;
/// Höhe eines Hauptreglers samt Wert und Name.
pub const KNOB_LARGE_H: f32 = KNOB_LARGE + KNOB_TEXT_H;
/// Höhe eines Reglers der einfachen Ansicht samt Wert und Name.
pub const KNOB_STAR_H: f32 = KNOB_STAR + KNOB_TEXT_H;
/// Breite eines Reglers samt Beschriftung in Pixeln.
pub const KNOB_W: f32 = 64.0;
/// Strichstärke der Bögen in Pixeln.
const ARC_WIDTH: f32 = 3.0;
/// Beginn des Bogens in Grad (unten links, Uhrzeigersinn, Bildschirm y nach unten).
const ARC_START_DEG: f32 = 135.0;
/// Länge des Bogens in Grad.
const ARC_SWEEP_DEG: f32 = 270.0;
/// Pixel eines Rastschritts bei einem Mausrad mit genauem Weg (Touchpad).
const WHEEL_PIXELS_PER_NOTCH: f32 = 20.0;

/// Ereignis eines [`Knob`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum KnobEvent {
    /// Der Wert hat sich durch Ziehen, Mausrad oder Doppelklick geändert.
    Changed(f32),
}

/// Drehregler als gpui Ansicht mit Wert und Beschriftung darunter.
///
/// Senkrecht ziehen ändert den Wert, Umschalt gedrückt macht es fein, ein Doppelklick setzt
/// den Standard, das Mausrad stuft (mit Umschalt fein). Änderungen kommen als [`KnobEvent`].
pub struct Knob {
    state: KnobState,
    label: SharedString,
    theme: Theme,
    /// Durchmesser in Pixeln.
    face: f32,
    /// Höhe samt Wert und Name in Pixeln.
    height: f32,
}

impl Knob {
    /// Neuer Regler auf dem Standardwert.
    pub fn new(spec: KnobSpec, label: impl Into<SharedString>, theme: Theme) -> Self {
        Self {
            state: KnobState::new(spec),
            label: label.into(),
            theme,
            face: KNOB_SIZE,
            height: KNOB_H,
        }
    }

    /// Ändert Größe und Beschriftung. Ist `height` größer als nötig, steht die Scheibe in der Mitte
    /// ihres Platzes. So liegen neben einem Hauptregler alle Scheiben und alle Namen auf einer Linie.
    pub fn dress(
        &mut self,
        face: f32,
        height: f32,
        label: impl Into<SharedString>,
        cx: &mut Context<Self>,
    ) {
        self.face = face;
        self.height = height.max(face + KNOB_TEXT_H);
        self.label = label.into();
        cx.notify();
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
            cx.emit(KnobEvent::Changed(self.state.value()));
        }
        cx.notify();
    }

    fn on_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.click_count >= 2 {
            let changed = self.state.reset();
            self.report(changed, cx);
        } else {
            self.state
                .begin_drag(f32::from(event.position.y), event.modifiers.shift);
            cx.notify();
        }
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
        let changed = self
            .state
            .drag_to(f32::from(event.position.y), event.modifiers.shift);
        self.report(changed, cx);
    }

    fn on_up(&mut self, cx: &mut Context<Self>) {
        if self.state.is_dragging() {
            self.state.end_drag();
            cx.notify();
        }
    }

    fn on_scroll(&mut self, delta: ScrollDelta, fine: bool, cx: &mut Context<Self>) {
        let notches = match delta {
            ScrollDelta::Lines(l) => l.y,
            ScrollDelta::Pixels(p) => f32::from(p.y) / WHEEL_PIXELS_PER_NOTCH,
        };
        let changed = self.state.wheel(notches, fine);
        self.report(changed, cx);
    }
}

impl EventEmitter<KnobEvent> for Knob {}

/// Punkt auf dem Kreis um `center` beim Winkel `deg` (Grad, Uhrzeigersinn, y nach unten).
fn on_circle(center: Point<gpui::Pixels>, radius: f32, deg: f32) -> Point<gpui::Pixels> {
    let rad = deg.to_radians();
    point(
        center.x + px(radius * rad.cos()),
        center.y + px(radius * rad.sin()),
    )
}

/// Zeichnet einen Bogen zwischen zwei Anteilen der Bahn, nichts, wenn sie gleich sind.
fn paint_arc(
    window: &mut Window,
    center: Point<gpui::Pixels>,
    radius: f32,
    (from, to): (f32, f32),
    color: Hsla,
) {
    let frac = to - from;
    if frac <= 0.0 {
        return;
    }
    let steps = ((ARC_SWEEP_DEG * frac / 6.0).ceil() as usize).max(2);
    let mut path = gpui::PathBuilder::stroke(px(ARC_WIDTH));
    for i in 0..=steps {
        let deg = ARC_START_DEG + ARC_SWEEP_DEG * (from + frac * (i as f32 / steps as f32));
        let p = on_circle(center, radius, deg);
        if i == 0 {
            path.move_to(p);
        } else {
            path.line_to(p);
        }
    }
    if let Ok(path) = path.build() {
        window.paint_path(path, color);
    }
}

impl Render for Knob {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let frac = self.state.frac();
        let arc = self.state.spec().arc(self.state.value());
        let dragging = self.state.is_dragging();
        let entity = cx.entity();
        let track = Hsla::from(t.meter_bg);
        let accent = Hsla::from(t.accent);
        let pointer = Hsla::from(t.text);
        let radius = (self.face - ARC_WIDTH) / 2.0;
        let face = div().relative().flex_none().size(px(self.face)).child(
            canvas(
                |_, _, _| (),
                move |bounds, (), window, _| {
                    let center = bounds.center();
                    paint_arc(window, center, radius, (0.0, 1.0), track);
                    paint_arc(window, center, radius, arc, accent);
                    // Zeiger vom Rand des inneren Kreises nach außen.
                    let deg = ARC_START_DEG + ARC_SWEEP_DEG * frac;
                    let mut line = gpui::PathBuilder::stroke(px(2.0));
                    line.move_to(on_circle(center, radius * 0.35, deg));
                    line.line_to(on_circle(center, radius * 0.8, deg));
                    if let Ok(line) = line.build() {
                        window.paint_path(line, pointer);
                    }
                    if !dragging {
                        return;
                    }
                    // Solange gezogen wird, hört der Regler Bewegung und Loslassen im
                    // ganzen Fenster ab, damit das Ziehen außerhalb weiterläuft.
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
        );
        div()
            .flex()
            .flex_col()
            .flex_none()
            .items_center()
            .gap(px(TEXT_GAP))
            .h(px(self.height))
            .min_w(px(KNOB_W))
            .whitespace_nowrap()
            .cursor_ns_resize()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, _, cx| this.on_down(event, cx)),
            )
            .on_scroll(cx.listener(|this, event: &gpui::ScrollEvent, _, cx| {
                this.on_scroll(event.delta, event.modifiers.shift, cx);
            }))
            .child(div().flex().flex_1().items_center().child(face))
            .child(
                div()
                    .line_height(px(VALUE_H))
                    .text_size(px(FONT_CHIP))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(Hsla::from(t.text))
                    .child(self.state.spec().format(self.state.value())),
            )
            .child(
                div()
                    .line_height(px(LABEL_H))
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(self.label.clone()),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HZ: KnobSpec = KnobSpec::new(20.0, 20_000.0, 1000.0, Mapping::Log, Unit::Hz);
    const DB: KnobSpec = KnobSpec::new(-36.0, 36.0, 0.0, Mapping::Linear, Unit::Db);
    const MS: KnobSpec = KnobSpec::new(0.0, 2000.0, 250.0, Mapping::Log, Unit::Ms);
    const PCT: KnobSpec = KnobSpec::new(0.0, 1.0, 0.3, Mapping::Linear, Unit::Percent);

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-3 * (1.0 + b.abs())
    }

    #[test]
    fn cents_and_semitones_show_whole_steps_without_decimals() {
        let ct = KnobSpec::new(-100.0, 100.0, 0.0, Mapping::Linear, Unit::Cent);
        assert_eq!(ct.format(8.0), "8 ct");
        assert_eq!(ct.format(-0.3), "0 ct");
        let ht = KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Semitones);
        assert_eq!(ht.format(-3.0), "-3 HT");
        assert_eq!(ht.format(1.52), "+1,5 HT");
        assert_eq!(ht.format(-0.01), "0 HT");
        let steps = KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, Unit::Steps);
        assert_eq!(
            [2.0, 0.3, -0.3, -5.0].map(|v| steps.format(v)),
            ["+2", "0", "0", "-5"]
        );
    }

    #[test]
    fn an_amount_in_decibel_has_no_sign() {
        let amount = KnobSpec::new(0.0, 40.0, 14.0, Mapping::Linear, Unit::Db);
        assert_eq!(amount.format(14.0), "14,0 dB");
        assert_eq!(DB.format(14.0), "+14,0 dB");
    }

    #[test]
    fn a_knob_around_zero_draws_from_the_middle() {
        let arc = |unit, value| {
            let spec = KnobSpec::new(-12.0, 12.0, 0.0, Mapping::Linear, unit);
            spec.arc(value)
        };
        assert_eq!(arc(Unit::Steps, 6.0), (0.5, 0.75));
        assert_eq!(arc(Unit::Semitones, -6.0), (0.25, 0.5));
        assert_eq!(arc(Unit::Steps, 0.0), (0.5, 0.5));
        assert_eq!(arc(Unit::Db, 6.0), (0.0, 0.75));
        assert_eq!(PCT.arc(0.4), (0.0, PCT.to_frac(0.4)));
    }

    #[test]
    fn linear_maps_ends_and_middle() {
        assert!(close(DB.to_frac(-36.0), 0.0));
        assert!(close(DB.to_frac(36.0), 1.0));
        assert!(close(DB.to_frac(0.0), 0.5));
        assert!(close(DB.from_frac(0.25), -18.0));
    }

    #[test]
    fn log_gives_equal_frac_per_octave() {
        assert!(close(HZ.to_frac(20.0), 0.0));
        assert!(close(HZ.to_frac(20_000.0), 1.0));
        // 20 Hz bis 20 kHz sind drei Dekaden, 200 Hz liegt bei einem Drittel.
        assert!(close(HZ.to_frac(200.0), 1.0 / 3.0));
        assert!(close(HZ.to_frac(2000.0), 2.0 / 3.0));
        assert!(close(HZ.from_frac(0.5), 632.455_5));
    }

    #[test]
    fn log_with_zero_minimum_is_shifted() {
        assert!(close(MS.to_frac(0.0), 0.0));
        assert!(close(MS.to_frac(2000.0), 1.0));
        assert!(close(MS.from_frac(0.0), 0.0));
        assert!(close(MS.from_frac(1.0), 2000.0));
        // Die untere Hälfte des Wegs deckt weniger als ein Viertel des Bereichs ab.
        assert!(MS.from_frac(0.5) < 100.0);
        assert!(MS.from_frac(0.5) > 20.0);
    }

    #[test]
    fn round_trip_and_monotonic() {
        for spec in [HZ, DB, MS, PCT] {
            let mut last = spec.from_frac(0.0);
            for i in 1..=200 {
                let f = i as f32 / 200.0;
                let v = spec.from_frac(f);
                assert!(v > last, "{spec:?} {f}");
                assert!(close(spec.to_frac(v), f), "{spec:?} {f}");
                last = v;
            }
        }
    }

    #[test]
    fn out_of_range_and_nan_are_safe() {
        assert!(close(DB.clamp(99.0), 36.0));
        assert!(close(DB.clamp(-99.0), -36.0));
        assert!(close(DB.clamp(f32::NAN), 0.0));
        assert!(close(HZ.to_frac(1.0), 0.0));
        assert!(close(HZ.to_frac(1e9), 1.0));
        assert!(close(HZ.to_frac(f32::NAN), HZ.to_frac(1000.0)));
        assert!(close(HZ.from_frac(-3.0), 20.0));
        assert!(close(HZ.from_frac(7.0), 20_000.0));
        assert!(close(HZ.from_frac(f32::NAN), 1000.0));
    }

    #[test]
    fn format_uses_units() {
        assert_eq!(HZ.format(440.0), "440 Hz");
        assert_eq!(HZ.format(1500.0), "1,5 kHz");
        assert_eq!(HZ.format(20_000.0), "20 kHz");
        assert_eq!(DB.format(-3.0), "-3,0 dB");
        assert_eq!(DB.format(2.54), "+2,5 dB");
        assert_eq!(DB.format(0.0), "0,0 dB");
        assert_eq!(MS.format(250.0), "250 ms");
        assert_eq!(MS.format(12.5), "12,5 ms");
        assert_eq!(MS.format(2000.0), "2,0 s");
        assert_eq!(PCT.format(0.35), "35 %");
        let q = KnobSpec::new(0.1, 20.0, 1.0, Mapping::Log, Unit::None);
        assert_eq!(q.format(0.707), "0,71");
        assert_eq!(q.format(12.0), "12,0");
    }

    #[test]
    fn format_shows_low_hertz_with_decimals() {
        let rate = KnobSpec::new(0.05, 10.0, 0.8, Mapping::Log, Unit::Hz);
        assert_eq!(rate.format(0.8), "0,80 Hz");
        assert_eq!(rate.format(0.05), "0,05 Hz");
        assert_eq!(rate.format(9.5), "9,50 Hz");
        assert_eq!(rate.format(10.0), "10 Hz");
        let hpf = KnobSpec::new(0.0, 2000.0, 0.0, Mapping::Log, Unit::Hz);
        assert_eq!(hpf.format(0.0), "0 Hz");
    }

    #[test]
    fn drag_up_raises_without_jumping() {
        let mut k = KnobState::new(DB);
        k.begin_drag(300.0, false);
        assert!(close(k.value(), 0.0));
        assert!(k.drag_to(300.0 - DRAG_PIXELS / 2.0, false));
        assert!(close(k.value(), 36.0));
        assert!(k.drag_to(300.0 + DRAG_PIXELS / 4.0, false));
        assert!(close(k.value(), -18.0));
        assert!(k.drag_to(-5000.0, false));
        assert!(close(k.value(), 36.0));
        k.end_drag();
        assert!(!k.is_dragging());
        assert!(!k.drag_to(0.0, false));
    }

    #[test]
    fn fine_drag_is_a_tenth_and_switching_does_not_jump() {
        let mut k = KnobState::new(PCT);
        k.begin_drag(100.0, true);
        k.drag_to(100.0 - DRAG_PIXELS, true);
        assert!(close(k.value(), 0.3 + 0.1));
        let before = k.value();
        // Wechsel auf grob an derselben Stelle ändert nichts.
        k.drag_to(100.0 - DRAG_PIXELS, false);
        assert!(close(k.value(), before));
        k.drag_to(100.0 - DRAG_PIXELS - 16.0, false);
        assert!(close(k.value(), before + 0.1));
    }

    #[test]
    fn reset_and_set_value() {
        let mut k = KnobState::new(HZ);
        assert!(close(k.value(), 1000.0));
        assert!(k.set_value(5000.0));
        assert!(!k.set_value(5000.0));
        assert!(k.set_value(1e9));
        assert!(close(k.value(), 20_000.0));
        assert!(k.reset());
        assert!(close(k.value(), 1000.0));
        assert!(!k.reset());
        k.begin_drag(0.0, false);
        assert!(!k.set_value(50.0), "während des Ziehens gesperrt");
        k.reset();
        assert!(!k.is_dragging());
    }

    #[test]
    fn wheel_steps_and_fine() {
        let mut k = KnobState::new(DB);
        assert!(k.wheel(1.0, false));
        assert!(close(k.value(), 0.0 + 72.0 * WHEEL_STEP));
        assert!(k.wheel(-2.0, false));
        assert!(close(k.value(), -72.0 * WHEEL_STEP));
        k.reset();
        assert!(k.wheel(1.0, true));
        assert!(close(k.value(), 72.0 * WHEEL_STEP * FINE_FACTOR));
        assert!(!k.wheel(0.0, false));
        assert!(!k.wheel(f32::NAN, false));
        k.set_value(36.0);
        assert!(!k.wheel(5.0, false), "am Anschlag keine Änderung");
    }
}
