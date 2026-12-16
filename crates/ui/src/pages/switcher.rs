//! Umschalter mit den Segmenten SONG und BEAT für die obere Leiste.

use gpui::{
    Context, Div, Hsla, InteractiveElement, IntoElement, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, div, px,
};

use super::Page;
use crate::shell::Shell;
use crate::theme::Theme;

/// Zeichnet die Segmente. Das aktive Segment trägt die Akzentfarbe, ein Klick auf ein Segment
/// wählt die Seite in der Shell.
pub fn view(active: Page, theme: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let t = *theme;
    let segments = Page::ALL.map(|page| {
        let selected = page == active;
        let segment = div()
            .id(page.label())
            .flex()
            .items_center()
            .justify_center()
            .px_4()
            .h_full()
            .rounded_sm()
            .text_sm()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .cursor_pointer()
            .child(page.label());
        let segment: Stateful<Div> = if selected {
            segment
                .bg(Hsla::from(t.accent))
                .text_color(Hsla::from(t.background))
        } else {
            segment
                .text_color(Hsla::from(t.text_muted))
                .hover(|s| s.bg(Hsla::from(t.border)).text_color(Hsla::from(t.text)))
        };
        segment.on_click(cx.listener(move |shell, _, _window, cx| shell.set_page(page, cx)))
    });
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .p_1()
        .h(px(32.0))
        .rounded_md()
        .bg(Hsla::from(t.background))
        .border_1()
        .border_color(Hsla::from(t.border))
        .children(segments)
}
