//! Aufnahme in der Shell (ADR 0027): was die Aufnahme Taste mit einem wartenden Play macht und
//! was die Statuszeile nach dem Stopp sagt.

use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::link::RecordingLink;
use crate::mock::demo_rows;

fn open(cx: &mut TestAppContext) -> (Entity<Shell>, RecordingLink, &mut VisualTestContext) {
    let probe = RecordingLink::new();
    let link = Box::new(probe.clone());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.load_demo(cx);
            page.edit_project(cx, |project| {
                project
                    .tracks
                    .iter_mut()
                    .filter(|t| t.kind == rustdaw_model::TrackKind::Audio)
                    .for_each(|t| t.rec_arm = true);
            });
        });
    });
    cx.run_until_parked();
    (shell, probe, cx)
}

/// Aufnahme, während "Lädt…" steht: das Play bleibt vorgemerkt und geht später hinaus.
fn record_while_loading(cx: &mut TestAppContext, master: bool, call: &str) {
    let (shell, probe, cx) = open(cx);
    shell.update(cx, |shell, cx| {
        shell.record_master = master;
        shell.state.request_play(Instant::now(), false);
        assert!(shell.state.play_waiting());
        shell.toggle_recording(cx);
        assert_eq!(probe.record_calls(), [call], "die Aufnahme läuft");
        assert!(shell.state.play_waiting(), "das Play wartet weiter");
        assert!(!probe.sent().contains(&Command::Play));
        assert!(shell.state.poll_play_wait(Instant::now(), true));
        assert!(probe.sent().contains(&Command::Play));
        assert_eq!(probe.record_calls(), [call]);
    });
}

#[gpui::test]
fn recording_the_input_while_loading_keeps_the_pending_play(cx: &mut TestAppContext) {
    record_while_loading(cx, false, "start");
}

#[gpui::test]
fn recording_the_master_while_loading_keeps_the_pending_play(cx: &mut TestAppContext) {
    record_while_loading(cx, true, "start_master");
}

#[gpui::test]
fn recording_from_stop_still_starts_the_playback(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    shell.update(cx, |shell, cx| {
        shell.toggle_recording(cx);
        assert!(probe.sent().contains(&Command::Play) || shell.state.play_waiting());
    });
}
