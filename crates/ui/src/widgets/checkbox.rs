//! Checkbox mit Beschriftung.

use gpui::{
    App, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, ParentElement,
    SharedString, Styled, Window, div, px,
};

use crate::design::{CHECKBOX, FONT_CHIP};
use crate::theme::Theme;

/// Kästchen mit Beschriftung, etwa "Mute". Ein Klick auf Kästchen oder Text ruft `on_toggle`
/// mit dem neuen Zustand. Der Aufrufer hält den Zustand und zeichnet neu.
pub fn checkbox(
    id: &'static str,
    label: impl Into<SharedString>,
    checked: bool,
    theme: &Theme,
    on_toggle: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let mut boxed = div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(CHECKBOX))
        .rounded(px(3.0))
        .border(px(1.5))
        .border_color(Hsla::from(theme.text_dim));
    if checked {
        boxed = boxed.child(
            div()
                .size(px(CHECKBOX - 7.0))
                .rounded(px(2.0))
                .bg(Hsla::from(theme.accent)),
        );
    }
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(7.0))
        .cursor_pointer()
        .on_mouse_down(MouseButton::Left, move |_, window, cx| {
            on_toggle(!checked, window, cx)
        })
        .child(boxed)
        .child(
            div()
                .text_size(px(FONT_CHIP))
                .font_weight(FontWeight::MEDIUM)
                .text_color(Hsla::from(theme.text))
                .child(label.into()),
        )
}
