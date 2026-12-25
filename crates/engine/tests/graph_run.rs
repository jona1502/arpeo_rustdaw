//! Offline Render Test: die Reihenfolge der Busse kommt aus dem Graphen (ADR 0021, Nachtrag
//! "Graph im Plan"), der Klang bleibt bitgleich zum Stand davor.
//!
//! Die erwartete Pruefsumme stammt aus dem Stand vor dem Umbau (Tiefensortierung in
//! `Plan::normalize`).

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, InsertKind, InsertTarget, PLAN_FADE_FRAMES, Plan, PlanTrack,
    TempoTable, demo_engine,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const LONG: u64 = 100_000;

fn region(track: usize, level: f32) -> AudioRegion {
    // Etwas Struktur, damit Summenreihenfolgen und Inserts hoerbar werden.
    let data: Vec<f32> = (0..LONG as usize)
        .map(|i| level * ((i as f32) * 0.01 * (track as f32 + 1.0)).sin())
        .collect();
    AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 0,
        len_samples: LONG,
        source_offset_samples: 0,
        gain: 1.0,
        track,
        audio: Arc::new(ClipAudio::mono(data)),
    }
}

fn track(gain: f32, pan: f32, output: Option<usize>, inserts: Option<usize>) -> PlanTrack {
    PlanTrack {
        gain,
        pan,
        output,
        inserts,
        ..PlanTrack::default()
    }
}

/// Spuren 0..=2 in Bus 3, Bus 3 in Bus 4, Bus 4 in Bus 5 (Kette), 5 in den Master, dazu Spur 6
/// direkt und Spur 7 in Bus 4 (spaeter angelegt als die Quellen).
fn scene() -> Box<Plan> {
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = vec![
        track(0.5, -0.5, Some(3), Some(0)),
        track(0.4, 0.3, Some(3), None),
        track(0.3, 0.0, Some(3), None),
        track(0.8, 0.1, Some(4), Some(1)),
        track(0.7, -0.2, Some(5), None),
        track(0.9, 0.0, None, Some(2)),
        track(0.2, 0.7, None, None),
        track(0.35, -0.9, Some(4), None),
    ];
    p.regions = (0..8).map(|t| region(t, 0.3 + 0.05 * t as f32)).collect();
    Box::new(p)
}

fn render_scene(block: usize) -> Vec<f32> {
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(scene()).unwrap();
    for (target, kind) in [
        (InsertTarget::Plan(0), InsertKind::Saturation),
        (InsertTarget::Plan(1), InsertKind::Compressor),
        (InsertTarget::Plan(2), InsertKind::Delay),
        (InsertTarget::Master, InsertKind::Eq),
    ] {
        tx.send(Command::SetInsertKind {
            target,
            slot: 0,
            kind: Some(kind),
        })
        .unwrap();
    }
    tx.send(Command::Play).unwrap();
    let frames = e.latency_samples() + PLAN_FADE_FRAMES as usize + 20_000;
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out
}

fn fnv(samples: &[f32]) -> u64 {
    samples.iter().fold(0xcbf29ce484222325u64, |h, s| {
        (h ^ u64::from(s.to_bits())).wrapping_mul(0x100000001b3)
    })
}

#[test]
fn routed_scene_with_inserts_and_bus_chain_is_bit_identical() {
    let out = render_scene(256);
    assert!(
        out.iter().any(|s| s.abs() > 0.01),
        "scene must not be silent"
    );
    // Der Wert stammt aus der Zeit, als der Begrenzer 72 Frames laenger vorausschaute. Mit so viel
    // Stille davor ist die Ausgabe dieselbe.
    let shifted: Vec<f32> = std::iter::repeat_n(0.0, 2 * 72).chain(out).collect();
    // Der Wert gilt für die Mathe Bibliothek von Linux. `sin` und `exp` runden anderswo in der
    // letzten Stelle anders, das ist nicht hörbar, ändert aber den Hash.
    if cfg!(target_os = "linux") {
        assert_eq!(fnv(&shifted), EXPECTED);
    }
}

const EXPECTED: u64 = 5284956142527974435;
