//! Schalter der Ansicht über der Spurliste und die Seitenleiste mit Inserts und Sends einer Spur.
//!
//! Die Logik steht ohne gpui in [`crate::song::track_view`], die Plätze zeichnen die Bausteine
//! aus [`crate::song::slot_widgets`]. Hier steht auch, wie die Song Seite deren Klicks umsetzt
//! ([`SlotHost`]): mit denselben Menüs, Fenstern und Edits wie die Spalten der Spurliste.

use gpui::{
    AnyElement, Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Pixels, Point, StatefulInteractiveElement, Styled, Window, div,
    prelude::FluentBuilder, px,
};
use rustdaw_model::TrackId;

use crate::assets::{Icon, icon};
use crate::design::{
    CHIP_RADIUS, FONT_CHIP, FONT_LABEL, FONT_SMALL, ICON_S, RULER_H, TRACK_SWATCH,
};
use crate::fxdrop::{FxDrag, FxTarget};
use crate::pages::song::SongEvent;
use crate::pages::song::SongPage;
use crate::song::inserts::{self, ChipAction};
use crate::song::send_overlay::SendUi;
use crate::song::sends::Rect;
use crate::song::slot_widgets::{self, SlotHost};
use crate::song::track_list::rgb_hsla;
use crate::song::track_view::{SIDEBAR_W, TrackView, TrackViewMode, insert_rows, send_rows};
use crate::theme::Theme;
use crate::widgets::segmented::segmented_sized;

/// Höhe einer Reihe der Schalter über der Spurliste.
const CONTROL_ROW_H: f32 = 22.0;
/// Innenabstand der Schalter vom Rand der Spurliste.
const CONTROL_PAD: f32 = 8.0;
/// Breiteste Segmentwahl "Spalten | Seitenleiste".
const MODE_MAX_W: f32 = 180.0;
/// Innenabstand der Seitenleiste.
const SIDEBAR_PAD: f32 = 10.0;

impl SlotHost for SongPage {
    fn drop_fx(&mut self, target: FxTarget, drag: &FxDrag, ctrl: bool, cx: &mut Context<Self>) {
        cx.emit(SongEvent::FxDrop {
            target,
            drag: drag.clone(),
            ctrl,
        });
    }

    fn open_insert_effect(
        &mut self,
        track: TrackId,
        slot: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_effect(track, slot, cx);
    }

    fn open_insert_menu_at(
        &mut self,
        track: TrackId,
        slot: usize,
        at: Point<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_insert_menu(track, slot, at, cx);
    }

    fn insert_slot_action(
        &mut self,
        track: TrackId,
        slot: usize,
        action: ChipAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(edit) = inserts::action_edit(&self.project, track, slot, action) {
            self.close_insert_menu(cx);
            self.apply_insert(edit, cx);
        }
    }

    fn open_send_window(
        &mut self,
        track: TrackId,
        slot: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_send_popup(track, slot, window, cx);
    }

    fn open_send_menu_at(
        &mut self,
        track: TrackId,
        slot: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = Rect {
            x: f32::from(at.x),
            y: f32::from(at.y),
            w: 0.0,
            h: 0.0,
        };
        self.open_send_chip_menu(track, slot, at, window, cx);
    }

    fn open_send_add(
        &mut self,
        track: TrackId,
        slot: usize,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let at = Rect {
            x: f32::from(at.x),
            y: f32::from(at.y),
            w: 0.0,
            h: 0.0,
        };
        self.open_send_menu(track, slot, at, window, cx);
    }

    fn remove_send(&mut self, track: TrackId, slot: usize, cx: &mut Context<Self>) {
        self.remove_send_slot(track, slot, cx);
    }
}

/// Ein Schalter "Inserts" oder "Sends": im Akzent, solange die Spalte sichtbar ist, gedämpft
/// und ohne Wirkung in der Seitenleiste.
fn column_toggle(
    id: &'static str,
    label: &'static str,
    on: bool,
    enabled: bool,
    t: &Theme,
    cx: &mut Context<SongPage>,
    toggle: fn(&mut SongPage, &mut Context<SongPage>),
) -> impl IntoElement {
    let t = *t;
    let color = match (enabled, on) {
        (false, _) => t.text_dim,
        (true, true) => t.accent,
        (true, false) => t.text_muted,
    };
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(5.0))
        .h(px(CONTROL_ROW_H))
        .px(px(6.0))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(if enabled && on { t.accent } else { t.border }))
        .text_size(px(FONT_CHIP))
        .text_color(Hsla::from(color))
        .child(
            div()
                .size(px(7.0))
                .rounded_full()
                .border_1()
                .border_color(Hsla::from(color))
                .when(on, |d| d.bg(Hsla::from(color))),
        )
        .child(label)
        .when(enabled, |d| {
            d.cursor_pointer()
                .hover(move |s| s.bg(Hsla::from(t.control)))
                .on_click(cx.listener(move |page, _, _, cx| toggle(page, cx)))
        })
}

/// Der Streifen über der Kopfzeile ohne Schalter, für die Beat Seite.
pub fn empty_controls(t: &Theme) -> Div {
    div()
        .flex_none()
        .h(px(RULER_H))
        .bg(Hsla::from(t.ruler))
        .border_b_1()
        .border_color(Hsla::from(t.border))
}

/// Die Schalter im Streifen über der Kopfzeile der Spurliste (neben dem Lineal): oben
/// "Inserts" und "Sends", darunter "Spalten | Seitenleiste". `width` ist die Breite der Liste.
pub fn view_controls(
    theme: &Theme,
    view: TrackView,
    width: f32,
    cx: &mut Context<SongPage>,
) -> Div {
    let t = *theme;
    let enabled = view.toggles_active();
    let page = cx.entity().downgrade();
    let active = TrackViewMode::ALL
        .iter()
        .position(|m| *m == view.mode)
        .unwrap_or(0);
    let labels = TrackViewMode::ALL.map(TrackViewMode::label);
    let mode_w = (width - 2.0 * CONTROL_PAD).clamp(0.0, MODE_MAX_W);
    div()
        .flex()
        .flex_col()
        .flex_none()
        .justify_center()
        .gap(px(6.0))
        .h(px(RULER_H))
        .px(px(CONTROL_PAD))
        .overflow_hidden()
        .bg(Hsla::from(t.ruler))
        .border_b_1()
        .border_color(Hsla::from(t.border))
        .child(
            div()
                .flex()
                .gap(px(6.0))
                .child(column_toggle(
                    "track-view-inserts",
                    "Inserts",
                    view.inserts,
                    enabled,
                    &t,
                    cx,
                    SongPage::toggle_inserts_column,
                ))
                .child(column_toggle(
                    "track-view-sends",
                    "Sends",
                    view.sends,
                    enabled,
                    &t,
                    cx,
                    SongPage::toggle_sends_column,
                )),
        )
        .child(segmented_sized(
            "track-view-mode",
            &labels,
            active,
            mode_w,
            &t,
            move |ix, _window, cx| {
                if let Some(mode) = TrackViewMode::ALL.get(ix).copied() {
                    let _ = page.update(cx, |page, cx| page.set_track_view_mode(mode, cx));
                }
            },
        ))
}

/// Titel eines Abschnitts der Seitenleiste.
fn section_title(text: &'static str, t: &Theme) -> Div {
    div()
        .pt(px(10.0))
        .pb(px(4.0))
        .text_size(px(FONT_SMALL))
        .font_weight(FontWeight::SEMIBOLD)
        .text_color(Hsla::from(t.text_muted))
        .child(text)
}

/// Die Seitenleiste für die Spur `track`: Kopf mit Farbe, Name und Kreuz, darunter alle zehn
/// Inserts und alle zehn Sends. `None`, wenn es die Spur nicht gibt.
pub fn sidebar(
    page: &SongPage,
    track: TrackId,
    send_ui: &SendUi,
    cx: &mut Context<SongPage>,
) -> Option<AnyElement> {
    let t = page.theme;
    let tr = page.project.track(track)?;
    let mut inserts = div().flex().flex_col();
    for row in insert_rows(tr) {
        inserts = inserts.child(slot_widgets::insert_slot_row(track, &row, &t, cx));
    }
    let sends = send_rows(&page.project, tr);
    let mut send_list = div().flex().flex_col();
    if sends.is_empty() {
        send_list = send_list.child(
            div()
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text_muted))
                .child("Send Spuren haben keine Sends"),
        );
    }
    for (slot, chip) in &sends {
        let selected = send_ui.open == Some((track, *slot));
        send_list = send_list.child(slot_widgets::send_slot_row(
            track,
            *slot,
            chip.as_ref(),
            selected,
            &send_ui.bounds,
            &t,
            cx,
        ));
    }
    let head = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.0))
        .h(px(RULER_H))
        .px(px(SIDEBAR_PAD))
        .bg(Hsla::from(t.ruler))
        .border_b_1()
        .border_color(Hsla::from(t.border))
        .child(
            div()
                .flex_none()
                .size(px(TRACK_SWATCH))
                .rounded(px(CHIP_RADIUS))
                .bg(rgb_hsla(tr.color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(t.text))
                .child(tr.name.clone()),
        )
        .child(
            div()
                .id("track-sidebar-close")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(22.0))
                .rounded(px(CHIP_RADIUS))
                .cursor_pointer()
                .hover(move |s| s.bg(Hsla::from(t.control)))
                .child(
                    icon(Icon::Close)
                        .size(px(ICON_S))
                        .text_color(Hsla::from(t.text_muted)),
                )
                .on_click(cx.listener(|page, _, _, cx| page.close_sidebar(cx))),
        );
    Some(
        div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(SIDEBAR_W))
            .h_full()
            .bg(Hsla::from(t.surface))
            .border_r_1()
            .border_color(Hsla::from(t.border_strong))
            // Ein Klick in die Leiste gibt der Spurliste den Fokus, dann schließt Escape sie.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|page, _, window, cx| page.focus_list(window, cx)),
            )
            .child(head)
            .child(
                div()
                    .id("track-sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(SIDEBAR_PAD))
                    .pb(px(SIDEBAR_PAD))
                    .child(section_title("INSERTS", &t))
                    .child(inserts)
                    .child(section_title("SENDS", &t))
                    .child(send_list),
            )
            .into_any_element(),
    )
}
