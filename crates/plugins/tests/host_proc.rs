//! Der echte Host Prozess `rustdaw-plugin-host` mit den Test Plugins aus
//! `examples/test_plugins.rs`: Audio über geteilten Speicher, Parameter und Latenz über den
//! Steuerkanal, Absturz und verpasste Fristen (ADR 0023, Stufe 2).
#![cfg(target_os = "linux")]

mod common;

use std::time::{Duration, Instant};

use common::*;
use rustdaw_plugins::client::{DryReason, HostConfig, HostError, Processed, spawn};
use rustix::process::{Pid, Signal, kill_process};

/// Großzügige Frist für Blöcke, die nass werden sollen, auch auf einem vollen Rechner.
const SLACK: Duration = Duration::from_secs(2);

fn process(
    audio: &mut rustdaw_plugins::client::PluginAudio,
    input: &(Vec<f32>, Vec<f32>),
    timeout: Duration,
) -> (Processed, Vec<f32>, Vec<f32>) {
    let n = input.0.len();
    let (mut l, mut r) = (vec![9.0; n], vec![9.0; n]);
    let got = audio.process([&input.0, &input.1], [&mut l, &mut r], timeout);
    (got, l, r)
}

fn scaled(v: &[f32], gain: f32) -> Vec<f32> {
    v.iter().map(|s| s * gain).collect()
}

fn kill(pid: u32) {
    let pid = Pid::from_raw(pid as i32).unwrap();
    kill_process(pid, Signal::KILL).unwrap();
}

#[test]
fn audio_round_trips_through_the_plugin_process() {
    let (_control, mut audio) = start(GAIN_ID, 128);
    for frames in [128, 1, 77] {
        let input = ramp(frames);
        let (got, l, r) = process(&mut audio, &input, SLACK);
        assert_eq!(got, Processed::Wet, "{frames}");
        assert_eq!((l, r), input.clone(), "Gain 1 lässt das Signal gleich");
    }
    let timing = audio.last_timing().expect("plausible Zeiten");
    assert!(timing.wake <= timing.round_trip);
    assert_eq!(audio.misses(), 0);
}

#[test]
fn a_param_change_applies_from_the_next_block() {
    let (mut control, mut audio) = start(GAIN_ID, 64);
    let input = ramp(64);
    control.set_param(GAIN, 0.5).unwrap();
    let (got, l, r) = process(&mut audio, &input, SLACK);
    assert_eq!(got, Processed::Wet);
    assert_eq!(l, scaled(&input.0, 0.5));
    assert_eq!(r, scaled(&input.1, 0.5));
    control.set_param(GAIN, 2.0).unwrap();
    let (_, l, _) = process(&mut audio, &input, SLACK);
    assert_eq!(l, scaled(&input.0, 2.0));
    let gain = control.params().unwrap().into_iter().find(|p| p.id == GAIN);
    assert_eq!(gain.map(|p| p.value), Some(2.0));
}

#[test]
fn params_are_listed_with_range_and_default() {
    let (mut control, _audio) = start(GAIN_ID, 64);
    let params = control.params().unwrap();
    let summary: Vec<_> = params
        .iter()
        .map(|p| (p.id, p.name.as_str(), p.min, p.max, p.default, p.value))
        .collect();
    assert_eq!(
        summary,
        vec![
            (GAIN, "Gain", 0.0, 4.0, 1.0, 1.0),
            (SLEEP, "Sleep", 0.0, 1000.0, 0.0, 0.0)
        ]
    );
    assert!(matches!(
        control.set_param(99, 1.0),
        Err(HostError::Failed(_))
    ));
    assert!(matches!(
        control.set_param(GAIN, f64::NAN),
        Err(HostError::Invalid(_))
    ));
    // Der Kanal bleibt nach einer abgelehnten Anfrage im Takt.
    assert_eq!(control.latency().unwrap(), LATENCY);
}

#[test]
fn latency_is_reported_at_start_and_on_request() {
    let (mut control, _audio) = start(GAIN_ID, 64);
    assert_eq!(control.startup_latency(), LATENCY);
    assert_eq!(control.latency().unwrap(), LATENCY);
}

#[test]
fn a_mono_plugin_gets_the_middle_and_plays_on_both_sides() {
    let (_control, mut audio) = start(MONO_ID, 64);
    let (left, right) = (vec![0.5; 64], vec![0.25; 64]);
    let (got, l, r) = process(&mut audio, &(left, right), SLACK);
    assert_eq!(got, Processed::Wet);
    assert_eq!(l, vec![0.375; 64]);
    assert_eq!(l, r);
}

#[test]
fn a_wrong_id_or_file_fails_cleanly() {
    let got = spawn(
        &host(),
        &HostConfig::new(test_plugins(), "org.rustdaw.gibtsnicht", 48_000.0, 64),
    );
    assert!(matches!(got, Err(HostError::Failed(_))), "{:?}", got.err());
    let dir = std::env::temp_dir().join(format!("rustdaw-hostproc-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let fake = dir.join("fake.clap");
    std::fs::write(&fake, b"kein ELF").unwrap();
    let got = spawn(&host(), &HostConfig::new(&fake, GAIN_ID, 48_000.0, 64));
    assert!(matches!(got, Err(HostError::Failed(_))), "{:?}", got.err());
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn killing_the_host_mid_block_wakes_the_client_and_passes_dry() {
    let (mut control, mut audio) = start(GAIN_ID, 64);
    let input = ramp(64);
    control.set_param(GAIN, 0.5).unwrap();
    assert_eq!(process(&mut audio, &input, SLACK).0, Processed::Wet);
    // Der nächste Block schläft eine Sekunde im Plugin, währenddessen stirbt der Prozess.
    control.set_param(SLEEP, 1000.0).unwrap();
    let pid = control.pid();
    let killer = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(50));
        kill(pid);
    });
    let started = Instant::now();
    let (got, l, r) = process(&mut audio, &input, Duration::from_secs(10));
    let waited = started.elapsed();
    killer.join().unwrap();
    assert_eq!(got, Processed::Dry(DryReason::Dead));
    assert_eq!(
        (l, r),
        input.clone(),
        "trocken heißt Eingang gleich Ausgang"
    );
    assert!(waited < Duration::from_millis(900), "gewartet {waited:?}");
    assert!(control.is_dead() && audio.is_dead());
    let started = Instant::now();
    assert_eq!(
        process(&mut audio, &input, Duration::from_secs(10)).0,
        Processed::Dry(DryReason::Dead)
    );
    assert!(started.elapsed() < Duration::from_millis(10));
    assert_eq!(control.set_param(GAIN, 1.0), Err(HostError::Exited));
    assert!(control.shutdown().is_some_and(|s| !s.success()));
}

#[test]
fn a_missed_deadline_passes_dry_counts_and_recovers() {
    let (mut control, mut audio) = start(GAIN_ID, 64);
    let input = ramp(64);
    control.set_param(GAIN, 0.5).unwrap();
    control.set_param(SLEEP, 200.0).unwrap();
    let started = Instant::now();
    let (got, l, r) = process(&mut audio, &input, Duration::from_millis(5));
    let waited = started.elapsed();
    assert_eq!(got, Processed::Dry(DryReason::DeadlineMissed));
    assert_eq!((l, r), input.clone());
    assert!(waited < Duration::from_millis(100), "gewartet {waited:?}");
    assert_eq!(audio.misses(), 1);
    // Der Host schläft noch im alten Block: kein neuer Block, sofort trocken.
    let started = Instant::now();
    let (got, _, _) = process(&mut audio, &input, Duration::from_millis(5));
    assert_eq!(got, Processed::Dry(DryReason::Busy));
    assert!(started.elapsed() < Duration::from_millis(5));
    assert_eq!(control.misses(), 2);
    // Der Steuerkanal antwortet, während der Audio Thread des Hosts schläft.
    control.set_param(SLEEP, 0.0).unwrap();
    let until = Instant::now() + Duration::from_secs(5);
    loop {
        let (got, l, _) = process(&mut audio, &input, SLACK);
        if got == Processed::Wet {
            assert_eq!(l, scaled(&input.0, 0.5));
            break;
        }
        assert_eq!(got, Processed::Dry(DryReason::Busy));
        assert!(Instant::now() < until, "erholt sich nicht");
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(!audio.is_dead());
}

#[test]
fn a_bad_block_is_dry_without_asking_the_host() {
    let (_control, mut audio) = start(GAIN_ID, 64);
    let (l, r) = ramp(65);
    let (mut ol, mut or) = (vec![0.0; 65], vec![0.0; 65]);
    let got = audio.process([&l, &r], [&mut ol, &mut or], SLACK);
    assert_eq!(got, Processed::Dry(DryReason::BadBlock));
    assert_eq!((ol, or), (l, r));
    let short = [0.5f32; 3];
    let (mut a, mut b) = ([0.0f32; 4], [0.0f32; 4]);
    let got = audio.process([&short, &short], [&mut a, &mut b], SLACK);
    assert_eq!(got, Processed::Dry(DryReason::BadBlock));
    assert_eq!(a, [0.5, 0.5, 0.5, 0.0]);
    assert_eq!(audio.misses(), 0);
}

#[test]
fn shutdown_ends_the_host_cleanly() {
    let (control, mut audio) = start(GAIN_ID, 64);
    let input = ramp(64);
    assert_eq!(process(&mut audio, &input, SLACK).0, Processed::Wet);
    let status = control.shutdown().expect("Exit Status");
    assert!(status.success(), "{status:?}");
    assert_eq!(
        process(&mut audio, &input, SLACK).0,
        Processed::Dry(DryReason::Dead)
    );
}

/// Dauertest aus ADR 0023: 10 Instanzen, je 100 000 Blöcke zu 128 Frames, nacheinander wie in
/// einer Engine, so schnell wie möglich (nicht im Takt der Soundkarte). Meldet die Weck Latenz
/// und die Rundreise als Perzentile. Von Hand:
/// `cargo test --release -p rustdaw-plugins --test host_proc -- --ignored --nocapture`.
#[test]
#[ignore = "Dauertest, läuft von Hand"]
fn soak_ten_instances() {
    const INSTANCES: usize = 10;
    const BLOCKS: usize = 100_000;
    const FRAMES: usize = 128;
    let mut instances: Vec<_> = (0..INSTANCES)
        .map(|_| start(GAIN_ID, FRAMES as u32))
        .collect();
    let input = ramp(FRAMES);
    let (mut l, mut r) = (vec![0.0; FRAMES], vec![0.0; FRAMES]);
    let mut wake = Vec::with_capacity(INSTANCES * BLOCKS);
    let mut round = Vec::with_capacity(INSTANCES * BLOCKS);
    let mut dry = 0usize;
    let deadline = Duration::from_millis(2);
    let started = Instant::now();
    for _ in 0..BLOCKS {
        for (_, audio) in &mut instances {
            match audio.process([&input.0, &input.1], [&mut l, &mut r], deadline) {
                Processed::Wet => {
                    if let Some(t) = audio.last_timing() {
                        wake.push(t.wake.as_nanos() as u64);
                        round.push(t.round_trip.as_nanos() as u64);
                    }
                }
                Processed::Dry(_) => dry += 1,
            }
        }
    }
    let elapsed = started.elapsed();
    let report = |name: &str, v: &mut Vec<u64>| {
        v.sort_unstable();
        let at = |q: f64| v[((v.len() - 1) as f64 * q) as usize] as f64 / 1000.0;
        println!(
            "{name}: p50 {:.1} us, p99 {:.1} us, p99.9 {:.1} us, max {:.1} us",
            at(0.5),
            at(0.99),
            at(0.999),
            at(1.0)
        );
    };
    println!(
        "{INSTANCES} Instanzen x {BLOCKS} Blöcke zu {FRAMES} Frames in {:.1} s, {dry} trocken",
        elapsed.as_secs_f64()
    );
    report("Wecken", &mut wake);
    report("Rundreise", &mut round);
    for (control, audio) in &instances {
        assert!(!audio.is_dead());
        println!("Instanz {}: {} verpasst", control.pid(), control.misses());
    }
}

/// Presets im Plugin und in Dateien, sortiert, ohne die für andere Plugins.
#[test]
fn presets_come_from_the_plugin_and_from_files() {
    let dir = test_plugins().with_file_name("clap presets");
    std::fs::create_dir_all(dir.join("Bank")).unwrap();
    std::fs::write(dir.join("Bank/Laut.test.gain"), "3").unwrap();
    std::fs::write(dir.join("Bank/kaputt.Test.gain"), "nichts").unwrap();
    std::fs::write(dir.join("Lies mich.txt"), "2").unwrap();
    // Eine Schleife aus Links endet.
    let _ = std::os::unix::fs::symlink(&dir, dir.join("Bank/Schleife"));

    let (mut control, mut audio) = start(GAIN_ID, 64);
    assert!(control.load_preset(0).is_err(), "noch nicht gelesen");
    assert_eq!(
        control.presets().unwrap(),
        ["Halb", "kaputt", "Laut"],
        "ohne Endung"
    );
    let input = ramp(64);
    for (index, gain) in [(0, 0.5), (2, 3.0)] {
        control.load_preset(index).unwrap();
        assert!(control.status().unwrap().changed);
        let params = control.params().unwrap();
        assert_eq!(params[0].value, f64::from(gain));
        let (got, out, _) = process(&mut audio, &input, SLACK);
        assert_eq!((got, out), (Processed::Wet, scaled(&input.0, gain)));
    }
    assert!(matches!(control.load_preset(1), Err(HostError::Failed(_))));
    assert!(control.load_preset(3).is_err());
    let (mut mono, _audio) = start(MONO_ID, 64);
    assert!(mono.presets().unwrap().is_empty());
}
