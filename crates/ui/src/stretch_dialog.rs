//! Das Fenster "Clip an Projekt Tempo anpassen" als gpui Ansicht.
//!
//! Modal wie [`crate::bpm_dialog`]: fragt das Original Tempo des Clips (mit Vorgabe) und das
//! Verfahren. Die Ansicht zeichnet nur und meldet [`StretchDialogEvent`], Dehnen erledigt die
//! Shell. Escape bricht ab, Enter bestätigt.

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, Render, StatefulInteractiveElement,
    Styled, Window, div, px,
};

use crate::chrome::popup_view::check_row;
use crate::design::{
    FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_POPUP_TITLE, POPUP_PAD_X, POPUP_RADIUS,
};
use crate::song::stretch::{StretchAlgo, bpm_input_text, parse_bpm_input};
use crate::theme::Theme;

const WINDOW_W: f32 = 460.0;
const BUTTON_H: f32 = 30.0;
const BUTTON_W: f32 = 120.0;

/// Was das Fenster seinem Besitzer meldet.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum StretchDialogEvent {
    /// OK: Original Tempo und Verfahren.
    Accept {
        /// Original Tempo des Clips in BPM.
        source_bpm: f64,
        /// Gewähltes Verfahren.
        algo: StretchAlgo,
    },
    /// Abgebrochen.
    Cancel,
}

/// Das Fenster mit Tempo Feld, Verfahren und zwei Knöpfen.
pub struct StretchDialog {
    clip_name: String,
    text: String,
    algo: StretchAlgo,
    theme: Theme,
    focus: FocusHandle,
}

impl StretchDialog {
    /// Neues Fenster für den Clip `clip_name`, das Feld mit `prefill` belegt (leer ohne).
    pub fn new(
        clip_name: &str,
        prefill: Option<f64>,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            clip_name: clip_name.to_owned(),
            text: prefill.map(bpm_input_text).unwrap_or_default(),
            algo: StretchAlgo::default(),
            theme,
            focus: cx.focus_handle(),
        }
    }

    fn accept(&mut self, cx: &mut Context<Self>) {
        if let Some(source_bpm) = parse_bpm_input(&self.text) {
            cx.emit(StretchDialogEvent::Accept {
                source_bpm,
                algo: self.algo,
            });
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        match k.key.as_str() {
            "escape" => cx.emit(StretchDialogEvent::Cancel),
            "enter" => self.accept(cx),
            "backspace" => {
                self.text.pop();
            }
            _ => {
                if !(k.modifiers.control || k.modifiers.alt || k.modifiers.platform)
                    && let Some(text) = &k.key_char
                {
                    for c in text
                        .chars()
                        .filter(|c| c.is_ascii_digit() || *c == '.' || *c == ',')
                    {
                        if self.text.len() < 7 {
                            self.text.push(c);
                        }
                    }
                }
            }
        }
        cx.notify();
    }
}

impl EventEmitter<StretchDialogEvent> for StretchDialog {}

impl Focusable for StretchDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

fn button(id: &'static str, label: &str, primary: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    let base = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(BUTTON_W))
        .h(px(BUTTON_H))
        .rounded(px(FIELD_RADIUS))
        .text_size(px(FONT_LABEL))
        .font_weight(FontWeight::MEDIUM)
        .cursor_pointer()
        .child(label.to_owned());
    if primary {
        base.bg(Hsla::from(t.accent))
            .text_color(Hsla::from(t.on_accent))
    } else {
        base.bg(Hsla::from(t.control))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .text_color(Hsla::from(t.text))
    }
}

impl Render for StretchDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let valid = parse_bpm_input(&self.text).is_some();
        let field = div()
            .flex()
            .items_center()
            .px(px(8.0))
            .h(px(BUTTON_H))
            .w(px(100.0))
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(if valid { t.border_strong } else { t.accent }))
            .bg(Hsla::from(t.control))
            .text_size(px(FONT_LABEL))
            .child(format!("{}|", self.text));
        let algo_row =
            |id: &'static str, algo: StretchAlgo, this: &Self, cx: &mut Context<Self>| {
                check_row(id, algo.label(), this.algo == algo, &t).on_click(cx.listener(
                    move |this, _, _, cx| {
                        this.algo = algo;
                        cx.notify();
                    },
                ))
            };
        let beats = algo_row("stretch-dialog-beats", StretchAlgo::Beats, self, cx);
        let tonal = algo_row("stretch-dialog-tonal", StretchAlgo::Tonal, self, cx);
        let ok = button("stretch-dialog-ok", "OK", true, &t).on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, cx| this.accept(cx)),
        );
        let panel = div()
            .id("stretch-dialog")
            .debug_selector(|| "stretch-dialog".into())
            .key_context("StretchDialog")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _window, cx| this.on_key(event, cx)))
            .occlude()
            .flex()
            .flex_col()
            .gap(px(14.0))
            .w(px(WINDOW_W))
            .p(px(POPUP_PAD_X))
            .rounded(px(POPUP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .shadow_lg()
            .text_color(Hsla::from(t.text))
            .child(
                div()
                    .text_size(px(FONT_POPUP_TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("Clip an Projekt Tempo anpassen"),
            )
            .child(
                div()
                    .text_size(px(FONT_LABEL))
                    .child(format!("Original Tempo von „{}“ in BPM:", self.clip_name)),
            )
            .child(field)
            .child(
                div()
                    .text_size(px(FONT_CHIP))
                    .flex()
                    .flex_col()
                    .child(beats)
                    .child(tonal),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(10.0))
                    .child(
                        button("stretch-dialog-cancel", "Abbrechen", false, &t).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|_, _, _, cx| cx.emit(StretchDialogEvent::Cancel)),
                        ),
                    )
                    .child(ok),
            );
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                    .occlude()
                    .bg(Hsla::from(t.background).opacity(0.55))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
                    ),
            )
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[gpui::test]
    fn a_long_name_stays_inside_the_smallest_window(cx: &mut gpui::TestAppContext) {
        use crate::layout_tests::{SMALLEST, assert_inside, window};
        let names = ["sehr-langer-name-ohne-luecke".repeat(8)];
        let (_, cx) =
            cx.add_window_view(|_, cx| StretchDialog::new(&names[0], None, Theme::dark(), cx));
        cx.simulate_resize(gpui::size(px(SMALLEST.0), px(SMALLEST.1)));
        cx.run_until_parked();
        let all = window(cx);
        assert_inside(cx, "stretch-dialog", all);
    }
}
