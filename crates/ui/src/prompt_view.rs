//! Rückfragen und Meldungen wie "Änderungen speichern?" als eigenes Fenster in der Oberfläche.
//!
//! Linux hat dafür nichts Eigenes. gpui zeichnet ein schlichtes weißes Feld, das keine Tasten kennt,
//! langen Text abschneidet und Klicks dahinter durchlässt. Hier heißt Escape Abbrechen und Enter nimmt
//! den Knopf "ok", beides nur, wenn es ihn gibt: keine Taste verwirft etwas.

use gpui::{
    App, AppContext, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, PromptButton,
    PromptResponse, Render, SharedString, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};

use crate::design::{
    FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_POPUP_TITLE, POPUP_PAD_X, POPUP_RADIUS,
};
use crate::shell::Shell;
use crate::theme::Theme;

/// Breite des Fensters.
const WINDOW_W: f32 = 520.0;
/// Höhe, ab der ein langer Text (viele Dateien) rollt. Unten steht dann eine halbe Zeile und verrät,
/// dass es weitergeht.
const DETAIL_MAX_H: f32 = 312.0;
/// Höhe der Knöpfe.
const BUTTON_H: f32 = 30.0;

/// Zeichnet alle Rückfragen des Programms selbst.
pub fn install(cx: &mut App) {
    cx.set_prompt_builder(|_level, message, detail, buttons, handle, window, cx| {
        let shell = window.root::<Shell>().flatten();
        let theme = shell.map_or_else(Theme::dark, |shell| shell.read(cx).theme());
        let view = cx.new(|cx| PromptView {
            message: message.to_owned().into(),
            detail: detail
                .unwrap_or_default()
                .lines()
                .map(|line| line.to_owned().into())
                .collect(),
            buttons: buttons.to_vec(),
            theme,
            focus: cx.focus_handle(),
        });
        handle.with_view(view, window, cx)
    });
}

struct PromptView {
    message: SharedString,
    /// Der erklärende Text, je Zeile ein Eintrag.
    detail: Vec<SharedString>,
    buttons: Vec<PromptButton>,
    theme: Theme,
    focus: FocusHandle,
}

/// Der Knopf, den Escape drückt: Abbrechen, oder der einzige einer bloßen Meldung.
fn escape_button(buttons: &[PromptButton]) -> Option<usize> {
    let cancel = buttons.iter().position(PromptButton::is_cancel);
    cancel.or((buttons.len() == 1).then_some(0))
}

/// Der Knopf, den Enter drückt.
fn enter_button(buttons: &[PromptButton]) -> Option<usize> {
    buttons
        .iter()
        .position(|b| matches!(b, PromptButton::Ok(_)))
}

impl PromptView {
    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let pressed = match event.keystroke.key.as_str() {
            "escape" => escape_button(&self.buttons),
            "enter" => enter_button(&self.buttons),
            _ => None,
        };
        // Eine gehaltene Taste gehörte noch dem, was die Frage ausgelöst hat.
        if let Some(ix) = pressed.filter(|_| !event.is_held) {
            cx.emit(PromptResponse(ix));
        }
        cx.stop_propagation();
    }
}

impl EventEmitter<PromptResponse> for PromptView {}

impl Focusable for PromptView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for PromptView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let main = enter_button(&self.buttons);
        // Der Hauptknopf steht rechts, wie in den anderen Fenstern.
        let buttons = self.buttons.iter().enumerate().rev().map(|(ix, button)| {
            let strong = main == Some(ix);
            div()
                .id(("prompt-button", ix))
                .debug_selector(|| format!("prompt-button-{ix}"))
                .flex()
                .flex_none()
                .items_center()
                .h(px(BUTTON_H))
                .px(px(16.0))
                .rounded(px(FIELD_RADIUS))
                .border_1()
                .border_color(Hsla::from(if strong { t.accent } else { t.border_strong }))
                .bg(Hsla::from(if strong { t.accent } else { t.control }))
                .when(strong, |d| d.text_color(Hsla::from(t.on_accent)))
                .text_size(px(FONT_CHIP))
                .cursor_pointer()
                .hover(|d| d.opacity(0.85))
                .child(button.label().clone())
                .on_click(cx.listener(move |_, _, _, cx| cx.emit(PromptResponse(ix))))
        });
        let detail = self.detail.iter().enumerate().map(|(ix, line)| {
            div()
                .debug_selector(|| format!("prompt-line-{ix}"))
                .w_full()
                .child(line.clone())
        });
        let panel = div()
            .debug_selector(|| "prompt".into())
            .key_context("Prompt")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event, _, cx| this.on_key(event, cx)))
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
            .child(
                div()
                    .text_size(px(FONT_POPUP_TITLE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(self.message.clone()),
            )
            .when(!self.detail.is_empty(), |panel| {
                panel.child(
                    div()
                        .id("prompt-detail")
                        .debug_selector(|| "prompt-detail".into())
                        .max_h(px(DETAIL_MAX_H))
                        .overflow_y_scroll()
                        .text_size(px(FONT_LABEL))
                        .text_color(Hsla::from(t.text_muted))
                        .children(detail),
                )
            })
            .child(
                div()
                    .flex()
                    .flex_none()
                    .flex_wrap()
                    .justify_end()
                    .gap(px(10.0))
                    .children(buttons),
            );
        // Modal: der Hintergrund fängt alle Klicks ab, einer daneben antwortet nicht.
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .font_family(crate::assets::FONT_FAMILY)
            .text_color(Hsla::from(t.text))
            .bg(Hsla::from(t.background).opacity(0.55))
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| window.focus(&this.focus, cx)),
            )
            .child(panel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_key_presses_a_button_that_loses_something() {
        let ask = [
            PromptButton::ok("Speichern"),
            PromptButton::new("Verwerfen"),
            PromptButton::cancel("Abbrechen"),
        ];
        assert_eq!(escape_button(&ask), Some(2));
        assert_eq!(enter_button(&ask), Some(0));
        assert_eq!(escape_button(&ask[..2]), None);
        assert_eq!(escape_button(&ask[..1]), Some(0));
        // "Überschreiben" und "Verwerfen" sind keine Knöpfe für Enter.
        assert_eq!(enter_button(&ask[1..]), None);
    }
}
