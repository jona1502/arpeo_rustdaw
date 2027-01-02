//! Tests der Wahl A-E, F-J oder A-J je Spur (ADR 0092): Logik, Zeilenhöhen, Wahl im Menü, Kopf
//! "gemischt" und gemerkter Text. Die Leiste neben den Plätzen prüft `slot_strip_tests`.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};
use rustdaw_model::{Project, Rgb, Send, Slot, Track, TrackId, TrackKind};

use crate::design::{TRACK_BIG_ROW_H, TRACK_TALL_ROW_H};
use crate::fxdrop::FxTarget;
use crate::layout_tests::{assert_inside, bounds};
use crate::pages::song::{SongEvent, SongPage};
use crate::song::slot_choice::{SlotChoices, SlotColumn};
use crate::song::track_layout::Collapsed;
use crate::song::track_list::SlotWindow;
use crate::song::track_ops::TrackMenuItem;
use crate::song::track_view::TrackViewMode;
use crate::theme::Theme;
use crate::timeline::rows::RowHeights;

pub(super) const VOCAL: TrackId = TrackId(0);
pub(super) const KEYS: TrackId = TrackId(1);
pub(super) const HALL: TrackId = TrackId(2);

/// Audio Spur mit Plugins auf B und H und einem Send auf A, eine MIDI und eine Send Spur.
pub(super) fn project() -> Project {
    let mut p = Project::new("t");
    for (name, kind) in [
        ("Vocal", TrackKind::Audio),
        ("Keys", TrackKind::Midi),
        ("Hall", TrackKind::Bus),
    ] {
        let id = p.next_track_id();
        p.tracks.push(Track::new(id, name, Rgb(200, 80, 80), kind));
    }
    p.tracks[0].inserts[1] = Slot::built_in("EQ");
    p.tracks[0].inserts[7] = Slot::built_in("Comp");
    p.tracks[0].sends[0] = Send {
        target: Some(HALL),
        level_db: -12.0,
        ..Send::default()
    };
    p
}

pub(super) type Events = Rc<RefCell<Vec<SongEvent>>>;

pub(super) fn open(cx: &mut TestAppContext) -> (Entity<SongPage>, Events, &mut VisualTestContext) {
    open_with(project(), cx)
}

pub(super) fn open_with(
    project: Project,
    cx: &mut TestAppContext,
) -> (Entity<SongPage>, Events, &mut VisualTestContext) {
    let (page, cx) = cx.add_window_view(|_, cx| SongPage::with_project(project, Theme::dark(), cx));
    cx.simulate_resize(size(px(1920.0), px(1600.0)));
    let events: Events = Rc::default();
    let sink = events.clone();
    cx.update(|_, cx| {
        cx.subscribe(&page, move |_, event: &SongEvent, _| {
            sink.borrow_mut().push(event.clone())
        })
        .detach();
    });
    cx.run_until_parked();
    (page, events, cx)
}

pub(super) fn shown(cx: &mut VisualTestContext, id: &str) -> bool {
    cx.debug_bounds(Box::leak(id.to_owned().into_boxed_str()))
        .is_some()
}

pub(super) fn hover(cx: &mut VisualTestContext, id: &str) {
    let at = bounds(cx, id).center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
}

pub(super) fn click(cx: &mut VisualTestContext, id: &str) {
    let at = bounds(cx, id).center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

pub(super) fn row_height(cx: &mut VisualTestContext, track: TrackId) -> f32 {
    f32::from(bounds(cx, &format!("track-row-{}", track.0)).size.height)
}

pub(super) fn set(
    page: &Entity<SongPage>,
    column: SlotColumn,
    owner: Option<TrackId>,
    window: SlotWindow,
    cx: &mut VisualTestContext,
) {
    page.update(cx, |p, cx| p.set_track_window(column, owner, window, cx));
    cx.run_until_parked();
}

pub(super) fn window_of(
    page: &Entity<SongPage>,
    column: SlotColumn,
    owner: Option<TrackId>,
    cx: &mut VisualTestContext,
) -> SlotWindow {
    page.read_with(cx, |p, _| p.track_window(column, owner))
}

/// Wie [`bounds`], für Tests der Leiste mit zusammengesetzten Kennungen.
pub(super) fn bounds_of(cx: &mut VisualTestContext, id: &str) -> gpui::Bounds<gpui::Pixels> {
    bounds(cx, id)
}

fn spec(page: &Entity<SongPage>, cx: &mut VisualTestContext) -> String {
    page.read_with(cx, |p, _| p.row_heights_spec())
}

/// Jede Spurzeile liegt genau neben ihrer Zeile der Zeitleiste.
fn assert_rows_match(page: &Entity<SongPage>, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let timeline = page.read_with(cx, |p, _| p.timeline().clone());
    let area = bounds(cx, "song-timeline");
    let expected: Vec<(TrackId, f32, f32)> = timeline.read_with(cx, |tl, _| {
        let rows = tl.row_layout();
        tl.project()
            .tracks
            .iter()
            .enumerate()
            .map(|(i, t)| {
                let top = tl.header_height() + rows.top(i) - tl.scroll_y();
                (t.id, top, rows.height(i))
            })
            .collect()
    });
    let tracks: Vec<TrackId> =
        page.read_with(cx, |p, _| p.project().tracks.iter().map(|t| t.id).collect());
    for track in tracks {
        let (_, top, height) = *expected
            .iter()
            .find(|(id, ..)| *id == track)
            .expect("Zeile der Zeitleiste");
        let row = bounds(cx, &format!("track-row-{}", track.0));
        assert_eq!(row.size.height, px(height), "Höhe der Spur {}", track.0);
        assert_eq!(row.top(), area.top() + px(top), "Lage der Spur {}", track.0);
    }
}

// ---- Logik ------------------------------------------------------------------------------

#[test]
fn choices_survive_their_text_form() {
    let p = project();
    let mut choices = SlotChoices::default();
    choices.set(SlotColumn::Inserts, Some(VOCAL), Some(SlotWindow::All));
    choices.set(SlotColumn::Sends, Some(VOCAL), Some(SlotWindow::FJ));
    choices.set(SlotColumn::Inserts, None, Some(SlotWindow::AE));
    choices.set(SlotColumn::Inserts, Some(TrackId(99)), Some(SlotWindow::FJ));
    let text = choices.encode(&p);
    assert!(!text.contains(char::is_whitespace), "{text}");
    let back = SlotChoices::decode(&text);
    assert_eq!(
        back.get(SlotColumn::Inserts, Some(VOCAL)),
        Some(SlotWindow::All)
    );
    assert_eq!(
        back.get(SlotColumn::Sends, Some(VOCAL)),
        Some(SlotWindow::FJ)
    );
    assert_eq!(back.get(SlotColumn::Inserts, None), Some(SlotWindow::AE));
    assert_eq!(back.get(SlotColumn::Inserts, Some(TrackId(99))), None);
    // Höhen und Unsinn werden übergangen, auch Sends für den Master.
    let other = "m:180,3:60,i:aj,ix:aj,i3:zz,s:,sm:aj,kaputt";
    assert_eq!(SlotChoices::decode(other), SlotChoices::default());
    assert_eq!(SlotChoices::default().encode(&p), "");
}

#[test]
fn the_header_is_uniform_only_when_every_row_agrees() {
    let p = project();
    let mut choices = SlotChoices::default();
    let of = |c: &SlotChoices, column| c.uniform(&p, column, SlotWindow::AE);
    assert_eq!(of(&choices, SlotColumn::Inserts), Some(SlotWindow::AE));
    choices.set(SlotColumn::Inserts, Some(KEYS), Some(SlotWindow::FJ));
    assert_eq!(of(&choices, SlotColumn::Inserts), None);
    assert_eq!(of(&choices, SlotColumn::Sends), Some(SlotWindow::AE));
    // Alle Zeilen samt Master einig: das gilt, auch gegen die Voreinstellung.
    for owner in [None, Some(VOCAL), Some(KEYS), Some(HALL)] {
        choices.set(SlotColumn::Inserts, owner, Some(SlotWindow::All));
    }
    assert_eq!(of(&choices, SlotColumn::Inserts), Some(SlotWindow::All));
    // Send Spuren und der Master haben keine Sends.
    for owner in [VOCAL, KEYS] {
        choices.set(SlotColumn::Sends, Some(owner), Some(SlotWindow::FJ));
    }
    assert_eq!(of(&choices, SlotColumn::Sends), Some(SlotWindow::FJ));
}

#[test]
fn a_to_j_of_one_track_makes_only_its_row_taller() {
    let mut collapsed = Collapsed::default();
    collapsed.set_choice(SlotColumn::Sends, Some(KEYS), Some(SlotWindow::All));
    assert_eq!(collapsed.row_h(KEYS), TRACK_TALL_ROW_H);
    assert_eq!(collapsed.row_h(VOCAL), TRACK_BIG_ROW_H);
    assert_eq!(collapsed.master_row_h(), TRACK_BIG_ROW_H);
    // Eine eigene gezogene Höhe bleibt.
    collapsed.set_height(Some(KEYS), Some(90.0));
    assert_eq!(collapsed.row_h(KEYS), 90.0);
}

// ---- Seite ------------------------------------------------------------------------------

#[gpui::test]
fn one_row_can_show_a_to_j_while_the_others_stay(cx: &mut TestAppContext) {
    let (page, events, cx) = open(cx);
    set(&page, SlotColumn::Inserts, Some(KEYS), SlotWindow::All, cx);
    assert_eq!(row_height(cx, KEYS), TRACK_TALL_ROW_H);
    assert_eq!(row_height(cx, VOCAL), TRACK_BIG_ROW_H);
    assert!(shown(cx, "insert-plus-1-9"));
    assert!(!shown(cx, "insert-plus-0-9"));
    assert_rows_match(&page, cx);
    // Nur Ansicht: gemeldet werden nur die Höhen, kein Edit.
    assert!(
        events
            .borrow()
            .iter()
            .all(|e| matches!(e, SongEvent::RowHeights))
    );
    assert!(!events.borrow().is_empty());
    set(&page, SlotColumn::Inserts, None, SlotWindow::All, cx);
    let master = f32::from(bounds(cx, "master-row").size.height);
    assert_eq!(master, TRACK_TALL_ROW_H);
    assert!(shown(cx, "master-insert-plus-9"));
    assert_rows_match(&page, cx);
    // Zurück auf die Wahl des Kopfs: keine eigene mehr.
    set(&page, SlotColumn::Inserts, Some(KEYS), SlotWindow::AE, cx);
    set(&page, SlotColumn::Inserts, None, SlotWindow::AE, cx);
    assert_eq!(spec(&page, cx), "");
    assert_eq!(row_height(cx, KEYS), TRACK_BIG_ROW_H);
    assert_rows_match(&page, cx);
}

#[gpui::test]
fn f_to_j_of_one_row_shows_its_slots(cx: &mut TestAppContext) {
    let (page, _, cx) = open(cx);
    set(&page, SlotColumn::Inserts, Some(VOCAL), SlotWindow::FJ, cx);
    assert!(shown(cx, "insert-chip-0-7"));
    assert!(!shown(cx, "insert-chip-0-1"));
    assert!(shown(cx, "insert-plus-1-0"));
    // Der belegte Platz B außerhalb des Fensters wird gezählt.
    assert!(shown(cx, "slots-hidden-inserts-0"));
    set(&page, SlotColumn::Inserts, Some(VOCAL), SlotWindow::All, cx);
    assert!(!shown(cx, "slots-hidden-inserts-0"));
}

#[gpui::test]
fn the_row_strip_is_there_without_hover_and_picks_for_that_track(cx: &mut TestAppContext) {
    let (page, _, cx) = open(cx);
    let cell = bounds(cx, "insert-cell-0");
    assert_inside(cx, "slot-window-inserts-0", cell);
    assert!(shown(cx, "slot-window-inserts-0-A-J"));
    click(cx, "slot-window-inserts-0-F-J");
    assert_eq!(
        window_of(&page, SlotColumn::Inserts, Some(VOCAL), cx),
        SlotWindow::FJ
    );
    assert_eq!(
        window_of(&page, SlotColumn::Inserts, Some(KEYS), cx),
        SlotWindow::AE
    );
    // Der Klick trifft keinen Platz darunter.
    page.read_with(cx, |p, _| assert_eq!(p.open_insert_slot(), None));
    click(cx, "slot-window-sends-0-A-J");
    assert_eq!(
        window_of(&page, SlotColumn::Sends, Some(VOCAL), cx),
        SlotWindow::All
    );
    assert_eq!(row_height(cx, VOCAL), TRACK_TALL_ROW_H);
    assert_rows_match(&page, cx);
    // Der Master hat nur die Wahl der Inserts, Send Spuren keine für Sends.
    click(cx, "slot-window-inserts-master-F-J");
    assert_eq!(
        window_of(&page, SlotColumn::Inserts, None, cx),
        SlotWindow::FJ
    );
    assert!(shown(cx, "master-insert-plus-7"));
    assert!(!shown(cx, "slot-window-sends-2"));
}

#[gpui::test]
fn only_a_column_without_strip_marks_a_deviating_row(cx: &mut TestAppContext) {
    let (page, _, cx) = open(cx);
    set(&page, SlotColumn::Inserts, Some(VOCAL), SlotWindow::FJ, cx);
    // Die Leiste zeigt den Stand selbst.
    assert!(shown(cx, "slot-window-inserts-0"));
    assert!(!shown(cx, "slot-window-mark-inserts-0"));
    // Schmale Spalten haben keine Leiste, dort bleibt die Marke.
    // Von breit nach schmal: beim Verbreitern käme die Stufe wegen der Hysterese nie vor.
    let mut narrow = false;
    for width in (700u16..=1300).rev().step_by(6) {
        cx.simulate_resize(size(px(f32::from(width)), px(900.0)));
        cx.run_until_parked();
        if shown(cx, "insert-cell-0") && !shown(cx, "slot-window-inserts-0") {
            narrow = true;
            assert!(shown(cx, "slot-window-mark-inserts-0"), "bei {width}");
            assert!(!shown(cx, "slot-window-mark-inserts-1"), "bei {width}");
        }
    }
    assert!(narrow);
    // Niedrige Zeilen haben auch die Marke nicht.
    cx.simulate_resize(size(px(1920.0), px(1600.0)));
    page.update(cx, |p, cx| p.set_row_heights("0:60", cx));
    cx.run_until_parked();
    assert!(!shown(cx, "slot-window-mark-inserts-0"));
}

#[gpui::test]
fn a_deviating_row_makes_the_header_mixed(cx: &mut TestAppContext) {
    let (page, _, cx) = open(cx);
    assert!(!shown(cx, "inserts-window-mixed"));
    set(&page, SlotColumn::Inserts, Some(VOCAL), SlotWindow::FJ, cx);
    assert!(shown(cx, "inserts-window-mixed"));
    assert!(!shown(cx, "sends-window-mixed"));
    page.read_with(cx, |p, _| {
        assert_eq!(p.header_window(SlotColumn::Inserts), None)
    });
    // Der Kopf setzt alle auf einmal, auch wenn seine Wahl schon galt.
    click(cx, "inserts-window-A-E");
    assert!(!shown(cx, "inserts-window-mixed"));
    assert_eq!(
        window_of(&page, SlotColumn::Inserts, Some(VOCAL), cx),
        SlotWindow::AE
    );
    assert_eq!(spec(&page, cx), "");
    set(&page, SlotColumn::Sends, Some(KEYS), SlotWindow::All, cx);
    click(cx, "sends-window-F-J");
    for owner in [VOCAL, KEYS] {
        assert_eq!(
            window_of(&page, SlotColumn::Sends, Some(owner), cx),
            SlotWindow::FJ
        );
        assert_eq!(row_height(cx, owner), TRACK_BIG_ROW_H);
    }
}

#[gpui::test]
fn the_track_menu_and_the_master_menu_pick_too(cx: &mut TestAppContext) {
    let (page, _, cx) = open(cx);
    let menu = |cx: &mut VisualTestContext, owner: &str| {
        let at = bounds(cx, owner).center();
        cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
        cx.run_until_parked();
    };
    menu(cx, "track-head-0");
    click(cx, "menu-slots-inserts-A-J");
    assert_eq!(
        window_of(&page, SlotColumn::Inserts, Some(VOCAL), cx),
        SlotWindow::All
    );
    assert!(!shown(cx, "track-menu"));
    menu(cx, "track-head-0");
    click(cx, "menu-slots-sends-F-J");
    assert_eq!(
        window_of(&page, SlotColumn::Sends, Some(VOCAL), cx),
        SlotWindow::FJ
    );
    // Send Spuren haben keine Sends.
    menu(cx, "track-head-2");
    assert!(shown(cx, "menu-slots-inserts-A-J"));
    assert!(!shown(cx, "menu-slots-sends-A-J"));
    page.update(cx, |p, cx| p.close_menu(cx));
    cx.run_until_parked();
    menu(cx, "master-name-cell");
    click(cx, "menu-slots-inserts-F-J");
    assert_eq!(
        window_of(&page, SlotColumn::Inserts, None, cx),
        SlotWindow::FJ
    );
    assert!(!shown(cx, "master-auto-menu"));
}

#[gpui::test]
fn new_duplicated_and_deleted_tracks_are_handled(cx: &mut TestAppContext) {
    let (page, events, cx) = open(cx);
    set(&page, SlotColumn::Inserts, Some(VOCAL), SlotWindow::All, cx);
    page.update(cx, |p, cx| p.add_track(TrackKind::Audio, cx));
    cx.run_until_parked();
    let ids = |cx: &mut VisualTestContext| {
        page.read_with(cx, |p, _| {
            p.project().tracks.iter().map(|t| t.id).collect::<Vec<_>>()
        })
    };
    let new = *ids(cx).iter().find(|id| id.0 > HALL.0).expect("neue Spur");
    assert_eq!(
        window_of(&page, SlotColumn::Inserts, Some(new), cx),
        SlotWindow::AE
    );
    assert_eq!(row_height(cx, new), TRACK_BIG_ROW_H);
    let before = ids(cx);
    events.borrow_mut().clear();
    page.update(cx, |p, cx| p.duplicate_track(VOCAL, cx));
    cx.run_until_parked();
    let copy = *ids(cx)
        .iter()
        .find(|id| !before.contains(id))
        .expect("Kopie");
    assert_eq!(
        window_of(&page, SlotColumn::Inserts, Some(copy), cx),
        SlotWindow::All
    );
    assert_eq!(row_height(cx, copy), TRACK_TALL_ROW_H);
    assert!(
        events
            .borrow()
            .iter()
            .any(|e| matches!(e, SongEvent::RowHeights))
    );
    assert_rows_match(&page, cx);
    page.update(cx, |p, cx| p.delete_track(copy, cx));
    cx.run_until_parked();
    let text = spec(&page, cx);
    assert_eq!(text, format!("i{}:aj", VOCAL.0));
    assert_rows_match(&page, cx);
}

#[gpui::test]
fn the_choice_comes_back_from_the_remembered_text(cx: &mut TestAppContext) {
    let (page, _, cx) = open(cx);
    set(&page, SlotColumn::Inserts, Some(KEYS), SlotWindow::All, cx);
    set(&page, SlotColumn::Sends, Some(VOCAL), SlotWindow::FJ, cx);
    page.update(cx, |p, cx| p.set_row_heights("0:200", cx));
    cx.run_until_parked();
    assert_eq!(
        window_of(&page, SlotColumn::Inserts, Some(KEYS), cx),
        SlotWindow::AE
    );
    page.update(cx, |p, cx| p.set_row_heights("0:200,i1:aj,s0:fj", cx));
    cx.run_until_parked();
    assert_eq!(
        window_of(&page, SlotColumn::Sends, Some(VOCAL), cx),
        SlotWindow::FJ
    );
    assert_eq!(row_height(cx, VOCAL), 200.0);
    assert_eq!(row_height(cx, KEYS), TRACK_TALL_ROW_H);
    assert_eq!(spec(&page, cx), "0:200,s0:fj,i1:aj");
    assert_rows_match(&page, cx);
}

#[gpui::test]
fn the_sidebar_view_has_slim_rows_per_track(cx: &mut TestAppContext) {
    let (page, _, cx) = open(cx);
    set(&page, SlotColumn::Inserts, Some(KEYS), SlotWindow::All, cx);
    page.update(cx, |p, cx| {
        p.set_track_view_mode(TrackViewMode::Sidebar, cx)
    });
    cx.run_until_parked();
    assert_eq!(row_height(cx, KEYS), crate::design::TRACK_SLIM_ROW_H);
    assert_rows_match(&page, cx);
    page.update(cx, |p, cx| {
        p.set_track_view_mode(TrackViewMode::Columns, cx)
    });
    cx.run_until_parked();
    assert_eq!(row_height(cx, KEYS), TRACK_TALL_ROW_H);
}

#[gpui::test]
fn an_effect_dropped_on_an_f_to_j_slot_of_another_track_lands_there(cx: &mut TestAppContext) {
    let (page, events, cx) = open(cx);
    set(&page, SlotColumn::Inserts, Some(KEYS), SlotWindow::FJ, cx);
    let from = bounds(cx, "insert-chip-0-1").center();
    // Der oberste Platz F, dicht an der Leiste der Zeile.
    let slot = bounds(cx, "insert-plus-1-5");
    let to = point(slot.right() - px(12.0), slot.top() + px(3.0));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_move(
        from + point(px(12.0), px(0.0)),
        Some(MouseButton::Left),
        Modifiers::default(),
    );
    cx.run_until_parked();
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::default());
    cx.run_until_parked();
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    let dropped: Vec<FxTarget> = events
        .borrow()
        .iter()
        .filter_map(|e| match e {
            SongEvent::FxDrop { target, .. } => Some(*target),
            _ => None,
        })
        .collect();
    assert_eq!(dropped, [FxTarget::Slot(KEYS, 5)]);
}

#[gpui::test]
fn the_track_menu_keeps_its_other_entries(cx: &mut TestAppContext) {
    let (page, _, cx) = open(cx);
    page.update(cx, |p, cx| {
        p.open_menu(VOCAL, point(px(100.0), px(200.0)), cx);
    });
    cx.run_until_parked();
    let item = format!("track-menu-item-{:?}", TrackMenuItem::Rename);
    assert!(shown(cx, &item));
    let menu = bounds(cx, "track-menu");
    for label in ["A-E", "F-J", "A-J"] {
        assert_inside(cx, &format!("menu-slots-inserts-{label}"), menu);
        assert_inside(cx, &format!("menu-slots-sends-{label}"), menu);
    }
}
