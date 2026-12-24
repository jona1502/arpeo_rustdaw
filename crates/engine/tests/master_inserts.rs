//! Offline Render Tests fuer die Master Inserts hinter den Plan Spuren (ADR 0019, Nachtrag
//! "Master Inserts").
//!
//! Die Quelle ist eine Gleichspannung auf einer Plan Spur, so ist der Pegel jedes Frames direkt
//! ablesbar. Alle Pegel bleiben unter der Decke des Begrenzers.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, INSERT_SLOTS, InsertKind, InsertTarget,
    PLAN_FADE_FRAMES, Plan, PlanTrack, TempoTable, demo_engine,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const LONG: u64 = 400_000;

fn dc_plan(level: f32) -> Box<Plan> {
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = vec![PlanTrack::default()];
    p.regions = vec![AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 0,
        len_samples: LONG,
        source_offset_samples: 0,
        gain: 1.0,
        track: 0,
        audio: Arc::new(ClipAudio::mono(vec![level; LONG as usize])),
    }];
    Box::new(p)
}

/// Demo Engine mit Master 1, Plan gesetzt, laeuft.
fn playing(level: f32) -> (Engine, CommandSender) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(dc_plan(level)).unwrap();
    tx.send(Command::Play).unwrap();
    let settle = e.latency_samples() + PLAN_FADE_FRAMES as usize + 10;
    render(&mut e, settle, 128);
    (e, tx)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.to_vec()
}

fn set_kind(tx: &mut CommandSender, slot: usize, kind: Option<InsertKind>) {
    tx.send(Command::SetInsertKind {
        target: InsertTarget::Master,
        slot,
        kind,
    })
    .unwrap();
}

#[test]
fn the_master_chain_has_ten_slots_like_the_model() {
    assert_eq!(INSERT_SLOTS, 10);
    let (mut e, mut tx) = demo_engine(SR as f32);
    set_kind(&mut tx, 9, Some(InsertKind::Limiter));
    e.render(&mut [0.0; 128]);
    assert_eq!(
        e.insert_kind(InsertTarget::Master, 9),
        Some(InsertKind::Limiter)
    );
}

#[test]
fn a_master_insert_in_the_last_slot_changes_the_plan_output() {
    let (mut e, mut tx) = playing(0.5);
    let dry = render(&mut e, 256, 128);
    // Pan in der Mitte mit gleicher Leistung.
    let centre = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
    assert!((dry[255][0] - centre).abs() < 1e-4, "{:?}", dry[255]);
    set_kind(&mut tx, 9, Some(InsertKind::Limiter));
    // Obergrenze -20 dBFS, also 0.1.
    tx.send(Command::SetInsertParam {
        target: InsertTarget::Master,
        slot: 9,
        param: 0,
        value: -20.0,
    })
    .unwrap();
    let wet = render(&mut e, SR as usize / 2, 128);
    let last = wet[wet.len() - 1];
    assert!(last[0] <= 0.11 && last[1] <= 0.11, "{last:?}");
}

#[test]
fn an_emptied_master_chain_is_bit_identical_to_a_fresh_engine() {
    let (mut fresh, _tx_fresh) = playing(0.2);
    let (mut used, mut tx) = playing(0.2);
    set_kind(&mut tx, 9, Some(InsertKind::Saturation));
    let a = render(&mut fresh, 1024, 128);
    let b = render(&mut used, 1024, 128);
    assert_ne!(a, b, "die Saettigung muss hoerbar sein");
    set_kind(&mut tx, 9, None);
    let a = render(&mut fresh, 4096, 128);
    let b = render(&mut used, 4096, 128);
    // Der Effekt blendet 10 ms aus, und die Vorausschau des Begrenzers haelt noch ein paar Frames
    // von vorher.
    let fade = SR as usize / 100;
    let skip = fresh.latency_samples() + fade + 128;
    for (i, (x, y)) in a.iter().zip(&b).enumerate().skip(skip) {
        assert_eq!(x[0].to_bits(), y[0].to_bits(), "Frame {i}");
        assert_eq!(x[1].to_bits(), y[1].to_bits(), "Frame {i}");
    }
}
