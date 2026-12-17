//! Der Analyse Abgriff eines Insert Platzes (ADR 0047): Eingang und Ausgang eines Platzes
//! gehen nur dann in einen Ring, wenn ein Fenster ihn anfordert.

use rustdaw_engine::{Command, InsertKind, InsertTarget, demo_engine};

const SR: f32 = 48_000.0;

fn playing_engine() -> (rustdaw_engine::Engine, rustdaw_engine::CommandSender) {
    let (engine, mut tx) = demo_engine(SR);
    tx.send(Command::SetBpm(400.0)).unwrap();
    for track in 0..3 {
        for step in 0..16 {
            tx.send(Command::SetStep {
                track,
                step,
                on: true,
            })
            .unwrap();
        }
    }
    tx.send(Command::Play).unwrap();
    (engine, tx)
}

fn eq_on_master(tx: &mut rustdaw_engine::CommandSender, gain_db: f32) {
    tx.send(Command::SetInsertKind {
        target: InsertTarget::Master,
        slot: 0,
        kind: Some(InsertKind::Eq),
    })
    .unwrap();
    // Band 0 ist das Low Shelf: Gain ist Parameter 2.
    tx.send(Command::SetInsertParam {
        target: InsertTarget::Master,
        slot: 0,
        param: 2,
        value: gain_db,
    })
    .unwrap();
}

fn rms(x: impl Iterator<Item = f32>) -> f32 {
    let (sum, n) = x.fold((0.0f64, 0usize), |(s, n), v| (s + f64::from(v * v), n + 1));
    (sum / n.max(1) as f64).sqrt() as f32
}

#[test]
fn nothing_is_written_until_a_window_asks_for_it() {
    let (mut engine, mut tx) = playing_engine();
    eq_on_master(&mut tx, 12.0);
    let mut tap = engine.take_analysis_tap().expect("einmal abholbar");
    assert!(engine.take_analysis_tap().is_none());
    let mut buf = vec![0.0f32; 2 * 512];
    for _ in 0..20 {
        engine.render(&mut buf);
    }
    let mut out = vec![0.0f32; 2 * 4096];
    assert_eq!(tap.read(&mut out), 0);
    assert_eq!(tap.dropped_frames(), 0);
    assert_eq!(tap.request(), None);
    assert_eq!(tap.sample_rate(), SR);
}

#[test]
fn input_and_output_of_the_requested_slot_arrive_in_pairs() {
    let (mut engine, mut tx) = playing_engine();
    eq_on_master(&mut tx, 12.0);
    let mut tap = engine.take_analysis_tap().unwrap();
    tap.set_request(Some((InsertTarget::Master, 0)));
    assert_eq!(tap.request(), Some((InsertTarget::Master, 0)));
    let mut buf = vec![0.0f32; 2 * 512];
    // Warmlauf, damit der Effekt steht und der Takt spielt.
    for _ in 0..10 {
        engine.render(&mut buf);
    }
    let mut out = vec![0.0f32; 2 * 8192];
    tap.read(&mut out);
    for _ in 0..8 {
        engine.render(&mut buf);
    }
    let frames = tap.read(&mut out);
    assert_eq!(frames, 8 * 512, "jedes Stueck, ohne Luecke");
    let pre = rms(out[..2 * frames].chunks(2).map(|f| f[0]));
    let post = rms(out[..2 * frames].chunks(2).map(|f| f[1]));
    assert!(pre > 1e-4, "Eingang hat Signal: {pre}");
    assert!(post > pre, "Low Shelf +12 dB macht lauter: {pre} {post}");
}

#[test]
fn a_flat_eq_leaves_input_and_output_equal_and_a_bypass_too() {
    let (mut engine, mut tx) = playing_engine();
    eq_on_master(&mut tx, 0.0);
    let mut tap = engine.take_analysis_tap().unwrap();
    tap.set_request(Some((InsertTarget::Master, 0)));
    let mut buf = vec![0.0f32; 2 * 512];
    for _ in 0..4 {
        engine.render(&mut buf);
    }
    let mut out = vec![0.0f32; 2 * 4096];
    let frames = tap.read(&mut out);
    assert!(frames > 0);
    for f in out[..2 * frames].chunks(2) {
        assert!((f[0] - f[1]).abs() < 1e-3, "{f:?}");
    }
    tx.send(Command::SetInsertBypass {
        target: InsertTarget::Master,
        slot: 0,
        bypass: true,
    })
    .unwrap();
    eq_on_master(&mut tx, 12.0);
    for _ in 0..20 {
        engine.render(&mut buf);
    }
    tap.read(&mut out);
    engine.render(&mut buf);
    let frames = tap.read(&mut out);
    for f in out[..2 * frames].chunks(2) {
        assert_eq!(f[0], f[1], "im Bypass bitgleich");
    }
}

#[test]
fn a_slow_reader_loses_frames_and_the_audio_never_waits() {
    let (mut engine, mut tx) = playing_engine();
    eq_on_master(&mut tx, 6.0);
    let mut tap = engine.take_analysis_tap().unwrap();
    tap.set_request(Some((InsertTarget::Master, 0)));
    let mut buf = vec![0.0f32; 2 * 1024];
    // Rund 5 s Audio ohne zu lesen: weit mehr als der Ring fasst.
    for _ in 0..240 {
        engine.render(&mut buf);
    }
    assert!(tap.dropped_frames() > 0);
    let mut out = vec![0.0f32; 2 * 1_000_000];
    let frames = tap.read(&mut out);
    assert_eq!(frames, rustdaw_engine::ANALYSIS_FRAMES);
    // Danach ist wieder Platz, es geht ohne Verlust weiter.
    let dropped = tap.dropped_frames();
    engine.render(&mut buf);
    assert_eq!(tap.read(&mut out), 1024);
    assert_eq!(tap.dropped_frames(), dropped);
}

#[test]
fn clearing_the_request_stops_the_writing_and_a_new_slot_follows() {
    let (mut engine, mut tx) = playing_engine();
    eq_on_master(&mut tx, 6.0);
    let mut tap = engine.take_analysis_tap().unwrap();
    let mut buf = vec![0.0f32; 2 * 256];
    let mut out = vec![0.0f32; 2 * 4096];
    tap.set_request(Some((InsertTarget::Master, 0)));
    engine.render(&mut buf);
    assert_eq!(tap.read(&mut out), 256);
    tap.set_request(None);
    engine.render(&mut buf);
    assert_eq!(tap.read(&mut out), 0);
    // Ein leerer Platz liefert nichts, und er zaehlt auch keine Verluste.
    tap.set_request(Some((InsertTarget::Master, 5)));
    for _ in 0..4 {
        engine.render(&mut buf);
    }
    assert_eq!(tap.read(&mut out), 0);
    assert_eq!(tap.dropped_frames(), 0);
    tap.set_request(Some((InsertTarget::Master, 0)));
    engine.render(&mut buf);
    assert_eq!(tap.read(&mut out), 256);
}

#[test]
fn a_dropped_reader_stops_the_writing() {
    let (mut engine, mut tx) = playing_engine();
    eq_on_master(&mut tx, 6.0);
    let tap = engine.take_analysis_tap().unwrap();
    tap.set_request(Some((InsertTarget::Master, 0)));
    drop(tap);
    let mut buf = vec![0.0f32; 2 * 256];
    for _ in 0..400 {
        engine.render(&mut buf);
    }
}
