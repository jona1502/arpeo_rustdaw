//! Loop Aufnahme in der Shell, während die Songposition noch steht (ADR 0038): ein Sprung beim
//! Warten verschiebt nur den Start, ein Stopp beim Warten legt nichts an.

use gpui::{TestAppContext, VisualTestContext};

use super::*;
use crate::link::RecordingLink;
use crate::mock::demo_rows;

/// Scharfe Audio Spuren und Schleife an.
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
        shell.set_looping(true, cx);
    });
    cx.run_until_parked();
    (shell, probe, cx)
}

fn transport(probe: &RecordingLink, shell: &mut Shell, cx: &mut Context<Shell>) {
    probe.push_event(Event::Transport {
        playing: true,
        bpm: 120.0,
    });
    shell.state.poll(0.0);
    shell.forward_events(cx);
}

#[gpui::test]
fn a_seek_while_loading_keeps_the_loop_take(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(cx);
    shell.update(cx, |shell, cx| {
        shell.state.request_play(Instant::now(), false);
        shell.toggle_recording(cx);
        let range = shell.loop_take.expect("Schleife gemerkt");
        shell.seek(Tick(range.0.0 + 960), cx);
        assert_eq!(shell.loop_take, Some(range));
    });
}

#[gpui::test]
fn a_seek_during_the_count_in_keeps_the_loop_take_a_later_one_does_not(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    shell.update(cx, |shell, cx| {
        probe.set_position_held(true);
        transport(&probe, shell, cx);
        shell.toggle_recording(cx);
        let range = shell.loop_take.expect("Schleife gemerkt");
        shell.seek(Tick(range.0.0 + 960), cx);
        assert_eq!(shell.loop_take, Some(range));
        // Läuft die Position, passt die Datei nach einem Sprung nicht mehr zu Durchgängen.
        probe.set_position_held(false);
        shell.seek(range.0, cx);
        assert_eq!(shell.loop_take, None);
    });
}

#[gpui::test]
fn stopping_during_the_count_in_makes_no_takes_and_no_clip(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    let clips = |shell: &Shell, cx: &App| {
        let tracks = &shell.song_page.read(cx).project().tracks;
        let clips: usize = tracks.iter().map(|t| t.clips.len()).sum();
        let groups: usize = tracks.iter().map(|t| t.take_groups.len()).sum();
        (clips, groups)
    };
    shell.update(cx, |shell, cx| {
        probe.set_position_held(true);
        transport(&probe, shell, cx);
        let before = clips(shell, cx);
        shell.toggle_recording(cx);
        shell.toggle_recording(cx);
        probe.push_recorded(crate::link::Recorded {
            path: Some("/r/rec-8.wav".into()),
            start: Tick(0),
            lead_micros: 0,
            wait_micros: None,
            note: None,
            landing: crate::link::Landing::Armed,
        });
        shell.collect_recordings(cx);
        assert_eq!(clips(shell, cx), before);
        assert_eq!(shell.loop_take, None);
        assert!(shell.status.is_some());
    });
}
