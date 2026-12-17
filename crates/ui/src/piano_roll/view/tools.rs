//! Werkzeuge der Piano Roll in der Ansicht: Dialog (Quantisieren, Humanisieren, Velocity,
//! Legato, Arpeggio, Strum) und das Kontextmenü der Velocity Spur. Die Logik steht in [`super::super::tools`],
//! hier ist nur die Verdrahtung mit Maus, Tastatur und Zeichnen.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Pixels, Point, SharedString, Styled, anchored, deferred, div, px,
};

use super::super::tools::dialog::ToolKind;
use super::super::tools::strum::SongTime;
use super::PianoRollView;
use crate::design::{FIELD_RADIUS, FONT_SMALL};

/// Breite des Dialogs.
const DIALOG_W: f32 = 300.0;
/// Höhe einer Zeile im Dialog und im Menü.
const ROW_H: f32 = 26.0;
/// Abstand des Dialogs von der Kopfleiste und vom rechten Rand.
const DIALOG_GAP: f32 = 8.0;
/// Höhe der Kopfleiste, der Dialog beginnt darunter.
const HEADER_H: f32 = 26.0;

/// Einträge des Kontextmenüs der Velocity Spur.
const LANE_MENU: [(&str, ToolKind); 4] = [
    ("Velocity skalieren…", ToolKind::VelocityScale),
    ("Velocity fest setzen…", ToolKind::VelocitySet),
    ("Crescendo…", ToolKind::Crescendo),
    ("Decrescendo…", ToolKind::Decrescendo),
];

impl PianoRollView {
    /// Öffnet den Dialog `kind`. Ohne offenen Clip tut es nichts. Der Dialog schließt das
    /// Kontextmenü und ersetzt einen anderen offenen Dialog.
    pub(super) fn open_tool(&mut self, kind: ToolKind, cx: &mut Context<Self>) {
        if self.open.is_none() {
            return;
        }
        self.tools.adopt_grid(self.grid.snap);
        self.tool_open = Some(kind);
        self.lane_menu = None;
        cx.notify();
    }

    /// Schließt Dialog und Menü. `true`, wenn eines offen war.
    pub(super) fn close_tool(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.tool_open.take().is_some() || self.lane_menu.take().is_some();
        if was {
            cx.notify();
        }
        was
    }

    /// Wendet den offenen Dialog an: ein Undo Schritt, danach schließt er.
    pub(super) fn apply_tool(&mut self, cx: &mut Context<Self>) {
        let (Some(kind), Some(open)) = (self.tool_open.take(), self.open.as_ref()) else {
            return;
        };
        let before = open.notes.clone();
        let time = SongTime {
            clip_start: open.start,
            tempo: &self.tempo,
        };
        let result = self.tools.apply_timed(
            kind,
            &before,
            &self.selected,
            self.grid.meter,
            open.length,
            time,
        );
        if let Some((edited, label)) = result {
            self.commit(before, edited.notes, edited.selected, label, cx);
        }
        cx.notify();
    }

    /// Rechtsklick: in der Velocity Spur öffnet er das Kontextmenü, sonst schließt er es.
    pub(super) fn on_right_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.sync();
        let in_lane = self.layout().is_some_and(|layout| {
            let (x, y) = self.local(event.position);
            x >= super::super::geometry::KEYS_W && y >= layout.lane_top
        });
        self.lane_menu = (in_lane && self.open.is_some()).then_some(event.position);
        cx.notify();
    }

    /// Der Dialog als schwebendes Feld oben rechts, `None` solange keiner offen ist.
    pub(super) fn tool_dialog(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let kind = self.tool_open?;
        let t = self.theme;
        let rows = self.tools.rows(kind, !self.selected.is_empty());
        let mut panel = panel_frame(self)
            .absolute()
            .top(px(HEADER_H + DIALOG_GAP))
            .right(px(DIALOG_GAP))
            .w(px(DIALOG_W))
            .child(
                div()
                    .px(px(12.0))
                    .py(px(4.0))
                    .text_color(Hsla::from(t.text_muted))
                    .child(SharedString::from(kind.title())),
            );
        for (row, entry) in rows.into_iter().enumerate() {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(ROW_H))
                    .px(px(12.0))
                    .gap(px(6.0))
                    .child(div().flex_1().child(SharedString::from(entry.label)))
                    .child(self.adjust_button("−", kind, row, -1, cx))
                    .child(
                        div()
                            .w(px(96.0))
                            .flex()
                            .justify_center()
                            .child(SharedString::from(entry.value)),
                    )
                    .child(self.adjust_button("+", kind, row, 1, cx)),
            );
        }
        let buttons = div()
            .flex()
            .flex_row()
            .justify_end()
            .gap(px(6.0))
            .px(px(12.0))
            .pt(px(6.0))
            .child(self.text_button("Abbrechen", false, cx, |this, cx| {
                this.close_tool(cx);
            }))
            .child(self.text_button("Anwenden", true, cx, Self::apply_tool));
        Some(
            panel.child(buttons).child(
                div()
                    .px(px(12.0))
                    .pt(px(4.0))
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child("Umschalt beim Klick: grobe Schritte. Enter wendet an, Esc schließt."),
            ),
        )
    }

    /// Das Kontextmenü der Velocity Spur, `None` solange es zu ist. Es hängt mit der
    /// Unterkante am Klickpunkt, weil die Spur unten im Fenster liegt.
    pub(super) fn lane_menu_view(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let at: Point<Pixels> = self.lane_menu?;
        let mut panel = panel_frame(self).min_w(px(190.0));
        for (label, kind) in LANE_MENU {
            panel = panel.child(
                div()
                    .flex()
                    .items_center()
                    .h(px(ROW_H))
                    .px(px(12.0))
                    .mx(px(4.0))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(|s| s.bg(Hsla::from(self.theme.control)))
                    .child(SharedString::from(label))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            this.open_tool(kind, cx);
                            cx.stop_propagation();
                        }),
                    ),
            );
        }
        Some(
            deferred(
                anchored()
                    .position(at)
                    .anchor(gpui::Anchor::BottomLeft)
                    .snap_to_window_with_margin(px(8.0))
                    .child(panel),
            )
            .with_priority(2),
        )
    }

    /// "−" oder "+" einer Dialogzeile.
    fn adjust_button(
        &self,
        text: &'static str,
        kind: ToolKind,
        row: usize,
        dir: i32,
        cx: &Context<Self>,
    ) -> impl IntoElement + use<> {
        let t = self.theme;
        div()
            .flex()
            .items_center()
            .justify_center()
            .size(px(ROW_H - 4.0))
            .rounded(px(4.0))
            .bg(Hsla::from(t.control))
            .border_1()
            .border_color(Hsla::from(t.border))
            .cursor_pointer()
            .child(text)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.tools.adjust(kind, row, dir, event.modifiers.shift);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }

    /// Textknopf des Dialogs, `primary` färbt ihn zum Akzent hin.
    fn text_button(
        &self,
        text: &'static str,
        primary: bool,
        cx: &Context<Self>,
        action: fn(&mut Self, &mut Context<Self>),
    ) -> impl IntoElement + use<> {
        let t = self.theme;
        let bg = if primary {
            t.control.mix(t.accent, 45)
        } else {
            t.control
        };
        div()
            .flex()
            .items_center()
            .px(px(10.0))
            .h(px(ROW_H - 4.0))
            .rounded(px(4.0))
            .bg(Hsla::from(bg))
            .border_1()
            .border_color(Hsla::from(t.border))
            .cursor_pointer()
            .when(primary, |d| d.text_color(Hsla::from(t.text)))
            .child(text)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    action(this, cx);
                    cx.stop_propagation();
                }),
            )
    }
}

/// Rahmen für Dialog und Menü, wie die Popups der Transportleiste.
fn panel_frame(view: &PianoRollView) -> Div {
    let t = view.theme;
    div()
        .flex()
        .flex_col()
        .py(px(6.0))
        .rounded(px(FIELD_RADIUS))
        .bg(Hsla::from(t.panel))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .shadow_lg()
        .occlude()
        .text_size(px(FONT_SMALL + 2.0))
        .text_color(Hsla::from(t.text))
}
