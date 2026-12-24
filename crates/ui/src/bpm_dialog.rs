//! Das Fenster "BPM automatisch erkennen?" als gpui Ansicht.
//!
//! Modal wie die Audio Einstellungen: ein abgedunkelter Hintergrund fängt Klicks ab. Die Ansicht
//! zeichnet nur und meldet die Antwort als [`BpmDialogEvent`], Speichern und Erkennen erledigt die
//! Shell. Escape heißt "Nicht erkennen" ohne Merken, Enter "Erkennen".

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, Render, StatefulInteractiveElement,
    Styled, Window, div, px,
};

use crate::bpm_ask::{BpmAnswer, question_text};
use crate::chrome::popup_view::check_row;
use crate::design::{
    FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_POPUP_TITLE, POPUP_PAD_X, POPUP_RADIUS,
};
use crate::theme::Theme;

/// Breite des Fensters in Pixeln.
const WINDOW_W: f32 = 460.0;
/// Höhe der Knöpfe in Pixeln.
const BUTTON_H: f32 = 30.0;
/// Breite der Knöpfe in Pixeln.
const BUTTON_W: f32 = 120.0;

/// Was das Fenster seinem Besitzer meldet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BpmDialogEvent {
    /// Der Nutzer hat geantwortet. `remember` ist der Haken "Antwort merken".
    Answer {
        /// Erkennen oder nicht.
        answer: BpmAnswer,
        /// Ob die Antwort gemerkt werden soll.
        remember: bool,
    },
}

/// Das Fenster mit Frage, Haken und zwei Knöpfen.
pub struct BpmDialog {
    text: String,
    remember: bool,
    theme: Theme,
    focus: FocusHandle,
}

impl BpmDialog {
    /// Neues Fenster für die importierten Dateien `names`, Haken aus.
    pub fn new(names: &[String], theme: Theme, cx: &mut Context<Self>) -> Self {
        Self {
            text: question_text(names),
            remember: false,
            theme,
            focus: cx.focus_handle(),
        }
    }

    fn answer(&self, answer: BpmAnswer, cx: &mut Context<Self>) {
        cx.emit(BpmDialogEvent::Answer {
            answer,
            remember: self.remember,
        });
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(BpmDialogEvent::Answer {
                answer: BpmAnswer::Skip,
                remember: false,
            }),
            "enter" => self.answer(BpmAnswer::Detect, cx),
            _ => {}
        }
    }
}

impl EventEmitter<BpmDialogEvent> for BpmDialog {}

impl Focusable for BpmDialog {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Ein Knopf, hervorgehoben mit Akzent oder schlicht.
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

impl Render for BpmDialog {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let panel = div()
            .id("bpm-dialog")
            .debug_selector(|| "bpm-dialog".into())
            .key_context("BpmDialog")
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
                    .child("BPM automatisch erkennen?"),
            )
            .child(div().text_size(px(FONT_LABEL)).child(self.text.clone()))
            .child(div().text_size(px(FONT_CHIP)).child(
                check_row("bpm-dialog-remember", "Antwort merken", self.remember, &t).on_click(
                    cx.listener(|this, _, _, cx| {
                        this.remember = !this.remember;
                        cx.notify();
                    }),
                ),
            ))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap(px(10.0))
                    .child(
                        button("bpm-dialog-skip", "Nicht erkennen", false, &t).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| this.answer(BpmAnswer::Skip, cx)),
                        ),
                    )
                    .child(
                        button("bpm-dialog-detect", "Erkennen", true, &t).on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| this.answer(BpmAnswer::Detect, cx)),
                        ),
                    ),
            );

        // Der Hintergrund fängt Klicks ab und gibt dem Fenster den Fokus zurück: modal, ein Klick
        // daneben antwortet nicht.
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
        let (_, cx) = cx.add_window_view(|_, cx| BpmDialog::new(&names, Theme::dark(), cx));
        cx.simulate_resize(gpui::size(px(SMALLEST.0), px(SMALLEST.1)));
        cx.run_until_parked();
        let all = window(cx);
        assert_inside(cx, "bpm-dialog", all);
    }
}
