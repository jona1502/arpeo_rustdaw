//! Fensterrahmen mit Leiste, Seitenleiste, Hauptbereich und Statusleiste.

use gpui::{Context, Hsla, IntoElement, ParentElement, Render, Styled, Window, div, px};

use crate::layout::{SIDEBAR_WIDTH, STATUS_BAR_HEIGHT, TOP_BAR_HEIGHT};
use crate::theme::Theme;

/// Wurzelansicht des Fensters. Leere Platzhalter, keine Interaktion.
pub struct Shell {
    theme: Theme,
}

impl Shell {
    /// Erzeugt die Shell mit dem dunklen Theme.
    pub fn new() -> Self {
        Self {
            theme: Theme::dark(),
        }
    }
}

impl Default for Shell {
    fn default() -> Self {
        Self::new()
    }
}

impl Render for Shell {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let bar = |label: &'static str| div().flex().flex_none().items_center().px_3().child(label);
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(Hsla::from(t.background))
            .text_color(Hsla::from(t.text))
            .child(
                bar("rustdaw")
                    .h(px(TOP_BAR_HEIGHT))
                    .w_full()
                    .bg(Hsla::from(t.surface))
                    .border_b_1()
                    .border_color(Hsla::from(t.border)),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(
                        div()
                            .w(px(SIDEBAR_WIDTH))
                            .h_full()
                            .flex_none()
                            .bg(Hsla::from(t.surface))
                            .border_r_1()
                            .border_color(Hsla::from(t.border))
                            .p_3()
                            .child("Browser"),
                    )
                    .child(
                        div()
                            .flex_1()
                            .h_full()
                            .bg(Hsla::from(t.background))
                            .p_3()
                            .child("Arrangement"),
                    ),
            )
            .child(
                bar(concat!("rustdaw ", env!("CARGO_PKG_VERSION")))
                    .h(px(STATUS_BAR_HEIGHT))
                    .w_full()
                    .bg(Hsla::from(t.surface))
                    .border_t_1()
                    .border_color(Hsla::from(t.border))
                    .text_xs()
                    .text_color(Hsla::from(t.text_muted)),
            )
    }
}
