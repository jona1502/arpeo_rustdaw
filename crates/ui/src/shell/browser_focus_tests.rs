//! Wohin die Tasten gehen, nachdem man im Browser geklickt oder von dort etwas gezogen hat.

use std::path::Path;
use std::sync::Arc;

use gpui::{
    ExternalPaths, FileDropEvent, Modifiers, Pixels, Point, TestAppContext, VisualTestContext,
    point,
};

use super::*;
use crate::bpm_ask::BpmAnswer;
use crate::layout_tests::bounds;
use crate::mock::{MockEngine, demo_rows};
use crate::song::import::{AudioInfo as FileInfo, AudioProbe, ProbeError};

struct Probe;

impl AudioProbe for Probe {
    fn probe(&self, _path: &Path) -> Result<FileInfo, ProbeError> {
        Ok(FileInfo {
            duration_seconds: 2.0,
            peaks: vec![0.5],
            detail: None,
        })
    }
}

/// Eine Stelle in der Zeitleiste, unter allen Spuren.
const LANE: Point<Pixels> = point(px(1200.0), px(520.0));

/// Eine leere Shell mit einer Datei in der Liste "Abgelegt" des Browsers.
fn open(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.bind_keys(crate::global_key_bindings());
        crate::timeline::actions::bind_keys(cx);
    });
    let link = Box::new(MockEngine::new(demo_rows()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(gpui::size(px(1280.0), px(800.0)));
    shell.update(cx, |shell, cx| {
        shell.prefs.set_bpm_answer(Some(BpmAnswer::Skip));
        shell.set_audio_probe(Arc::new(Probe), cx);
    });
    drop_from_outside(point(px(100.0), px(300.0)), cx);
    (shell, cx)
}

fn drop_from_outside(position: Point<Pixels>, cx: &mut VisualTestContext) {
    let paths = ExternalPaths(vec!["/m/a.wav".into()].into());
    cx.simulate_event(FileDropEvent::Entered { position, paths });
    cx.simulate_event(FileDropEvent::Pending { position });
    cx.simulate_event(FileDropEvent::Submit { position });
    cx.run_until_parked();
}

fn keys(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn click(id: &str, cx: &mut VisualTestContext) {
    let at = bounds(cx, id).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

fn clips(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |s, cx| {
        let tracks = &s.song_page.read(cx).project().tracks;
        tracks.iter().map(|t| t.clips.len()).sum()
    })
}

/// Filtertext und ob die Wiedergabe läuft oder auf das Laden wartet.
fn typed_or_played(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (String, bool) {
    shell.read_with(cx, |s, cx| {
        let plays = s.state.transport.playing || s.state.play_waiting();
        (s.browser.read(cx).filter().to_owned(), plays)
    })
}

#[gpui::test]
fn the_space_bar_plays_after_a_file_was_dragged_into_the_timeline(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    // Der Filter hatte den Fokus, der Zug nimmt ihn mit in die Zeitleiste.
    click("browser-filter", cx);
    let from = bounds(cx, "browser-file-0").center();
    let none = Modifiers::default();
    cx.simulate_mouse_down(from, MouseButton::Left, none);
    for at in [from + point(px(20.0), px(5.0)), LANE] {
        cx.simulate_mouse_move(at, MouseButton::Left, none);
    }
    cx.simulate_mouse_up(LANE, MouseButton::Left, none);
    cx.run_until_parked();
    assert_eq!(clips(&shell, cx), 1, "die Datei liegt im Song");
    let in_timeline =
        cx.update(|window, cx| shell.read(cx).song_page.read(cx).has_focus(window, cx));
    assert!(in_timeline);
    keys("space", cx);
    assert_eq!(typed_or_played(&shell, cx), (String::new(), true));
}

#[gpui::test]
fn the_space_bar_plays_after_a_drop_from_the_file_manager(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    click("browser-filter", cx);
    drop_from_outside(LANE, cx);
    assert_eq!(clips(&shell, cx), 1);
    keys("space", cx);
    assert_eq!(typed_or_played(&shell, cx), (String::new(), true));
}

#[gpui::test]
fn a_click_on_a_file_leaves_the_filter_alone(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    click("browser-file-0", cx);
    keys("a space", cx);
    assert_eq!(typed_or_played(&shell, cx), (String::new(), true));
}

#[gpui::test]
fn the_filter_takes_text_once_it_is_clicked(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    click("browser-file-0", cx);
    click("browser-filter", cx);
    keys("a space w backspace", cx);
    assert_eq!(typed_or_played(&shell, cx), ("a ".to_owned(), false));
}
