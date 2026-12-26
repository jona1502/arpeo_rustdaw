//! Die Take Zeilen in der Spurliste (ADR 0038): Name des Takes, "Als Spur" und Löschen, in der
//! Fußzeile "Comp auflösen" und "Zuklappen". Die Zeile in der Zeitleiste zeichnet
//! `timeline::canvas`, beide sind gleich hoch.

use gpui::{
    Context, Div, Hsla, InteractiveElement, MouseButton, ParentElement, Stateful, Styled, div, px,
};
use rustdaw_model::{Take, TakeGroup, Track};

use crate::assets::{Icon, icon};
use crate::design::{
    CHIP_RADIUS, FONT_CHIP, FONT_SMALL, ICON_S, TAKE_FOOT_H, TAKE_ROW_H, TRACK_BUTTON_PAD_R,
    TRACK_NAME_GAP,
};
use crate::pages::song::SongPage;
use crate::song::track_list::{CHEVRON_PAD_L, CHEVRON_W, rgb_hsla};
use crate::song::track_manage_view::RowUi;
use crate::theme::Theme;

/// Einrückung wie bei den Automation Zeilen.
const TAKE_INDENT: f32 = CHEVRON_PAD_L + CHEVRON_W;
/// Höhe der kleinen Schalter.
const SMALL_BTN_H: f32 = 18.0;

/// Ein kleiner Schalter mit Text.
fn button(id: String, label: &'static str, t: &Theme) -> Stateful<Div> {
    let t = *t;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .h(px(SMALL_BTN_H))
        .px(px(6.0))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border))
        .cursor_pointer()
        .text_size(px(FONT_SMALL))
        .text_color(Hsla::from(t.text_muted))
        .hover(move |s| s.text_color(Hsla::from(t.text)).bg(Hsla::from(t.control)))
        .child(label)
}

/// Die Zeile eines Takes.
pub fn take_row(
    owner: &Track,
    group: &TakeGroup,
    take: &Take,
    ui: &RowUi,
    theme: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *theme;
    let (track, group, take_id) = (owner.id, group.id, take.id);
    let key = take_id.0;
    let to_track = button(format!("take-track-{key}"), "Als Spur", &t).on_mouse_down(
        MouseButton::Left,
        cx.listener(move |page, _, _, cx| {
            cx.stop_propagation();
            page.take_as_track(track, group, take_id, cx);
        }),
    );
    let remove = div()
        .id(format!("take-remove-{key}"))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(SMALL_BTN_H))
        .rounded(px(CHIP_RADIUS))
        .cursor_pointer()
        .hover(move |s| s.bg(Hsla::from(t.control)))
        .child(
            icon(Icon::Close)
                .size(px(ICON_S))
                .text_color(Hsla::from(t.text_muted)),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |page, _, _, cx| {
                cx.stop_propagation();
                page.delete_take(track, group, take_id, cx);
            }),
        );
    let head = head(ui)
        .child(
            div()
                .flex_none()
                .w(px(3.0))
                .h(px(TAKE_ROW_H - 16.0))
                .rounded(px(1.5))
                .bg(rgb_hsla(owner.color)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text))
                .child(crate::song::record_takes::short_take_name(&take.name).to_owned()),
        )
        .child(to_track)
        .child(remove);
    row(format!("take-row-{key}"), TAKE_ROW_H, ui, &t).child(head)
}

/// Die Fußzeile einer Gruppe.
pub fn footer_row(
    owner: &Track,
    group: &TakeGroup,
    ui: &RowUi,
    theme: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *theme;
    let (track, group) = (owner.id, group.id);
    let key = group.0;
    let dissolve = button(format!("comp-dissolve-{key}"), "Comp auflösen", &t).on_mouse_down(
        MouseButton::Left,
        cx.listener(move |page, _, _, cx| {
            cx.stop_propagation();
            page.dissolve_comp(track, group, cx);
        }),
    );
    let fold = button(format!("takes-fold-{key}"), "Zuklappen", &t).on_mouse_down(
        MouseButton::Left,
        cx.listener(move |page, _, _, cx| {
            cx.stop_propagation();
            page.toggle_takes(track, cx);
        }),
    );
    row(format!("take-footer-{key}"), TAKE_FOOT_H, ui, &t)
        .child(head(ui).child(dissolve).child(fold))
}

/// Die Spalte TRACK einer Take Zeile.
fn head(ui: &RowUi) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(TRACK_NAME_GAP))
        .w(px(ui.cols.track))
        .h_full()
        .pl(px(TAKE_INDENT))
        .pr(px(TRACK_BUTTON_PAD_R))
}

/// Der Rahmen einer Zeile über die ganze Spurliste.
fn row(id: String, height: f32, ui: &RowUi, t: &Theme) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .w(px(ui.cols.total()))
        .h(px(height))
        .border_b_1()
        .border_color(Hsla::from(t.row_separator))
}
