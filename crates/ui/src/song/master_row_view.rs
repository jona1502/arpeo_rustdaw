//! Ansicht der Master Zeile unter dem Kopf der Spurliste, die Logik steht in
//! [`crate::song::master_row`].
//!
//! Die Zeile zeigt Lautstärke und Insert Plätze des Masters. Plätze und Menü lehnen sich an
//! [`crate::song::slot_widgets`] an, melden ihre Klicks aber als Master Ereignisse an die Shell,
//! denn der Master ist keine Spur.

use std::cell::Cell;
use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, ClickEvent, Context, DispatchPhase, Div, Hsla, InteractiveElement,
    IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels,
    Point, ScrollEvent, Stateful, StatefulInteractiveElement, Styled, anchored, canvas, deferred,
    div, prelude::FluentBuilder, px,
};
use rustdaw_model::Project;

use crate::design::{
    CHIP_GAP, CHIP_RADIUS, FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_SMALL, FONT_TRACK,
    INSERT_MENU_ITEM_H, INSERT_MENU_PAD_X, INSERT_MENU_W, INSERTS_PAD_L, MENU_MAX_H, SLIDER_THUMB,
    SLIDER_THUMB_RING, SLIDER_TRACK_H, TRACK_BUTTON, TRACK_BUTTON_GAP, TRACK_BUTTON_PAD_R,
    TRACK_NAME_GAP, TRACK_SWATCH,
};
use crate::fx_chains::CHAINS_ENTRY;
use crate::fxdrop::{self, FxDrag, FxOwner, FxSource};
use crate::midi_learn::ControlTarget;
use crate::mixer::format_db;
use crate::pages::song::{SongEvent, SongPage};
use crate::popup::effect_logic::InsertOwner;
use crate::shell::midi_learn::midi_click;
use crate::song::master_row::{
    MASTER_LABEL, MASTER_ROW_H, MenuItem, cells, menu_detail, menu_items, menu_label,
};
use crate::song::slot_widgets;
use crate::song::track_layout::ColumnWidths;
use crate::song::track_list::{CHEVRON_GAP, CHEVRON_PAD_L, CHEVRON_W, SlotWindow};
use crate::song::track_volume::slider_width;
use crate::song::track_volume_view::HIT_H;
use crate::theme::Theme;
use crate::widgets::slider::{Scale, SliderState};

/// Sitzungszustand der Master Zeile.
pub struct MasterState {
    /// Master Lautstärke in dB, wie die Shell sie zuletzt gemeldet hat.
    pub db: f32,
    /// Laufender Zug am Regler.
    pub drag: Option<SliderState>,
    /// Linke Kante und Länge der Bahn im Fenster, vom letzten Zeichnen gemessen.
    pub bounds: Rc<Cell<(f32, f32)>>,
    /// Das offene Menü eines Platzes: Platz und Stelle.
    pub menu: Option<(usize, Point<Pixels>)>,
    /// Das offene Kontextmenü der Zeile ("Automation zeigen"): die Stelle.
    pub auto_menu: Option<Point<Pixels>>,
}

impl Default for MasterState {
    fn default() -> Self {
        Self {
            db: 0.0,
            drag: None,
            bounds: Rc::new(Cell::new((0.0, 0.0))),
            menu: None,
            auto_menu: None,
        }
    }
}

/// Die Master Zeile: Name mit Lautstärke Regler, Insert Plätze, leere Spalte SENDS.
pub fn row(
    project: &Project,
    state: &MasterState,
    theme: &Theme,
    window: SlotWindow,
    cols: ColumnWidths,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *theme;
    let name = div()
        .flex()
        .items_center()
        .min_w_0()
        .child(
            div()
                .debug_selector(|| "master-label".into())
                .truncate()
                .text_size(px(FONT_TRACK))
                .text_color(Hsla::from(t.text))
                .child(MASTER_LABEL),
        )
        .child(
            div()
                .debug_selector(|| "master-value".into())
                .flex_none()
                .pl(px(4.0))
                .text_size(px(FONT_SMALL))
                .text_color(Hsla::from(t.text_muted))
                .whitespace_nowrap()
                .child(format!("{} dB", format_db(state.db))),
        );
    let body = match slider_width(cols.track) {
        // Zu schmal für den Regler: der Name allein.
        None => div()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .h_full()
            .ml(px(TRACK_NAME_GAP))
            .child(name_only(&t)),
        Some(width) => div()
            .flex()
            .flex_col()
            .justify_center()
            .flex_1()
            .min_w_0()
            .h_full()
            .gap(px(4.0))
            .child(div().ml(px(TRACK_NAME_GAP)).child(name))
            .child(
                div()
                    .ml(px(TRACK_NAME_GAP))
                    .child(slider(state, width, &t, cx)),
            ),
    };
    // Statt Pfeil und Farbe ein neutrales Quadrat, statt M, S, Rec, I freier Platz: so liegen
    // Name und Regler genau unter denen der Spuren.
    let name_cell = div()
        .id("master-name-cell")
        .debug_selector(|| "master-name-cell".into())
        .flex()
        .flex_none()
        .items_center()
        .w(px(cols.track))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|page, event: &MouseDownEvent, _, cx| {
                page.open_master_auto_menu(event.position, cx);
            }),
        )
        .h_full()
        .pl(px(CHEVRON_PAD_L + CHEVRON_W + CHEVRON_GAP))
        .pr(px(TRACK_BUTTON_PAD_R))
        .child(
            div()
                .flex_none()
                .size(px(TRACK_SWATCH))
                .rounded(px(CHIP_RADIUS))
                .bg(Hsla::from(t.text_dim)),
        )
        .child(body)
        .child(
            div()
                .flex_none()
                .w(px(4.0 * TRACK_BUTTON + 3.0 * TRACK_BUTTON_GAP)),
        );

    let mut insert_cell = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(CHIP_GAP))
        .w(px(cols.inserts))
        .h_full()
        .pl(px(INSERTS_PAD_L))
        .overflow_hidden();
    if cols.inserts > 0.0 {
        for cell in cells(project, window) {
            insert_cell = match cell.name {
                Some(name) => {
                    insert_cell.child(insert_chip(cell.slot, name, cell.bypassed, &t, cx))
                }
                None => insert_cell.child(insert_plus(cell.slot, &t, cx)),
            };
        }
    }
    let send_cell = div().flex_none().w(px(cols.sends)).h_full();

    div()
        .id("master-row")
        .flex()
        .flex_none()
        .w(px(cols.total()))
        .h(px(MASTER_ROW_H))
        .border_b_1()
        .border_color(Hsla::from(t.border_strong))
        .text_color(Hsla::from(t.text))
        .child(name_cell)
        .when(cols.inserts > 0.0, |d| d.child(insert_cell))
        .when(cols.sends > 0.0, |d| d.child(send_cell))
}

/// Der Name allein, wenn die Spalte für den Regler zu schmal ist.
fn name_only(t: &Theme) -> Div {
    div()
        .debug_selector(|| "master-label".into())
        .truncate()
        .text_size(px(FONT_TRACK))
        .text_color(Hsla::from(t.text))
        .child(MASTER_LABEL)
}

/// Der Regler: eine waagrechte Bahn wie im Spurkopf. Ziehen (mit Umschalt fein), Mausrad und
/// Doppelklick (auf 0 dB) wirken über die Seite.
fn slider(state: &MasterState, width: f32, t: &Theme, cx: &mut Context<SongPage>) -> Stateful<Div> {
    let t = *t;
    let dragging = state.drag.is_some();
    let inner = (width - SLIDER_THUMB).max(0.0);
    let frac = Scale::Level.to_frac(state.db);
    let half = SLIDER_THUMB / 2.0;
    let rail_top = (HIT_H - SLIDER_TRACK_H) / 2.0;
    let rail = |w: f32, color| {
        div()
            .absolute()
            .left(px(half))
            .top(px(rail_top))
            .w(px(w))
            .h(px(SLIDER_TRACK_H))
            .rounded_full()
            .bg(Hsla::from(color))
    };
    let bounds = state.bounds.clone();
    let page = cx.entity();
    let slider = div()
        .id("master-volume")
        .relative()
        .flex_none()
        .w(px(width))
        .h(px(HIT_H))
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |page, event: &MouseDownEvent, _, cx| {
                let x = f32::from(event.position.x);
                page.master_volume_down(x, event.click_count, event.modifiers.shift, cx);
            }),
        )
        .on_scroll(cx.listener(move |page, event: &ScrollEvent, _, cx| {
            let dy = f32::from(event.delta.pixel_delta(px(20.0)).y);
            if dy != 0.0 && dy.is_finite() {
                page.nudge_master_volume(dy > 0.0, cx);
            }
            cx.stop_propagation();
        }))
        .child(rail(inner, t.meter_bg))
        .child(rail(frac * inner, t.accent))
        .child(
            div()
                .absolute()
                .left(px(frac * inner))
                .top(px((HIT_H - SLIDER_THUMB) / 2.0))
                .size(px(SLIDER_THUMB))
                .rounded_full()
                .border(px(SLIDER_THUMB_RING))
                .border_color(Hsla::from(t.text))
                .bg(Hsla::from(t.panel)),
        )
        .child(
            canvas(
                move |b, _, _| {
                    bounds.set((
                        f32::from(b.origin.x) + half,
                        f32::from(b.size.width) - SLIDER_THUMB,
                    ));
                },
                move |_, (), window, _| {
                    if !dragging {
                        return;
                    }
                    let moved = page.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            let x = f32::from(event.position.x);
                            let pressed = event.pressed_button == Some(MouseButton::Left);
                            moved.update(cx, |page, cx| {
                                page.master_volume_move(x, event.modifiers.shift, pressed, cx);
                            });
                        }
                    });
                    let released = page.clone();
                    window.on_mouse_event(move |_: &MouseUpEvent, phase, _, cx| {
                        if phase == DispatchPhase::Bubble {
                            released.update(cx, |page, cx| page.master_volume_up(cx));
                        }
                    });
                },
            )
            .absolute()
            .size_full(),
        );
    midi_click(
        slider,
        ControlTarget::MasterVolume,
        cx,
        |_, target, at, cx| {
            cx.emit(SongEvent::MidiMenu { target, at });
        },
    )
}

/// Ein belegter Master Platz: Linksklick öffnet das Effektfenster, Rechtsklick das Menü.
fn insert_chip(
    slot: usize,
    name: &str,
    bypassed: bool,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let tc = *t;
    let mut c = slot_widgets::chip(name, t)
        .id(format!("master-insert-chip-{slot}"))
        .cursor_pointer()
        .hover(|s| s.border_color(Hsla::from(tc.border_strong)));
    if bypassed {
        c = c.text_color(Hsla::from(t.text_dim));
    }
    let drag = FxDrag {
        source: FxSource::Slot {
            owner: FxOwner::Master,
            slot,
        },
        label: name.to_string(),
    };
    let c = fxdrop::drag_source(c, drag, tc);
    drop_zone(c, slot, &tc, cx)
        .on_click(cx.listener(move |page, _: &ClickEvent, _, cx| page.open_master_effect(slot, cx)))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |page, e: &MouseDownEvent, _, cx| {
                page.open_master_menu(slot, e.position, cx);
            }),
        )
}

/// Das "+" eines freien Master Platzes, es öffnet die Effektauswahl.
fn insert_plus(slot: usize, t: &Theme, cx: &mut Context<SongPage>) -> Stateful<Div> {
    let tc = *t;
    let zone = slot_widgets::plus(t)
        .id(format!("master-insert-plus-{slot}"))
        .cursor_pointer()
        .hover(|s| s.bg(Hsla::from(tc.control)));
    drop_zone(zone, slot, &tc, cx).on_click(cx.listener(move |page, e: &ClickEvent, _, cx| {
        page.open_master_menu(slot, e.position(), cx);
    }))
}

/// Macht einen Master Platz zum Ziel für gezogene Effekte.
fn drop_zone(
    el: Stateful<Div>,
    slot: usize,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let this = cx.entity().downgrade();
    fxdrop::drop_zone(el, t, move |drag, ctrl, _, cx| {
        let drag = drag.clone();
        this.update(cx, |page, cx| page.drop_master_fx(slot, &drag, ctrl, cx))
            .ok();
    })
}

/// Das Menü am Master Platz: bei freiem Platz die Effekte, bei belegtem Bypass und Entfernen.
/// `None`, wenn kein Menü offen ist oder der Platz nicht mehr passt.
pub fn menu(
    project: &Project,
    state: &MasterState,
    theme: &Theme,
    cx: &mut Context<SongPage>,
) -> Option<AnyElement> {
    let t = *theme;
    let (slot, at) = state.menu?;
    let items = menu_items(project, slot);
    if items.is_empty() {
        return None;
    }
    let mut panel = div()
        .id("master-menu")
        .flex()
        .flex_col()
        .w(px(INSERT_MENU_W))
        .max_h(px(MENU_MAX_H))
        .overflow_y_scroll()
        .py_1()
        .occlude()
        .rounded(px(FIELD_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .bg(Hsla::from(t.panel))
        .on_mouse_down_out(cx.listener(|page, _: &MouseDownEvent, _, cx| {
            page.close_master_menu(cx);
        }));
    panel = panel.child(
        div()
            .id("master-menu-chains")
            .debug_selector(|| "master-menu-chains".into())
            .flex()
            .items_center()
            .h(px(INSERT_MENU_ITEM_H))
            .px(px(INSERT_MENU_PAD_X))
            .text_size(px(FONT_CHIP))
            .cursor_pointer()
            .text_color(Hsla::from(t.text))
            .hover(move |s| s.bg(Hsla::from(t.control)))
            .child(CHAINS_ENTRY)
            .on_click(cx.listener(move |page, _, _, cx| {
                page.close_master_menu(cx);
                let owner = InsertOwner::Master;
                cx.emit(SongEvent::OpenChains { owner, at });
            })),
    );
    for item in items {
        let id = match item {
            MenuItem::Effect(i) => format!("master-menu-effect-{i}"),
            MenuItem::Bypass => "master-menu-bypass".to_string(),
            MenuItem::Remove => "master-menu-remove".to_string(),
        };
        let detail = menu_detail(item);
        panel = panel.child(
            div()
                .id(id)
                .flex()
                .items_center()
                .justify_between()
                .h(px(INSERT_MENU_ITEM_H))
                .px(px(INSERT_MENU_PAD_X))
                .text_size(px(FONT_CHIP))
                .cursor_pointer()
                .text_color(Hsla::from(t.text))
                .hover(move |s| s.bg(Hsla::from(t.control)))
                .child(menu_label(project, slot, item))
                .when(!detail.is_empty(), |d| {
                    d.child(
                        div()
                            .text_size(px(FONT_LABEL.min(FONT_SMALL)))
                            .text_color(Hsla::from(t.text_muted))
                            .child(detail),
                    )
                })
                .on_click(cx.listener(move |page, _, _, cx| page.pick_master_item(item, cx))),
        );
    }
    Some(
        deferred(
            anchored()
                .position(at)
                .anchor(Anchor::TopLeft)
                .snap_to_window_with_margin(px(8.0))
                .child(panel),
        )
        .with_priority(4)
        .into_any_element(),
    )
}

/// Das Kontextmenü der Master Zeile: "Automation zeigen" oder "Automation verbergen" (`shown`
/// sagt, ob die Zeilen gerade da sind). `None`, wenn es nicht offen ist.
pub fn automation_menu(
    state: &MasterState,
    shown: bool,
    theme: &Theme,
    cx: &mut Context<SongPage>,
) -> Option<AnyElement> {
    let t = *theme;
    let at = state.auto_menu?;
    let label = if shown {
        "Automation verbergen"
    } else {
        "Automation zeigen"
    };
    let panel = div()
        .id("master-auto-menu")
        .flex()
        .flex_col()
        .w(px(INSERT_MENU_W))
        .py_1()
        .occlude()
        .rounded(px(FIELD_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .bg(Hsla::from(t.panel))
        .on_mouse_down_out(cx.listener(|page, _: &MouseDownEvent, _, cx| {
            page.close_master_auto_menu(cx);
        }))
        .child(
            div()
                .id("master-auto-menu-toggle")
                .flex()
                .items_center()
                .h(px(INSERT_MENU_ITEM_H))
                .px(px(INSERT_MENU_PAD_X))
                .text_size(px(FONT_CHIP))
                .cursor_pointer()
                .text_color(Hsla::from(t.text))
                .hover(move |s| s.bg(Hsla::from(t.control)))
                .child(label)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|page, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        page.pick_master_auto_menu(cx);
                    }),
                ),
        );
    Some(
        deferred(
            anchored()
                .position(at)
                .anchor(Anchor::TopLeft)
                .snap_to_window_with_margin(px(8.0))
                .child(panel),
        )
        .with_priority(4)
        .into_any_element(),
    )
}
