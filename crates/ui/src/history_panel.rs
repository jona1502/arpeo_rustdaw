//! Verlaufsliste im unteren Dock: dünne gpui Schicht über [`HistoryList`].
//!
//! Die Rechnung (Liste, Sprung, Tastenziel) steckt in `history.rs`. Hier stehen nur die Zeilen,
//! die Tastenzuordnung und die Verdrahtung mit der Shell, die den Sprung über ihr gewöhnliches
//! Undo und Redo ausführt.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, FocusHandle, Hsla, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, ScrollHandle, StatefulInteractiveElement, Styled, div, point, px,
};

use crate::design::{FONT_LABEL, FONT_SMALL};
use crate::history::{HistoryList, HistoryNav};
use crate::shell::Shell;
use crate::theme::Theme;

/// Höhe einer Zeile in logischen Pixeln.
const ROW_H: f32 = 24.0;

/// Obere Kante der Zeile `index` im Inhalt, mit der Kopfzeile "Älteste Schritte verworfen"
/// davor, falls es sie gibt.
pub fn row_top(index: usize, truncated: bool) -> f32 {
    (index + usize::from(truncated)) as f32 * ROW_H
}

/// Neue Scrollposition (Abstand des Inhalts vom oberen Rand, nicht negativ), bei der die Zeile
/// mit der oberen Kante `row_top` und der Höhe `row_h` ganz im Fenster der Höhe `view_h` liegt.
/// Liegt sie schon ganz darin, bleibt `scroll_top` unverändert, sonst wird so wenig wie möglich
/// bewegt.
pub fn scroll_top_for_row(row_top: f32, row_h: f32, view_h: f32, scroll_top: f32) -> f32 {
    if row_top < scroll_top {
        row_top
    } else if row_top + row_h > scroll_top + view_h {
        // Unterkante bündig, aber nie so weit, dass die Oberkante der Zeile hinausrutscht.
        (row_top + row_h - view_h).min(row_top).max(0.0)
    } else {
        scroll_top
    }
}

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

/// Scrollt die Liste so, dass die aktuelle Zeile sichtbar ist. Das Fenster misst der Handle vom
/// letzten Bild, im allerersten Bild ist es noch leer, dann bleibt alles stehen und die Antwort
/// ist `false`, der Aufrufer versucht es im nächsten Bild noch einmal.
pub fn reveal_current(list: &HistoryList, scroll: &ScrollHandle) -> bool {
    let view_h = f32::from(scroll.bounds().size.height);
    if view_h <= 0.0 {
        return false;
    }
    let offset = scroll.offset();
    let top = row_top(list.current, list.truncated);
    let new = scroll_top_for_row(top, ROW_H, view_h, -f32::from(offset.y));
    if (new + f32::from(offset.y)).abs() > f32::EPSILON {
        scroll.set_offset(point(offset.x, px(-new)));
    }
    true
}

/// Zeichnet die Verlaufsliste. Klick auf eine Zeile und die Tasten springen über
/// [`Shell::jump_to_history`].
pub fn history_panel(
    list: &HistoryList,
    t: Theme,
    focus: &FocusHandle,
    scroll: &ScrollHandle,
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
        .track_scroll(scroll)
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

    #[test]
    fn rows_stack_below_the_truncation_header() {
        assert_eq!(row_top(0, false), 0.0);
        assert_eq!(row_top(3, false), 3.0 * ROW_H);
        assert_eq!(row_top(0, true), ROW_H);
        assert_eq!(row_top(3, true), 4.0 * ROW_H);
    }

    #[test]
    fn a_visible_row_does_not_scroll() {
        assert_eq!(scroll_top_for_row(48.0, 24.0, 120.0, 0.0), 0.0);
        assert_eq!(scroll_top_for_row(100.0, 24.0, 120.0, 20.0), 20.0);
    }

    #[test]
    fn a_row_below_the_view_scrolls_up_to_the_bottom_edge() {
        // Zeile endet bei 304, Fenster 120 hoch: Oberkante des Fensters bei 184.
        assert_eq!(scroll_top_for_row(280.0, 24.0, 120.0, 0.0), 184.0);
    }

    #[test]
    fn a_row_above_the_view_scrolls_down_to_the_top_edge() {
        assert_eq!(scroll_top_for_row(48.0, 24.0, 120.0, 200.0), 48.0);
    }

    #[test]
    fn a_view_smaller_than_the_row_shows_the_row_top() {
        assert_eq!(scroll_top_for_row(100.0, 24.0, 10.0, 0.0), 100.0);
    }

    #[test]
    fn scroll_top_is_never_negative() {
        assert_eq!(scroll_top_for_row(0.0, 24.0, 120.0, 0.0), 0.0);
        assert!(scroll_top_for_row(5.0, 24.0, 20.0, 0.0) >= 0.0);
    }
}
