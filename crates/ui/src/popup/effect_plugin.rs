//! Der Rumpf eines Effektfensters für ein Plugin des Systems: wie es ihm geht, sein eigenes
//! Fenster und seine Parameter als Regler.
//!
//! Ein Regler ist eine Zeile mit Balken: ziehen ändert den Wert relativ zum Griff, ein
//! Doppelklick setzt den Standard. Die Werte gehören dem Plugin, sie gehen nicht ins Undo.

use gpui::{
    AnyElement, Context, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, StatefulInteractiveElement, Styled, TextOverflow, div, px, relative,
};

use crate::design::{FONT_CHIP, FONT_SMALL};
use crate::plugin_instances::{PluginHealth, PluginParam, PluginView};
use crate::popup::effect_logic::Key;
use crate::shell::Shell;
use crate::theme::Theme;

/// So viele Parameter zeigt das Fenster. Manche Plugins haben Tausende, die stehen in ihrem
/// eigenen Fenster.
const SHOWN: usize = 200;
/// Höhe einer Zeile in Pixeln.
const ROW_H: f32 = 22.0;
/// Größte Höhe der Liste in Pixeln.
const LIST_H: f32 = 330.0;
/// So viele Pixel Zug gehen über den ganzen Wertebereich.
const DRAG_RANGE: f32 = 240.0;

/// Ein laufender Zug an einem Parameter.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParamDrag {
    /// Die Instanz.
    pub instance: u64,
    /// Kennung des Parameters.
    pub id: u32,
    start_x: f32,
    start: f64,
    min: f64,
    max: f64,
    stepped: bool,
    last: f64,
}

impl ParamDrag {
    /// Greift den Parameter an der Stelle `x`.
    pub fn new(instance: u64, param: &PluginParam, x: f32) -> Self {
        Self {
            instance,
            id: param.id,
            start_x: x,
            start: param.value,
            min: param.min,
            max: param.max,
            stepped: param.stepped,
            last: param.value,
        }
    }

    /// Der Wert mit dem Zeiger bei `x`, `None` ohne Änderung seit dem letzten Aufruf.
    pub fn to(&mut self, x: f32) -> Option<f64> {
        let part = f64::from((x - self.start_x) / DRAG_RANGE);
        let mut value = self.start + part * (self.max - self.min);
        if self.stepped {
            value = value.round();
        }
        let value = value.max(self.min).min(self.max);
        if !value.is_finite() || value == self.last {
            return None;
        }
        self.last = value;
        Some(value)
    }
}

/// Anteil des Balkens, 0 bis 1.
fn fraction(p: &PluginParam) -> f32 {
    let part = (p.value - p.min) / (p.max - p.min);
    if part.is_finite() {
        part.clamp(0.0, 1.0) as f32
    } else {
        0.0
    }
}

/// Die Zeile über den Reglern und ob sie einen Fehler meldet.
fn status(view: Option<&PluginView>) -> (String, bool) {
    let Some(view) = view else {
        return ("Plugins sind nicht angebunden".to_owned(), true);
    };
    match &view.health {
        PluginHealth::Loading => ("Lädt …".to_owned(), false),
        PluginHealth::Resting => ("Ruht, solange die Spur eingefroren ist".to_owned(), false),
        PluginHealth::Failed(why) => (format!("Startet nicht: {why}"), true),
        PluginHealth::Dead => (
            "Abgestürzt, der Song läuft ohne das Plugin weiter. „Neu laden“ startet es mit dem \
             letzten Zustand."
                .to_owned(),
            true,
        ),
        PluginHealth::Ready => {
            let mut text = "Bereit".to_owned();
            if view.latency > 0 {
                text.push_str(&format!(", Latenz {} Samples", view.latency));
            }
            if view.misses > 0 {
                text.push_str(&format!(", {} Aussetzer", view.misses));
            }
            (text, false)
        }
    }
}

/// Der Rumpf für die Instanz `instance`.
pub fn plugin_body(
    key: Key,
    instance: u64,
    title: &str,
    view: Option<&PluginView>,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let t = *theme;
    let (text, bad) = status(view);
    let button = |id: &str, label: &'static str| {
        div()
            .id(format!("effect-plugin-{id}-{}-{}", key.0, key.1))
            .flex()
            .flex_none()
            .items_center()
            .h(px(24.0))
            .px(px(10.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(Hsla::from(t.border))
            .bg(Hsla::from(t.control))
            .text_size(px(FONT_CHIP))
            .cursor_pointer()
            .hover(move |s| s.border_color(Hsla::from(t.border_strong)))
            .child(label)
    };
    let mut buttons = div().flex().gap(px(8.0));
    if let Some(view) = view.filter(|v| v.health == PluginHealth::Ready && v.has_window) {
        let open = view.window_open;
        let title = title.to_owned();
        let label = if open {
            "Fenster schließen"
        } else {
            "Fenster öffnen"
        };
        buttons = buttons.child(button("window", label).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _: &MouseDownEvent, _, cx| {
                shell.toggle_plugin_window(instance, open, &title, cx);
            }),
        ));
    }
    let restarts = |h: &PluginHealth| {
        matches!(
            h,
            PluginHealth::Ready | PluginHealth::Failed(_) | PluginHealth::Dead
        )
    };
    if view.is_some_and(|v| restarts(&v.health)) {
        buttons = buttons.child(button("reload", "Neu laden").on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _: &MouseDownEvent, _, cx| {
                shell.reload_plugin(instance, cx);
            }),
        ));
    }
    let small = |text: String, color: Hsla| {
        div()
            .text_size(px(FONT_SMALL))
            .text_color(color)
            .child(text)
    };
    let muted = Hsla::from(t.text_muted);
    let mut body = div()
        .flex()
        .flex_col()
        .gap(px(8.0))
        .child(small(
            text,
            if bad { Hsla::from(t.meter_warn) } else { muted },
        ))
        .children(view.and_then(|v| v.note.clone()).map(|n| small(n, muted)))
        .child(buttons);
    let params = view
        .filter(|v| v.health == PluginHealth::Ready)
        .map_or(&[][..], |v| v.params.as_slice());
    if !params.is_empty() {
        let mut list = div()
            .id(format!("effect-plugin-params-{}-{}", key.0, key.1))
            .flex()
            .flex_col()
            .gap(px(3.0))
            .max_h(px(LIST_H))
            .overflow_y_scroll();
        for param in params.iter().take(SHOWN) {
            list = list.child(param_row(key, instance, param, &t, cx));
        }
        body = body.child(list);
        if params.len() > SHOWN {
            let more = params.len() - SHOWN;
            body = body.child(small(
                format!("{more} weitere Parameter im Fenster des Plugins"),
                muted,
            ));
        }
    }
    body.into_any_element()
}

fn param_row(
    key: Key,
    instance: u64,
    param: &PluginParam,
    t: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let grabbed = param.clone();
    div()
        .id(format!("effect-param-{}-{}-{}", key.0, key.1, param.id))
        .relative()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(8.0))
        .h(px(ROW_H))
        .px(px(8.0))
        .rounded(px(3.0))
        .overflow_hidden()
        .bg(Hsla::from(t.control))
        .text_size(px(FONT_CHIP))
        .cursor_ew_resize()
        .child(
            div()
                .absolute()
                .left_0()
                .top_0()
                .h_full()
                .w(relative(fraction(param)))
                .bg(Hsla::from(t.accent).opacity(0.3)),
        )
        .child(
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_overflow(TextOverflow::Truncate("…".into()))
                .child(param.name.clone()),
        )
        .child(
            div()
                .relative()
                .flex_none()
                .text_color(Hsla::from(t.text_muted))
                .child(param.text.clone()),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, e: &MouseDownEvent, _, cx| {
                if e.click_count >= 2 {
                    shell.set_plugin_param(instance, grabbed.id, grabbed.default, cx);
                } else {
                    let drag = ParamDrag::new(instance, &grabbed, f32::from(e.position.x));
                    shell.effects.start_param_drag(drag);
                    cx.notify();
                }
            }),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn param(stepped: bool) -> PluginParam {
        PluginParam {
            id: 3,
            name: "Gain".to_owned(),
            min: -12.0,
            max: 12.0,
            default: 0.0,
            value: 0.0,
            stepped,
            automatable: true,
            text: String::new(),
        }
    }

    #[test]
    fn dragging_moves_the_value_relative_to_the_grip_and_stops_at_the_ends() {
        let mut drag = ParamDrag::new(1, &param(false), 100.0);
        assert_eq!(drag.to(100.0), None);
        assert_eq!(drag.to(100.0 + DRAG_RANGE / 4.0), Some(6.0));
        assert_eq!(drag.to(5000.0), Some(12.0));
        assert_eq!(drag.to(6000.0), None);
        assert_eq!(drag.to(-5000.0), Some(-12.0));
        assert_eq!(drag.to(f32::NAN), None);
    }

    #[test]
    fn stepped_parameters_only_take_whole_values() {
        let mut drag = ParamDrag::new(1, &param(true), 0.0);
        assert_eq!(drag.to(2.0), None);
        assert_eq!(drag.to(11.0), Some(1.0));
    }

    #[test]
    fn a_parameter_without_a_range_has_an_empty_bar() {
        let mut p = param(false);
        (p.min, p.max) = (0.0, 0.0);
        assert_eq!(fraction(&p), 0.0);
        p.max = 4.0;
        p.value = 1.0;
        assert_eq!(fraction(&p), 0.25);
    }

    #[test]
    fn the_status_names_what_went_wrong() {
        let mut view = PluginView {
            health: PluginHealth::Ready,
            has_window: false,
            window_open: false,
            params: Vec::new(),
            latency: 64,
            misses: 2,
            note: None,
        };
        assert_eq!(
            status(Some(&view)),
            ("Bereit, Latenz 64 Samples, 2 Aussetzer".to_owned(), false)
        );
        view.health = PluginHealth::Failed("fehlt".to_owned());
        assert_eq!(
            status(Some(&view)),
            ("Startet nicht: fehlt".to_owned(), true)
        );
        assert!(status(None).1);
    }
}
