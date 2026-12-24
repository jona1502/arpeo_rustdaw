//! Ansicht der Automation Zeilen in der Spurliste (ADR 0040): der Kopf einer Lane mit Name,
//! Modus Schalter (Aus, Lesen, Touch, Latch, Write) und Entfernen, die Zeile "+ Lane" und das
//! Menü, das ihr Knopf öffnet. Die Zeile in der Zeitleiste zeichnet `timeline::canvas`, beide sind gleich hoch und liegen auf
//! gleicher Höhe.

use gpui::{
    Anchor, AnyElement, Context, Div, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Point, Stateful, StatefulInteractiveElement, Styled,
    anchored, deferred, div, prelude::FluentBuilder, px,
};
use rustdaw_model::{AutoLane, AutoMode, Project, Rgb};

use crate::assets::{Icon, icon};
use crate::design::{
    CHIP_RADIUS, FONT_CHIP, FONT_SMALL, ICON_S, LANE_ADD_ROW_H, LANE_ROW_H, TRACK_BUTTON_PAD_R,
    TRACK_NAME_GAP,
};
use crate::pages::song::SongPage;
use crate::song::lane_rows::LaneMenu;
use crate::song::track_list::{CHEVRON_PAD_L, CHEVRON_W, rgb_hsla};
use crate::song::track_manage_view::RowUi;
use crate::song::wiring::MASTER_LANE_COLOR;
use crate::theme::Theme;
use crate::timeline::autolane::mode_label;
use crate::timeline::lane_target::{
    LaneOwner, MenuEntry, add_menu, describe, entry_at, has_free_target, head_label,
};
use crate::timeline::plugin_params::PluginParams;

/// Einrückung der Lane Zeilen: unter dem Namen der Spur, hinter dem Pfeil.
const LANE_INDENT: f32 = CHEVRON_PAD_L + CHEVRON_W;
/// Breite des Farbstreifens am Anfang einer Lane Zeile.
const COLOR_BAR_W: f32 = 3.0;
/// Höhe der kleinen Schalter (Modus, Entfernen, "+ Lautstärke").
const SMALL_BTN_H: f32 = 20.0;

/// Der Kopf einer Lane in der Spurliste: Farbstreifen der Spur (beim Master grau), Name des
/// Ziels, Modus und Entfernen. Ein Klick auf den Modus schaltet weiter (Lesen, Touch, Latch,
/// Write, Aus), die aufnehmenden Modi stehen in der Farbe der scharfen Aufnahme. Fehlt das Ziel,
/// steht "Ziel fehlt" im Namen und die Zeile ist gedimmt, entfernen geht weiter.
pub fn lane_row(
    project: &Project,
    owner: LaneOwner,
    lane: &AutoLane,
    color: Option<Rgb>,
    ui: &RowUi,
    theme: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *theme;
    let lane_id = lane.id;
    let key = owner_key(owner);
    let none = PluginParams::default();
    let info = describe(project, ui.params.unwrap_or(&none), lane.target);
    let name = head_label(&info);
    let off = lane.mode == AutoMode::Off || info.missing;
    // Aufnehmende Modi (Touch, Latch, Write) leuchten in der Farbe der scharfen Aufnahme.
    let recording = !info.missing
        && matches!(
            lane.mode,
            AutoMode::Touch | AutoMode::Latch | AutoMode::Write
        );
    let mode_color = if recording {
        t.rec_armed
    } else if off {
        t.text_dim
    } else {
        t.accent
    };
    let mode = div()
        .id(format!("lane-mode-{key}-{}", lane_id.0))
        .flex()
        .flex_none()
        .items_center()
        .h(px(SMALL_BTN_H))
        .px(px(7.0))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .cursor_pointer()
        .text_size(px(FONT_SMALL))
        .border_color(Hsla::from(if off { t.border } else { mode_color }))
        .text_color(Hsla::from(mode_color))
        .child(mode_label(lane.mode))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |page, _, _, cx| {
                cx.stop_propagation();
                page.cycle_lane_mode(owner, lane_id, cx);
            }),
        );
    let remove = div()
        .id(format!("lane-remove-{key}-{}", lane_id.0))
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
                page.remove_lane(owner, lane_id, cx);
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
                .bg(rgb_hsla(color.unwrap_or(MASTER_LANE_COLOR))),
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
        .id(format!("lane-row-{key}-{}", lane_id.0))
        .flex()
        .flex_none()
        .w(px(ui.cols.total()))
        .h(px(LANE_ROW_H))
        .border_b_1()
        .border_color(Hsla::from(t.row_separator))
        .child(head)
}

/// Ein Teil der Kennung eines Besitzers für Element Kennungen.
fn owner_key(owner: LaneOwner) -> String {
    match owner {
        LaneOwner::Master => "master".to_owned(),
        LaneOwner::Track(id) => id.0.to_string(),
    }
}

/// Die Zeile "+ Lane" unter den Lanes eines Besitzers: ein Knopf, der das Menü der Ziele öffnet
/// (siehe [`menu`]). Ohne freies Ziel bleibt die Zeile leer.
pub fn add_lane_row(
    project: &Project,
    owner: LaneOwner,
    ui: &RowUi,
    theme: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *theme;
    let key = owner_key(owner);
    let free = has_free_target(project, owner);
    let button = div()
        .id(format!("lane-add-{key}"))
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
        .child("Lane")
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |page, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                page.open_lane_menu(owner, event.position, cx);
            }),
        );
    let buttons = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(TRACK_NAME_GAP))
        .w(px(ui.cols.track))
        .h_full()
        .pl(px(LANE_INDENT))
        .when(free, |d| d.child(button));
    div()
        .id(format!("lane-add-row-{key}"))
        .flex()
        .flex_none()
        .w(px(ui.cols.total()))
        .h(px(LANE_ADD_ROW_H))
        .border_b_1()
        .border_color(Hsla::from(t.row_separator))
        .child(buttons)
}

/// Höhe eines Eintrags im Menü "+ Lane".
const MENU_ITEM_H: f32 = 24.0;
/// Breite des Menüs "+ Lane".
const MENU_W: f32 = 230.0;
/// Höchste Höhe des Menüs, danach scrollt es (der EQ hat 20 Parameter).
const MENU_MAX_H: f32 = 360.0;

/// Das Menü "+ Lane": die Ziele des Besitzers als Liste. Ein Untermenü (Sends, Inserts, der
/// Platz eines Inserts) ersetzt die Liste durch seine Einträge mit "Zurück" oben. Belegte Ziele
/// und leere Untermenüs sind ausgegraut und tun nichts. `None`, wenn kein Menü offen ist.
pub fn menu(
    project: &Project,
    params: &PluginParams,
    state: Option<&LaneMenu<Point<Pixels>>>,
    theme: &Theme,
    cx: &mut Context<SongPage>,
) -> Option<AnyElement> {
    let t = *theme;
    let state = state?;
    let root = add_menu(project, params, state.owner);
    // Der Pfad zeigt auf das offene Untermenü; ein ungültiger Pfad zeigt die Wurzel.
    let (title, entries): (Option<&str>, &[MenuEntry]) = match entry_at(&root, &state.path) {
        Some(MenuEntry::Group { label, children }) => (Some(label.as_str()), children.as_slice()),
        _ => (None, root.as_slice()),
    };
    let open = title.is_some();
    let mut panel = div()
        .id("lane-add-menu")
        .flex()
        .flex_col()
        .w(px(MENU_W))
        .max_h(px(MENU_MAX_H))
        .py_1()
        .occlude()
        .overflow_y_scroll()
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .bg(Hsla::from(t.panel))
        .on_mouse_down_out(cx.listener(|page, _: &MouseDownEvent, _, cx| {
            page.close_lane_menu(cx);
        }));
    if let Some(title) = title {
        panel = panel.child(
            div()
                .id("lane-add-menu-back")
                .flex()
                .items_center()
                .h(px(MENU_ITEM_H))
                .px_3()
                .gap(px(6.0))
                .cursor_pointer()
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text_muted))
                .hover(|s| s.bg(Hsla::from(t.control)))
                .child(format!("\u{2039} {title}"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|page, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        page.lane_menu_back(cx);
                    }),
                ),
        );
    }
    for (i, entry) in entries.iter().enumerate() {
        let enabled = entry.enabled();
        let group = matches!(entry, MenuEntry::Group { .. });
        let color = if enabled { t.text } else { t.text_dim };
        panel = panel.child(
            div()
                .id(("lane-add-menu-item", i + usize::from(open) * 1000))
                .flex()
                .items_center()
                .justify_between()
                .h(px(MENU_ITEM_H))
                .px_3()
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(color))
                .when(enabled, |d| {
                    d.cursor_pointer().hover(|s| s.bg(Hsla::from(t.control)))
                })
                .child(div().truncate().child(entry.label().to_owned()))
                .when(group, |d| d.child("\u{203a}"))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |page, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        page.pick_lane_menu_entry(i, cx);
                    }),
                ),
        );
    }
    Some(
        deferred(
            anchored()
                .position(state.at)
                .anchor(Anchor::TopLeft)
                .snap_to_window_with_margin(px(8.0))
                .child(panel),
        )
        .with_priority(4)
        .into_any_element(),
    )
}
