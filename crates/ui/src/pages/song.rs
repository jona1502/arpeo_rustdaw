//! Song Seite: vorerst eine leere Fläche mit Hinweis, der Inhalt kommt mit späteren Aufgaben.

use gpui::{Context, Hsla, IntoElement, ParentElement, Render, Styled, Window, div};

use crate::theme::Theme;

/// Platzhalter der Song Seite.
pub struct SongPage {
    theme: Theme,
}

impl SongPage {
    /// Leere Song Seite im gegebenen Theme.
    pub fn new(theme: Theme) -> Self {
        Self { theme }
    }

    /// Wechselt das Theme und zeichnet neu.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }
}

impl Render for SongPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .flex()
            .items_center()
            .justify_center()
            .size_full()
            .bg(Hsla::from(t.background))
            .text_sm()
            .text_color(Hsla::from(t.text_muted))
            .child("Song Seite: Arrangement folgt")
    }
}
