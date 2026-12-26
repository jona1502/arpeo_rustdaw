//! VST3 über den echten Scanner und Host Prozess, mit den Plugins aus `examples/test_vst3.rs`
//! (ADR 0059).
#![cfg(target_os = "linux")]

mod common;

use std::time::{Duration, Instant};

use common::*;
use rustdaw_plugins::client::{
    HostConfig, HostError, Note, PluginAudio, PluginControl, Processed, Transport, spawn,
};
use rustdaw_plugins::scanner::{DEFAULT_TIMEOUT, ScanCommand, run_scan};
use rustdaw_plugins::{PluginFormat, PluginKind};

const SLACK: Duration = Duration::from_secs(2);
const GAIN_ID: u32 = 1000;
const MODE: u32 = 7;
const METER: u32 = 8;
const TICKS: u32 = 9;
const PRESET: u32 = 10;
const CC: u32 = 11;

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
    let found = run_scan(&scanner, &vst3_bundle(), DEFAULT_TIMEOUT).unwrap();
    assert_eq!(found.len(), 2, "ohne die Bedienung");
    let (gain, synth) = (&found[0], &found[1]);
    assert_eq!(
        (gain.id.as_str(), gain.format),
        (VST3_GAIN, PluginFormat::Vst3)
    );
    assert_eq!(
        (gain.name.as_str(), gain.vendor.as_str()),
        ("Test Gain", "Arpeo")
    );
    assert_eq!(
        (gain.version.as_str(), gain.kind()),
        ("1.2.3", PluginKind::AudioEffect)
    );
    assert_eq!(
        (synth.id.as_str(), synth.kind()),
        (VST3_SYNTH, PluginKind::Instrument)
    );
}

#[test]
fn an_effect_processes_and_describes_its_parameters() {
    let (mut control, mut audio) = start_vst3(VST3_GAIN, 64);
    assert!(control.caps().state && !control.caps().notes);
    assert_eq!(
        block(&mut audio, 0.25, -0.5),
        (vec![0.25; 64], vec![-0.5; 64])
    );

    let params = control.params().unwrap();
    let find = |id| params.iter().find(|p| p.id == id).unwrap();
    let (gain, mode, meter) = (find(GAIN_ID), find(MODE), find(METER));
    assert_eq!((gain.name.as_str(), gain.text.as_str()), ("Gain", "1.00 x"));
    assert_eq!((gain.min, gain.max, gain.default), (0.0, 1.0, 0.5));
    assert!(gain.automatable && !gain.hidden && !gain.stepped);
    assert_eq!(
        (mode.max, mode.stepped, mode.text.as_str()),
        (3.0, true, "Stufe 0")
    );
    assert!(meter.hidden && !meter.automatable);
    assert_eq!(meter.default, 0.0, "statt NaN");
    assert!(
        find(CC).hidden && !find(PRESET).hidden,
        "MIDI Regler sind keine Knöpfe"
    );
    assert_eq!(meter.value, 0.5, "vom Prozessor gemeldet");

    control.set_param(GAIN_ID, 1.0).unwrap();
    wait_for("Regler", || block(&mut audio, 0.25, 0.0).0[63] == 0.5);
    assert_eq!(param(&mut control, GAIN_ID), 1.0, "auch in der Bedienung");
    assert!(audio.automate(GAIN_ID, 0.25));
    assert_eq!(block(&mut audio, 0.5, 0.0).0, vec![0.25; 64]);
    assert_eq!(param(&mut control, GAIN_ID), 0.25);
}

#[test]
fn sidechain_and_extra_output_work_once_connected() {
    let (mut control, mut audio) = start_vst3(VST3_GAIN, 64);
    let caps = control.caps();
    assert!(caps.sidechain);
    assert_eq!(caps.outputs, 1);
    let run = |audio: &mut PluginAudio, key: Option<f32>| {
        let (mut l, mut r) = ([9.0; 64], [9.0; 64]);
        let key = key.map(|k| ([k; 64], [k * 3.0; 64]));
        let key = key.as_ref().map(|(l, r)| [&l[..], &r[..]]);
        let input: [&[f32]; 2] = [&[0.25; 64], &[0.5; 64]];
        let got = audio.process_keyed(input, key, [&mut l, &mut r], SLACK);
        assert_eq!(got, Processed::Wet);
        let (mut xl, mut xr) = ([9.0; 64], [9.0; 64]);
        assert!(audio.extra(0, &mut xl, &mut xr));
        assert_eq!(xl, xr, "Mono auf beiden Seiten");
        (l[63], r[63], xl[63])
    };
    assert_eq!(run(&mut audio, Some(0.125)), (0.25, 0.5, 0.0), "noch aus");
    control.set_param(MODE, 1.0).unwrap();
    control.connect(true, true).unwrap();
    // Mono hört die Mitte beider Seiten.
    assert_eq!(run(&mut audio, Some(0.125)), (0.5, 0.75, 0.25));
    assert_eq!(
        run(&mut audio, None),
        (0.25, 0.5, 0.125),
        "ohne Quelle still"
    );
    assert_eq!(param(&mut control, MODE), 1.0);
    control.connect(false, false).unwrap();
    assert_eq!(run(&mut audio, Some(0.125)), (0.25, 0.5, 0.0));

    let (mut l, mut r) = ([9.0; 64], [9.0; 64]);
    assert!(!audio.extra(1, &mut l, &mut r), "gibt es nicht");
    assert!(!audio.extra(0, &mut l[..32], &mut r[..32]), "andere Länge");
    assert_eq!((l, r), ([9.0; 64], [9.0; 64]));
    let (synth, _audio) = start_vst3(VST3_SYNTH, 64);
    assert_eq!((synth.caps().sidechain, synth.caps().outputs), (false, 0));
}

#[test]
fn a_plugin_that_refuses_its_extra_outputs_keeps_running() {
    let (mut control, mut audio) = start_vst3(VST3_GAIN, 64);
    control.set_param(MODE, 3.0).unwrap();
    wait_for("Stufe", || control.status().unwrap().latency == 300);
    assert!(control.connect(true, true).is_err());
    assert_eq!(block(&mut audio, 0.25, 0.0).0, vec![0.25; 64]);
    control.connect(true, false).unwrap();
    assert_eq!(block(&mut audio, 0.25, 0.0).0, vec![0.25; 64]);
}

#[test]
fn a_new_latency_restarts_the_plugin_in_place() {
    let (mut control, mut audio) = start_vst3(VST3_GAIN, 64);
    assert_eq!(control.startup_latency(), 0);
    control.set_param(MODE, 2.0).unwrap();
    wait_for("Latenz", || control.status().unwrap().latency == 200);
    assert_eq!(param(&mut control, MODE), 2.0);
    wait_for("Audio nach dem Neustart", || {
        block(&mut audio, 1.0, 0.0).0[0] == 1.0
    });
}

#[test]
fn a_program_list_becomes_presets() {
    let (mut control, mut audio) = start_vst3(VST3_GAIN, 64);
    let presets = control.presets().unwrap();
    assert_eq!(presets[..2], ["Leise", "Laut"]);
    control.load_preset(1).unwrap();
    wait_for("Programm", || {
        control.status().unwrap();
        block(&mut audio, 0.5, 0.0).0[63] == 1.0
    });
    assert_eq!(param(&mut control, PRESET), 1.0);
    assert!(control.load_preset(99).is_err());
    let (mut synth, _audio) = start_vst3(VST3_SYNTH, 64);
    assert!(synth.presets().unwrap().is_empty());
}

/// Dateien neben dem Bündel, erkannt an der Kennung darin.
#[test]
fn preset_files_load_the_state_of_the_plugin() {
    let dir = vst3_bundle().with_file_name("presets").join("Arpeo/Gain");
    std::fs::create_dir_all(&dir).unwrap();
    let write = |name: &str, id: &str, gain: f64| {
        let state = [gain, 0.0].map(f64::to_le_bytes).concat();
        let mut file = b"VST3\x01\0\0\0".to_vec();
        file.extend(id.as_bytes());
        file.extend((48 + state.len() as i64).to_le_bytes());
        file.extend(&state);
        file.extend(b"List\x01\0\0\0Comp");
        file.extend(48i64.to_le_bytes());
        file.extend((state.len() as i64).to_le_bytes());
        std::fs::write(dir.join(name), file).unwrap();
    };
    write("Viertel.VSTPreset", VST3_GAIN, 0.125);
    write("Fremd.vstpreset", VST3_SYNTH, 0.5);
    let mut refused = std::fs::read(dir.join("Viertel.VSTPreset")).unwrap();
    // Der Zustand ist jetzt nur noch acht Bytes lang.
    let size = refused.len() - 8;
    refused[size..].copy_from_slice(&8i64.to_le_bytes());
    std::fs::write(dir.join("Abgelehnt.vstpreset"), refused).unwrap();
    std::fs::write(dir.join("Kaputt.vstpreset"), "VST3").unwrap();

    let (mut control, mut audio) = start_vst3(VST3_GAIN, 64);
    let names = ["Leise", "Laut", "Abgelehnt", "Viertel"];
    assert_eq!(control.presets().unwrap(), names);
    // Den Zustand nimmt das Plugin nicht, es bleibt, wie es war.
    assert!(matches!(control.load_preset(2), Err(HostError::Failed(_))));
    assert_eq!(param(&mut control, GAIN_ID), 0.5);
    assert!(!control.status().unwrap().changed);
    control.load_preset(3).unwrap();
    assert!(control.status().unwrap().changed);
    assert_eq!(param(&mut control, GAIN_ID), 0.125);
    assert_eq!(block(&mut audio, 0.5, 0.0).0, vec![0.125; 64]);
}

#[test]
fn values_a_preset_changes_reach_the_processor() {
    let (mut control, mut audio) = start_vst3(VST3_GAIN, 64);
    control.set_param(PRESET, 1.0).unwrap();
    wait_for("Preset", || {
        control.status().unwrap();
        block(&mut audio, 0.5, 0.0).0[63] == 1.0
    });
}

#[test]
fn the_plugin_follows_the_tempo_and_knows_an_export() {
    for offline in [false, true] {
        let mut config = HostConfig::new(vst3_bundle(), VST3_GAIN, 48_000.0, 64);
        config.offline = offline;
        let (_control, mut audio) = spawn(&host(), &config).unwrap();
        assert!(audio.automate(GAIN_ID, 0.0));
        audio.set_transport(Transport {
            tempo: 90.0,
            playing: true,
            ..Transport::default()
        });
        let want = if offline { 1.09 } else { 0.09 };
        let got = block(&mut audio, 0.0, 0.0).0[0];
        assert!((got - want).abs() < 1e-6, "{got}");
    }
}

#[test]
fn an_instrument_plays_notes_on_their_frame() {
    let (control, mut audio) = start_vst3(VST3_SYNTH, 64);
    assert!(control.caps().notes && !control.caps().gui);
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
    assert_eq!(r[16], 0.5, "auf Stereo umgestellt");
    audio.note(note(0, true));
    assert_eq!(block(&mut audio, 0.0, 0.0).0[63], 1.0);
    audio.all_notes_off();
    assert_eq!(block(&mut audio, 0.0, 0.0).0[63], 0.0);
}

#[test]
fn state_travels_to_another_instance() {
    let (mut control, _audio) = start_vst3(VST3_GAIN, 64);
    control.set_param(GAIN_ID, 0.125).unwrap();
    let state = control.save_state().unwrap();
    let (mut other, mut audio) = start_vst3(VST3_GAIN, 64);
    other.load_state(&state).unwrap();
    assert_eq!(param(&mut other, GAIN_ID), 0.125);
    assert_eq!(block(&mut audio, 1.0, 1.0).0, vec![0.25; 64]);
    for broken in [&b""[..], b"abc", &[255; 8]] {
        assert!(other.load_state(broken).is_err(), "{broken:?}");
    }
    assert_eq!(param(&mut other, GAIN_ID), 0.125);
}

/// Braucht einen X Server, wie der Test mit CLAP in `host_instrument.rs`.
#[test]
fn the_window_talks_to_the_plugin() {
    let (mut control, mut audio) = start_vst3(VST3_GAIN, 64);
    if std::env::var_os("DISPLAY").is_none() {
        assert!(!control.caps().gui);
        assert!(control.open_gui("x").is_err());
        return;
    }
    assert!(control.caps().gui);
    control.open_gui("Test Gain").unwrap();
    let status = control.status().unwrap();
    assert!(status.gui_open && status.changed);
    wait_for("Wert aus dem Fenster", || {
        block(&mut audio, 1.0, 1.0).0[63] == 0.5
    });
    wait_for("Zeitgeber", || param(&mut control, TICKS) > 0.003);
    control.close_gui().unwrap();
    assert!(!control.status().unwrap().gui_open);
    let ticks = param(&mut control, TICKS);
    std::thread::sleep(Duration::from_millis(50));
    assert_eq!(param(&mut control, TICKS), ticks);
    control.open_gui("noch einmal").unwrap();
    control.close_gui().unwrap();
}

#[test]
fn the_wheels_reach_the_instrument() {
    let (mut control, mut audio) = start_vst3(VST3_SYNTH, 64);
    audio.note(Note {
        offset: 0,
        key: 60,
        velocity: 1.0,
        on: true,
    });
    check_wheels(&mut audio);
    // Die Bedienung erfährt den Wert, der Regler selbst ist kein Knopf.
    let params = control.params().unwrap();
    assert!(params[0].value > 0.99 && params[1].value == 0.0);
    assert!(params.iter().all(|p| p.hidden));
}
