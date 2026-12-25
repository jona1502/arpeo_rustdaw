//! Überlage mit der Übersicht der Tastenkürzel (F1).

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::commands::CommandRegistry;
use crate::shortcuts::ShortcutsState;
use crate::theme::Theme;
use crate::widgets::caret::typed;

/// Breite der Überlage in logischen Pixeln.
const WIDTH: f32 = 640.0;
/// Höhe der Überlage.
const HEIGHT: f32 = 520.0;
/// Abstand vom oberen Fensterrand.
const TOP_OFFSET: f32 = 60.0;
/// Höhe einer Zeile.
const ROW_HEIGHT: f32 = 26.0;
/// Breite der Spalte mit den Kürzeln.
const KEYS_WIDTH: f32 = 250.0;

/// Was die Überlage ihrem Besitzer meldet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShortcutsEvent {
    /// Der Nutzer will die Übersicht schließen (Escape, F1 oder Klick daneben).
    Dismiss,
}

/// Gpui Ansicht der Übersicht: Filterfeld oben, darunter die Kürzel nach Bereich.
pub struct ShortcutsOverlay {
    state: ShortcutsState,
    theme: Theme,
    focus: FocusHandle,
}

impl ShortcutsOverlay {
    /// Erzeugt die Überlage über dem Befehlsregister.
    pub fn new(registry: &CommandRegistry, theme: Theme, cx: &mut Context<Self>) -> Self {
        Self {
            state: ShortcutsState::new(registry),
            theme,
            focus: cx.focus_handle(),
        }
    }

    /// Setzt das Theme, damit die Überlage zum Modus der Shell passt.
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let m = &k.modifiers;
        match k.key.as_str() {
            "escape" | "f1" => cx.emit(ShortcutsEvent::Dismiss),
            "backspace" => self.state.backspace(),
            _ => {
                if !(m.control || m.alt || m.platform)
                    && let Some(text) = &k.key_char
                {
                    self.state.push_text(text);
                }
            }
        }
        cx.notify();
    }
}

impl EventEmitter<ShortcutsEvent> for ShortcutsOverlay {}

impl Focusable for ShortcutsOverlay {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for ShortcutsOverlay {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let muted = Hsla::from(t.text_muted);
        let query = if self.state.query().is_empty() {
            div().text_color(muted).child("Tastenkürzel filtern")
        } else {
            div().child(typed(self.state.query().to_owned()))
        };
        let mut list = div().flex().flex_col().pb_2();
        let groups = self.state.visible();
        if groups.is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .h(px(ROW_HEIGHT))
                    .flex()
                    .items_center()
                    .text_color(muted)
                    .child("Kein Treffer"),
            );
        }
        for group in groups {
            list = list.child(
                div()
                    .px_3()
                    .pt_2()
                    .h(px(ROW_HEIGHT + 8.0))
                    .flex()
                    .items_center()
                    .text_xs()
                    .text_color(muted)
                    .child(group.title.to_uppercase()),
            );
            for row in group.rows {
                list = list.child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_3()
                        .px_3()
                        .min_h(px(ROW_HEIGHT))
                        .child(
                            div()
                                .w(px(KEYS_WIDTH))
                                .flex_none()
                                .text_color(Hsla::from(t.accent))
                                .child(row.keys),
                        )
                        .child(div().flex_1().child(row.text)),
                );
            }
        }
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .justify_center()
            .pt(px(TOP_OFFSET))
            .child(
                div()
                    .key_context("Shortcuts")
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(|this, event, _window, cx| this.on_key(event, cx)))
                    .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(ShortcutsEvent::Dismiss)))
                    .flex()
                    .flex_col()
                    .w(px(WIDTH))
                    .h(px(HEIGHT))
                    .bg(Hsla::from(t.surface))
                    .text_color(Hsla::from(t.text))
                    .border_1()
                    .border_color(Hsla::from(t.border))
                    .rounded_md()
                    .shadow_lg()
                    .child(
                        div()
                            .px_3()
                            .h(px(ROW_HEIGHT + 8.0))
                            .flex_none()
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(Hsla::from(t.border))
                            .child(query),
                    )
                    .child(
                        div()
                            .id("shortcuts-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(list),
                    ),
            )
    }
}
