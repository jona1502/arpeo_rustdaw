//! Golden Tests: deterministische Szenen werden offline gerendert und gegen eingecheckte
//! Referenz WAVs in `tests/golden/` verglichen.
//!
//! Referenzen neu schreiben (nach einer gewollten Klangaenderung, danach Diff pruefen und
//! committen):
//!
//! ```text
//! RUSTDAW_BLESS=1 CARGO_BUILD_JOBS=4 cargo test -p rustdaw-engine --test golden
//! ```
//!
//! Format: 48 kHz, Stereo, 16 Bit PCM, 0,75 s (rund 144 KB). Der Vergleich geschieht in f32
//! nach der 16 Bit Quantisierung der Referenz. Toleranz: maximale Abweichung 1e-3 (rund -60 dBFS,
//! faengt Algorithmusaenderungen, ignoriert Rundungsrauschen) und RMS Abweichung 2e-4.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, InsertKind, InsertTarget, NoteEvent,
    Plan, PlanSend, PlanTrack, TempoTable, demo_engine,
};
use std::path::PathBuf;
use std::sync::Arc;

const SR: u32 = 48_000;
const FRAMES: usize = 36_000;
const MASTER: f32 = 0.3;
const BLOCK: usize = 512;
const MAX_ABS: f32 = 1e-3;
const MAX_RMS: f32 = 2e-4;

fn path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/golden")
        .join(format!("{name}.wav"))
}

/// Rendert `FRAMES` Frames in festen Bloecken, interleaved Stereo.
fn render(engine: &mut Engine) -> Vec<f32> {
    let mut out = vec![0.0f32; FRAMES * 2];
    for b in out.chunks_mut(BLOCK * 2) {
        engine.render(b);
    }
    out
}

fn write(p: &PathBuf, data: &[f32]) {
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: SR,
        bits_per_sample: 16,
        sample_format: hound::SampleFormat::Int,
    };
    let mut w = hound::WavWriter::create(p, spec).unwrap();
    for &s in data {
        w.write_sample((s.clamp(-1.0, 1.0) * 32767.0).round() as i16)
            .unwrap();
    }
    w.finalize().unwrap();
}

fn read(p: &PathBuf) -> Vec<f32> {
    let mut r = hound::WavReader::open(p).unwrap_or_else(|e| {
        panic!(
            "Referenz {} fehlt ({e}), mit RUSTDAW_BLESS=1 erzeugen",
            p.display()
        )
    });
    let spec = r.spec();
    assert_eq!(
        (spec.channels, spec.sample_rate),
        (2, SR),
        "falsches Format"
    );
    r.samples::<i16>()
        .map(|s| s.unwrap() as f32 / 32767.0)
        .collect()
}

fn check(name: &str, engine: &mut Engine) {
    let actual = render(engine);
    let p = path(name);
    if std::env::var_os("RUSTDAW_BLESS").is_some_and(|v| v == "1") {
        write(&p, &actual);
        eprintln!("geblesst: {}", p.display());
        return;
    }
    let expected = read(&p);
    assert_eq!(expected.len(), actual.len(), "{name}: Laenge weicht ab");
    let (mut max, mut at, mut sq) = (0.0f32, 0usize, 0.0f64);
    for (i, (a, e)) in actual.iter().zip(&expected).enumerate() {
        let d = (a - e).abs();
        if d > max {
            (max, at) = (d, i);
        }
        sq += (d as f64) * (d as f64);
    }
    let rms = (sq / actual.len() as f64).sqrt() as f32;
    assert!(
        max <= MAX_ABS && rms <= MAX_RMS,
        "{name}: max {max:.2e} (Grenze {MAX_ABS:.0e}) bei Frame {} Kanal {}, rms {rms:.2e} (Grenze {MAX_RMS:.0e}). \
         Gewollt? Mit RUSTDAW_BLESS=1 neu schreiben.",
        at / 2,
        at % 2
    );
}

fn scene(cmds: impl IntoIterator<Item = Command>) -> (Engine, CommandSender) {
    let (e, mut tx) = demo_engine(SR as f32);
    // Master unter der Decke des Begrenzers, damit Clipping keine Abweichungen verdeckt
    tx.send(Command::SetMaster(MASTER)).unwrap();
    for c in cmds {
        tx.send(c).unwrap();
    }
    tx.send(Command::Play).unwrap();
    (e, tx)
}

fn insert(target: InsertTarget, slot: usize, kind: InsertKind) -> Command {
    Command::SetInsertKind {
        target,
        slot,
        kind: Some(kind),
    }
}

#[test]
fn demo_beat() {
    let (mut e, _tx) = scene([]);
    check("demo_beat", &mut e);
}

#[test]
fn fast_swung_beat() {
    let (mut e, _tx) = scene([Command::SetBpm(150.0), Command::SetSwing(0.6)]);
    check("fast_swung_beat", &mut e);
}

#[test]
fn track_saturation_and_pan() {
    let (mut e, _tx) = scene([
        insert(InsertTarget::Track(0), 0, InsertKind::Saturation),
        Command::SetPan {
            track: 2,
            pan: -0.7,
        },
        Command::SetGain {
            track: 1,
            gain: 0.5,
        },
    ]);
    check("track_saturation_and_pan", &mut e);
}

#[test]
fn master_eq_and_compressor() {
    let (mut e, _tx) = scene([
        insert(InsertTarget::Master, 0, InsertKind::Eq),
        insert(InsertTarget::Master, 1, InsertKind::Compressor),
    ]);
    check("master_eq_and_compressor", &mut e);
}

#[test]
fn master_limiter_hot_signal() {
    let (mut e, _tx) = scene([
        Command::SetMaster(4.0),
        insert(InsertTarget::Master, 0, InsertKind::Limiter),
    ]);
    check("master_limiter_hot_signal", &mut e);
}

/// Plan: Audio Clip (Sinus 440 Hz, links) und Noten (rechts) ueber das eingebaute Instrument.
#[test]
fn plan_clip_and_notes() {
    let sine: Vec<f32> = (0..24_000)
        .map(|i| 0.5 * (std::f32::consts::TAU * 440.0 * i as f32 / SR as f32).sin())
        .collect();
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = vec![
        PlanTrack {
            pan: -0.8,
            ..PlanTrack::default()
        },
        PlanTrack {
            pan: 0.8,
            ..PlanTrack::default()
        },
    ];
    p.regions = vec![AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 2_000,
        len_samples: 24_000,
        source_offset_samples: 0,
        gain: 1.0,
        track: 0,
        audio: Arc::new(ClipAudio::mono(sine)),
    }];
    let note = |sample, on, pitch| NoteEvent {
        sample,
        on,
        pitch,
        velocity: if on { 0.8 } else { 0.0 },
        track: 1,
    };
    p.notes = vec![
        note(0, true, 60),
        note(12_000, false, 60),
        note(12_000, true, 67),
        note(30_000, false, 67),
    ];
    let (mut e, mut tx) = scene([]);
    tx.set_plan(Box::new(p)).unwrap();
    check("plan_clip_and_notes", &mut e);
}

/// Plan: Noten (links) und ein Clip (rechts) senden je mit einem Send hinter und vor dem Fader in
/// einen Bus mit Hall (ADR 0046). Der Bus laeuft vor der Quelle im Index, der Send gegen die
/// Indexreihenfolge.
#[test]
fn plan_sends_into_a_reverb_bus() {
    let sine: Vec<f32> = (0..24_000)
        .map(|i| 0.5 * (std::f32::consts::TAU * 330.0 * i as f32 / SR as f32).sin())
        .collect();
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    let send = |level, pre_fader| {
        Some(PlanSend {
            target: 0,
            level,
            pre_fader,
            pan: 0.0,
        })
    };
    let mut clip = PlanTrack {
        pan: -0.6,
        gain: 0.8,
        inserts: None,
        ..PlanTrack::default()
    };
    clip.sends[0] = send(0.5, false);
    let mut notes = PlanTrack {
        pan: 0.6,
        gain: 0.0,
        inserts: None,
        ..PlanTrack::default()
    };
    // Fader zu: nur der Send vor dem Fader ist zu hoeren, als Hall.
    notes.sends[0] = send(0.6, true);
    p.tracks = vec![
        PlanTrack {
            inserts: Some(0),
            ..PlanTrack::default()
        },
        clip,
        notes,
    ];
    p.regions = vec![AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 2_000,
        len_samples: 24_000,
        source_offset_samples: 0,
        gain: 1.0,
        track: 1,
        audio: Arc::new(ClipAudio::mono(sine)),
    }];
    let note = |sample, on, pitch| NoteEvent {
        sample,
        on,
        pitch,
        velocity: if on { 0.8 } else { 0.0 },
        track: 2,
    };
    p.notes = vec![
        note(0, true, 60),
        note(12_000, false, 60),
        note(12_000, true, 67),
        note(30_000, false, 67),
    ];
    let (mut e, mut tx) = scene([insert(InsertTarget::Plan(0), 0, InsertKind::Reverb)]);
    tx.set_plan(Box::new(p)).unwrap();
    check("plan_sends_into_a_reverb_bus", &mut e);
}
