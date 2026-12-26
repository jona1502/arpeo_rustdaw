//! Titelzeile der Velocity Spur: links ihr Name, rechts die Note unter dem Zeiger und der Hinweis
//! des Tastaturklaviers.

use gpui::{
    Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement,
    SharedString, Styled, div, px,
};

use super::super::look::hover_text;
use super::super::ruler::RULER_H;
use super::PianoRollView;
use super::header::HEADER_H;
use crate::design::FONT_SMALL;

impl PianoRollView {
    /// Die Zeile über der Velocity Spur, `None` ohne offenen Clip oder solange die Fläche
    /// unbekannt ist.
    pub(super) fn lane_title(&self) -> Option<impl IntoElement + use<>> {
        self.open.as_ref()?;
        let layout = self.layout()?;
        let row_h = layout.lane_top - layout.grid_h;
        if row_h < 1.0 {
            return None;
        }
        let t = self.theme;
        let row = div()
            .absolute()
            .top(px(HEADER_H + RULER_H + layout.grid_h))
            .left_0()
            .right_0()
            .h(px(row_h))
            .flex()
            .flex_row()
            .items_center()
            .gap(px(14.0))
            .px(px(10.0))
            .overflow_hidden()
            .occlude()
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(t.text_muted))
            .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
            })
            .child("Velocity")
            .child(div().flex_1())
            .children(self.typing_hint().map(SharedString::from))
            .children(self.hover_text().map(SharedString::from));
        Some(row)
    }

    /// Name und Velocity der Note unter dem Zeiger, `None` ohne Note.
    fn hover_text(&self) -> Option<String> {
        let note = self.open.as_ref()?.notes.get(self.hover_note?)?;
        Some(hover_text(note))
    }
}
