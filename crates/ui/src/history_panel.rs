//! Verlaufsliste im unteren Dock: dünne gpui Schicht über [`HistoryList`].
//!
//! Die Rechnung (Liste, Sprung, Tastenziel) steckt in `history.rs`. Hier stehen nur die Zeilen,
//! die Tastenzuordnung und die Verdrahtung mit der Shell, die den Sprung über ihr gewöhnliches
//! Undo und Redo ausführt.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, FocusHandle, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, StatefulInteractiveElement, Styled, div, px,
};

use crate::design::{FONT_LABEL, FONT_SMALL};
use crate::history::{HistoryList, HistoryNav};
use crate::shell::Shell;
use crate::theme::Theme;

/// Höhe einer Zeile in logischen Pixeln.
const ROW_H: f32 = 24.0;

/// Taste des Panels als Bewegung in der Liste, `None` für alle anderen Tasten.
pub fn nav_for_key(key: &str) -> Option<HistoryNav> {
    match key {
        "up" => Some(HistoryNav::Up),
        "down" => Some(HistoryNav::Down),
        "home" => Some(HistoryNav::Home),
        "end" => Some(HistoryNav::End),
        _ => None,
    }
}

/// Zeichnet die Verlaufsliste. Klick auf eine Zeile und die Tasten springen über
/// [`Shell::jump_to_history`].
pub fn history_panel(
    list: &HistoryList,
    t: Theme,
    focus: &FocusHandle,
    cx: &mut Context<Shell>,
) -> impl IntoElement {
    let mut rows = div().flex().flex_col().w_full();
    if list.truncated {
        rows = rows.child(
            div()
                .px_3()
                .h(px(ROW_H))
                .flex()
                .items_center()
                .text_size(px(FONT_SMALL))
                .text_color(Hsla::from(t.text_dim))
                .child("Älteste Schritte verworfen"),
        );
    }
    for (index, label) in list.labels.iter().enumerate() {
        let current = index == list.current;
        let future = index > list.current;
        let color = if current {
            t.on_accent
        } else if future {
            t.text_dim
        } else {
            t.text
        };
        rows = rows.child(
            div()
                .id(("history-row", index))
                .flex()
                .items_center()
                .h(px(ROW_H))
                .px_3()
                .cursor_pointer()
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(color))
                .when(current, |d| d.bg(Hsla::from(t.accent)))
                .when(!current, |d| d.hover(|h| h.bg(Hsla::from(t.control))))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _, window, cx| {
                        window.focus(&shell.history_focus(), cx);
                        shell.jump_to_history(index, cx);
                    }),
                )
                .child(label.clone()),
        );
    }
    div()
        .id("bottom-history")
        .key_context("History")
        .track_focus(focus)
        .size_full()
        .overflow_y_scroll()
        .on_key_down(cx.listener(|shell, event: &KeyDownEvent, _window, cx| {
            let Some(nav) = nav_for_key(&event.keystroke.key) else {
                return;
            };
            shell.navigate_history(nav, cx);
            cx.stop_propagation();
        }))
        .child(rows)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arrow_home_and_end_keys_map_to_moves() {
        assert_eq!(nav_for_key("up"), Some(HistoryNav::Up));
        assert_eq!(nav_for_key("down"), Some(HistoryNav::Down));
        assert_eq!(nav_for_key("home"), Some(HistoryNav::Home));
        assert_eq!(nav_for_key("end"), Some(HistoryNav::End));
    }

    #[test]
    fn other_keys_are_not_handled() {
        for key in ["left", "enter", "a", "pageup", "escape"] {
            assert_eq!(nav_for_key(key), None, "{key}");
        }
    }
}
