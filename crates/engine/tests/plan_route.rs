//! Offline Render Tests fuer den Ausgang der Plan Spuren in Busse (ADR 0019, Nachtrag
//! "Ausgang je Spur").
//!
//! Die Quellen sind Gleichspannung, so ist der Pegel jedes Frames direkt ablesbar. Alle Spuren
//! stehen hart links (Pan -1), dann ist der Faktor links genau der Pegel und rechts 0. Die
//! Tempo Tabelle ist `constant(1.0)`, alle Pegel bleiben unter der Decke des Begrenzers.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, InsertKind, InsertTarget,
    PLAN_FADE_FRAMES, Plan, PlanTrack, PlanTrackValue, TempoTable, demo_engine,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const TOL: f32 = 1e-5;
const LONG: u64 = 400_000;

fn dc(track: usize, level: f32) -> AudioRegion {
    AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 0,
        len_samples: LONG,
        source_offset_samples: 0,
        gain: 1.0,
        track,
        audio: Arc::new(ClipAudio::mono(vec![level; LONG as usize])),
    }
}

/// Hart links, Pegel `gain`, Ausgang `output`.
fn track(gain: f32, output: Option<usize>) -> PlanTrack {
    PlanTrack {
        gain,
        pan: -1.0,
        output,
        ..PlanTrack::default()
    }
}

fn plan(id: u32, tracks: Vec<PlanTrack>, regions: Vec<AudioRegion>) -> Box<Plan> {
    let mut p = Plan::new(id, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = tracks;
    p.regions = regions;
    Box::new(p)
}

/// Demo Engine mit Master 1, Plan gesetzt, laeuft und ist ueber Latenz und Einblendung hinweg.
fn playing(p: Box<Plan>, block: usize) -> (Engine, CommandSender) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(p).unwrap();
    tx.send(Command::Play).unwrap();
    let settle = e.latency_samples() + PLAN_FADE_FRAMES as usize + 10;
    render(&mut e, settle, block);
    (e, tx)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.to_vec()
}

fn all_close(out: &[[f32; 2]], l: f32, r: f32) -> bool {
    out.iter()
        .all(|f| (f[0] - l).abs() <= TOL && (f[1] - r).abs() <= TOL)
}

#[test]
fn a_track_routed_to_a_bus_passes_through_the_bus_fader() {
    for block in [1usize, 37, 256, 1000] {
        // Spur 0 (0.4) geht in den Bus 1 (Pegel 0.5), nichts geht direkt auf den Master.
        let p = plan(
            1,
            vec![track(1.0, Some(1)), track(0.5, None)],
            vec![dc(0, 0.4)],
        );
        let (mut e, _tx) = playing(p, block);
        let out = render(&mut e, 2048, block);
        assert!(all_close(&out, 0.2, 0.0), "{block}: {:?}", out[0]);
    }
}

#[test]
fn chained_buses_run_in_dependency_order_without_a_block_of_delay() {
    for block in [1usize, 37, 256, 1000] {
        // Spur 0 -> Bus 2 -> Bus 1 -> Master: der Index steht gegen die Reihenfolge des
        // Signals. Jeder Bus halbiert, also 0.4 * 0.5 * 0.5.
        let p = plan(
            1,
            vec![track(1.0, Some(2)), track(0.5, None), track(0.5, Some(1))],
            vec![dc(0, 0.4)],
        );
        let (mut e, _tx) = playing(p, block);
        let out = render(&mut e, 2048, block);
        assert!(all_close(&out, 0.1, 0.0), "{block}: {:?}", out[0]);
    }
}

#[test]
fn a_bus_sums_all_its_inputs_and_its_own_content_before_its_fader() {
    // Spuren 0 (0.1) und 2 (0.2) in den Bus 1, der selbst 0.05 spielt, Bus Pegel 0.5. Spur 3
    // geht direkt auf den Master (0.03).
    let p = plan(
        1,
        vec![
            track(1.0, Some(1)),
            track(0.5, None),
            track(1.0, Some(1)),
            track(1.0, None),
        ],
        vec![dc(0, 0.1), dc(1, 0.05), dc(2, 0.2), dc(3, 0.03)],
    );
    let (mut e, _tx) = playing(p, 128);
    let out = render(&mut e, 1024, 128);
    assert!(all_close(&out, 0.35 * 0.5 + 0.03, 0.0), "{:?}", out[0]);
}

#[test]
fn muting_the_bus_silences_its_inputs_and_a_solo_on_an_input_keeps_the_bus() {
    let p = plan(
        1,
        vec![track(1.0, Some(1)), track(1.0, None), track(1.0, None)],
        vec![dc(0, 0.3), dc(2, 0.1)],
    );
    let (mut e, mut tx) = playing(p, 128);
    let lat = e.latency_samples();
    let settle = |e: &mut Engine| render(e, 2 * lat + 2048, 128);
    // Solo auf der Quelle: der Bus bleibt hoerbar, die andere Spur schweigt.
    tx.send(Command::SetPlanTrack {
        track: 0,
        value: PlanTrackValue::Solo(true),
    })
    .unwrap();
    let out = settle(&mut e);
    assert!(
        all_close(&out[out.len() - 64..], 0.3, 0.0),
        "{:?}",
        out.last()
    );
    // Solo auf dem Bus: seine Quelle bleibt hoerbar.
    for (track, solo) in [(0, false), (1, true)] {
        tx.send(Command::SetPlanTrack {
            track,
            value: PlanTrackValue::Solo(solo),
        })
        .unwrap();
    }
    let out = settle(&mut e);
    assert!(
        all_close(&out[out.len() - 64..], 0.3, 0.0),
        "{:?}",
        out.last()
    );
    // Ohne Solo, Bus stumm: nur noch die direkte Spur.
    for (track, value) in [
        (1, PlanTrackValue::Solo(false)),
        (1, PlanTrackValue::Mute(true)),
    ] {
        tx.send(Command::SetPlanTrack { track, value }).unwrap();
    }
    let out = settle(&mut e);
    assert!(
        all_close(&out[out.len() - 64..], 0.1, 0.0),
        "{:?}",
        out.last()
    );
}

#[test]
fn the_meter_of_a_bus_measures_its_routed_inputs_after_its_fader() {
    let p = plan(
        1,
        vec![track(1.0, Some(1)), track(0.5, None)],
        vec![dc(0, 0.4)],
    );
    let (mut e, _tx) = playing(p, 128);
    let meters = e.meters();
    let _ = meters.take_plan_track(1);
    render(&mut e, 4800, 128);
    let bus = meters.take_plan_track(1).expect("Meter des Busses");
    assert!((bus.peak_l - 0.2).abs() < 1e-4, "{bus:?}");
    let src = meters.take_plan_track(0).expect("Meter der Quelle");
    assert!((src.peak_l - 0.4).abs() < 1e-4, "{src:?}");
}

#[test]
fn a_new_plan_can_change_the_routing() {
    let routed = plan(
        1,
        vec![track(1.0, Some(1)), track(0.5, None)],
        vec![dc(0, 0.4)],
    );
    let (mut e, mut tx) = playing(routed, 128);
    let direct = plan(
        2,
        vec![track(1.0, None), track(0.5, None)],
        vec![dc(0, 0.4)],
    );
    tx.set_plan(direct).unwrap();
    let out = render(&mut e, 4096, 128);
    let tail = &out[out.len() - 64..];
    assert!(all_close(tail, 0.4, 0.0), "{:?}", tail[0]);
}

#[test]
fn a_bus_insert_chain_sees_the_sum_of_its_routed_inputs() {
    for block in [1usize, 37, 256, 1000] {
        // Spuren 0 (0.4) und 2 (0.3) gehen in den Bus 1 ohne eigenen Inhalt. Der Bus hat die
        // Kette 5 mit einem Limiter auf -20 dB und den Pegel 0.5. Die Kette sieht die Summe 0.7
        // und begrenzt sie auf 0.1, der Fader dahinter halbiert. Liefe jede Spur einzeln oder
        // gar nicht durch die Kette, kaeme mehr heraus.
        let mut bus = track(0.5, None);
        bus.inserts = Some(5);
        let p = plan(
            1,
            vec![track(1.0, Some(1)), bus, track(1.0, Some(1))],
            vec![dc(0, 0.4), dc(2, 0.3)],
        );
        let (mut e, mut tx) = playing(p, block);
        tx.send(Command::SetInsertKind {
            target: InsertTarget::Plan(5),
            slot: 0,
            kind: Some(InsertKind::Limiter),
        })
        .unwrap();
        tx.send(Command::SetInsertParam {
            target: InsertTarget::Plan(5),
            slot: 0,
            param: 0,
            value: -20.0,
        })
        .unwrap();
        render(&mut e, 9600, block);
        let out = render(&mut e, 2048, block);
        let want = 0.5 * 10f32.powf(-20.0 / 20.0);
        let l = out.last().unwrap()[0];
        assert!((l - want).abs() < 2e-3, "{block}: {l} statt {want}");
        assert!(out.iter().all(|f| f[1].abs() < 1e-6), "{block}: ganz links");
    }
}
