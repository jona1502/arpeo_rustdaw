//! Offline Render Tests fuer Sends der Plan Spuren (ADR 0046).
//!
//! Die Quellen sind Gleichspannung, alle Spuren stehen hart links (Pan -1), dann ist der Faktor
//! links genau der Pegel und rechts 0.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, PLAN_FADE_FRAMES, Plan, PlanSend,
    PlanTrack, PlanTrackValue, TempoTable, demo_engine,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const TOL: f32 = 1e-5;
const LONG: u64 = 400_000;
const BLOCKS: [usize; 4] = [1, 37, 256, 1000];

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

fn send(target: usize, level: f32, pre_fader: bool) -> Option<PlanSend> {
    Some(PlanSend {
        target,
        level,
        pre_fader,
        pan: 0.0,
    })
}

/// Hart links, Pegel `gain`, ein Send auf Platz 0, Ausgang `output`.
fn track(gain: f32, output: Option<usize>, s: Option<PlanSend>) -> PlanTrack {
    let mut t = PlanTrack {
        gain,
        pan: -1.0,
        output,
        ..PlanTrack::default()
    };
    t.sends[0] = s;
    t
}

fn plan(tracks: Vec<PlanTrack>, regions: Vec<AudioRegion>) -> Box<Plan> {
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = tracks;
    p.regions = regions;
    Box::new(p)
}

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

fn all_close(out: &[[f32; 2]], l: f32) -> bool {
    out.iter()
        .all(|f| (f[0] - l).abs() <= TOL && f[1].abs() <= TOL)
}

/// Wiedergabe von Spur 1 (Quelle, 0.4) mit Bus auf Index 0, damit der Send gegen die
/// Indexreihenfolge laeuft. Liefert den eingeschwungenen Ausgang.
fn run(source: PlanTrack, bus_gain: f32, block: usize) -> Vec<[f32; 2]> {
    let p = plan(vec![track(bus_gain, None, None), source], vec![dc(1, 0.4)]);
    let (mut e, _tx) = playing(p, block);
    render(&mut e, 2048, block)
}

#[test]
fn a_post_fader_send_is_source_times_fader_times_level_in_the_bus() {
    for block in BLOCKS {
        // Direkt auf den Master 0.4 * 0.5, dazu der Send: 0.4 * 0.5 * 0.5 durch den Bus (Pegel 1).
        let out = run(track(0.5, None, send(0, 0.5, false)), 1.0, block);
        assert!(all_close(&out, 0.2 + 0.1), "{block}: {:?}", out[0]);
        // Der Bus Fader wirkt auf den Send.
        let out = run(track(0.5, None, send(0, 0.5, false)), 0.5, block);
        assert!(all_close(&out, 0.2 + 0.05), "{block}: {:?}", out[0]);
    }
}

#[test]
fn a_pre_fader_send_ignores_the_track_fader() {
    for block in BLOCKS {
        let out = run(track(0.5, None, send(0, 0.5, true)), 1.0, block);
        assert!(all_close(&out, 0.2 + 0.2), "{block}: {:?}", out[0]);
        // Fader ganz zu: nur der Send ist zu hoeren, ein Post Send waere stumm.
        let out = run(track(0.0, None, send(0, 0.5, true)), 1.0, block);
        assert!(all_close(&out, 0.2), "{block}: {:?}", out[0]);
        let out = run(track(0.0, None, send(0, 0.5, false)), 1.0, block);
        assert!(all_close(&out, 0.0), "{block}: {:?}", out[0]);
    }
}

#[test]
fn a_muted_track_sends_nothing_before_or_after_the_fader() {
    for pre in [false, true] {
        let mut t = track(0.5, None, send(0, 0.5, pre));
        t.mute = true;
        let out = run(t, 1.0, 256);
        assert!(all_close(&out, 0.0), "pre {pre}: {:?}", out[0]);
    }
}

#[test]
fn a_send_target_stays_audible_under_a_solo_on_the_source() {
    let mut t = track(1.0, None, send(0, 1.0, false));
    t.solo = true;
    // Das Ziel hat kein Solo, hoerbar bleibt es trotzdem: direkt 0.4 plus Send 0.4.
    let out = run(t, 1.0, 256);
    assert!(all_close(&out, 0.8), "{:?}", out[0]);
    // Solo auf einer dritten Spur: Quelle und Send schweigen.
    let p = plan(
        vec![
            track(1.0, None, None),
            track(1.0, None, send(0, 1.0, false)),
            track(1.0, None, None),
        ],
        vec![dc(1, 0.4), dc(2, 0.1)],
    );
    let (mut e, mut tx) = playing(p, 256);
    tx.send(Command::SetPlanTrack {
        track: 2,
        value: PlanTrackValue::Solo(true),
    })
    .unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 2 * lat + 4096, 256);
    assert!(all_close(&out[out.len() - 64..], 0.1), "{:?}", out.last());
}

#[test]
fn a_send_level_change_arrives_live_without_a_new_plan() {
    let p = plan(
        vec![
            track(1.0, None, None),
            track(1.0, Some(2), send(0, 0.5, false)),
            track(0.0, None, None),
        ],
        vec![dc(1, 0.4)],
    );
    let (mut e, mut tx) = playing(p, 256);
    let out = render(&mut e, 2048, 256);
    assert!(all_close(&out, 0.2), "{:?}", out[0]);
    tx.send(Command::SetPlanTrack {
        track: 1,
        value: PlanTrackValue::SendLevel(0, 1.0),
    })
    .unwrap();
    let out = render(&mut e, 4096, 256);
    assert!(all_close(&out[out.len() - 64..], 0.4), "{:?}", out.last());
    // Ein freier Platz und ein nicht endlicher Wert aendern nichts.
    for value in [
        PlanTrackValue::SendLevel(5, 1.0),
        PlanTrackValue::SendLevel(0, f32::NAN),
    ] {
        tx.send(Command::SetPlanTrack { track: 1, value }).unwrap();
    }
    let out = render(&mut e, 4096, 256);
    assert!(all_close(&out[out.len() - 64..], 0.4), "{:?}", out.last());
}

#[test]
fn two_sends_to_the_same_bus_and_a_send_chain_sum_up_in_order() {
    for block in BLOCKS {
        // Spur 2 (0.4) sendet mit zwei Plaetzen (0.25 und 0.5) auf Bus 1, der in Bus 0 ausgibt.
        let mut src = track(1.0, None, send(1, 0.25, false));
        src.sends[1] = send(1, 0.5, true);
        src.output = None;
        let p = plan(
            vec![track(1.0, None, None), track(1.0, Some(0), None), src],
            vec![dc(2, 0.4)],
        );
        let (mut e, _tx) = playing(p, block);
        let out = render(&mut e, 2048, block);
        assert!(all_close(&out, 0.4 + 0.4 * 0.75), "{block}: {:?}", out[0]);
    }
}

fn panned(target: usize, level: f32, pre_fader: bool, pan: f32) -> Option<PlanSend> {
    send(target, level, pre_fader).map(|s| PlanSend { pan, ..s })
}

/// Eingeschwungener Ausgang einer Quelle (0.4, Fader zu, Send vor dem Fader mit Pegel 0.5) in
/// einen Bus in Mittelstellung: nur der Send ist zu hoeren.
fn send_only(pan: f32, block: usize) -> [f32; 2] {
    let bus = PlanTrack::default();
    let source = track(0.0, None, panned(0, 0.5, true, pan));
    let p = plan(vec![bus, source], vec![dc(1, 0.4)]);
    let (mut e, _tx) = playing(p, block);
    let out = render(&mut e, 2048, block);
    assert!(out.iter().all(|f| *f == out[0]), "eingeschwungen");
    out[0]
}

#[test]
fn a_panned_send_attenuates_only_the_opposite_side() {
    for block in BLOCKS {
        let centre = send_only(0.0, block);
        assert!(centre[0] > 0.1 && centre[0] == centre[1], "{centre:?}");
        // Balance: die eigene Seite bleibt bitgleich zur Mitte, die andere faellt linear.
        for (pan, l, r) in [
            (-1.0, 1.0, 0.0),
            (-0.5, 1.0, 0.5),
            (0.25, 0.75, 1.0),
            (1.0, 0.0, 1.0),
        ] {
            let out = send_only(pan, block);
            assert!(
                (out[0] - centre[0] * l).abs() <= TOL,
                "{block} {pan}: {out:?}"
            );
            assert!(
                (out[1] - centre[1] * r).abs() <= TOL,
                "{block} {pan}: {out:?}"
            );
        }
    }
}

#[test]
fn a_send_pan_change_arrives_live_and_ramps() {
    let source = track(0.0, None, panned(0, 0.5, true, 0.0));
    let p = plan(vec![PlanTrack::default(), source], vec![dc(1, 0.4)]);
    let (mut e, mut tx) = playing(p, 256);
    let centre = render(&mut e, 2048, 256)[0];
    tx.send(Command::SetPlanTrack {
        track: 1,
        value: PlanTrackValue::SendPan(0, 1.0),
    })
    .unwrap();
    let out = render(&mut e, 4096, 256);
    let last = out[out.len() - 1];
    assert!(last[0].abs() <= TOL, "{last:?}");
    assert!((last[1] - centre[1]).abs() <= TOL, "{last:?}");
    // Kein Sprung: je Sample hoechstens ein Schritt der Rampe (10 ms bei 48 kHz sind 480).
    let step = out
        .windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs())
        .fold(0.0f32, f32::max);
    assert!(step > 0.0 && step < centre[0] / 100.0, "{step}");
    // Ein nicht endlicher Wert und ein freier Platz aendern nichts.
    for value in [
        PlanTrackValue::SendPan(0, f32::NAN),
        PlanTrackValue::SendPan(5, -1.0),
    ] {
        tx.send(Command::SetPlanTrack { track: 1, value }).unwrap();
    }
    let out = render(&mut e, 4096, 256);
    assert!(out[out.len() - 1][0].abs() <= TOL);
}
