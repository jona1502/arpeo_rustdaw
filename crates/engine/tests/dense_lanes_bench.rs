//! Messung fuer dichte Hold und Mute Lanes (Issue #304): Laufzeit des Callbacks mit 64 Spuren,
//! deren Lanes alle `STEP` Samples springen.
//!
//! `#[ignore]`, die Zahlen haengen vom Rechner ab. Aufruf:
//! `cargo test -p rustdaw-engine --release --test dense_lanes_bench -- --ignored --nocapture
//! --test-threads=1`.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, InsertKind, InsertTarget, Plan,
    PlanLane, PlanPoint, PlanTarget, PlanTrack, TempoTable, demo_engine,
};
use rustdaw_model::PointCurve;
use std::sync::Arc;
use std::time::Instant;

const SR: u32 = 48_000;
const BLOCK: usize = 128;
const TRACKS: usize = 64;
/// Gerenderte Bloecke je Durchgang und Anzahl der Durchgaenge.
const BLOCKS: usize = 600;
const PASSES: usize = 5;
const WARMUP: usize = 100;
const LEN: usize = (WARMUP + BLOCKS * PASSES + 10) * BLOCK;

#[derive(Clone, Copy)]
enum Kind {
    None,
    HoldVolume,
    Mute,
    Both,
}

fn send(e: &mut Engine, tx: &mut CommandSender, cmd: Command) {
    let mut scratch = vec![0.0f32; 2 * BLOCK];
    while tx.send(cmd).is_err() {
        e.render(&mut scratch);
    }
}

/// Eine Lane mit einem Punkt alle `step` Samples, versetzt um `offset`.
fn lane(id: u32, target: PlanTarget, step: u64, offset: u64, mute: bool) -> PlanLane {
    let points: Vec<PlanPoint> = (0..LEN as u64 / step)
        .map(|n| PlanPoint {
            sample: n * step + offset,
            value: if mute {
                (n % 2) as f32
            } else {
                -12.0 + (n % 4) as f32 * 3.0
            },
            curve: PointCurve::Hold,
        })
        .collect();
    PlanLane {
        id,
        target,
        points: points.into_boxed_slice(),
        scale: None,
    }
}

fn setup(kind: Kind, fx: bool, step: u64, stagger: bool) -> (Engine, CommandSender) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    let mut seed = 1u32;
    let noise: Vec<f32> = (0..LEN)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            ((seed >> 8) as f32 / (1u32 << 24) as f32 - 0.5) * 0.1
        })
        .collect();
    let audio = Arc::new(ClipAudio::mono(noise));
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = (0..TRACKS)
        .map(|i| PlanTrack {
            inserts: fx.then_some(i),
            ..PlanTrack::default()
        })
        .collect();
    p.regions = (0..TRACKS)
        .map(|track| AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: 0,
            len_samples: LEN as u64,
            source_offset_samples: 0,
            gain: 0.5,
            track,
            audio: Arc::clone(&audio),
        })
        .collect();
    let offset = |t: usize| if stagger { (t as u64 * 5) % step } else { 0 };
    let mut id = 0;
    for t in 0..TRACKS {
        if matches!(kind, Kind::HoldVolume | Kind::Both) {
            p.lanes
                .push(lane(id, PlanTarget::TrackVolume(t), step, offset(t), false));
            id += 1;
        }
        if matches!(kind, Kind::Mute | Kind::Both) {
            p.lanes.push(lane(
                id,
                PlanTarget::TrackMute(t),
                step * 4,
                offset(t) + 1,
                true,
            ));
            id += 1;
        }
    }
    if fx {
        for i in 0..TRACKS {
            for (slot, kind) in [InsertKind::Eq, InsertKind::Compressor]
                .into_iter()
                .enumerate()
            {
                send(
                    &mut e,
                    &mut tx,
                    Command::SetInsertKind {
                        target: InsertTarget::Plan(i),
                        slot,
                        kind: Some(kind),
                    },
                );
            }
        }
    }
    tx.set_plan(Box::new(p)).unwrap();
    send(&mut e, &mut tx, Command::SetMaster(1.0));
    send(&mut e, &mut tx, Command::Play);
    (e, tx)
}

fn run(name: &str, kind: Kind, fx: bool, step: u64, stagger: bool) {
    let (mut e, _tx) = setup(kind, fx, step, stagger);
    let mut out = vec![0.0f32; 2 * BLOCK];
    for _ in 0..WARMUP {
        e.render(&mut out);
    }
    let budget = BLOCK as f64 / SR as f64 * 1e6;
    let mut best = f64::MAX;
    let mut worst = 0.0f64;
    for _ in 0..PASSES {
        let mut times = Vec::with_capacity(BLOCKS);
        for _ in 0..BLOCKS {
            let t = Instant::now();
            e.render(&mut out);
            times.push(t.elapsed().as_secs_f64() * 1e6);
        }
        let mean = times.iter().sum::<f64>() / BLOCKS as f64;
        times.sort_by(f64::total_cmp);
        if mean < best {
            best = mean;
            worst = times[BLOCKS * 99 / 100];
        }
    }
    eprintln!(
        "{name}: Mittel {best:.1} us ({:.2} %), p99 {worst:.1} us ({:.2} %)",
        best / budget * 100.0,
        worst / budget * 100.0
    );
}

#[test]
#[ignore = "Messung, siehe Moduldoku"]
fn dense_lanes_cost() {
    run("ohne Lanes, ohne FX", Kind::None, false, 16, false);
    run(
        "Hold 16, gleich, ohne FX",
        Kind::HoldVolume,
        false,
        16,
        false,
    );
    run(
        "Hold 16, versetzt, ohne FX",
        Kind::HoldVolume,
        false,
        16,
        true,
    );
    run("Mute 16, gleich, ohne FX", Kind::Mute, false, 16, false);
    run(
        "Hold+Mute 16, versetzt, ohne FX",
        Kind::Both,
        false,
        16,
        true,
    );
    run(
        "Hold 64, versetzt, ohne FX",
        Kind::HoldVolume,
        false,
        64,
        true,
    );
    run("ohne Lanes, EQ+Komp", Kind::None, true, 16, false);
    run(
        "Hold 16, gleich, EQ+Komp",
        Kind::HoldVolume,
        true,
        16,
        false,
    );
    run(
        "Hold 16, versetzt, EQ+Komp",
        Kind::HoldVolume,
        true,
        16,
        true,
    );
    run(
        "Hold+Mute 16, versetzt, EQ+Komp",
        Kind::Both,
        true,
        16,
        true,
    );
}
