//! Kleine Bausteine, die Titel- und Transportleiste gemeinsam nutzen.

use std::sync::Arc;

use gpui::{Div, FontFeatures, Hsla, IntoElement, Styled, div, px};

use crate::theme::Theme;

/// Dünne senkrechte Trennlinie der Leisten.
pub fn divider(theme: &Theme, height: f32) -> impl IntoElement + use<> {
    div()
        .flex_none()
        .w(px(1.0))
        .h(px(height))
        .bg(Hsla::from(theme.border_strong))
}

/// Dehnbarer Abstand: wird bis `max` Pixel breit, schrumpft bei knappem Platz bis auf
/// [`GAP_MIN`]. So passt die Leiste in kleinere Fenster als den Entwurf mit 1672 Pixeln.
pub fn gap(max: f32) -> Div {
    div().flex_1().min_w(px(GAP_MIN)).max_w(px(max))
}

/// Dehnbarer Abstand ohne Obergrenze, nimmt den Rest der Breite.
pub fn spacer() -> Div {
    div().flex_1().min_w(px(GAP_MIN))
}

/// Kleinster Abstand zwischen zwei Gruppen in Pixeln.
pub const GAP_MIN: f32 = 6.0;

/// Ziffern mit fester Breite, damit Zeit und Tempo beim Zählen nicht wandern.
pub fn tabular_nums() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}
