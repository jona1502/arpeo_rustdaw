//! Regler der eingebauten Effekte im Effektfenster.
//!
//! Zu jedem Platz mit EQ, Delay, Reverb oder Limiter gibt es einen [`KnobSet`] mit je einem
//! [`Knob`] pro Drehregler der Parametertabelle ([`crate::fx_params`]). Die Werte hält die
//! [`FxValues`] der Fensterschicht, die Regler zeigen sie und melden Änderungen zurück.
//! Schalter (Ping Pong, EQ Band an) sind Checkboxen, die direkt in die Werte schreiben.

use gpui::{
    AnyElement, App, AppContext as _, Bounds, Context, Entity, FontWeight, Hsla, IntoElement,
    ParentElement, Styled, Subscription, Window, canvas, div, fill, point, px, size,
};

use crate::design::{FONT_SMALL, POPUP_RADIUS};
use crate::eq_curve::{BandSetting, CURVE_MAX_HZ, CURVE_MIN_HZ, curve};
use crate::fx_params::{Control, EQ_BANDS, FxKind, eq_band_name};
use crate::fx_values::{FxValues, eq_settings};
use crate::popup::effect_logic::Key;
use crate::shell::Shell;
use crate::theme::Theme;
use crate::widgets::checkbox::checkbox;
use crate::widgets::field_bg;
use crate::widgets::knob::{KNOB_W, Knob, KnobEvent};

/// Breite der EQ Kurve in Pixeln.
const CURVE_W: f32 = 332.0;
/// Höhe der EQ Kurve in Pixeln.
const CURVE_H: f32 = 84.0;
/// Pegel am oberen und unteren Rand der EQ Kurve in dB (plus und minus).
const CURVE_DB: f32 = 24.0;
/// Stützpunkte der EQ Kurve.
const CURVE_POINTS: usize = 96;

/// Die Regler eines Effektfensters samt ihren Abonnements.
pub struct KnobSet {
    pub(crate) kind: FxKind,
    theme: Theme,
    /// Je Engine Index ein Regler, bei Schaltern `None`.
    knobs: Vec<Option<Entity<Knob>>>,
    _subscriptions: Vec<Subscription>,
}

impl KnobSet {
    /// Baut die Regler der Art `kind` auf die Startwerte `values`. Jede Änderung eines Reglers
    /// geht an [`crate::popup::effect::EffectLayer::set_param`].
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
                    shell.effects.set_param(key, kind, index, value, cx);
                },
            ));
            knobs.push(Some(knob));
        }
        Self {
            kind,
            theme: *theme,
            knobs,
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
    }

    /// Setzt alle Regler auf ihren Standard.
    pub fn reset(&self, cx: &mut Context<Shell>) {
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
    let toggle = move |index: usize| {
        let shell = shell.clone();
        move |on: bool, _: &mut Window, cx: &mut App| {
            shell.update(cx, |shell, cx| {
                shell
                    .effects
                    .set_param(key, kind, index, f32::from(u8::from(on)), cx);
            });
        }
    };
    let cell = |index: usize| -> Option<AnyElement> {
        let param = kind.param(index)?;
        match param.control {
            Control::Knob(_) => set
                .knobs
                .get(index)?
                .as_ref()
                .map(|k| k.clone().into_any_element()),
            Control::Choice { .. } => None,
            Control::Toggle { .. } => {
                let on = current.get(index).copied().unwrap_or(0.0) >= 0.5;
                Some(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .justify_center()
                        .w(px(KNOB_W))
                        .h(px(56.0))
                        .child(checkbox("fx-toggle", param.name, on, theme, toggle(index)))
                        .into_any_element(),
                )
            }
        }
    };
    if kind == FxKind::Eq {
        let bands = eq_settings(&current);
        let columns = (0..EQ_BANDS).fold(div().flex().flex_row().gap(px(2.0)), |row, band| {
            let on = bands.get(band).is_some_and(|b| b.enabled);
            let mut col = div().flex().flex_col().items_center().gap(px(4.0)).child(
                div()
                    .text_size(px(FONT_SMALL))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(Hsla::from(theme.text_muted))
                    .child(eq_band_name(band)),
            );
            col = col.child(checkbox(
                "fx-band-on",
                "an",
                on,
                theme,
                toggle(EQ_BANDS * 3 + band),
            ));
            for field in 0..3 {
                if let Some(c) = cell(band * 3 + field) {
                    col = col.child(c);
                }
            }
            row.child(col)
        });
        return div()
            .flex()
            .flex_col()
            .gap(px(10.0))
            .child(eq_curve(bands, theme))
            .child(columns)
            .into_any_element();
    }
    (0..kind.param_count())
        .filter_map(cell)
        .fold(
            div()
                .flex()
                .flex_row()
                .flex_wrap()
                .items_start()
                .gap(px(4.0)),
            |row, c| row.child(c),
        )
        .into_any_element()
}

/// Die Kurve des EQ: Fläche, Raster bei 100 Hz, 1 kHz und 10 kHz, 0 dB Linie und der
/// Frequenzgang aus den Bandeinstellungen.
fn eq_curve(bands: Vec<BandSetting>, theme: &Theme) -> AnyElement {
    let bg = field_bg(theme);
    let grid = Hsla::from(theme.border);
    let line = Hsla::from(theme.accent);
    canvas(
        |_, _, _| (),
        move |bounds, (), window: &mut Window, _| {
            window.paint_quad(fill(bounds, bg));
            let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            let span = (CURVE_MAX_HZ / CURVE_MIN_HZ).ln();
            let x_of = |hz: f32| x0 + w * (hz / CURVE_MIN_HZ).ln() / span;
            let y_of = |db: f32| y0 + h * (0.5 - db.clamp(-CURVE_DB, CURVE_DB) / (2.0 * CURVE_DB));
            for hz in [100.0, 1000.0, 10_000.0] {
                let r = Bounds::new(point(px(x_of(hz)), px(y0)), size(px(1.0), px(h)));
                window.paint_quad(fill(r, grid));
            }
            let zero = Bounds::new(point(px(x0), px(y_of(0.0))), size(px(w), px(1.0)));
            window.paint_quad(fill(zero, grid));
            let mut path = gpui::PathBuilder::stroke(px(1.5));
            for (i, (hz, db)) in curve(&bands, CURVE_POINTS).into_iter().enumerate() {
                let p = point(px(x_of(hz)), px(y_of(db)));
                if i == 0 {
                    path.move_to(p);
                } else {
                    path.line_to(p);
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, line);
            }
        },
    )
    .flex_none()
    .w(px(CURVE_W))
    .h(px(CURVE_H))
    .rounded(px(POPUP_RADIUS / 3.0))
    .into_any_element()
}
