//! Segmentwahl mit zwei oder mehr Feldern, etwa PRE und POST.

use gpui::{
    App, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement, Styled,
    Window, div, px,
};

use super::field_bg;
use crate::design::{FIELD_RADIUS, FONT_CHIP, SEGMENTED_H, SEGMENTED_W};
use crate::theme::Theme;

/// Wahl des Segments `index` bei `count` Segmenten und aktivem Segment `active`.
///
/// Liefert das neue aktive Segment, oder `None`, wenn es schon aktiv ist oder nicht
/// existiert.
pub fn select(active: usize, count: usize, index: usize) -> Option<usize> {
    (index < count && index != active).then_some(index)
}

/// Segmentwahl mit gleich breiten Feldern. Das aktive Feld füllt sich mit dem Akzent und
/// zeigt dunkle Schrift (Hintergrundfarbe des Themes). `on_select` bekommt den Index des
/// angeklickten, noch nicht aktiven Segments. Der Aufrufer hält die Wahl.
pub fn segmented(
    id: &'static str,
    labels: &[&'static str],
    active: usize,
    theme: &Theme,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    segmented_sized(id, labels, active, SEGMENTED_W, theme, on_select)
}

/// Wie [`segmented`], aber mit eigener Breite in Pixeln, etwa für mehr als zwei Felder.
pub fn segmented_sized(
    id: &'static str,
    labels: &[&'static str],
    active: usize,
    width: f32,
    theme: &Theme,
    on_select: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let count = labels.len();
    let on_select = std::rc::Rc::new(on_select);
    let mut row = div()
        .flex()
        .flex_none()
        .overflow_hidden()
        .w(px(width))
        .h(px(SEGMENTED_H))
        .rounded(px(FIELD_RADIUS))
        .border_1()
        .border_color(Hsla::from(theme.border))
        .bg(field_bg(theme));
    for (ix, label) in labels.iter().enumerate() {
        let is_active = ix == active;
        let on_select = on_select.clone();
        let segment = div()
            .id((id, ix))
            .flex()
            .flex_1()
            .items_center()
            .justify_center()
            .h_full()
            .cursor_pointer()
            .text_size(px(FONT_CHIP))
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                if let Some(new) = select(active, count, ix) {
                    on_select(new, window, cx);
                }
            });
        let segment = if is_active {
            segment
                .bg(Hsla::from(theme.accent))
                .text_color(Hsla::from(theme.background))
                .font_weight(FontWeight::SEMIBOLD)
        } else {
            segment
                .text_color(Hsla::from(theme.text))
                .font_weight(FontWeight::MEDIUM)
        };
        row = row.child(segment.child(*label));
    }
    row
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn selects_other_segment() {
        assert_eq!(select(1, 2, 0), Some(0));
        assert_eq!(select(0, 3, 2), Some(2));
    }

    #[test]
    fn same_segment_is_no_change() {
        assert_eq!(select(1, 2, 1), None);
    }

    #[test]
    fn out_of_range_is_ignored() {
        assert_eq!(select(0, 2, 2), None);
        assert_eq!(select(0, 0, 0), None);
    }
}
