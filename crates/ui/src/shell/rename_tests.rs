//! Umbenennen am Ort: der alte Name ist markiert, die erste Taste ersetzt ihn.

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use super::*;
use crate::layout_tests::bounds;
use crate::mock::{MockEngine, demo_rows};
use crate::song::track_ops::{TrackManageEdit, rename_edit};

/// Eine Shell mit einer gewählten Spur "Gesang".
fn open(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.bind_keys(crate::global_key_bindings());
        crate::timeline::actions::bind_keys(cx);
    });
    let link = Box::new(MockEngine::new(demo_rows()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(gpui::size(px(1600.0), px(900.0)));
    cx.update(|window, cx| {
        let focus = shell.read(cx).focus_handle().clone();
        window.focus(&focus, cx);
    });
    shell.update(cx, |shell, cx| {
        shell.run_command(TRACK_ADD_AUDIO, cx);
        shell.song_page.update(cx, |page, cx| {
            let id = page.project().tracks[0].id;
            let edit = rename_edit(page.project(), id, "Gesang").expect("neuer Name");
            page.apply_manage(TrackManageEdit::Rename(edit), cx);
            page.select_track(Some(id), cx);
        });
    });
    cx.run_until_parked();
    (shell, cx)
}

fn keys(keys: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(keys);
    cx.run_until_parked();
}

fn name(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |s, cx| {
        s.song_page.read(cx).project().tracks[0].name.clone()
    })
}

#[gpui::test]
fn typing_replaces_the_name_of_a_track(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    keys("f2", cx);
    keys("b a s s enter", cx);
    assert_eq!(name(&shell, cx), "bass");
}

#[gpui::test]
fn the_arrow_keys_keep_the_old_name_and_ctrl_a_marks_it_again(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    keys("f2", cx);
    keys("right space 2 enter", cx);
    assert_eq!(name(&shell, cx), "Gesang 2");
    keys("f2", cx);
    keys("right 3 ctrl-a l i v e enter", cx);
    assert_eq!(name(&shell, cx), "live");
    keys("f2", cx);
    keys("x escape", cx);
    assert_eq!(name(&shell, cx), "live");
}

/// Doppelklick auf den Namen am Kanalzug `place`, dann tippen.
fn rename_in(place: &str, command: CommandId, cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    let id = shell.read_with(cx, |s, cx| s.song_page.read(cx).project().tracks[0].id.0);
    shell.update(cx, |shell, cx| shell.run_command(command, cx));
    cx.run_until_parked();
    let position = bounds(cx, &format!("{place}-{id}")).center();
    cx.simulate_event(MouseDownEvent {
        button: MouseButton::Left,
        position,
        modifiers: Modifiers::default(),
        click_count: 2,
        first_mouse: false,
    });
    cx.run_until_parked();
    keys("l i v e space 2 enter", cx);
    assert_eq!(name(&shell, cx), "live 2");
}

#[gpui::test]
fn typing_replaces_the_name_in_the_mixer(cx: &mut TestAppContext) {
    rename_in("mixer-name", VIEW_MIXER, cx);
}

#[gpui::test]
fn typing_replaces_the_name_in_the_full_mixer(cx: &mut TestAppContext) {
    rename_in("full-mixer-name", VIEW_MIXER_FULL, cx);
}
