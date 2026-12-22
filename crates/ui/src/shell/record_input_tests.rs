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
            page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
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

/// Eine Aufnahme ohne Lauf der Position, deren Schreiber etwas zu melden hat.
#[gpui::test]
fn a_take_without_a_clip_still_reports_lost_samples(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    probe.push_recorded(crate::link::Recorded {
        path: Some("/r/rec-7.wav".into()),
        start: Tick(0),
        lead_micros: 0,
        wait_micros: None,
        note: Some("Aufnahme: 12 Samples verloren (Schreiber zu langsam)".into()),
        landing: crate::link::Landing::Armed,
    });
    shell.update(cx, |shell, cx| {
        shell.collect_recordings(cx);
        let (text, _) = shell.status.as_ref().expect("Meldung");
        assert!(text.contains("/r/rec-7.wav"), "{text}");
        assert!(text.contains("12 Samples verloren"), "{text}");
    });
}

/// Im Vorzähler spielt die Engine schon, die Position steht: der Kopf wartet mit ihr.
#[gpui::test]
fn the_playhead_waits_while_the_position_is_held(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    probe.set_position_held(true);
    probe.push_event(Event::Transport {
        playing: true,
        bpm: 120.0,
    });
    shell.update(cx, |shell, cx| {
        shell.state.poll(0.0);
        shell.forward_events(cx);
        shell.sync_typing(cx);
        let later = Instant::now() + Duration::from_secs(1);
        assert_eq!(shell.song_page.read(cx).playhead_at(later, cx), Tick(0));
        // Sobald die Position läuft, läuft auch der Kopf.
        probe.set_position_held(false);
        shell.sync_typing(cx);
        let later = Instant::now() + Duration::from_secs(1);
        assert!(shell.song_page.read(cx).playhead_at(later, cx) > Tick(0));
    });
}
