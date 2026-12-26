//! Instrumente, Zustand, Fenster und Neustart über den echten Host Prozess, mit dem Test
//! Synthesizer aus `examples/test_plugins.rs` (ADR 0023, Stufe 3).
#![cfg(target_os = "linux")]

mod common;

use std::time::{Duration, Instant};

use common::*;
use rustdaw_plugins::client::{
    Control, DryReason, HostError, Note, PluginAudio, PluginControl, Processed, Transport,
};

const SLACK: Duration = Duration::from_secs(2);
const LEVEL: u32 = 1;
const TICKS: u32 = 2;
const DELAY: u32 = 3;

fn on(offset: u32, key: u8, velocity: f32) -> Note {
    Note {
        offset,
        key,
        velocity,
        on: true,
    }
}

fn off(offset: u32, key: u8) -> Note {
    Note {
        on: false,
        ..on(offset, key, 0.0)
    }
}

/// Ein Block ohne Eingang, beide Seiten.
fn block(audio: &mut PluginAudio) -> (Vec<f32>, Vec<f32>) {
    let silent = [0.0f32; 64];
    let (mut l, mut r) = (vec![9.0; 64], vec![9.0; 64]);
    let got = audio.process([&silent, &silent], [&mut l, &mut r], SLACK);
    assert_eq!(got, Processed::Wet);
    (l, r)
}

fn near(got: f32, want: f32) -> bool {
    (got - want).abs() < 1e-3
}

fn param(control: &mut PluginControl, id: u32) -> f64 {
    let params = control.params().unwrap();
    params.iter().find(|p| p.id == id).unwrap().value
}

fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !done() {
        assert!(Instant::now() < until, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn a_second_output_is_read_after_each_block() {
    let (control, mut audio) = start(SYNTH_ID, 64);
    assert_eq!(control.caps().outputs, 1);
    let (mut l, mut r) = ([9.0; 64], [9.0; 64]);
    assert!(!audio.extra(0, &mut l, &mut r), "noch kein Block");
    block(&mut audio);
    assert!(audio.extra(0, &mut l, &mut r));
    assert_eq!((l, r), ([0.125; 64], [-0.125; 64]));
}

#[test]
fn a_wheel_turned_back_while_the_plugin_got_no_blocks_ends_at_rest() {
    let (_control, mut audio) = start(SYNTH_ID, 64);
    audio.note(on(0, 60, 0.5));
    block(&mut audio);
    let turn = |audio: &mut PluginAudio, number, value| {
        audio.control(Control {
            offset: 0,
            number,
            value,
        });
    };
    for i in 0..3000 {
        turn(&mut audio, Control::PITCH, i);
        turn(&mut audio, Control::MODULATION, 90);
    }
    turn(&mut audio, Control::PITCH, 8192);
    turn(&mut audio, Control::MODULATION, 0);
    block(&mut audio);
    block(&mut audio);
    let level = block(&mut audio).0[63];
    assert!(near(level, 0.5), "{level}");
}

#[test]
fn notes_start_and_end_on_their_frame() {
    let (control, mut audio) = start(SYNTH_ID, 64);
    assert!(control.caps().notes && control.caps().state);
    assert_eq!(block(&mut audio).0, vec![0.0; 64]);
    audio.note(on(16, 60, 0.5));
    audio.note(on(32, 64, 0.25));
    audio.note(off(48, 60));
    let (l, _) = block(&mut audio);
    for (i, &s) in l.iter().enumerate() {
        let want = match i {
            0..16 => 0.0,
            16..32 => 0.5,
            32..48 => 0.75,
            _ => 0.25,
        };
        assert!(near(s, want), "Frame {i}: {s} statt {want}");
    }
    assert!(near(block(&mut audio).0[0], 0.25), "klingt weiter");
    audio.all_notes_off();
    assert_eq!(block(&mut audio).0, vec![0.0; 64]);
}

#[test]
fn notes_of_a_lost_block_come_with_the_next() {
    let (_control, mut audio) = start(SYNTH_ID, 64);
    audio.note(on(0, 60, 1.0));
    block(&mut audio);
    // Ein ungültiger Block geht nicht zum Host, das Loslassen bleibt im Ring.
    audio.note(off(5, 60));
    let got = audio.process([&[], &[]], [&mut [], &mut []], SLACK);
    assert_eq!(got, Processed::Dry(DryReason::BadBlock));
    assert!(near(block(&mut audio).0[63], 0.0));
}

#[test]
fn a_full_ring_lets_every_note_go() {
    let (_control, mut audio) = start(SYNTH_ID, 64);
    for i in 0..3000u32 {
        audio.note(on(0, (i % 128) as u8, 1.0));
    }
    block(&mut audio);
    audio.all_notes_off();
    assert_eq!(block(&mut audio).0, vec![0.0; 64]);
}

#[test]
fn notes_before_a_panic_do_not_sound_after_it() {
    let (_control, mut audio) = start(SYNTH_ID, 64);
    // Der Block dieser Note fällt aus, dann kommt Stopp.
    audio.note(on(0, 60, 1.0));
    audio.all_notes_off();
    audio.note(on(0, 64, 0.25));
    assert!(near(block(&mut audio).0[63], 0.25), "nur die Note danach");
}

#[test]
fn the_transport_reaches_the_plugin() {
    let (_control, mut audio) = start(SYNTH_ID, 64);
    audio.set_transport(Transport {
        playing: true,
        tempo: 120.0,
        beats: 6.5,
        seconds: 3.25,
    });
    assert_eq!(block(&mut audio).1, vec![6.5; 64]);
    audio.set_transport(Transport::default());
    assert_eq!(block(&mut audio).1, vec![0.0; 64]);
}

#[test]
fn state_moves_to_another_instance() {
    let (mut control, _audio) = start(SYNTH_ID, 64);
    control.set_param(LEVEL, 0.25).unwrap();
    // Ohne einen einzigen Block kommt der Wert über `params.flush` an.
    wait_for("Parameter ohne Block", || {
        param(&mut control, LEVEL) == 0.25
    });
    let level = control.params().unwrap().remove(0);
    assert_eq!((level.text.as_str(), level.hidden), ("25 %", false));
    let state = control.save_state().unwrap();

    let (mut other, mut audio) = start(SYNTH_ID, 64);
    other.load_state(&state).unwrap();
    assert_eq!(param(&mut other, LEVEL), 0.25);
    audio.note(on(0, 60, 1.0));
    assert!(near(block(&mut audio).0[0], 0.25));
    let broken = other.load_state(&[1, 2, 3]);
    assert!(matches!(broken, Err(HostError::Failed(_))), "{broken:?}");
    assert_eq!(param(&mut other, LEVEL), 0.25, "Kanal bleibt im Takt");
}

#[test]
fn a_plugin_without_state_says_so() {
    let (mut control, _audio) = start(GAIN_ID, 64);
    let caps = control.caps();
    assert!(!caps.state && !caps.notes && !caps.gui);
    assert!(matches!(control.save_state(), Err(HostError::Failed(_))));
    assert!(matches!(control.open_gui("x"), Err(HostError::Failed(_))));
}

#[test]
fn a_new_latency_restarts_the_plugin_in_place() {
    let (mut control, mut audio) = start(SYNTH_ID, 64);
    assert_eq!(control.status().unwrap().latency, 0);
    control.set_param(DELAY, 100.0).unwrap();
    wait_for("neue Latenz", || control.status().unwrap().latency == 100);
    audio.note(on(0, 60, 0.5));
    let silent = [0.0f32; 64];
    let (mut l, mut r) = ([0.0f32; 64], [0.0f32; 64]);
    wait_for("Audio nach dem Neustart", || {
        audio.process([&silent, &silent], [&mut l, &mut r], SLACK) == Processed::Wet
    });
    assert!(near(l[0], 0.5));
}

#[test]
fn a_younger_audio_half_takes_over() {
    let (control, mut old) = start(SYNTH_ID, 64);
    old.note(on(0, 60, 1.0));
    block(&mut old);
    let mut new = control.audio();
    let input = ramp(64);
    let (mut l, mut r) = (vec![0.0; 64], vec![0.0; 64]);
    let got = old.process([&input.0, &input.1], [&mut l, &mut r], SLACK);
    assert_eq!(got, Processed::Dry(DryReason::Superseded));
    assert_eq!((l, r), input);
    old.note(on(0, 61, 1.0)); // ohne Wirkung
    assert_eq!(block(&mut new).0, vec![0.0; 64], "alte Noten enden");
}

#[test]
fn the_audio_thread_of_the_host_is_known() {
    let (control, _audio) = start(SYNTH_ID, 64);
    wait_for("Kennung", || control.audio_thread().is_some());
    let tid = control.audio_thread().unwrap();
    let task = format!("/proc/{}/task/{tid}/comm", control.pid());
    assert_eq!(
        std::fs::read_to_string(task).unwrap().trim(),
        "plugin-audio"
    );
}

/// Braucht einen X Server. Ohne `DISPLAY` meldet der Host, dass es kein Fenster gibt.
#[test]
fn the_window_opens_ticks_and_closes() {
    let (mut control, _audio) = start(SYNTH_ID, 64);
    if std::env::var_os("DISPLAY").is_none() {
        assert!(!control.caps().gui);
        assert!(matches!(control.open_gui("x"), Err(HostError::Failed(_))));
        return;
    }
    assert!(control.caps().gui);
    control.open_gui("Test Synth, Spur 1 ä").unwrap();
    let status = control.status().unwrap();
    assert!(status.gui_open && status.changed);
    assert!(!control.status().unwrap().changed, "nur einmal gemeldet");
    wait_for("Zeitgeber", || param(&mut control, TICKS) > 3.0);
    control.open_gui("noch einmal").unwrap();
    control.close_gui().unwrap();
    assert!(!control.status().unwrap().gui_open);
    let ticks = param(&mut control, TICKS);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(param(&mut control, TICKS), ticks, "Zeitgeber abgemeldet");
    control.close_gui().unwrap();
}

/// Der Zustand direkt nach einem gesetzten Regler enthält ihn schon, auch ohne laufende Blöcke.
#[test]
fn a_state_saved_right_after_a_change_contains_it() {
    let (mut first, _audio) = start(SYNTH_ID, 64);
    first.set_param(LEVEL, 0.125).unwrap();
    let state = first.save_state().unwrap();
    let (mut second, _audio) = start(SYNTH_ID, 64);
    second.load_state(&state).unwrap();
    assert_eq!(param(&mut second, LEVEL), 0.125);
}

#[test]
fn automation_moves_a_parameter_from_the_next_block_on() {
    let (mut control, mut audio) = start(SYNTH_ID, 64);
    let params = control.params().unwrap();
    let automatable = |id| params.iter().find(|p| p.id == id).unwrap().automatable;
    assert!(automatable(LEVEL) && !automatable(TICKS));
    audio.note(on(0, 60, 1.0));
    assert!(audio.automate(LEVEL, 0.25));
    assert!(
        near(block(&mut audio).0[0], 0.25),
        "gilt ab dem ersten Frame"
    );
    // Der letzte Wert gewinnt, unbekannte und feste Parameter bleiben ohne Folge.
    for (id, value) in [(LEVEL, 0.9), (77, 0.1), (TICKS, 0.7), (LEVEL, 0.5)] {
        assert!(audio.automate(id, value));
    }
    assert!(near(block(&mut audio).0[0], 0.5));
    assert_eq!(param(&mut control, TICKS), 0.0);
    // Ohne Blöcke läuft der Ring voll und nimmt nichts mehr an, danach geht es weiter.
    let taken = (0..3000).filter(|_| audio.automate(LEVEL, 1.0)).count();
    assert!((1024..3000).contains(&taken), "{taken}");
    assert!(near(block(&mut audio).0[0], 1.0));
    assert!(audio.automate(LEVEL, 0.0));
    assert!(near(block(&mut audio).0[0], 0.0));
}

/// Ruht das Plugin (umgangen oder still), kommt die Automation trotzdem an. Was der Nutzer danach
/// setzt, gilt.
#[test]
fn automation_reaches_a_resting_plugin_before_a_later_change_by_hand() {
    let (mut control, mut audio) = start(SYNTH_ID, 64);
    audio.note(on(0, 60, 1.0));
    block(&mut audio);
    assert!(audio.automate(LEVEL, 0.25));
    wait_for("ohne Block", || {
        near(param(&mut control, LEVEL) as f32, 0.25)
    });
    assert!(audio.automate(LEVEL, 0.5));
    control.set_param(LEVEL, 0.75).unwrap();
    assert!(near(block(&mut audio).0[0], 0.75));
}

#[test]
fn the_wheels_reach_the_instrument() {
    let (_control, mut audio) = start(SYNTH_ID, 64);
    audio.note(on(0, 60, 1.0));
    check_wheels(&mut audio);
}
