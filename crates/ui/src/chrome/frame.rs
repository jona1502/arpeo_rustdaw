//! Fensterrahmen bei eigener Dekoration: Randgriffe zum Ändern der Größe und eine dünne Linie.
//!
//! Ohne Systemdekoration übernimmt niemand das Ziehen am Rand, das Fenster ließe sich nicht
//! mehr vergrößern. Die Griffe rufen `start_window_resize`, den Rest erledigt der Compositor.

use gpui::{
    AnyElement, Context, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ResizeEdge, Styled, Window, div, px,
};

use super::titlebar::client_decorated;
use crate::design::RESIZE_EDGE;
use crate::shell::Shell;
use crate::theme::Theme;

/// Griffe an allen vier Rändern und Ecken plus eine Randlinie. Leer, wenn das Fenster nicht
/// selbst dekoriert ist oder maximiert oder im Vollbild läuft.
pub fn overlay(window: &Window, theme: &Theme, cx: &mut Context<Shell>) -> Vec<AnyElement> {
    if !client_decorated(window) || window.is_maximized() || window.is_fullscreen() {
        return Vec::new();
    }
    let e = RESIZE_EDGE;
    let c = RESIZE_EDGE * 2.0;
    let handle = |edge: ResizeEdge, cx: &mut Context<Shell>| {
        div().absolute().on_mouse_down(
            MouseButton::Left,
            cx.listener(move |_shell, _: &MouseDownEvent, window, _cx| {
                window.start_window_resize(edge);
            }),
        )
    };
    let mut out: Vec<AnyElement> = Vec::new();
    out.push(
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .border_1()
            .border_color(Hsla::from(theme.border_strong))
            .into_any_element(),
    );
    out.extend([
        handle(ResizeEdge::Top, cx)
            .top_0()
            .left(px(c))
            .right(px(c))
            .h(px(e))
            .cursor_ns_resize()
            .into_any_element(),
        handle(ResizeEdge::Bottom, cx)
            .bottom_0()
            .left(px(c))
            .right(px(c))
            .h(px(e))
            .cursor_ns_resize()
            .into_any_element(),
        handle(ResizeEdge::Left, cx)
            .left_0()
            .top(px(c))
            .bottom(px(c))
            .w(px(e))
            .cursor_ew_resize()
            .into_any_element(),
        handle(ResizeEdge::Right, cx)
            .right_0()
            .top(px(c))
            .bottom(px(c))
            .w(px(e))
            .cursor_ew_resize()
            .into_any_element(),
        handle(ResizeEdge::TopLeft, cx)
            .top_0()
            .left_0()
            .size(px(c))
            .cursor_nwse_resize()
            .into_any_element(),
        handle(ResizeEdge::TopRight, cx)
            .top_0()
            .right_0()
            .size(px(c))
            .cursor_nesw_resize()
            .into_any_element(),
        handle(ResizeEdge::BottomLeft, cx)
            .bottom_0()
            .left_0()
            .size(px(c))
            .cursor_nesw_resize()
            .into_any_element(),
        handle(ResizeEdge::BottomRight, cx)
            .bottom_0()
            .right_0()
            .size(px(c))
            .cursor_nwse_resize()
            .into_any_element(),
    ]);
    out
}
