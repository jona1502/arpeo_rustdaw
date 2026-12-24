//! Absenkung der Dynamik Effekte je Insert Platz (ADR 0067).

use rustdaw_dsp::rack::RackKind;
use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, INSERT_SLOTS, InsertKind, InsertTarget,
    PLAN_MIX_TRACKS, Plan, PlanTrack, TempoTable, demo_engine,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const CHAIN: InsertTarget = InsertTarget::Plan(3);

/// Laufende Engine mit einer Plan Spur, die `len` Samples lang 0,5 (-6 dBFS) liefert.
fn playing(len: usize) -> (Engine, CommandSender) {
    let (engine, mut tx) = demo_engine(SR as f32);
    let mut plan = Plan::new(1, SR);
    plan.tempo = TempoTable::constant(1.0);
    plan.tracks = vec![PlanTrack {
        inserts: Some(3),
        ..PlanTrack::default()
    }];
    plan.regions = vec![AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 0,
        len_samples: len as u64,
        source_offset_samples: 0,
        gain: 1.0,
        track: 0,
        audio: Arc::new(ClipAudio::mono(vec![0.5; len])),
    }];
    tx.set_plan(Box::new(plan)).unwrap();
    tx.send(Command::Play).unwrap();
    (engine, tx)
}

fn put(tx: &mut CommandSender, target: InsertTarget, slot: usize, kind: Option<InsertKind>) {
    tx.send(Command::SetInsertKind { target, slot, kind })
        .unwrap();
}

fn set(tx: &mut CommandSender, slot: usize, param: u8, value: f32) {
    tx.send(Command::SetInsertParam {
        target: CHAIN,
        slot,
        param,
        value,
    })
    .unwrap();
}

fn run(engine: &mut Engine, frames: usize) {
    for _ in 0..frames.div_ceil(128) {
        engine.render(&mut [0.0; 256]);
    }
}

#[test]
fn a_compressor_shows_what_its_curve_says() {
    let (mut engine, mut tx) = playing(200_000);
    let reader = engine.reductions();
    // Schwelle -18 dB, Verhaeltnis 2, 12 dB darueber: 6 dB Absenkung.
    put(&mut tx, CHAIN, 1, Some(InsertKind::Compressor));
    put(
        &mut tx,
        InsertTarget::Master,
        0,
        Some(InsertKind::Compressor),
    );
    assert_eq!(reader.read(CHAIN, 1), 0.0, "vor dem ersten Block");
    run(&mut engine, 48_000);
    let track = reader.read(CHAIN, 1);
    assert!((track - 6.0).abs() < 0.2, "{track}");
    assert!(reader.read(InsertTarget::Master, 0) > 0.2);
    for (target, slot) in [
        (CHAIN, 0),
        (CHAIN, 2),
        (CHAIN, INSERT_SLOTS),
        (InsertTarget::Plan(2), 1),
        (InsertTarget::Plan(4), 1),
        (InsertTarget::Plan(PLAN_MIX_TRACKS), 0),
        (InsertTarget::Track(0), 1),
        (InsertTarget::Track(usize::MAX), 0),
        (InsertTarget::Master, 1),
    ] {
        assert_eq!(reader.read(target, slot), 0.0, "{target:?} {slot}");
    }
}

#[test]
fn dynamic_effects_show_something_and_an_eq_nothing() {
    let settings: [(InsertKind, &[(u8, f32)]); 6] = [
        (InsertKind::Limiter, &[(0, -12.0)]),
        // Die Schwelle ueber dem Signal: das Gate bleibt zu.
        (InsertKind::Gate, &[(0, -1.0)]),
        (InsertKind::Rack(RackKind::VintageComp), &[]),
        (InsertKind::Rack(RackKind::Maximizer), &[(0, -18.0)]),
        (InsertKind::Rack(RackKind::SoftClip), &[(0, -18.0)]),
        (InsertKind::Eq, &[]),
    ];
    for (kind, params) in settings {
        let (mut engine, mut tx) = playing(200_000);
        let reader = engine.reductions();
        put(&mut tx, CHAIN, 0, Some(kind));
        for &(param, value) in params {
            set(&mut tx, 0, param, value);
        }
        run(&mut engine, 24_000);
        let db = reader.read(CHAIN, 0);
        assert_eq!(db > 1.0, kind != InsertKind::Eq, "{kind:?}: {db}");
    }
}

#[test]
fn the_soft_clipper_works_on_a_track_and_on_the_master() {
    for target in [CHAIN, InsertTarget::Master] {
        let peak = |kind: Option<InsertKind>| {
            let (mut engine, mut tx) = playing(200_000);
            let reader = engine.reductions();
            put(&mut tx, target, 0, kind);
            tx.send(Command::SetInsertParam {
                target,
                slot: 0,
                param: 0,
                value: -18.0,
            })
            .unwrap();
            run(&mut engine, 24_000);
            let mut out = [0.0; 256];
            engine.render(&mut out);
            let top = out.iter().fold(0.0f32, |m, v| m.max(v.abs()));
            (top, reader.read(target, 0))
        };
        let (dry, _) = peak(None);
        let (wet, shown) = peak(Some(InsertKind::Rack(RackKind::SoftClip)));
        let cut = 20.0 * (dry / wet).log10();
        // Am Master kommt das Signal leiser an, dort sind es knapp 0,8 dB.
        assert!(cut > 0.5, "{target:?}: {cut}");
        assert!((cut - shown).abs() < 0.05, "{target:?}: {cut} {shown}");
    }
}

#[test]
fn bypass_stop_and_removal_show_zero_after_the_next_block() {
    let (mut engine, mut tx) = playing(400_000);
    let reader = engine.reductions();
    let bypass = |on| Command::SetInsertBypass {
        target: CHAIN,
        slot: 1,
        bypass: on,
    };
    put(&mut tx, CHAIN, 1, Some(InsertKind::Compressor));
    run(&mut engine, 24_000);
    assert!(reader.read(CHAIN, 1) > 5.0);
    tx.send(bypass(true)).unwrap();
    run(&mut engine, 128);
    assert_eq!(reader.read(CHAIN, 1), 0.0, "Bypass");
    tx.send(bypass(false)).unwrap();
    run(&mut engine, 24_000);
    assert!(reader.read(CHAIN, 1) > 5.0, "wieder an");
    tx.send(Command::Stop).unwrap();
    run(&mut engine, 128);
    assert_eq!(reader.read(CHAIN, 1), 0.0, "Stop");
    tx.send(Command::Play).unwrap();
    run(&mut engine, 24_000);
    assert!(reader.read(CHAIN, 1) > 5.0, "wieder Play");
    put(&mut tx, CHAIN, 1, Some(InsertKind::Eq));
    run(&mut engine, 128);
    assert_eq!(reader.read(CHAIN, 1), 0.0, "ersetzt");
    put(&mut tx, CHAIN, 1, None);
    run(&mut engine, 128);
    assert_eq!(reader.read(CHAIN, 1), 0.0, "entfernt");
}

#[test]
fn a_sleeping_chain_shows_zero() {
    let (mut engine, mut tx) = playing(4_800);
    let reader = engine.reductions();
    put(&mut tx, CHAIN, 0, Some(InsertKind::Gate));
    run(&mut engine, 24_000);
    assert!(reader.read(CHAIN, 0) > 10.0, "das Gate schliesst");
    run(&mut engine, 480_000);
    assert!(!engine.insert_running(CHAIN));
    assert_eq!(reader.read(CHAIN, 0), 0.0);
}

#[test]
fn a_long_block_keeps_the_deepest_moment() {
    let (mut engine, mut tx) = playing(4_800);
    let reader = engine.reductions();
    put(&mut tx, CHAIN, 0, Some(InsertKind::Compressor));
    set(&mut tx, 0, 3, 0.1);
    set(&mut tx, 0, 4, 1.0);
    // Der Ton endet weit vor dem Block, die Absenkung ist am Ende laengst weg.
    engine.render(&mut vec![0.0; 2 * 9_600]);
    let deepest = reader.read(CHAIN, 0);
    assert!((deepest - 6.0).abs() < 0.3, "{deepest}");
    run(&mut engine, 128);
    assert!(reader.read(CHAIN, 0) < 0.1);
}
