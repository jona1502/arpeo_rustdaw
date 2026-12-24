//! Ein Effekt aus dem Rack aendert seine Latenz im Betrieb (ADR 0074).

mod switched;

use std::sync::Arc;

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, InsertKind, InsertTarget,
    MonitorControl, MonitorInput, ParamScale, Plan, PlanLane, PlanPoint, PlanTarget, PlanTrack,
    TempoTable, demo_engine,
};
use rustdaw_model::{ParamDescriptor, ParamId, PointCurve};
use switched::{KIND, LATE, LIVE, switched};

const SR: u32 = 48_000;
const TOL: f32 = 1e-4;
const LONG: usize = 200_000;
const DENOISE: usize = 1024;
const BLOCKS: [usize; 4] = [1, 37, 256, 1000];
const TUNE: InsertTarget = InsertTarget::Plan(1);
/// Groesster Schritt des Sinus von Frame zu Frame.
const STEP: f32 = 0.25 * std::f32::consts::TAU * 220.0 / SR as f32;

fn region(track: usize, start: u64, samples: Vec<f32>) -> AudioRegion {
    AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: start,
        len_samples: samples.len() as u64,
        source_offset_samples: 0,
        gain: 1.0,
        track,
        audio: Arc::new(ClipAudio::mono(samples)),
    }
}

fn sine() -> Vec<f32> {
    (0..LONG)
        .map(|i| 0.25 * (std::f32::consts::TAU * 220.0 * i as f32 / SR as f32).sin())
        .collect()
}

fn track(pan: f32, chain: usize) -> PlanTrack {
    PlanTrack {
        pan,
        inserts: Some(chain),
        ..PlanTrack::default()
    }
}

/// Spur 0 links (Kette 0), Spur 1 rechts (Kette 1), beide mit `samples` ab `start`.
fn pair(start: u64, samples: &[f32]) -> Box<Plan> {
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = vec![track(-1.0, 0), track(1.0, 1)];
    p.regions = vec![
        region(0, start, samples.to_vec()),
        region(1, start, samples.to_vec()),
    ];
    Box::new(p)
}

fn denoise(tx: &mut CommandSender, target: InsertTarget, slot: usize) {
    let kind = Some(InsertKind::Denoise);
    tx.send(Command::SetInsertKind { target, slot, kind })
        .unwrap();
    set(tx, target, slot, 0, 0.0);
}

fn set(tx: &mut CommandSender, target: InsertTarget, slot: usize, param: u8, value: f32) {
    tx.send(Command::SetInsertParam {
        target,
        slot,
        param,
        value,
    })
    .unwrap();
}

fn live(tx: &mut CommandSender, target: InsertTarget, on: bool) {
    set(tx, target, 0, LIVE, f32::from(u8::from(on)));
}

fn bypass(tx: &mut CommandSender, target: InsertTarget, bypass: bool) {
    tx.send(Command::SetInsertBypass {
        target,
        slot: 0,
        bypass,
    })
    .unwrap();
}

/// Der Pruef Effekt in `target` auf Platz 0, `more` setzt weitere, spielt ab dem ersten Frame.
fn start(
    plan: Box<Plan>,
    target: InsertTarget,
    more: impl Fn(&mut CommandSender),
) -> (Engine, CommandSender) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.install(target, 0, switched()).unwrap();
    more(&mut tx);
    tx.set_plan(plan).unwrap();
    tx.send(Command::Play).unwrap();
    e.prepare();
    (e, tx)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.to_vec()
}

fn base() -> usize {
    demo_engine(SR as f32).0.latency_samples()
}

fn steepest(out: &[[f32; 2]], side: usize) -> f32 {
    out.windows(2)
        .map(|w| (w[1][side] - w[0][side]).abs())
        .fold(0.0, f32::max)
}

/// Beide Seiten liegen am Ende `latency` Frames hinter dem Lied, `done` Frames liefen vor `out`.
fn assert_in_place(out: &[[f32; 2]], done: usize, latency: usize, what: &str) {
    let song = sine();
    for (i, f) in out.iter().enumerate().skip(out.len() - 2_000) {
        let want = song[done + i - latency];
        assert!(
            (f[0] - want).abs() <= TOL && (f[1] - want).abs() <= TOL,
            "{what}, Frame {i}: {f:?} statt {want}"
        );
    }
}

#[test]
fn switching_while_playing_neither_clicks_nor_loses_the_place_in_the_song() {
    for block in BLOCKS {
        for bypassed in [false, true] {
            let (mut e, mut tx) = start(pair(0, &sine()), TUNE, |tx| bypass(tx, TUNE, bypassed));
            assert_eq!(e.latency_samples(), base() + LATE);
            let mut out = render(&mut e, 12_000, block);
            for on in [true, false, true] {
                let done = out.len();
                live(&mut tx, TUNE, on);
                out.extend(render(&mut e, 12_000, block));
                let latency = base() + if on { 0 } else { LATE };
                let what = format!("Live {on}, Bypass {bypassed}, Block {block}");
                assert_eq!(e.latency_samples(), latency, "{what}");
                for side in 0..2 {
                    let s = steepest(&out[done - 1..], side);
                    assert!(s < 2.0 * STEP, "{what}, Seite {side}: {s}");
                }
                assert_in_place(&out[done..], done, latency, &what);
            }
        }
    }
}

#[test]
fn switching_on_a_shorter_path_does_not_move_the_song() {
    // Die andere Spur haelt den laengsten Weg.
    let more = |tx: &mut CommandSender| denoise(tx, InsertTarget::Plan(0), 0);
    let (mut e, mut tx) = start(pair(0, &sine()), TUNE, more);
    let mut out = render(&mut e, 12_000, 256);
    for on in [true, false] {
        let done = out.len();
        live(&mut tx, TUNE, on);
        out.extend(render(&mut e, 12_000, 256));
        assert_eq!(e.latency_samples(), base() + DENOISE);
        assert_in_place(&out[done..], done, base() + DENOISE, &format!("Live {on}"));
        let s = steepest(&out[done - 1..], 1);
        assert!(s < 2.0 * STEP, "Live {on}: {s}");
    }
}

#[test]
fn hasty_switching_and_bypassing_ends_in_place() {
    for target in [TUNE, InsertTarget::Master] {
        let (mut e, mut tx) = start(pair(0, &sine()), target, |_| ());
        let mut out = render(&mut e, 12_000, 256);
        // Auch zweimal im selben Block, mitten im Warten und mitten in der Blende.
        let gaps = [0, 100, 0, 300, 1_200, 700, 0, 50, 961, 5];
        for (k, gap) in gaps.into_iter().enumerate() {
            live(&mut tx, target, k % 2 == 0);
            if k % 3 == 0 {
                bypass(&mut tx, target, k % 2 == 0);
            }
            out.extend(render(&mut e, gap, 64));
        }
        bypass(&mut tx, target, false);
        let done = out.len();
        out.extend(render(&mut e, 12_000, 64));
        assert_eq!(e.latency_samples(), base() + LATE);
        assert_in_place(&out[done..], done, base() + LATE, &format!("{target:?}"));
        for side in 0..2 {
            let s = steepest(&out[6_000..], side);
            assert!(s < 3.0 * STEP, "{target:?}, Seite {side}: {s}");
        }
    }
}

#[test]
fn switching_before_the_start_and_while_stopped_leaves_no_trace() {
    let assert_hit = |e: &mut Engine, what: &str| {
        let want = 1_000 + e.latency_samples();
        let out = render(e, 5_000, 256);
        for side in 0..2 {
            let hits: Vec<usize> = (0..out.len())
                .filter(|&i| out[i][side].abs() > 0.01)
                .collect();
            assert_eq!(hits, [want], "{what}, Seite {side}");
        }
    };
    for on in [true, false] {
        // Vor dem ersten Block, wie beim Laden, Einfrieren und Export.
        let (mut e, mut tx) = start(pair(1_000, &[0.25]), TUNE, |_| ());
        live(&mut tx, TUNE, !on);
        live(&mut tx, TUNE, on);
        e.prepare();
        assert_eq!(e.latency_samples(), base() + if on { 0 } else { LATE });
        assert_hit(&mut e, "Laden");
        // Im Stand, danach beginnt das Lied an seinem Platz.
        tx.send(Command::Stop).unwrap();
        render(&mut e, 48_000, 256);
        live(&mut tx, TUNE, !on);
        render(&mut e, 4_000, 256);
        tx.send(Command::Seek { tick: 0 }).unwrap();
        tx.send(Command::Play).unwrap();
        e.prepare();
        assert_hit(&mut e, "Stand");
    }
}

#[test]
fn a_lane_cannot_switch_the_latency() {
    let param = ParamDescriptor::new(ParamId(1), "Live", 0.0, 1.0, 0.0).unwrap();
    let mut plan = pair(0, &sine());
    plan.lanes = vec![PlanLane {
        id: 1,
        target: PlanTarget::Insert {
            track: 1,
            slot: 0,
            param: LIVE,
            kind: InsertKind::Rack(KIND),
        },
        points: vec![PlanPoint {
            sample: 0,
            value: 1.0,
            curve: PointCurve::Hold,
        }]
        .into(),
        scale: Some(ParamScale::new(Arc::new(param), 0.0)),
    }];
    let (mut e, _tx) = start(plan, TUNE, |_| ());
    let out = render(&mut e, 12_000, 256);
    assert_eq!(e.latency_samples(), base() + LATE);
    assert_in_place(&out, 0, base() + LATE, "Lane");
}

// Mithoeren bei der Aufnahme.

/// Spur 1 wird ueberwacht, nichts spielt.
fn monitored(
    more: impl Fn(&mut CommandSender),
) -> (Engine, CommandSender, MonitorInput, MonitorControl) {
    let (mut e, mut tx) = start(pair(0, &[0.0]), TUNE, more);
    let (input, ctl) = e.take_monitor().unwrap();
    tx.send(Command::Stop).unwrap();
    ctl.set_track(1, true);
    (e, tx, input, ctl)
}

/// Frames vom Eingang bis zum Ausgang rechts, ohne den Begrenzer am Ende der Engine und ohne den
/// Vorrat im Ring des Eingangs.
fn heard_after(e: &mut Engine, input: &mut MonitorInput) -> usize {
    const BLOCK: usize = 256;
    for _ in 0..40 {
        input.push(&[0.0; 2 * BLOCK], 2);
        render(e, BLOCK, BLOCK);
    }
    // Der Ring wartet anfangs auf zwei Bloecke, danach liegt einer auf Vorrat.
    let mut data = [0.0; 2 * BLOCK];
    data[..2].fill(0.5);
    let mut out = Vec::new();
    for _ in 0..40 {
        input.push(&data, 2);
        data.fill(0.0);
        out.extend(render(e, BLOCK, BLOCK));
    }
    out.iter().position(|f| f[1].abs() > 0.01).unwrap() - BLOCK - base()
}

#[test]
fn a_monitored_track_with_live_does_not_wait_for_other_tracks() {
    for others in [0, 1, 3] {
        let (mut e, mut tx, mut input, _ctl) = monitored(|tx| {
            for slot in 0..others {
                denoise(tx, InsertTarget::Plan(0), slot);
            }
        });
        // Ohne "Live" gilt der Ausgleich wie immer.
        let normal = heard_after(&mut e, &mut input);
        assert_eq!(normal, LATE.max(others * DENOISE), "{others}");
        live(&mut tx, TUNE, true);
        assert_eq!(heard_after(&mut e, &mut input), 0, "{others}");
        // Die Latenz des Ausgangs bleibt, die anderen Spuren liegen richtig.
        assert_eq!(e.latency_samples(), base() + others * DENOISE);
    }
}

#[test]
fn a_monitored_track_with_live_still_waits_in_its_group() {
    let mut plan = pair(0, &[0.0]);
    plan.tracks.push(track(1.0, 2));
    plan.tracks[1].output = Some(2);
    let (mut e, mut tx) = start(plan, TUNE, |tx| denoise(tx, InsertTarget::Plan(0), 0));
    let (mut input, ctl) = e.take_monitor().unwrap();
    ctl.set_track(1, true);
    live(&mut tx, TUNE, true);
    // Die Gruppe traegt auch andere Spuren, ihr Ausgang wartet weiter.
    assert_eq!(heard_after(&mut e, &mut input), DENOISE);
}

#[test]
fn a_monitored_track_with_live_still_waits_for_the_master_inserts() {
    let (mut e, mut tx, mut input, _ctl) = monitored(|tx| denoise(tx, InsertTarget::Master, 0));
    live(&mut tx, TUNE, true);
    assert_eq!(heard_after(&mut e, &mut input), DENOISE);
}

#[test]
fn the_end_of_monitoring_brings_the_compensation_back() {
    let more = |tx: &mut CommandSender| denoise(tx, InsertTarget::Plan(0), 0);
    let (mut e, mut tx) = start(pair(0, &sine()), TUNE, more);
    let (mut input, ctl) = e.take_monitor().unwrap();
    live(&mut tx, TUNE, true);
    let mut out = render(&mut e, 12_000, 256);
    ctl.set_track(1, true);
    for _ in 0..40 {
        input.push(&[0.0; 512], 2);
        out.extend(render(&mut e, 256, 256));
    }
    // Beim Mithoeren wartet die ganze Spur nicht, also auch ihr Clip nicht: er liegt vorn.
    let ahead = &out[out.len() - 2_000..];
    assert!(ahead.iter().any(|f| (f[0] - f[1]).abs() > 0.01));
    ctl.set_track(1, false);
    let done = out.len();
    out.extend(render(&mut e, 12_000, 256));
    assert_in_place(&out[done..], done, base() + DENOISE, "danach");
    let s = steepest(&out[6_000..], 1);
    assert!(s < 2.0 * STEP, "Knack: {s}");
}
