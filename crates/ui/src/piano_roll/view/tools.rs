//! Werkzeuge der Piano Roll in der Ansicht: Dialog (Quantisieren, Humanisieren, Velocity,
//! Legato, Arpeggio, Strum, Zerteilen) und die Kontextmenüs der Noten und der Velocity Spur. Die Logik steht in [`super::super::tools`],
//! hier ist nur die Verdrahtung mit Maus, Tastatur und Zeichnen.

use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, Context, Div, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, SharedString, Styled, anchored, deferred, div, px,
};
use rustdaw_model::Tick;

use super::super::geometry::{KEYS_W, edge_zone_ticks, y_to_pitch};
use super::super::notes::hit_test;
use super::super::tools::dialog::ToolKind;
use super::super::tools::split::{PARTS, split};
use super::super::tools::strum::SongTime;
use super::header::HEADER_H;
use super::{NotesEdit, PianoRollView};
use crate::design::{FIELD_RADIUS, FONT_SMALL};

/// Breite des Dialogs.
const DIALOG_W: f32 = 300.0;
/// Höhe einer Zeile im Dialog und im Menü.
const ROW_H: f32 = 26.0;
/// Abstand des Dialogs von der Kopfleiste und vom rechten Rand.
const DIALOG_GAP: f32 = 8.0;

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
    pub fn open_tool(&mut self, kind: ToolKind, cx: &mut Context<Self>) {
        if self.open.is_none() {
            return;
        }
        self.tools.adopt_grid(self.grid.snap);
        self.tool_open = Some(kind);
        self.close_menus();
        cx.notify();
    }

    /// Schließt Dialog und Menü. `true`, wenn eines offen war.
    pub(super) fn close_tool(&mut self, cx: &mut Context<Self>) -> bool {
        let was = self.tool_open.is_some() || self.menu_open();
        self.tool_open = None;
        self.close_menus();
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

    /// Ob eines der Kontextmenüs offen ist.
    pub(super) fn menu_open(&self) -> bool {
        self.lane_menu.is_some() || self.note_menu.is_some()
    }

    /// Schließt die Kontextmenüs.
    pub(super) fn close_menus(&mut self) {
        self.lane_menu = None;
        self.note_menu = None;
    }

    /// Schneidet die gewählten Noten in `parts` gleiche Teile, ein Undo Schritt.
    pub(super) fn split_selected(&mut self, parts: u8, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref().filter(|_| self.drag.is_none()) else {
            return;
        };
        let before = open.notes.clone();
        let out = split(&before, &self.selected, parts);
        self.commit(before, out.notes, out.selected, NotesEdit::SPLIT, cx);
    }

    /// Rechtsklick: in der Velocity Spur und auf einer Note öffnet er deren Kontextmenü, sonst
    /// schließt er es. Eine nicht gewählte Note wird dabei die Auswahl.
    pub(super) fn on_right_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.sync();
        self.close_menus();
        cx.notify();
        let (x, y) = self.local(event.position);
        let (Some(layout), Some(open)) = (self.layout(), self.open.as_ref()) else {
            return;
        };
        if x < KEYS_W {
            return;
        }
        if y >= layout.lane_top {
            self.lane_menu = Some(event.position);
            return;
        }
        let tick = Tick(self.viewport.x_to_tick_f64(f64::from(x - KEYS_W)).max(0.0) as u64);
        let hit = (0.0..layout.grid_h)
            .contains(&y)
            .then(|| y_to_pitch(y, self.row_h, self.scroll_y))
            .flatten()
            .and_then(|p| hit_test(&open.notes, tick, p, edge_zone_ticks(&self.viewport)));
        if let Some(hit) = hit.filter(|_| self.drag.is_none()) {
            if !self.selected.contains(&hit.index) {
                self.selected = vec![hit.index];
            }
            self.note_menu = Some(event.position);
        }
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

    /// Das offene Kontextmenü, `None` solange keines offen ist. Das der Velocity Spur hängt mit
    /// der Unterkante am Klickpunkt, weil die Spur unten im Fenster liegt.
    pub(super) fn menu_view(&self, cx: &Context<Self>) -> Option<impl IntoElement + use<>> {
        let mut panel = panel_frame(self).min_w(px(190.0));
        let (at, corner) = if let Some(at) = self.lane_menu {
            for (label, kind) in LANE_MENU {
                panel = panel.child(self.menu_row(label.into(), None, cx, move |this, cx| {
                    this.open_tool(kind, cx);
                }));
            }
            (at, Anchor::BottomLeft)
        } else {
            for parts in PARTS {
                panel = panel.child(self.menu_row(
                    format!("In {parts} Teile schneiden").into(),
                    Some(format!("Alt+{parts}").into()),
                    cx,
                    move |this, cx| {
                        this.close_menus();
                        this.split_selected(parts, cx);
                    },
                ));
            }
            (self.note_menu?, Anchor::TopLeft)
        };
        Some(
            deferred(
                anchored()
                    .position(at)
                    .anchor(corner)
                    .snap_to_window_with_margin(px(8.0))
                    .child(panel),
            )
            .with_priority(2),
        )
    }

    /// Eine Zeile der Kontextmenüs, rechts ihr Kürzel.
    fn menu_row<F: Fn(&mut Self, &mut Context<Self>) + 'static>(
        &self,
        label: SharedString,
        keys: Option<SharedString>,
        cx: &Context<Self>,
        action: F,
    ) -> impl IntoElement + use<F> {
        let t = self.theme;
        div()
            .flex()
            .items_center()
            .gap(px(16.0))
            .h(px(ROW_H))
            .px(px(12.0))
            .mx(px(4.0))
            .rounded(px(4.0))
            .cursor_pointer()
            .hover(|s| s.bg(Hsla::from(t.control)))
            .child(div().flex_1().child(label))
            .when_some(keys, |d, keys| {
                d.child(div().text_color(Hsla::from(t.text_muted)).child(keys))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    action(this, cx);
                    cx.stop_propagation();
                    cx.notify();
                }),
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
