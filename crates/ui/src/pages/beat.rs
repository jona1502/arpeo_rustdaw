//! Beat Seite: hängt das Step Grid in den Hauptbereich.

use gpui::{Context, Entity, Hsla, IntoElement, ParentElement, Render, Styled, Window, div};

use crate::step_grid::StepGrid;
use crate::theme::Theme;

/// Die Beat Seite zeigt das Step Grid. Das Grid gehört der Shell, die Seite hält nur den Verweis.
pub struct BeatPage {
    grid: Entity<StepGrid>,
    theme: Theme,
}

impl BeatPage {
    /// Beat Seite über dem Step Grid der Shell.
    pub fn new(grid: Entity<StepGrid>, theme: Theme) -> Self {
        Self { grid, theme }
    }

    /// Wechselt das Theme der Seite. Das Step Grid bekommt sein Theme von der Shell.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }
}

impl Render for BeatPage {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(Hsla::from(self.theme.background))
            .child(self.grid.clone())
    }
}
