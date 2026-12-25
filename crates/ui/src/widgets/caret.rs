//! Die Schreibmarke der Textfelder: ein gezeichneter Strich in Farbe und Größe des Textes.
//!
//! Kein Zeichen, denn die Schrift Inter hat keinen passenden Strich.

use gpui::{
    App, Div, InteractiveElement, IntoElement, ParentElement, RenderOnce, SharedString, Styled,
    Window, div, px,
};

/// Breite des Strichs in Pixeln.
const WIDTH: f32 = 1.5;
/// Höhe im Verhältnis zur Schriftgröße.
const HEIGHT: f32 = 1.2;

/// Der Strich. Farbe und Schriftgröße nimmt er vom Element, in dem er steht.
#[derive(IntoElement)]
pub struct Caret;

impl RenderOnce for Caret {
    fn render(self, window: &mut Window, _: &mut App) -> impl IntoElement {
        let style = window.text_style();
        let size = style.font_size.to_pixels(window.rem_size());
        div()
            .debug_selector(|| "caret".into())
            .flex_none()
            .w(px(WIDTH))
            .h(size * HEIGHT)
            .bg(style.color)
    }
}

/// Eingegebener Text mit der Schreibmarke dahinter, in einer Zeile.
pub fn typed(text: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .whitespace_nowrap()
        .child(text.into())
        .child(Caret)
}
