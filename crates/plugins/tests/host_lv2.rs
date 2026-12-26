//! LV2 über den echten Scanner und Host Prozess, mit den Plugins aus `examples/test_lv2.rs`
//! (ADR 0058).
#![cfg(target_os = "linux")]

mod common;

use std::time::{Duration, Instant};

use common::*;
use rustdaw_plugins::client::{
    Control, HostConfig, HostError, Note, PluginAudio, PluginControl, Processed, Transport, spawn,
};
use rustdaw_plugins::scanner::{DEFAULT_TIMEOUT, ScanCommand, run_scan};
use rustdaw_plugins::{PluginFormat, PluginKind};

const SLACK: Duration = Duration::from_secs(2);
const LV2_GAIN_PARAM: u32 = 5;
const TICKS: u32 = 8;

fn block(audio: &mut PluginAudio, left: f32, right: f32) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (vec![9.0; 64], vec![9.0; 64]);
    let got = audio.process([&[left; 64], &[right; 64]], [&mut l, &mut r], SLACK);
    assert_eq!(got, Processed::Wet);
    (l, r)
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
fn the_scanner_reads_a_bundle() {
    let scanner = ScanCommand::new(env!("CARGO_BIN_EXE_rustdaw-plugin-scan"));
    let found = run_scan(&scanner, &lv2_bundle(), DEFAULT_TIMEOUT).unwrap();
    let find = |id: &str| found.iter().find(|p| p.id == id).unwrap();
    let gain = find(LV2_GAIN);
    assert_eq!(gain.format, PluginFormat::Lv2);
    assert_eq!(
        (gain.name.as_str(), gain.vendor.as_str()),
        ("Test Gain", "Arpeo")
    );
    assert_eq!(gain.version, "2.4");
    assert_eq!(gain.path, lv2_bundle());
    assert_eq!(gain.kind(), PluginKind::AudioEffect);
    assert_eq!(find(LV2_SYNTH).kind(), PluginKind::Instrument);
    assert_eq!(found.len(), 4);
}

#[test]
fn an_effect_processes_and_keeps_its_sidechain_silent() {
    let (mut control, mut audio) = start_lv2(LV2_GAIN, 64);
    assert_eq!(control.startup_latency(), 32);
    assert!(control.caps().state && !control.caps().notes);
    assert_eq!(
        block(&mut audio, 0.25, -0.5),
        (vec![0.25; 64], vec![-0.5; 64])
    );

    let params = control.params().unwrap();
    assert_eq!(params.len(), 3, "nur Eingänge");
    assert!(params[2].hidden, "Offline führt der Host");
    let gain = &params[0];
    assert_eq!((gain.id, gain.name.as_str()), (LV2_GAIN_PARAM, "Gain"));
    assert_eq!((gain.min, gain.max, gain.default), (0.0, 4.0, 1.0));
    assert_eq!((gain.text.as_str(), gain.stepped), ("1.00 dB", false));
    assert_eq!((params[1].text.as_str(), params[1].stepped), ("nie", true));

    control.set_param(LV2_GAIN_PARAM, 2.0).unwrap();
    wait_for("Regler", || block(&mut audio, 0.25, 0.0).0[63] == 0.5);
    assert_eq!(param(&mut control, LV2_GAIN_PARAM), 2.0);
    // Automation kommt als Anteil des Bereichs 0 bis 4.
    assert!(audio.automate(LV2_GAIN_PARAM, 0.75));
    assert_eq!(block(&mut audio, 0.25, 0.0).0, vec![0.75; 64]);
}

#[test]
fn an_effect_hears_its_sidechain_and_has_another_output() {
    for id in [
        LV2_GAIN,
        "urn:arpeo:test:gain-group",
        "urn:arpeo:test:gain-name",
    ] {
        hears_its_sidechain(id);
    }
}

fn hears_its_sidechain(id: &str) {
    let (mut control, mut audio) = start_lv2(id, 64);
    assert_eq!(
        (control.caps().sidechain, control.caps().outputs),
        (true, 1),
        "{id}"
    );
    control.connect(true, true).unwrap();
    let (mut l, mut r) = ([9.0; 64], [9.0; 64]);
    let input: [&[f32]; 2] = [&[0.25; 64], &[0.5; 64]];
    let key: [&[f32]; 2] = [&[0.5; 64], &[0.25; 64]];
    let got = audio.process_keyed(input, Some(key), [&mut l, &mut r], SLACK);
    assert_eq!(got, Processed::Wet);
    assert_eq!((l, r), ([0.625; 64], [0.875; 64]));
    assert!(audio.extra(0, &mut l, &mut r));
    assert_eq!((l, r), ([-0.625; 64], [-0.625; 64]));
}

#[test]
fn presets_come_from_every_bundle_and_set_the_controls() {
    let (mut control, mut audio) = start_lv2(LV2_GAIN, 64);
    assert!(control.load_preset(0).is_err(), "noch nicht gelesen");
    assert_eq!(control.presets().unwrap(), ["Extra: Leise", "Laut"]);
    for (index, gain) in [(0, 0.5), (1, 3.0)] {
        control.load_preset(index).unwrap();
        assert_eq!(param(&mut control, LV2_GAIN_PARAM), gain);
        assert_eq!(block(&mut audio, 0.25, 0.0).0, vec![0.25 * gain as f32; 64]);
        assert!(control.status().unwrap().changed);
    }
    assert!(matches!(control.load_preset(2), Err(HostError::Failed(_))));
    let (mut synth, _audio) = start_lv2(LV2_SYNTH, 64);
    assert!(synth.presets().unwrap().is_empty());
}

#[test]
fn the_plugin_follows_the_tempo() {
    let (control, mut audio) = start_lv2(LV2_GAIN, 64);
    control_zero(control, &mut audio);
    for tempo in [90.0, 140.0] {
        audio.set_transport(Transport {
            tempo,
            playing: true,
            ..Transport::default()
        });
        let got = block(&mut audio, 0.0, 0.0).0[0];
        assert!((got - tempo as f32 / 1000.0).abs() < 1e-6, "{got}");
    }
}

#[test]
fn an_export_stays_offline_after_loading_a_state() {
    let (mut live, _audio) = start_lv2(LV2_GAIN, 64);
    live.set_param(LV2_GAIN_PARAM, 0.0).unwrap();
    wait_for("Regler", || param(&mut live, LV2_GAIN_PARAM) == 0.0);
    let state = live.save_state().unwrap();
    let mut config = HostConfig::new(lv2_bundle(), LV2_GAIN, 48_000.0, 64);
    config.offline = true;
    let (mut export, mut audio) = spawn(&host(), &config).unwrap();
    export.load_state(&state).unwrap();
    assert_eq!(block(&mut audio, 0.0, 0.0).0, vec![1.0; 64]);
}

/// `livi` bricht bei solchen Grenzen ab, der Host muss sie vorher ablehnen.
#[test]
fn a_plugin_with_impossible_bounds_is_refused() {
    let config = HostConfig::new(lv2_bundle(), "urn:arpeo:test:broken", 48_000.0, 64);
    let got = spawn(&host(), &config).err().unwrap();
    assert!(matches!(got, HostError::Unsupported(_)), "{got:?}");
}

/// Mit Gain 0 gibt das Plugin das Tempo aus.
fn control_zero(mut control: PluginControl, audio: &mut PluginAudio) {
    assert!(audio.automate(LV2_GAIN_PARAM, 0.0));
    block(audio, 0.0, 0.0);
    assert_eq!(param(&mut control, LV2_GAIN_PARAM), 0.0);
    // Der Prozess lebt bis zum Ende des Tests, `audio` allein hielte ihn nicht.
    std::mem::forget(control);
}

#[test]
fn an_instrument_plays_notes_on_their_frame() {
    let (control, mut audio) = start_lv2(LV2_SYNTH, 64);
    assert!(control.caps().notes);
    let note = |offset, on| Note {
        offset,
        key: 60,
        velocity: 1.0,
        on,
    };
    audio.note(note(16, true));
    audio.note(note(48, false));
    let (l, r) = block(&mut audio, 0.0, 0.0);
    assert_eq!((l[15], l[16], l[47], l[48]), (0.0, 1.0, 1.0, 0.0));
    assert_eq!(l, r, "Mono auf beide Seiten");
    audio.note(note(0, true));
    assert_eq!(block(&mut audio, 0.0, 0.0).0[63], 1.0);
    audio.all_notes_off();
    assert_eq!(block(&mut audio, 0.0, 0.0).0[63], 0.0);
}

#[test]
fn state_travels_to_another_instance() {
    let (mut control, _audio) = start_lv2(LV2_GAIN, 64);
    control.set_param(LV2_GAIN_PARAM, 0.25).unwrap();
    wait_for("Regler ohne Block", || {
        param(&mut control, LV2_GAIN_PARAM) == 0.25
    });
    let state = control.save_state().unwrap();
    let (mut other, mut audio) = start_lv2(LV2_GAIN, 64);
    other.load_state(&state).unwrap();
    assert_eq!(param(&mut other, LV2_GAIN_PARAM), 0.25);
    assert_eq!(block(&mut audio, 1.0, 1.0).0, vec![0.25; 64]);
    assert!(other.load_state(b"kein Zustand").is_err());
    assert_eq!(param(&mut other, LV2_GAIN_PARAM), 0.25);
}

/// Braucht einen X Server, wie der Test mit CLAP in `host_instrument.rs`.
#[test]
fn the_window_talks_to_the_plugin() {
    let (mut control, mut audio) = start_lv2(LV2_GAIN, 64);
    if std::env::var_os("DISPLAY").is_none() {
        assert!(!control.caps().gui);
        assert!(control.open_gui("x").is_err());
        return;
    }
    assert!(control.caps().gui);
    control.open_gui("Test Gain").unwrap();
    assert!(control.status().unwrap().gui_open);
    wait_for("Wert aus dem Fenster", || {
        block(&mut audio, 1.0, 1.0).0[63] == 0.5
    });
    wait_for("Bedienung", || param(&mut control, TICKS) > 3.0);
    control.close_gui().unwrap();
    assert!(!control.status().unwrap().gui_open);
    let ticks = param(&mut control, TICKS);
    std::thread::sleep(Duration::from_millis(100));
    assert_eq!(param(&mut control, TICKS), ticks);
    control.open_gui("noch einmal").unwrap();
    control.close_gui().unwrap();
}

/// Braucht einen X Server und GTK 3, sonst hat das Plugin kein Fenster.
#[test]
fn a_gtk_window_shows_its_content_and_opens_again() {
    use libloading::os::unix::Library;
    let (mut control, mut audio) = start_lv2(LV2_SYNTH, 64);
    // SAFETY: Eine Bibliothek des Systems, ihr Laden hat keine Bedingungen.
    let gtk = unsafe { Library::new("libgtk-3.so.0") };
    if std::env::var_os("DISPLAY").is_none() || gtk.is_err() {
        assert!(!control.caps().gui);
        assert!(control.open_gui("x").is_err());
        return;
    }
    assert!(control.caps().gui);
    assert_eq!(block(&mut audio, 0.0, 0.0).0, vec![0.0; 64]);
    control.open_gui("Test Synth").unwrap();
    wait_for("Note aus dem sichtbaren Fenster", || {
        block(&mut audio, 0.0, 0.0).0[63] == 1.0
    });
    // Jetzt steht ein Dialog offen. Der Host Prozess antwortet trotzdem.
    let start = Instant::now();
    assert!(control.status().unwrap().gui_open);
    assert!(start.elapsed() < Duration::from_millis(500));
    control.close_gui().unwrap();
    assert!(!control.status().unwrap().gui_open);
    assert!(control.open_gui("zu früh").is_err());
    assert!(!control.status().unwrap().gui_open);
    wait_for("Ende des Dialogs", || {
        control.open_gui("noch einmal").is_ok()
    });
    assert!(control.status().unwrap().gui_open);
    control.close_gui().unwrap();
}

#[test]
fn the_wheels_reach_the_instrument() {
    let (_control, mut audio) = start_lv2(LV2_SYNTH, 64);
    audio.note(Note {
        offset: 0,
        key: 60,
        velocity: 1.0,
        on: true,
    });
    check_wheels(&mut audio);
    audio.control(Control {
        offset: 0,
        number: Control::PRESSURE,
        value: 127,
    });
    assert!(block(&mut audio, 0.0, 0.0).0[63] < 1.0, "Druck");
}
