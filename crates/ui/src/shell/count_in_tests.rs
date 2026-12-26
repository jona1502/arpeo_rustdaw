//! Vorzählen vor der Aufnahme (ADR 0027, Nachtrag "3 2 1"): welche Starts zählen, die Zahl über
//! der Seite und der Abbruch.

use gpui::{Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px, size};

use super::*;
use crate::chrome::popup::TransportPopup;
use crate::link::RecordingLink;
use crate::mock::demo_rows;
use crate::song::publish::CountIn;

fn open(cx: &mut TestAppContext) -> (Entity<Shell>, RecordingLink, &mut VisualTestContext) {
    let probe = RecordingLink::new();
    let link = Box::new(probe.clone());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    // Breit genug, dass die Mitte der Seite über der Zeitleiste liegt.
    cx.simulate_resize(size(px(2400.0), px(1200.0)));
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
                project
                    .tracks
                    .iter_mut()
                    .filter(|t| t.kind == TrackKind::Audio)
                    .for_each(|t| t.rec_arm = true);
            });
        });
    });
    cx.run_until_parked();
    (shell, probe, cx)
}

/// Die Engine spielt und zählt `beat`.
fn counting(
    shell: &Entity<Shell>,
    probe: &RecordingLink,
    beat: Option<u32>,
    cx: &mut VisualTestContext,
) {
    probe.set_position_held(beat.is_some());
    probe.set_count_in_beat(beat);
    probe.push_event(Event::Transport {
        playing: true,
        bpm: 120.0,
    });
    shell.update(cx, |shell, cx| shell.tick(cx));
    cx.run_until_parked();
}

fn stopped(probe: &RecordingLink) {
    probe.set_count_in_beat(None);
    probe.set_position_held(false);
    probe.push_event(Event::Transport {
        playing: false,
        bpm: 120.0,
    });
}

#[gpui::test]
fn only_a_recording_counts_in(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    shell.update(cx, |shell, cx| {
        shell.pick_count_in(CountIn::ThreeBeats, cx);
        shell.play(cx);
        assert_eq!(probe.counted_plays(), [false], "Abspielen zählt nicht");
        shell.stop(cx);
        shell.toggle_recording(cx);
        assert_eq!(probe.counted_plays(), [false, true]);
        shell.stop(cx);
        shell.toggle_play(cx);
        assert_eq!(
            probe.counted_plays(),
            [false, true, false],
            "danach nicht mehr"
        );
        shell.stop(cx);
        shell.toggle_count_in_play(cx);
        shell.toggle_play(cx);
        assert_eq!(
            probe.counted_plays().last(),
            Some(&true),
            "mit dem Haken schon"
        );
    });
}

#[gpui::test]
fn a_waiting_play_counts_in_once_it_belongs_to_a_recording(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    shell.update(cx, |shell, cx| {
        shell.state.request_play(Instant::now(), false);
        shell.toggle_recording(cx);
        assert!(probe.counted_plays().is_empty());
        shell.sync_clip_loads(Instant::now(), cx);
        assert_eq!(probe.counted_plays(), [true]);
    });
}

#[gpui::test]
fn midi_and_master_recordings_count_in_too(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    shell.update(cx, |shell, cx| {
        shell.record_master = true;
        shell.toggle_recording(cx);
        assert_eq!(probe.counted_plays(), [true], "Master");
        shell.stop(cx);
        // Ohne Audio Spur ist der Knopf nur scharf, das Play danach nimmt die Noten auf.
        shell.record_master = false;
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                project.tracks.iter_mut().for_each(|t| t.rec_arm = false);
            });
        });
        shell.toggle_recording(cx);
        shell.play(cx);
        assert_eq!(probe.counted_plays(), [true, true], "MIDI");
    });
}

#[gpui::test]
fn the_number_follows_the_engine_and_lets_clicks_through(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    shell.update(cx, |shell, cx| shell.toggle_recording(cx));
    assert!(cx.debug_bounds("count-in").is_none());
    for beat in [3, 2, 1] {
        counting(&shell, &probe, Some(beat), cx);
        shell.update(cx, |shell, _| assert_eq!(shell.count_in.beat, Some(beat)));
        assert!(cx.debug_bounds("count-in").is_some(), "{beat}");
    }
    // Der Klick auf die Zahl erreicht die Zeitleiste darunter und bricht nichts ab.
    let at = cx.debug_bounds("count-in").expect("Zahl").center();
    let focused = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.update_in(cx, |shell, window, cx| {
            shell.song_page.read(cx).has_focus(window, cx)
        })
    };
    assert!(!focused(&shell, cx));
    cx.simulate_click(at, Modifiers::default());
    assert!(focused(&shell, cx), "die Seite bekam den Klick");
    counting(&shell, &probe, None, cx);
    assert!(cx.debug_bounds("count-in").is_none(), "mit dem Song weg");
}

#[gpui::test]
fn escape_and_a_second_click_on_record_cancel_like_stop(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    for escape in [true, false] {
        shell.update(cx, |shell, cx| shell.toggle_recording(cx));
        counting(&shell, &probe, Some(3), cx);
        let sent = probe.sent().len();
        // Die echte Brücke meldet nach dem Stop sofort keine Zahl mehr.
        stopped(&probe);
        probe.set_count_in_beat(Some(3));
        if escape {
            cx.simulate_keystrokes("escape");
        } else {
            shell.update(cx, |shell, cx| shell.toggle_recording(cx));
        }
        assert!(probe.sent()[sent..].contains(&Command::Stop));
        assert_eq!(probe.record_calls().last(), Some(&"stop"));
        stopped(&probe);
        shell.update(cx, |shell, cx| shell.tick(cx));
        cx.run_until_parked();
        shell.update(cx, |shell, _| {
            assert!(!shell.chrome.recording && !shell.capturing);
            assert_eq!(shell.count_in.beat, None);
            assert!(shell.count_in.keys.is_none(), "Escape ist wieder frei");
        });
        assert!(cx.debug_bounds("count-in").is_none());
    }
}

#[gpui::test]
fn a_right_click_on_record_opens_the_choice_and_remembers_it(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    let at = cx.debug_bounds("tr-rec").expect("Knopf").center();
    cx.simulate_mouse_move(at, None, Modifiers::default());
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
    shell.update(cx, |shell, _| {
        assert_eq!(shell.chrome.popup, Some(TransportPopup::CountIn));
        assert!(!shell.chrome.recording && probe.record_calls().is_empty());
    });
    let row = cx.debug_bounds("popup-count-in-play").expect("Haken");
    // Die Zeilen der Auswahl liegen darüber: Aus, 3 2 1, 1 Takt, 2 Takte.
    let three = point(row.center().x, row.top() - px(9.0 + 2.5 * 28.0));
    cx.simulate_click(three, Modifiers::default());
    cx.simulate_click(row.center(), Modifiers::default());
    shell.update(cx, |shell, _| {
        let click = shell.prefs.click_settings();
        assert_eq!(click.count_in, CountIn::ThreeBeats);
        assert!(click.count_in_play);
        assert_eq!(shell.chrome.click, click);
    });
}
