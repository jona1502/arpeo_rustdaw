//! Die Fader im Vollbild Mixer mit der Maus.

use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point};

use super::*;
use crate::mock::{MockEngine, demo_rows};

fn open(cx: &mut TestAppContext) -> (Entity<Shell>, TrackId, &mut VisualTestContext) {
    let link = Box::new(MockEngine::new(demo_rows()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(gpui::size(px(1600.0), px(1000.0)));
    let track = shell.update(cx, |shell, cx| {
        let track = shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
                project.tracks[0].volume_db = -12.0;
                project.tracks[0].id
            })
        });
        shell.toggle_full_mixer(cx);
        track
    });
    cx.run_until_parked();
    (shell, track, cx)
}

fn bounds(name: &str, id: TrackId, cx: &mut VisualTestContext) -> gpui::Bounds<gpui::Pixels> {
    let id: &'static str = Box::leak(format!("full-mixer-{name}-{}", id.0).into_boxed_str());
    cx.debug_bounds(id).expect(id)
}

fn volume(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> f32 {
    shell.read_with(cx, |shell, cx| {
        shell.song_page.read(cx).project().tracks[0].volume_db
    })
}

#[gpui::test]
fn a_click_on_a_fader_sets_the_level_under_the_mouse(cx: &mut TestAppContext) {
    let (shell, track, cx) = open(cx);
    let thumb = bounds("thumb", track, cx).center();
    cx.simulate_click(thumb, Modifiers::default());
    cx.run_until_parked();
    let same = volume(&shell, cx);
    assert!((same + 12.0).abs() < 0.5, "auf der Kappe: {same} dB");
    let rail = bounds("fader", track, cx);
    cx.simulate_click(point(rail.center().x, rail.top()), Modifiers::default());
    cx.run_until_parked();
    let top = volume(&shell, cx);
    assert!(top > 5.0, "ganz oben: {top} dB");
}

/// Loslassen vor dem nächsten Bild beendet den Zug: danach folgt der Fader wieder dem Projekt.
#[gpui::test]
fn a_quick_click_does_not_hold_the_fader(cx: &mut TestAppContext) {
    let (shell, track, cx) = open(cx);
    let before = bounds("thumb", track, cx);
    let rail = bounds("fader", track, cx);
    let at = point(rail.center().x, rail.top());
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_ne!(bounds("thumb", track, cx), before);
    shell.update(cx, |shell, cx| shell.undo(cx));
    cx.run_until_parked();
    assert_eq!(volume(&shell, cx), -12.0);
    assert_eq!(bounds("thumb", track, cx), before);
}
