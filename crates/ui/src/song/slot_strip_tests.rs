//! Tests der Leiste "1 / 2 / alle" rechts neben den Plätzen (ADR 0092, Nachtrag): Lage,
//! Klicks, wo sie fehlt, Ablegen, Tooltips und der Pegeltext eines Sends.

use std::time::Duration;

use gpui::{
    Bounds, Modifiers, MouseButton, Pixels, TestAppContext, VisualTestContext, point, px, size,
};
use rustdaw_model::{Project, TrackId};

use super::slot_choice_tests::{
    Events, HALL, KEYS, VOCAL, bounds_of, click, hover, open, open_with, project, row_height, set,
    shown, window_of,
};
use crate::design::{TRACK_BIG_ROW_H, TRACK_TALL_ROW_H};
use crate::fxdrop::FxTarget;
use crate::i18n::{Lang, scoped};
use crate::layout_tests::{assert_apart, assert_inside, bounds};
use crate::pages::song::{SongEvent, SongPage};
use crate::song::slot_choice::SlotColumn;
use crate::song::track_list::SlotWindow;

use SlotColumn::{Inserts, Sends};

/// Breite der Leiste und ihr Abstand zu den Plätzen.
const STRIP_W: f32 = 13.0;
const STRIP_GAP: f32 = 3.0;

fn key(owner: Option<TrackId>) -> String {
    owner.map_or_else(|| "master".to_owned(), |id| id.0.to_string())
}

fn strip(column: SlotColumn, owner: Option<TrackId>) -> String {
    format!("slot-window-{}-{}", column.key(), key(owner))
}

fn buttons(column: SlotColumn, owner: Option<TrackId>) -> Vec<String> {
    let strip = strip(column, owner);
    SlotWindow::ALL
        .iter()
        .map(|w| format!("{strip}-{}", w.label()))
        .collect()
}

fn cell(column: SlotColumn, owner: Option<TrackId>) -> String {
    match (column, owner) {
        (Inserts, Some(id)) => format!("insert-cell-{}", id.0),
        (Inserts, None) => "master-insert-cell".to_owned(),
        (Sends, owner) => format!("send-cell-{}", key(owner)),
    }
}

/// Die gezeigten Plätze der Spalte von oben nach unten.
fn slot_ids(cx: &mut VisualTestContext, column: SlotColumn, owner: Option<TrackId>) -> Vec<String> {
    (0..10)
        .filter_map(|s| {
            let ids = match (column, owner) {
                (Inserts, Some(id)) => [
                    format!("insert-chip-{}-{s}", id.0),
                    format!("insert-plus-{}-{s}", id.0),
                ],
                (Inserts, None) => [
                    format!("master-insert-chip-{s}"),
                    format!("master-insert-plus-{s}"),
                ],
                (Sends, owner) => [
                    format!("send-chip-{}-{s}", key(owner)),
                    format!("send-plus-{}-{s}", key(owner)),
                ],
            };
            ids.into_iter().find(|id| shown(cx, id))
        })
        .collect()
}

/// Die Leiste steht rechts neben den Plätzen, mit derselben Oberkante wie der oberste, und
/// überschneidet keinen. Ihre drei Knöpfe liegen untereinander in ihr.
fn assert_beside(cx: &mut VisualTestContext, column: SlotColumn, owner: Option<TrackId>) {
    let id = strip(column, owner);
    let cell = bounds(cx, &cell(column, owner));
    assert_inside(cx, &id, cell);
    let area = bounds(cx, &id);
    assert_eq!(area.size.width, px(STRIP_W), "{id}");
    let slots = slot_ids(cx, column, owner);
    assert!(!slots.is_empty(), "{id}");
    assert_eq!(area.top(), bounds(cx, &slots[0]).top(), "{id}: Oberkante");
    for slot in &slots {
        let slot_bounds = bounds(cx, slot);
        assert!(
            slot_bounds.right() + px(STRIP_GAP) <= area.left() + px(0.5),
            "{id}: {slot} {slot_bounds:?} stößt an {area:?}"
        );
    }
    // Die Leiste ragt nicht unter den untersten Platz.
    let last = bounds(cx, slots.last().expect("Platz"));
    assert!(area.bottom() <= last.bottom() + px(0.5), "{id}: {area:?}");
    let buttons = buttons(column, owner);
    assert_apart(cx, &buttons);
    for button in &buttons {
        assert_inside(cx, button, area);
    }
}

fn button_bounds(
    cx: &mut VisualTestContext,
    column: SlotColumn,
    owner: Option<TrackId>,
) -> Vec<Bounds<Pixels>> {
    buttons(column, owner)
        .iter()
        .map(|b| bounds(cx, b))
        .collect()
}

fn resize(cx: &mut VisualTestContext, width: f32) {
    cx.simulate_resize(size(px(width), px(900.0)));
    cx.run_until_parked();
}

fn set_heights(page: &gpui::Entity<SongPage>, spec: &str, cx: &mut VisualTestContext) {
    page.update(cx, |p, cx| p.set_row_heights(spec, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn the_strip_stands_beside_the_slots_and_covers_none(cx: &mut TestAppContext) {
    let (page, _, cx) = open(cx);
    // Ohne Darüberfahren, bei jedem Fenster, auch mit "+N" am letzten Platz.
    for window in SlotWindow::ALL {
        set(&page, Inserts, Some(VOCAL), window, cx);
        set(&page, Sends, Some(VOCAL), window, cx);
        set(&page, Inserts, None, window, cx);
        for (column, owner) in [
            (Inserts, Some(VOCAL)),
            (Sends, Some(VOCAL)),
            (Inserts, Some(KEYS)),
            (Sends, Some(KEYS)),
            (Inserts, None),
        ] {
            assert_beside(cx, column, owner);
        }
        if window == SlotWindow::FJ {
            for (column, owner) in [(Inserts, VOCAL), (Sends, VOCAL)] {
                let mark = bounds_of(cx, &format!("slots-hidden-{}-{}", column.key(), owner.0));
                let area = bounds_of(cx, &strip(column, Some(owner)));
                assert!(mark.right() <= area.left(), "{mark:?} {area:?}");
            }
        }
    }
}

#[gpui::test]
fn each_button_picks_for_its_row_only(cx: &mut TestAppContext) {
    let (page, events, cx) = open(cx);
    for (column, owner, other) in [
        (Inserts, Some(VOCAL), Some(KEYS)),
        (Sends, Some(VOCAL), Some(KEYS)),
        (Inserts, None, Some(VOCAL)),
    ] {
        for window in [SlotWindow::FJ, SlotWindow::All, SlotWindow::AE] {
            click(cx, &format!("{}-{}", strip(column, owner), window.label()));
            assert_eq!(window_of(&page, column, owner, cx), window);
            assert_eq!(window_of(&page, column, other, cx), SlotWindow::AE);
        }
    }
    // Der Klick trifft keinen Platz und ist nur Ansicht.
    page.read_with(cx, |p, _| assert_eq!(p.open_insert_slot(), None));
    assert!(only_heights(&events));
    assert!(!shown(cx, "track-menu"));
}

fn only_heights(events: &Events) -> bool {
    events
        .borrow()
        .iter()
        .all(|e| matches!(e, SongEvent::RowHeights))
}

#[gpui::test]
fn the_buttons_stay_put_when_the_row_grows(cx: &mut TestAppContext) {
    let (_, _, cx) = open(cx);
    for (column, owner, row) in [
        (Inserts, Some(VOCAL), "track-row-0"),
        (Sends, Some(KEYS), "track-row-1"),
        (Inserts, None, "master-row"),
    ] {
        let before = button_bounds(cx, column, owner);
        click(cx, &format!("{}-A-J", strip(column, owner)));
        assert_eq!(bounds(cx, row).size.height, px(TRACK_TALL_ROW_H));
        assert_eq!(button_bounds(cx, column, owner), before);
        assert_beside(cx, column, owner);
        click(cx, &format!("{}-A-E", strip(column, owner)));
        assert_eq!(bounds(cx, row).size.height, px(TRACK_BIG_ROW_H));
        assert_eq!(button_bounds(cx, column, owner), before);
    }
}

#[gpui::test]
fn dragged_rows_keep_the_strip_beside_their_slots(cx: &mut TestAppContext) {
    let (page, _, cx) = open(cx);
    for height in [72, 90, 96, 127, 140, 200, 300] {
        set_heights(&page, &format!("m:{height},0:{height}"), cx);
        assert_eq!(row_height(cx, VOCAL), height as f32);
        for (column, owner) in [
            (Inserts, Some(VOCAL)),
            (Sends, Some(VOCAL)),
            (Inserts, None),
        ] {
            assert_beside(cx, column, owner);
        }
    }
}

#[gpui::test]
fn some_rows_have_no_strip(cx: &mut TestAppContext) {
    let (page, _, cx) = open(cx);
    // Send Spuren und der Master haben keine Sends.
    assert!(shown(cx, &strip(Inserts, Some(HALL))));
    assert!(!shown(cx, &strip(Sends, Some(HALL))));
    assert!(!shown(cx, &strip(Sends, None)));
    // Unter 72 px.
    set_heights(&page, "m:71,0:71", cx);
    for (column, owner) in [
        (Inserts, Some(VOCAL)),
        (Sends, Some(VOCAL)),
        (Inserts, None),
    ] {
        assert!(!shown(cx, &strip(column, owner)));
    }
    assert!(shown(cx, &strip(Inserts, Some(KEYS))));
    set_heights(&page, "", cx);
    page.update(cx, |p, cx| p.toggle_collapsed(VOCAL, cx));
    cx.run_until_parked();
    assert!(!shown(cx, &strip(Inserts, Some(VOCAL))));
}

#[gpui::test]
fn sub_tracks_have_no_strip(cx: &mut TestAppContext) {
    let mut p: Project = project();
    p.tracks[1].parent = Some(VOCAL);
    let (_, _, cx) = open_with(p, cx);
    assert!(shown(cx, "track-row-1"));
    assert!(shown(cx, &strip(Inserts, Some(VOCAL))));
    assert!(!shown(cx, &strip(Inserts, Some(KEYS))));
    assert!(!shown(cx, &strip(Sends, Some(KEYS))));
}

#[gpui::test]
fn narrow_columns_have_no_strip(cx: &mut TestAppContext) {
    let (_, _, cx) = open(cx);
    let (mut with, mut without) = (false, false);
    for width in (700u16..=1300).step_by(6) {
        resize(cx, f32::from(width));
        for (column, owner) in [
            (Inserts, Some(VOCAL)),
            (Sends, Some(VOCAL)),
            (Inserts, None),
        ] {
            let id = cell(column, owner);
            if !shown(cx, &id) {
                continue;
            }
            let wide = bounds(cx, &id).size.width;
            let has = shown(cx, &strip(column, owner));
            assert_eq!(has, wide >= px(110.0), "{id} {wide:?} bei {width}");
            if has {
                assert_beside(cx, column, owner);
                with = true;
            } else {
                without = true;
            }
        }
    }
    assert!(with && without, "beide Fälle kamen vor: {with} {without}");
}

#[gpui::test]
fn the_strip_opens_neither_a_slot_nor_the_track_menu(cx: &mut TestAppContext) {
    let (page, events, cx) = open(cx);
    for (column, owner) in [
        (Inserts, Some(VOCAL)),
        (Sends, Some(VOCAL)),
        (Inserts, None),
    ] {
        let area = bounds(cx, &strip(column, owner));
        let first = bounds(cx, &buttons(column, owner)[0]);
        // Auf einem Knopf und in der Lücke darunter.
        for at in [
            first.center(),
            point(area.center().x, first.bottom() + px(1.0)),
        ] {
            for button in [MouseButton::Right, MouseButton::Left] {
                cx.simulate_mouse_down(at, button, Modifiers::default());
                cx.run_until_parked();
                cx.simulate_mouse_up(at, button, Modifiers::default());
                cx.run_until_parked();
                assert!(!shown(cx, "track-menu"));
                assert!(!shown(cx, "master-auto-menu"));
            }
        }
    }
    page.read_with(cx, |p, _| {
        assert_eq!(p.open_insert_slot(), None);
        assert_eq!(p.selected_track(), None);
    });
    assert!(events.borrow().is_empty(), "{:?}", events.borrow().len());
}

/// Zieht den Insert Chip `from` und lässt ihn bei `to` los. Gibt die Ziele der Ablagen und ob
/// die Leiste dabei stehen blieb.
fn drag_to(
    events: &Events,
    from: &str,
    to: gpui::Point<Pixels>,
    during: &str,
    cx: &mut VisualTestContext,
) -> (Vec<FxTarget>, bool) {
    events.borrow_mut().clear();
    let start = bounds(cx, from).center();
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(
        start + point(px(12.0), px(0.0)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    cx.run_until_parked();
    let stays = shown(cx, during);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let dropped = events
        .borrow()
        .iter()
        .filter_map(|e| match e {
            SongEvent::FxDrop { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    (dropped, stays)
}

#[gpui::test]
fn plugins_still_drop_on_every_slot(cx: &mut TestAppContext) {
    let (page, events, cx) = open(cx);
    for window in [SlotWindow::AE, SlotWindow::FJ] {
        set(&page, Inserts, Some(KEYS), window, cx);
        for slot in window.range() {
            let target = bounds(cx, &format!("insert-plus-1-{slot}"));
            let to = point(target.right() - px(2.0), target.top() + px(2.0));
            let (dropped, stays) = drag_to(
                &events,
                "insert-chip-0-1",
                to,
                &strip(Inserts, Some(KEYS)),
                cx,
            );
            assert_eq!(dropped, [FxTarget::Slot(KEYS, slot)]);
            assert!(stays, "die Leiste bleibt beim Ziehen stehen");
        }
    }
    // Die Leiste selbst ist kein Platz.
    let to = bounds(cx, &buttons(Inserts, Some(KEYS))[0]).center();
    let (dropped, _) = drag_to(&events, "insert-chip-0-1", to, "insert-cell-1", cx);
    assert!(
        dropped.iter().all(|t| !matches!(t, FxTarget::Slot(..))),
        "{dropped:?}"
    );
    assert_eq!(window_of(&page, Inserts, Some(KEYS), cx), SlotWindow::FJ);
}

#[gpui::test]
fn each_button_names_its_slots_in_a_hint(cx: &mut TestAppContext) {
    let (_, _, cx) = open(cx);
    for lang in Lang::ALL {
        let _lang = scoped(lang);
        for (column, texts) in [
            (Inserts, ["Inserts 1-5", "Inserts 6-10", "Inserts 1-10"]),
            (Sends, ["Sends A-E", "Sends F-J", "Sends A-J"]),
        ] {
            for (button, text) in buttons(column, Some(VOCAL)).iter().zip(texts) {
                // Erst weg, damit der Hinweis davor verschwindet.
                cx.simulate_mouse_move(point(px(1.0), px(1.0)), None, Modifiers::default());
                cx.run_until_parked();
                hover(cx, button);
                cx.executor().advance_clock(Duration::from_secs(1));
                cx.run_until_parked();
                assert!(shown(cx, &format!("hint {text}")), "{text}");
            }
        }
    }
}

/// Ob der Pegel neben dem Namen steht. Passt er nicht, rutscht er unter die sichtbare Zeile.
fn level_shown(cx: &mut VisualTestContext) -> bool {
    let text = bounds(cx, "send-text-0-0");
    let name = bounds(cx, "send-name-0-0");
    assert!(name.size.width > px(0.0), "der Name bleibt: {name:?}");
    assert!(name.right() <= text.right() + px(0.5), "{name:?} {text:?}");
    assert!(name.top() < text.bottom(), "{name:?} {text:?}");
    let level = bounds(cx, "send-level-0-0");
    level.top() < text.bottom() - px(0.5)
}

fn named(name: &str) -> Project {
    let mut p = project();
    p.tracks[2].name = name.into();
    p
}

#[gpui::test]
fn every_send_shows_its_level_in_the_usual_column(cx: &mut TestAppContext) {
    let (_, _, cx) = open_with(named("Reverb Hall Large"), cx);
    assert!(shown(cx, "slot-window-sends-0"), "die Leiste steht daneben");
    assert!(level_shown(cx));
    let chip = bounds(cx, "send-chip-0-0");
    assert_inside(cx, "send-level-0-0", chip);
}

#[gpui::test]
fn a_narrow_column_drops_the_level_and_keeps_the_name(cx: &mut TestAppContext) {
    let (_, _, cx) = open_with(named("Reverb Hall Large"), cx);
    let mut dropped = false;
    for width in (700u16..=1300).step_by(6) {
        resize(cx, f32::from(width));
        if !shown(cx, "send-cell-0") {
            continue;
        }
        let chip = bounds(cx, "send-chip-0-0");
        assert_inside(cx, "send-text-0-0", chip);
        if level_shown(cx) {
            assert_inside(cx, "send-level-0-0", chip);
        } else {
            dropped = true;
        }
    }
    assert!(dropped, "keine Breite war schmal genug");
}

#[gpui::test]
fn the_hint_of_a_send_names_target_and_level(cx: &mut TestAppContext) {
    let (_, _, cx) = open_with(named("Reverb Hall Large"), cx);
    hover(cx, "send-chip-0-0");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
    let level = crate::mixer::format_db(named("x").tracks[0].sends[0].level_db);
    assert!(shown(cx, &format!("hint Reverb Hall Large · {level} dB")));
}
