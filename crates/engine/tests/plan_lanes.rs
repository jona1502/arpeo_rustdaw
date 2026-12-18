//! Offline Render Tests fuer Automation Lanes von Spurpegel und Pan (ADR 0040, Schritt 2).
//!
//! Die Referenz ist `rustdaw_model::AutoLane::value_at` auf den normalisierten Werten. Die
//! Tempo Tabelle ist `constant(1.0)`, ein Tick ist ein Sample. Die Quelle ist Gleichspannung, so
//! ist der Fader Faktor jedes Frames direkt ablesbar. Die Engine rechnet blockweise (hoechstens
//! 256 Frames) linear, daher eine Toleranz, die mit der Blockgroesse waechst.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, LANE_SILENT_DB, PLAN_FADE_FRAMES, Plan,
    PlanLane, PlanPoint, PlanTarget, PlanTrack, PositionReader, TempoTable, demo_engine,
};
use rustdaw_model::{AutoLane, AutoPoint, AutoTarget, LaneId, PointCurve, Tick, TrackId};
use std::f32::consts::FRAC_PI_4;
use std::sync::Arc;

const SR: u32 = 48_000;
const FADE: usize = PLAN_FADE_FRAMES as usize;
const LONG: u64 = 200_000;
const DC: f32 = 0.4;
/// Obergrenze des Fehlers der blockweise linearen Naeherung bei Bloecken bis 64 Frames.
const TOL: f32 = 1e-3;

fn dc(track: usize) -> AudioRegion {
    AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 0,
        len_samples: LONG,
        source_offset_samples: 0,
        gain: 1.0,
        track,
        audio: Arc::new(ClipAudio::mono(vec![DC; LONG as usize])),
    }
}

fn plan(id: u32, lanes: Vec<PlanLane>) -> Box<Plan> {
    let mut p = Plan::new(id, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = vec![PlanTrack::default()];
    p.regions = vec![dc(0)];
    p.lanes = lanes;
    Box::new(p)
}

fn setup(p: Box<Plan>) -> (Engine, CommandSender, PositionReader) {
    let (e, mut tx) = demo_engine(SR as f32);
    let pos = e.position();
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(p).unwrap();
    (e, tx, pos)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.to_vec()
}

fn curves() -> [(&'static str, PointCurve); 8] {
    [
        ("hold", PointCurve::Hold),
        ("linear", PointCurve::Linear),
        ("ease_in", PointCurve::EaseIn),
        ("ease_out", PointCurve::EaseOut),
        ("s_curve", PointCurve::SCurve),
        ("bend+", PointCurve::Bend(0.8)),
        ("bend-", PointCurve::Bend(-0.8)),
        ("bend0", PointCurve::Bend(0.0)),
    ]
}

/// Modell Lane (normalisiert) und die gleiche Lane im Plan. `map` bildet den normalisierten
/// Wert auf die Einheit des Ziels ab (muss affin sein, damit die Interpolation gleich ist).
fn lanes(
    points: &[(u64, f32, PointCurve)],
    target: PlanTarget,
    map: impl Fn(f32) -> f32,
) -> (AutoLane, PlanLane) {
    let mut model = AutoLane::new(LaneId(1), AutoTarget::TrackPan(TrackId(1)));
    let mut plan_points = Vec::new();
    for &(tick, value, curve) in points {
        model.insert_point(AutoPoint {
            tick: Tick(tick),
            value,
            curve,
        });
        plan_points.push(PlanPoint {
            sample: tick,
            value: map(value),
            curve,
        });
    }
    (
        model,
        PlanLane {
            id: 1,
            target,
            points: plan_points.into_boxed_slice(),
            scale: None,
        },
    )
}

fn pan_of(v: f32) -> f32 {
    2.0 * v - 1.0
}

fn db_of(v: f32) -> f32 {
    LANE_SILENT_DB + v * (0.0 - LANE_SILENT_DB)
}

/// Erwarteter linker und rechter Wert der Gleichspannung bei Pan `pan` und Pegel `gain`.
fn pan_expect(pan: f32, gain: f32) -> [f32; 2] {
    let a = (pan + 1.0) * FRAC_PI_4;
    [DC * a.cos() * gain, DC * a.sin() * gain]
}

fn gain_of_db(db: f32) -> f32 {
    if db <= LANE_SILENT_DB {
        0.0
    } else {
        10.0f32.powf(db / 20.0)
    }
}

fn near(a: [f32; 2], b: [f32; 2], tol: f32) -> bool {
    (a[0] - b[0]).abs() <= tol && (a[1] - b[1]).abs() <= tol
}

/// Naehe an einem Punkt der Lane: ein Block, der den Punkt enthaelt, laeuft linear vom Anfangs
/// zum Endwert und weicht von einem Knick oder einer Stufe bis zur Blocklaenge ab.
fn near_point(t: u64, points: &[u64], block: usize, curve: PointCurve) -> bool {
    // Bend(-0.8) ist am Anfang sehr steil (Exponent 1/3), dort braucht die Naeherung Platz.
    let w = if matches!(curve, PointCurve::Bend(b) if b < -0.5) {
        700
    } else {
        block.min(256) as u64 + 1
    };
    points.iter().any(|&s| t + w >= s && t <= s + w)
}

#[test]
fn pan_lane_follows_the_reference_for_every_curve() {
    for (name, curve) in curves() {
        for block in [1usize, 37, 64] {
            let pts = [
                (2_000, 0.0, curve),
                (6_000, 1.0, PointCurve::Linear),
                (8_000, 0.25, PointCurve::Linear),
            ];
            let (model, lane) = lanes(&pts, PlanTarget::TrackPan(0), pan_of);
            let (mut e, mut tx, _) = setup(plan(1, vec![lane]));
            tx.send(Command::Play).unwrap();
            let lat = e.latency_samples();
            let out = render(&mut e, 10_000 + lat, block);
            for t in FADE as u64..10_000 {
                let v = model.value_at(Tick(t)).unwrap();
                let want = pan_expect(pan_of(v), 1.0);
                if near_point(t, &[2_000, 6_000, 8_000], block, curve) {
                    continue;
                }
                let got = out[t as usize + lat];
                assert!(
                    near(got, want, TOL),
                    "{name}, Block {block}, Sample {t}: {got:?} statt {want:?}"
                );
            }
        }
    }
}

#[test]
fn volume_lane_in_db_follows_the_reference_for_every_curve() {
    for (name, curve) in curves() {
        let pts = [
            (1_000, 0.2, curve),
            (5_000, 1.0, PointCurve::Linear),
            (7_000, 0.6, PointCurve::Linear),
        ];
        let (model, lane) = lanes(&pts, PlanTarget::TrackVolume(0), db_of);
        let (mut e, mut tx, _) = setup(plan(1, vec![lane]));
        tx.send(Command::Play).unwrap();
        let lat = e.latency_samples();
        let out = render(&mut e, 9_000 + lat, 64);
        for t in FADE as u64..9_000 {
            if near_point(t, &[1_000, 5_000, 7_000], 64, curve) {
                continue;
            }
            let v = model.value_at(Tick(t)).unwrap();
            let want = pan_expect(0.0, gain_of_db(db_of(v)));
            let got = out[t as usize + lat];
            // Gain wird linear im Block interpoliert, nicht in dB: etwas mehr Spielraum.
            assert!(
                near(got, want, 4e-3),
                "{name}, Sample {t}: {got:?} statt {want:?}"
            );
        }
    }
}

#[test]
fn volume_at_or_below_the_silent_level_is_silent() {
    let pts = [
        (0, 0.0, PointCurve::Linear),
        (4_000, 0.0, PointCurve::Linear),
    ];
    let (_, lane) = lanes(&pts, PlanTarget::TrackVolume(0), db_of);
    let (mut e, mut tx, _) = setup(plan(1, vec![lane]));
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 3_000 + lat, 128);
    assert!(out.iter().all(|f| *f == [0.0, 0.0]));
}

#[test]
fn a_lane_without_points_and_a_lane_on_a_missing_track_change_nothing() {
    let empty = PlanLane {
        id: 1,
        target: PlanTarget::TrackVolume(0),
        points: Box::new([]),
        scale: None,
    };
    let missing = PlanLane {
        id: 2,
        target: PlanTarget::TrackPan(7),
        points: Box::new([PlanPoint {
            sample: 0,
            value: 1.0,
            curve: PointCurve::Linear,
        }]),
        scale: None,
    };
    let (mut e, mut tx, _) = setup(plan(1, vec![empty, missing]));
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 2_000 + lat, 100);
    for t in FADE..2_000 {
        assert!(near(out[t + lat], pan_expect(0.0, 1.0), 1e-5), "{t}");
    }
}

#[test]
fn a_lane_overrides_the_constant_of_its_track_but_not_mute() {
    let pts = [(0, 1.0, PointCurve::Linear)];
    let (_, lane) = lanes(&pts, PlanTarget::TrackPan(0), pan_of);
    // Konstanter Pan links, die Lane (Wert 1 = ganz rechts) gewinnt.
    let mut p = plan(1, vec![lane.clone()]);
    p.tracks[0].pan = -1.0;
    let (mut e, mut tx, _) = setup(p);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 2_000 + lat, 100);
    for t in FADE..2_000 {
        assert!(near(out[t + lat], pan_expect(1.0, 1.0), 1e-4), "{t}");
    }
    // Mute bleibt Mute.
    let mut p = plan(1, vec![lane]);
    p.tracks[0].mute = true;
    let (mut e, mut tx, _) = setup(p);
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 2_000 + lat, 100);
    assert!(out.iter().all(|f| f[0].abs() < 1e-6 && f[1].abs() < 1e-6));
}

#[test]
fn the_constant_gain_scales_nothing_while_a_volume_lane_runs() {
    // Die Lane ersetzt den Pegel der Spur, sie multipliziert ihn nicht.
    let pts = [(0, 1.0, PointCurve::Linear)]; // 0 dB
    let (_, lane) = lanes(&pts, PlanTarget::TrackVolume(0), db_of);
    let mut p = plan(1, vec![lane]);
    p.tracks[0].gain = 0.25;
    let (mut e, mut tx, _) = setup(p);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 2_000 + lat, 100);
    for t in FADE..2_000 {
        assert!(near(out[t + lat], pan_expect(0.0, 1.0), 1e-4), "{t}");
    }
}

#[test]
fn seek_into_the_middle_of_a_lane_lands_on_its_value() {
    let pts = [
        (1_000, 0.0, PointCurve::Linear),
        (21_000, 1.0, PointCurve::Linear),
    ];
    let (model, lane) = lanes(&pts, PlanTarget::TrackPan(0), pan_of);
    for block in [37usize, 64] {
        let (mut e, mut tx, _) = setup(plan(1, vec![lane.clone()]));
        tx.send(Command::Play).unwrap();
        let lat = e.latency_samples();
        let mut out = render(&mut e, 3_000, block);
        tx.send(Command::Seek { tick: 14_000 }).unwrap();
        out.extend(render(&mut e, 4_000, block));
        for j in 3_000 + FADE..7_000 - lat {
            let t = 14_000 + (j - 3_000) as u64;
            let want = pan_expect(pan_of(model.value_at(Tick(t)).unwrap()), 1.0);
            assert!(
                near(out[j + lat], want, TOL),
                "Block {block}, nach dem Seek {j}: {:?} statt {want:?}",
                out[j + lat]
            );
        }
        // Und rueckwaerts hinter den Anfang der Lane.
        tx.send(Command::Seek { tick: 100 }).unwrap();
        let back = render(&mut e, 2_000, block);
        for j in FADE..800 {
            assert!(
                near(back[j + lat], pan_expect(-1.0, 1.0), TOL),
                "Block {block}, vor der Lane {j}"
            );
        }
    }
}

#[test]
fn a_loop_restarts_the_lane() {
    let pts = [
        (0, 0.0, PointCurve::Linear),
        (10_000, 1.0, PointCurve::Linear),
    ];
    let (model, lane) = lanes(&pts, PlanTarget::TrackPan(0), pan_of);
    for block in [37usize, 64, 300] {
        let mut p = plan(1, vec![lane.clone()]);
        p.loop_range = Some((2_000, 6_000));
        let (mut e, mut tx, _) = setup(p);
        tx.send(Command::SetLoop { on: true }).unwrap();
        tx.send(Command::Play).unwrap();
        let lat = e.latency_samples();
        let out = render(&mut e, 9_000 + lat, block);
        for j in 6_000 + FADE..9_000 {
            let t = 2_000 + (j - 6_000) as u64;
            let want = pan_expect(pan_of(model.value_at(Tick(t)).unwrap()), 1.0);
            let tol = if block > 64 { 1e-3 } else { TOL };
            assert!(
                near(out[j + lat], want, tol),
                "Block {block}, nach der Naht {j}: {:?} statt {want:?}",
                out[j + lat]
            );
        }
    }
}

#[test]
fn a_plan_swap_with_the_same_lane_does_not_jump() {
    let pts = [
        (0, 0.0, PointCurve::Linear),
        (30_000, 1.0, PointCurve::Linear),
    ];
    let (_, lane) = lanes(&pts, PlanTarget::TrackPan(0), pan_of);
    let (mut e, mut tx, _) = setup(plan(1, vec![lane.clone()]));
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let mut out = render(&mut e, 10_000, 128);
    tx.set_plan(plan(2, vec![lane.clone()])).unwrap();
    out.extend(render(&mut e, 6_000, 128));
    // Auch mit einer Lane mehr (andere Lane Nummer an der Stelle des Cursors) ohne Sprung.
    let other = PlanLane {
        id: 9,
        target: PlanTarget::TrackVolume(0),
        points: Box::new([PlanPoint {
            sample: 0,
            value: 0.0,
            curve: PointCurve::Linear,
        }]),
        scale: None,
    };
    tx.set_plan(plan(3, vec![other, lane])).unwrap();
    out.extend(render(&mut e, 6_000, 128));
    let (at, step) = out
        .windows(2)
        .enumerate()
        .skip(lat + FADE + 8)
        .flat_map(|(i, w)| {
            [
                (i, (w[1][0] - w[0][0]).abs()),
                (i, (w[1][1] - w[0][1]).abs()),
            ]
        })
        .fold((0, 0.0), |m, x| if x.1 > m.1 { x } else { m });
    // Die Lane laeuft 0.4 * 1 ueber 30 000 Frames, jeder Sprung ueber ein paar Hundert
    // Tausendstel waere ein Fehler.
    assert!(step < 2e-3, "groesster Sprung {step} bei {at}");
}
