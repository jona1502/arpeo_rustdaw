//! Reiterzeile über der Velocity Spur. Die Logik, welcher Reiter wählbar ist, steht in
//! [`super::super::lanes`], hier liegen nur die Elemente mit Hinweis und Klick.

use gpui::prelude::FluentBuilder;
use gpui::{
    AppContext, Context, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use super::super::lanes::LaneTab;
use super::PianoRollView;
use crate::design::FONT_SMALL;
use crate::theme::Theme;

/// Höhe der Kopfleiste, die Reiterzeile liegt um so viel tiefer als das Raster der Fläche.
const HEADER_H: f32 = 26.0;

/// Hinweis an einem gedämpften Reiter.
struct LaneTip(&'static str, Theme);

impl Render for LaneTip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.1;
        div()
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(Hsla::from(t.border))
            .bg(Hsla::from(t.surface))
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(t.text))
            .child(self.0)
    }
}

impl PianoRollView {
    /// Die Reiter über der Velocity Spur, `None` ohne offenen Clip oder solange die Fläche
    /// unbekannt ist.
    pub(super) fn lane_tabs(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        self.open.as_ref()?;
        let layout = self.layout()?;
        let tabs_h = layout.lane_top - layout.grid_h;
        if tabs_h < 1.0 {
            return None;
        }
        let t = self.theme;
        let mut row = div()
            .absolute()
            .top(px(HEADER_H + layout.grid_h))
            .left_0()
            .right_0()
            .h(px(tabs_h))
            .flex()
            .flex_row()
            .items_end()
            .gap(px(14.0))
            .px(px(10.0))
            .overflow_hidden()
            .occlude()
            .text_size(px(FONT_SMALL))
            .on_mouse_down(MouseButton::Left, |_: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
            });
        for tab in LaneTab::ALL {
            let active = tab == self.lane_tab;
            let color = if !tab.enabled() {
                t.text_dim
            } else if active {
                t.text
            } else {
                t.text_muted
            };
            let item = div()
                .id(SharedString::from(format!("lane-tab-{}", tab.label())))
                .flex()
                .items_center()
                .h_full()
                .px(px(2.0))
                .border_b_2()
                .border_color(Hsla::from(if active { t.accent } else { t.panel }))
                .text_color(Hsla::from(color))
                .child(tab.label())
                .when(tab.enabled(), |d| {
                    d.cursor_pointer().on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            this.lane_tab = tab;
                            cx.stop_propagation();
                            cx.notify();
                        }),
                    )
                })
                .when_some(tab.tooltip(), |d, tip| {
                    d.tooltip(move |_, cx| cx.new(|_| LaneTip(tip, t)).into())
                });
            row = row.child(item);
        }
        Some(row)
    }
}
