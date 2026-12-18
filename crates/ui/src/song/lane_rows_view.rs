//! Ansicht der Automation Zeilen in der Spurliste (ADR 0040): der Kopf einer Lane mit Name,
//! Schalter Aus und Lesen und Entfernen, und die Zeile "+ Lane". Die Zeile in der Zeitleiste
//! zeichnet `timeline::canvas`, beide sind gleich hoch und liegen auf gleicher Höhe.

use gpui::{
    Context, Div, Hsla, InteractiveElement, MouseButton, ParentElement, Stateful, Styled, div, px,
};
use rustdaw_model::{AutoLane, AutoMode, Track};

use crate::assets::{Icon, icon};
use crate::design::{
    CHIP_RADIUS, FONT_CHIP, FONT_SMALL, ICON_S, LANE_ADD_ROW_H, LANE_ROW_H, TRACK_BUTTON_PAD_R,
    TRACK_NAME_GAP,
};
use crate::pages::song::SongPage;
use crate::song::lane_rows::free_kinds;
use crate::song::track_list::{CHEVRON_PAD_L, CHEVRON_W, rgb_hsla};
use crate::song::track_manage_view::RowUi;
use crate::theme::Theme;
use crate::timeline::autolane::{LaneKind, kind_of};

/// Einrückung der Lane Zeilen: unter dem Namen der Spur, hinter dem Pfeil.
const LANE_INDENT: f32 = CHEVRON_PAD_L + CHEVRON_W;
/// Breite des Farbstreifens am Anfang einer Lane Zeile.
const COLOR_BAR_W: f32 = 3.0;
/// Höhe der kleinen Schalter (Modus, Entfernen, "+ Lautstärke").
const SMALL_BTN_H: f32 = 20.0;

/// Der Kopf einer Lane in der Spurliste: Farbstreifen der Spur, Name des Ziels, Modus (Aus oder
/// Lesen) und Entfernen. Touch, Latch und Write gibt es noch nicht, sie werden nicht angeboten.
pub fn lane_row(
    track: &Track,
    lane: &AutoLane,
    ui: &RowUi,
    theme: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *theme;
    let (track_id, lane_id) = (track.id, lane.id);
    let name = kind_of(lane).map_or("?", LaneKind::label);
    let off = lane.mode == AutoMode::Off;
    let mode = div()
        .id(format!("lane-mode-{}-{}", track_id.0, lane_id.0))
        .flex()
        .flex_none()
        .items_center()
        .h(px(SMALL_BTN_H))
        .px(px(7.0))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .cursor_pointer()
        .text_size(px(FONT_SMALL))
        .border_color(Hsla::from(if off { t.border } else { t.accent }))
        .text_color(Hsla::from(if off { t.text_dim } else { t.accent }))
        .child(if off { "Aus" } else { "Lesen" })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |page, _, _, cx| {
                cx.stop_propagation();
                page.toggle_lane_mode(track_id, lane_id, cx);
            }),
        );
    let remove = div()
        .id(format!("lane-remove-{}-{}", track_id.0, lane_id.0))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(SMALL_BTN_H))
        .rounded(px(CHIP_RADIUS))
        .cursor_pointer()
        .hover(|s| s.bg(Hsla::from(t.control)))
        .child(
            icon(Icon::Close)
                .size(px(ICON_S))
                .text_color(Hsla::from(t.text_muted)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |page, _, _, cx| {
                cx.stop_propagation();
                page.remove_lane(track_id, lane_id, cx);
            }),
        );
    let head = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(TRACK_NAME_GAP))
        .w(px(ui.cols.track))
        .h_full()
        .pl(px(LANE_INDENT))
        .pr(px(TRACK_BUTTON_PAD_R))
        .child(
            div()
                .flex_none()
                .w(px(COLOR_BAR_W))
                .h(px(LANE_ROW_H - 24.0))
                .rounded(px(COLOR_BAR_W / 2.0))
                .bg(rgb_hsla(track.color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(if off { t.text_dim } else { t.text }))
                .child(name),
        )
        .child(mode)
        .child(remove);
    div()
        .id(format!("lane-row-{}-{}", track_id.0, lane_id.0))
        .flex()
        .flex_none()
        .w(px(ui.cols.total()))
        .h(px(LANE_ROW_H))
        .border_b_1()
        .border_color(Hsla::from(t.row_separator))
        .child(head)
}

/// Die Zeile "+ Lane" unter den Lanes einer Spur: ein Knopf je freiem Ziel ("+ Lautstärke",
/// "+ Pan"). Höchstens eine Lane je Ziel, deshalb fehlt der Knopf, sobald es sie gibt.
pub fn add_lane_row(
    track: &Track,
    ui: &RowUi,
    theme: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *theme;
    let track_id = track.id;
    let mut buttons = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(TRACK_NAME_GAP))
        .w(px(ui.cols.track))
        .h_full()
        .pl(px(LANE_INDENT));
    for kind in free_kinds(track) {
        buttons = buttons.child(
            div()
                .id(format!("lane-add-{}-{}", track_id.0, kind.label()))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(3.0))
                .h(px(SMALL_BTN_H))
                .px(px(6.0))
                .rounded(px(CHIP_RADIUS))
                .border_1()
                .border_color(Hsla::from(t.border))
                .cursor_pointer()
                .text_size(px(FONT_SMALL))
                .text_color(Hsla::from(t.text_muted))
                .hover(|s| s.text_color(Hsla::from(t.text)).bg(Hsla::from(t.control)))
                .child(
                    icon(Icon::Plus)
                        .size(px(ICON_S))
                        .flex_none()
                        .text_color(Hsla::from(t.text_muted)),
                )
                .child(kind.label())
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |page, _, _, cx| {
                        cx.stop_propagation();
                        page.add_lane(track_id, kind, cx);
                    }),
                ),
        );
    }
    div()
        .id(format!("lane-add-row-{}", track_id.0))
        .flex()
        .flex_none()
        .w(px(ui.cols.total()))
        .h(px(LANE_ADD_ROW_H))
        .border_b_1()
        .border_color(Hsla::from(t.row_separator))
        .child(buttons)
}
