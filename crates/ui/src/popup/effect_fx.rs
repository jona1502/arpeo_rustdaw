//! Regler der eingebauten Effekte im Effektfenster.
//!
//! Zu jedem Platz mit eingebautem Effekt (EQ, Kompressor, Sättigung, Delay, Reverb, Limiter,
//! Chorus, Flanger, Phaser, Bitcrusher) gibt es einen [`KnobSet`] mit je einem [`Knob`] pro
//! Drehregler der Parametertabelle ([`crate::fx_params`]). Die Werte hält die [`FxValues`] der
//! Fensterschicht, die Regler zeigen sie und melden Änderungen zurück. Schalter (Ping Pong,
//! EQ Band an) sind Checkboxen und kleine Wahlen (Detektor, Kennlinie, Stimmen, Stufen)
//! Segmentfelder, beide schreiben direkt in die Werte. Der Kompressor zeigt zusätzlich seine
//! Kennlinie und einen Platzhalter für die Absenkung, die Sättigung ihre Kennlinie.

use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, FontWeight, Hsla, IntoElement,
    ParentElement, Styled, Subscription, Window, canvas, div, fill, point, px, size,
};

use crate::comp_curve::{self, CURVE_MAX_DB, CURVE_MIN_DB, CompShape};
use crate::design::{FONT_SMALL, POPUP_RADIUS};
use crate::fx_params::{Control, EQ_BANDS, FxKind, eq_band_name};
use crate::fx_values::{FxValues, eq_settings};
use crate::midi_learn::ControlTarget;
use crate::popup::effect_logic::Key;
use crate::popup::eq_plot::{EqPlot, EqPlotEvent};
use crate::sat_curve::{self, SatShape};
use crate::shell::Shell;
use crate::shell::midi_learn::with_midi_menu;
use crate::theme::Theme;
use crate::widgets::checkbox::checkbox;
use crate::widgets::field_bg;
use crate::widgets::knob::{KNOB_W, Knob, KnobEvent};
use crate::widgets::segmented::segmented_sized;

/// Breite der Sättigungskurve in Pixeln.
const CURVE_W: f32 = 332.0;
/// Kantenlänge der Kompressor Kennlinie in Pixeln.
const COMP_SIDE: f32 = 132.0;
/// Höhe der Sättigungskurve in Pixeln.
const SAT_H: f32 = 96.0;
/// Pegel am oberen und unteren Rand der Sättigungskurve (plus und minus).
const SAT_RANGE: f32 = 1.5;
/// Stützpunkte der Kompressor und Sättigungskurve.
const SHAPE_POINTS: usize = 121;
/// Pixel je Zeichen und Rand für die Breite eines Schalters mit Beschriftung.
const TOGGLE_CHAR_W: f32 = 6.5;
const TOGGLE_PAD_W: f32 = 24.0;
/// Pixel je Zeichen und Rand für ein Segment einer Wahl.
const CHOICE_CHAR_W: f32 = 7.0;
const CHOICE_PAD_W: f32 = 14.0;
/// Größte Breite einer Wahl, sie ragt sonst aus dem Fenster.
const CHOICE_MAX_W: f32 = 340.0;

/// Breite einer Wahl: alle Segmente so breit wie die längste Beschriftung.
fn choice_width(labels: &[&str]) -> f32 {
    let longest = labels.iter().map(|l| l.chars().count()).max().unwrap_or(1);
    let segment = longest as f32 * CHOICE_CHAR_W + CHOICE_PAD_W;
    (segment * labels.len() as f32).min(CHOICE_MAX_W)
}

/// Die Regler eines Effektfensters samt ihren Abonnements.
pub struct KnobSet {
    pub(crate) kind: FxKind,
    theme: Theme,
    /// Je Engine Index ein Regler, bei Schaltern `None`.
    knobs: Vec<Option<Entity<Knob>>>,
    /// Beim EQ die Kurve mit Spektrum und Knoten (ADR 0050).
    pub(crate) plot: Option<Entity<EqPlot>>,
    _subscriptions: Vec<Subscription>,
}

impl KnobSet {
    /// Baut die Regler der Art `kind` auf die Startwerte `values`. Jede Änderung eines Reglers
    /// geht an `Shell::set_effect_param` und von dort an die Engine.
    pub fn build(
        key: Key,
        kind: FxKind,
        values: &[f32],
        theme: &Theme,
        cx: &mut Context<Shell>,
    ) -> Self {
        let mut knobs = Vec::with_capacity(kind.param_count());
        let mut subscriptions = Vec::new();
        for index in 0..kind.param_count() {
            let Some(param) = kind.param(index) else {
                knobs.push(None);
                continue;
            };
            let Control::Knob(spec) = param.control else {
                knobs.push(None);
                continue;
            };
            let start = values.get(index).copied().unwrap_or(spec.default);
            let knob = cx.new(|_| Knob::new(spec, param.name, *theme));
            knob.update(cx, |k, cx| k.set_value(start, cx));
            subscriptions.push(cx.subscribe(
                &knob,
                move |shell: &mut Shell, _, event: &KnobEvent, cx| {
                    let KnobEvent::Changed(value) = *event;
                    shell.set_effect_param(key, kind, index, value, cx);
                },
            ));
            knobs.push(Some(knob));
        }
        let plot = (kind == FxKind::Eq).then(|| {
            let plot = cx.new(|_| EqPlot::new(*theme, values));
            subscriptions.push(cx.subscribe(
                &plot,
                move |shell: &mut Shell, _, event: &EqPlotEvent, cx| {
                    let EqPlotEvent::Param { index, value } = *event;
                    shell.set_inspector_param(key, FxKind::Eq, index, value, cx);
                },
            ));
            plot
        });
        Self {
            kind,
            theme: *theme,
            knobs,
            plot,
            _subscriptions: subscriptions,
        }
    }

    /// Gleicht die Farben der Regler an das Theme an.
    pub fn set_theme(&mut self, theme: &Theme, cx: &mut Context<Shell>) {
        if self.theme == *theme {
            return;
        }
        self.theme = *theme;
        for knob in self.knobs.iter().flatten() {
            knob.update(cx, |k, cx| k.set_theme(*theme, cx));
        }
        if let Some(plot) = &self.plot {
            plot.update(cx, |p, cx| p.set_theme(*theme, cx));
        }
    }

    /// Zeigt den Wert `value` des Parameters `index` auch in der Kurve (nur EQ).
    pub fn sync_plot(&self, index: usize, value: f32, cx: &mut Context<Shell>) {
        if let Some(plot) = &self.plot {
            plot.update(cx, |p, cx| p.set_value(index, value, cx));
        }
    }

    /// Setzt den Regler mit dem Engine Index `index` von außen, ohne Ereignis.
    pub fn set_knob(&self, index: usize, value: f32, cx: &mut Context<Shell>) {
        if let Some(Some(knob)) = self.knobs.get(index) {
            knob.update(cx, |k, cx| k.set_value(value, cx));
        }
    }

    /// Setzt alle Regler auf ihren Standard.
    pub fn reset(&self, cx: &mut Context<Shell>) {
        if let Some(plot) = &self.plot {
            let defaults = crate::fx_values::defaults(self.kind);
            plot.update(cx, |p, cx| p.set_values(&defaults, cx));
        }
        for (index, knob) in self.knobs.iter().enumerate() {
            let default = self.kind.param(index).map(|p| p.default_value());
            if let (Some(knob), Some(default)) = (knob, default) {
                knob.update(cx, |k, cx| k.set_value(default, cx));
            }
        }
    }
}

/// Der Rumpf eines Effektfensters mit Reglern: bei EQ Kurve und fünf Bandspalten, sonst eine
/// Reihe aus Reglern und Schaltern.
pub fn fx_body(
    key: Key,
    set: &KnobSet,
    values: &FxValues,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let kind = set.kind;
    let current = values.values(key, kind);
    let shell = cx.entity();
    let setter = move |index: usize| {
        let shell = shell.clone();
        move |value: f32, _: &mut Window, cx: &mut App| {
            shell.update(cx, |shell, cx| {
                shell.set_effect_param(key, kind, index, value, cx);
            });
        }
    };
    let toggle = |index: usize| {
        let set = setter(index);
        move |on: bool, window: &mut Window, cx: &mut App| {
            set(f32::from(u8::from(on)), window, cx);
        }
    };
    // Rechtsklick auf Regler, Schalter und Wahl: "MIDI zuweisen".
    let mut midi = |index: usize, el: AnyElement| {
        let target = ControlTarget::Effect { key, kind, index };
        with_midi_menu(div().flex_none().child(el), target, cx)
    };
    let cell = |index: usize| -> Option<AnyElement> {
        let param = kind.param(index)?;
        match param.control {
            Control::Knob(_) => set
                .knobs
                .get(index)?
                .as_ref()
                .map(|k| k.clone().into_any_element()),
            Control::Choice {
                labels,
                values,
                default,
            } => {
                let at = current.get(index).copied().unwrap_or(values[default]);
                let active = param.control.choice_index(at);
                let set = setter(index);
                Some(
                    div()
                        .flex()
                        .flex_col()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .gap(px(4.0))
                        .min_w(px(KNOB_W))
                        .h(px(56.0))
                        .child(
                            div()
                                .text_size(px(FONT_SMALL))
                                .text_color(Hsla::from(theme.text_muted))
                                .child(param.name),
                        )
                        .child(segmented_sized(
                            param.name,
                            labels,
                            active,
                            choice_width(labels),
                            theme,
                            move |i, window, cx| {
                                if let Some(v) = values.get(i) {
                                    set(*v, window, cx);
                                }
                            },
                        ))
                        .into_any_element(),
                )
            }
            Control::Toggle { .. } => {
                let on = current.get(index).copied().unwrap_or(0.0) >= 0.5;
                let cell_w =
                    (param.name.chars().count() as f32 * TOGGLE_CHAR_W + TOGGLE_PAD_W).max(KNOB_W);
                Some(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .w(px(cell_w))
                        .h(px(56.0))
                        .child(checkbox("fx-toggle", param.name, on, theme, toggle(index)))
                        .into_any_element(),
                )
            }
        }
    };
    if kind == FxKind::Eq {
        let bands = eq_settings(&current);
        let columns = (0..EQ_BANDS).fold(
            div().flex().flex_row().justify_between().w_full(),
            |row, band| {
                let on = bands.get(band).is_some_and(|b| b.enabled);
                let mut col = div().flex().flex_col().items_center().gap(px(4.0)).child(
                    div()
                        .text_size(px(FONT_SMALL))
                        .font_weight(FontWeight::MEDIUM)
                        .text_color(Hsla::from(theme.text_muted))
                        .child(eq_band_name(band)),
                );
                let switch = EQ_BANDS * 3 + band;
                let on = checkbox("fx-band-on", "an", on, theme, toggle(switch));
                col = col.child(midi(switch, on.into_any_element()));
                for field in 0..3 {
                    let index = band * 3 + field;
                    if let Some(c) = cell(index) {
                        col = col.child(midi(index, c));
                    }
                }
                row.child(col)
            },
        );
        let mut body = div().flex().flex_col().gap(px(10.0));
        if let Some(plot) = &set.plot {
            body = body.child(plot.clone());
        }
        return body.child(columns).into_any_element();
    }
    let knobs = (0..kind.param_count())
        .filter_map(|index| Some(midi(index, cell(index)?)))
        .fold(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_start()
                .gap(px(4.0)),
            |row, c| row.child(c),
        );
    let head = match kind {
        FxKind::Compressor => Some(compressor_head(&current, theme)),
        FxKind::Saturation => Some(saturation_curve(&current, theme)),
        _ => None,
    };
    match head {
        Some(head) => div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(head)
            .child(knobs)
            .into_any_element(),
        None => knobs.into_any_element(),
    }
}

/// Fläche, Raster und Linienfarben der Kurven.
fn plot_colors(theme: &Theme) -> (Hsla, Hsla, Hsla) {
    (
        field_bg(theme),
        Hsla::from(theme.border),
        Hsla::from(theme.accent),
    )
}

/// Streckenzug durch `points` (schon in Pixeln) in der Farbe `color`.
fn paint_line(window: &mut Window, points: impl IntoIterator<Item = (f32, f32)>, color: Hsla) {
    let mut path = gpui::PathBuilder::stroke(px(1.5));
    for (i, (x, y)) in points.into_iter().enumerate() {
        let p = point(px(x), px(y));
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

/// Kopf des Kompressorfensters: links die Kennlinie, rechts ein Platzhalter für die Absenkung.
fn compressor_head(values: &[f32], theme: &Theme) -> AnyElement {
    let value = |i: usize| values.get(i).copied().unwrap_or(0.0);
    let shape = CompShape {
        threshold_db: value(0),
        ratio: value(1),
        knee_db: value(2),
    };
    let muted = Hsla::from(theme.text_muted);
    let meter = div()
        .flex()
        .flex_col()
        .flex_1()
        .gap(px(6.0))
        .child(
            div()
                .text_size(px(FONT_SMALL))
                .font_weight(FontWeight::MEDIUM)
                .text_color(muted)
                .child("Absenkung"),
        )
        .child(
            div()
                .h(px(12.0))
                .rounded(px(POPUP_RADIUS / 3.0))
                .bg(field_bg(theme)),
        )
        .child(
            div()
                .text_size(px(FONT_SMALL))
                .text_color(muted)
                .child("GR folgt mit dem Protokoll"),
        );
    div()
        .flex()
        .flex_row()
        .gap(px(14.0))
        .child(comp_curve_view(shape, theme))
        .child(meter)
        .into_any_element()
}

/// Kennlinie des Kompressors: Eingang waagerecht, Ausgang senkrecht, beide von -60 bis 0 dB,
/// dazu die Diagonale (keine Wirkung), die Schwelle und die Kurve.
fn comp_curve_view(shape: CompShape, theme: &Theme) -> AnyElement {
    let (bg, grid, line) = plot_colors(theme);
    canvas(
        |_, _, _| (),
        move |bounds, (), window: &mut Window, _| {
            window.paint_quad(fill(bounds, bg));
            let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let span = CURVE_MAX_DB - CURVE_MIN_DB;
            let x_of =
                |db: f32| x0 + w * (db.clamp(CURVE_MIN_DB, CURVE_MAX_DB) - CURVE_MIN_DB) / span;
            let y_of = |db: f32| {
                y0 + h * (1.0 - (db.clamp(CURVE_MIN_DB, CURVE_MAX_DB) - CURVE_MIN_DB) / span)
            };
            for db in [-40.0, -20.0] {
                let v = Bounds::new(point(px(x_of(db)), px(y0)), size(px(1.0), px(h)));
                let r = Bounds::new(point(px(x0), px(y_of(db))), size(px(w), px(1.0)));
                window.paint_quad(fill(v, grid));
                window.paint_quad(fill(r, grid));
            }
            let thr = Bounds::new(
                point(px(x_of(shape.threshold_db)), px(y0)),
                size(px(1.0), px(h)),
            );
            window.paint_quad(fill(thr, line.opacity(0.4)));
            paint_line(
                window,
                [
                    (x_of(CURVE_MIN_DB), y_of(CURVE_MIN_DB)),
                    (x_of(CURVE_MAX_DB), y_of(CURVE_MAX_DB)),
                ],
                grid,
            );
            paint_line(
                window,
                comp_curve::curve(shape, SHAPE_POINTS)
                    .into_iter()
                    .map(|(i, o)| (x_of(i), y_of(o))),
                line,
            );
        },
    )
    .flex_none()
    .w(px(COMP_SIDE))
    .h(px(COMP_SIDE))
    .rounded(px(POPUP_RADIUS / 3.0))
    .into_any_element()
}

/// Kennlinie der Sättigung: Eingang von -1 bis 1 mal Drive, Ausgang in der gewählten Form.
fn saturation_curve(values: &[f32], theme: &Theme) -> AnyElement {
    let value = |i: usize| values.get(i).copied().unwrap_or(0.0);
    let shape = SatShape::from_value(value(0));
    let drive = value(1);
    let (bg, grid, line) = plot_colors(theme);
    canvas(
        |_, _, _| (),
        move |bounds, (), window: &mut Window, _| {
            window.paint_quad(fill(bounds, bg));
            let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let x_of = |x: f32| x0 + w * (x + 1.0) / 2.0;
            let y_of = |y: f32| y0 + h * (0.5 - y.clamp(-SAT_RANGE, SAT_RANGE) / (2.0 * SAT_RANGE));
            let v = Bounds::new(point(px(x_of(0.0)), px(y0)), size(px(1.0), px(h)));
            let r = Bounds::new(point(px(x0), px(y_of(0.0))), size(px(w), px(1.0)));
            window.paint_quad(fill(v, grid));
            window.paint_quad(fill(r, grid));
            paint_line(
                window,
                sat_curve::curve(shape, drive, SHAPE_POINTS)
                    .into_iter()
                    .map(|(x, y)| (x_of(x), y_of(y))),
                line,
            );
        },
    )
    .flex_none()
    .w(px(CURVE_W))
    .h(px(SAT_H))
    .rounded(px(POPUP_RADIUS / 3.0))
    .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popup::effect_logic::EFFECT_W;
    use crate::song::inserts::EFFECTS;

    #[test]
    fn every_choice_fits_into_the_window_and_shows_its_labels() {
        for effect in &EFFECTS {
            let Some(kind) = FxKind::from_name(effect.short) else {
                continue;
            };
            for param in (0..kind.param_count()).filter_map(|i| kind.param(i)) {
                let Control::Choice { labels, .. } = param.control else {
                    continue;
                };
                let width = choice_width(labels);
                assert!(width <= EFFECT_W - 24.0, "{} {}", effect.short, param.name);
                let longest = labels.iter().map(|l| l.chars().count()).max().unwrap();
                let room = width / labels.len() as f32;
                assert!(
                    room >= longest as f32 * 6.5,
                    "{} {}",
                    effect.short,
                    param.name
                );
            }
        }
    }
}
