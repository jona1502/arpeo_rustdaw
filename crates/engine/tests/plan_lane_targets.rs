//! Offline Render Tests fuer Automation Lanes von Mute, Sends, Master und Insert Parametern
//! (ADR 0040, Schritt 3), dazu die Stufen (`Hold`) von Pegel und Pan.
//!
//! Die Referenz ist `rustdaw_model::AutoLane::value_at` auf den normalisierten Werten oder der
//! Wert, den der Plan Bau ausrechnet. Die Tempo Tabelle ist `constant(1.0)`, ein Tick ist ein
//! Sample. Die Quelle ist Gleichspannung auf Spuren, die hart links stehen (Pan -1): dann ist
//! der Faktor links genau der Pegel und rechts 0.

// Die Pruefungen laufen ueber Sample Nummern der Zeitleiste, die auch in den Meldungen stehen.
#![allow(clippy::needless_range_loop)]

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, InsertKind, InsertTarget,
    LANE_SILENT_DB, PARAM_RAMP_MS, PLAN_FADE_FRAMES, ParamScale, Plan, PlanLane, PlanPoint,
    PlanSend, PlanTarget, PlanTrack, TempoTable, demo_engine,
};
use rustdaw_model::{
    AutoLane, AutoPoint, AutoTarget, LaneId, ParamDescriptor, ParamId, PointCurve, Tick, TrackId,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const FADE: usize = PLAN_FADE_FRAMES as usize;
const LONG: u64 = 400_000;
const DC: f32 = 0.4;
/// Laenge der Rampe von Mute und Sends in Frames (10 ms).
const RAMP: usize = (PARAM_RAMP_MS * SR as f32 / 1000.0) as usize;
const BLOCKS: [usize; 5] = [1, 37, 64, 256, 300];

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

/// Hart links, damit der Faktor links der Pegel ist.
fn left_track() -> PlanTrack {
    PlanTrack {
        pan: -1.0,
        ..PlanTrack::default()
    }
}

fn point(sample: u64, value: f32, curve: PointCurve) -> PlanPoint {
    PlanPoint {
        sample,
        value,
        curve,
    }
}

fn lane(id: u32, target: PlanTarget, points: &[PlanPoint]) -> PlanLane {
    PlanLane {
        id,
        target,
        points: points.into(),
        scale: None,
    }
}

fn plan(tracks: Vec<PlanTrack>, lanes: Vec<PlanLane>) -> Box<Plan> {
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = tracks;
    p.regions = vec![dc(0)];
    p.lanes = lanes;
    Box::new(p)
}

fn playing(p: Box<Plan>) -> (Engine, CommandSender) {
    let (e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(p).unwrap();
    tx.send(Command::Play).unwrap();
    (e, tx)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.to_vec()
}

/// Linker Kanal der Samples `0..frames` der Zeitleiste (die Latenz des Begrenzers abgezogen).
fn left(e: &mut Engine, frames: usize, block: usize) -> Vec<f32> {
    let lat = e.latency_samples();
    let out = render(e, frames + lat, block);
    out[lat..].iter().map(|f| f[0]).collect()
}

fn gain(db: f32) -> f32 {
    if db <= LANE_SILENT_DB {
        0.0
    } else {
        10.0f32.powf(db / 20.0)
    }
}

fn close(a: f32, b: f32, tol: f32) -> bool {
    (a - b).abs() <= tol
}

fn max_jump(v: &[f32]) -> f32 {
    v.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_hold_step_in_the_volume_starts_on_its_sample() {
    // Vor Sample 5000 -6 dB, ab dort 0 dB: der neue Wert beginnt auf dem Sample, nicht davor.
    let old = DC * gain(-6.0);
    for block in BLOCKS {
        let lanes = vec![lane(
            1,
            PlanTarget::TrackVolume(0),
            &[
                point(0, -6.0, PointCurve::Hold),
                point(5_000, 0.0, PointCurve::Linear),
            ],
        )];
        let (mut e, _tx) = playing(plan(vec![left_track()], lanes));
        let out = left(&mut e, 6_000, block);
        for t in FADE..5_000 {
            assert!(
                close(out[t], old, 1e-4),
                "Block {block}, Sample {t}: {}",
                out[t]
            );
        }
        // Das Stueck ab der Stufe laeuft linear in hoechstens 256 Frames zum neuen Wert.
        assert!(out[5_000] <= old + 0.02, "Block {block}: {}", out[5_000]);
        for t in 5_000 + 256..6_000 {
            assert!(
                close(out[t], DC, 1e-4),
                "Block {block}, Sample {t}: {}",
                out[t]
            );
        }
    }
}

#[test]
fn a_hold_step_in_the_pan_starts_on_its_sample() {
    // Vor 4000 ganz links, danach ganz rechts: bis zur Stufe kommt nichts nach rechts.
    for block in BLOCKS {
        let lanes = vec![lane(
            1,
            PlanTarget::TrackPan(0),
            &[
                point(0, -1.0, PointCurve::Hold),
                point(4_000, 1.0, PointCurve::Linear),
            ],
        )];
        let (mut e, _tx) = playing(plan(vec![PlanTrack::default()], lanes));
        let lat = e.latency_samples();
        let out = render(&mut e, 5_000 + lat, block);
        for t in FADE..4_000 {
            let f = out[t + lat];
            assert!(
                close(f[0], DC, 1e-4) && f[1].abs() < 1e-4,
                "Block {block}, Sample {t}: {f:?}"
            );
        }
        for t in 4_000 + 256..5_000 {
            let f = out[t + lat];
            assert!(
                f[0].abs() < 1e-4 && close(f[1], DC, 1e-4),
                "Block {block}, Sample {t}: {f:?}"
            );
        }
    }
}

/// Mute Lane mit Stufen: hoerbar, ab `on` stumm, ab `off` wieder hoerbar.
fn mute_lane(on: u64, off: u64) -> PlanLane {
    lane(
        1,
        PlanTarget::TrackMute(0),
        &[
            point(0, 0.0, PointCurve::Hold),
            point(on, 1.0, PointCurve::Hold),
            point(off, 0.0, PointCurve::Hold),
        ],
    )
}

/// Die Stufe liegt auf ihrem Sample, die Rampe dauert hoechstens `RAMP + 1` Frames, nichts
/// springt.
fn check_mute(out: &[f32], on: usize, off: usize, what: &str) {
    for t in FADE..on {
        assert!(
            close(out[t], DC, 1e-5),
            "{what}: Sample {t} vor der Stufe: {}",
            out[t]
        );
    }
    // Die Rampe beginnt auf dem Sample der Stufe und faellt monoton.
    assert!(
        out[on] >= DC * 0.99,
        "{what}: erster Frame der Stufe {}",
        out[on]
    );
    for t in on..=on + RAMP {
        assert!(
            out[t + 1] <= out[t] + 1e-6,
            "{what}: Sample {t} faellt nicht"
        );
    }
    for t in on + RAMP + 1..off {
        assert!(out[t].abs() < 1e-5, "{what}: Sample {t} stumm: {}", out[t]);
    }
    assert!(
        out[off] <= DC * 0.01,
        "{what}: erster Frame nach dem Aufheben {}",
        out[off]
    );
    for t in off + RAMP + 2..off + 3_000 {
        assert!(
            close(out[t], DC, 1e-5),
            "{what}: Sample {t} nach dem Aufheben: {}",
            out[t]
        );
    }
    // Kein Klick: der groesste Sprung ist ein Schritt der Rampe.
    let step = DC / RAMP as f32;
    assert!(
        max_jump(&out[FADE..]) <= step * 1.5,
        "{what}: Sprung {}",
        max_jump(&out[FADE..])
    );
}

#[test]
fn a_mute_step_is_sample_exact_and_without_a_click() {
    for block in BLOCKS {
        for on in [5_000usize, 5_119, 5_120, 5_121, 5_375] {
            let off = on + 2_000;
            let (mut e, _tx) = playing(plan(
                vec![left_track()],
                vec![mute_lane(on as u64, off as u64)],
            ));
            let out = left(&mut e, off + 3_100, block);
            check_mute(&out, on, off, &format!("Block {block}, Stufe {on}"));
        }
    }
}

#[test]
fn a_mute_step_is_without_a_click_with_a_volume_lane_too() {
    // Mit einer Pegel Lane fuehrt die Lane den Fader, das Tor der Spur macht Mute: auch ein
    // Stueck von einem Frame vor dem Blockende knackt nicht.
    for block in BLOCKS {
        for on in [5_000usize, 5_119, 5_120, 5_375] {
            let off = on + 2_000;
            let lanes = vec![
                mute_lane(on as u64, off as u64),
                lane(
                    2,
                    PlanTarget::TrackVolume(0),
                    &[point(0, 0.0, PointCurve::Linear)],
                ),
            ];
            let (mut e, _tx) = playing(plan(vec![left_track()], lanes));
            let out = left(&mut e, off + 3_100, block);
            check_mute(
                &out,
                on,
                off,
                &format!("mit Pegel Lane, Block {block}, Stufe {on}"),
            );
        }
    }
}

#[test]
fn a_mute_lane_replaces_the_fixed_mute_and_solo_stays() {
    let mut t = left_track();
    t.mute = true;
    // Die Lane sagt hoerbar: sie gilt statt des festen Mute.
    let lanes = vec![lane(
        1,
        PlanTarget::TrackMute(0),
        &[point(0, 0.0, PointCurve::Hold)],
    )];
    let (mut e, _tx) = playing(plan(vec![t], lanes));
    let out = left(&mut e, 4_000, 128);
    assert!(close(out[3_000], DC, 1e-5), "{}", out[3_000]);
    // Solo auf einer anderen Spur macht diese stumm, auch wenn die Lane hoerbar sagt.
    let mut other = left_track();
    other.solo = true;
    let lanes = vec![lane(
        1,
        PlanTarget::TrackMute(0),
        &[point(0, 0.0, PointCurve::Hold)],
    )];
    let (mut e, _tx) = playing(plan(vec![left_track(), other], lanes));
    let out = left(&mut e, 4_000, 128);
    assert!(out[3_000].abs() < 1e-5, "{}", out[3_000]);
}

#[test]
fn a_mute_lane_follows_the_reference() {
    // Normalisierter Wert 0 oder 1 als Stufe, gegen `AutoLane::value_at` (Hold).
    let pts = [(0u64, 0.0f32), (3_000, 1.0), (6_000, 0.0), (7_000, 1.0)];
    let mut model = AutoLane::new(LaneId(1), AutoTarget::TrackMute(TrackId(1)));
    let mut plan_points = Vec::new();
    for &(tick, v) in &pts {
        model.insert_point(AutoPoint {
            tick: Tick(tick),
            value: v,
            curve: PointCurve::Hold,
        });
        plan_points.push(point(tick, v, PointCurve::Hold));
    }
    let (mut e, _tx) = playing(plan(
        vec![left_track()],
        vec![lane(1, PlanTarget::TrackMute(0), &plan_points)],
    ));
    let out = left(&mut e, 9_000, 100);
    for t in FADE..9_000 {
        let muted = model.value_at(Tick(t as u64)).unwrap() >= 0.5;
        // Weit genug von den Stufen, damit die Rampe durch ist.
        let near_step = pts
            .iter()
            .any(|&(s, _)| t >= s as usize && t <= s as usize + RAMP + 1);
        if near_step {
            continue;
        }
        let want = if muted { 0.0 } else { DC };
        assert!(
            close(out[t], want, 1e-5),
            "Sample {t}: {} statt {want}",
            out[t]
        );
    }
}

/// Zwei Spuren: Quelle (Fader 0, Send vor dem Fader mit Pegel `level`) und ein Bus, der die
/// Summe hart links ausgibt. Der Ausgang ist `DC * Send Pegel`.
fn send_tracks(level: f32) -> Vec<PlanTrack> {
    let mut source = PlanTrack {
        gain: 0.0,
        pan: -1.0,
        ..PlanTrack::default()
    };
    source.sends[0] = Some(PlanSend {
        target: 1,
        level,
        pre_fader: true,
    });
    vec![source, left_track()]
}

#[test]
fn a_send_lane_replaces_the_level_of_the_send() {
    for block in BLOCKS {
        // Der feste Pegel ist 0, die Lane holt den Send auf -6 dB.
        let lanes = vec![lane(
            1,
            PlanTarget::Send { track: 0, slot: 0 },
            &[point(0, -6.0, PointCurve::Linear)],
        )];
        let (mut e, _tx) = playing(plan(send_tracks(0.0), lanes));
        let out = left(&mut e, 6_000, block);
        assert!(
            close(out[5_000], DC * gain(-6.0), 1e-4),
            "Block {block}: {}",
            out[5_000]
        );
    }
}

#[test]
fn a_send_lane_with_a_hold_step_changes_on_its_sample() {
    for block in BLOCKS {
        let lanes = vec![lane(
            1,
            PlanTarget::Send { track: 0, slot: 0 },
            &[
                point(0, -12.0, PointCurve::Hold),
                point(5_000, 0.0, PointCurve::Linear),
            ],
        )];
        let (mut e, _tx) = playing(plan(send_tracks(1.0), lanes));
        let out = left(&mut e, 6_500, block);
        for t in FADE..5_000 {
            assert!(
                close(out[t], DC * gain(-12.0), 1e-4),
                "Block {block}, Sample {t}: {}",
                out[t]
            );
        }
        // Die Rampe des Sends (10 ms) beginnt auf dem Sample der Stufe.
        assert!(
            out[5_000] < DC * gain(-12.0) + 0.01,
            "Block {block}: {}",
            out[5_000]
        );
        for t in 5_000 + RAMP + 300..6_500 {
            assert!(
                close(out[t], DC, 1e-4),
                "Block {block}, Sample {t}: {}",
                out[t]
            );
        }
        assert!(max_jump(&out[FADE..]) <= (DC - DC * gain(-12.0)) / RAMP as f32 * 1.5);
    }
}

#[test]
fn a_send_lane_on_a_free_slot_or_a_missing_send_changes_nothing() {
    let lanes = vec![
        lane(
            1,
            PlanTarget::Send { track: 0, slot: 4 },
            &[point(0, 0.0, PointCurve::Linear)],
        ),
        lane(
            2,
            PlanTarget::Send { track: 1, slot: 0 },
            &[point(0, 0.0, PointCurve::Linear)],
        ),
    ];
    let (mut e, _tx) = playing(plan(send_tracks(0.0), lanes));
    let out = left(&mut e, 4_000, 128);
    assert!(out[3_000].abs() < 1e-6, "{}", out[3_000]);
}

#[test]
fn a_master_lane_multiplies_the_master_stage() {
    for block in BLOCKS {
        let lanes = vec![lane(
            1,
            PlanTarget::MasterVolume,
            &[point(0, -6.0, PointCurve::Linear)],
        )];
        let (mut e, mut tx) = playing(plan(vec![left_track()], lanes));
        // Die Lane multipliziert die feste Master Stufe (ADR 0040, Schritt 4), sie ersetzt
        // sie nicht.
        tx.send(Command::SetMaster(0.2)).unwrap();
        let out = left(&mut e, 6_000, block);
        assert!(
            close(out[5_000], DC * 0.2 * gain(-6.0), 1e-4),
            "Block {block}: {}",
            out[5_000]
        );
    }
}

#[test]
fn a_master_lane_follows_the_reference_in_db() {
    // Von -18 dB bei Sample 2000 auf 0 dB bei 8000, normalisiert gegen `value_at`, dB linear.
    let db_of = |v: f32| -18.0 * (1.0 - v);
    let mut model = AutoLane::new(LaneId(1), AutoTarget::MasterVolume);
    let pts = [(2_000u64, 0.0f32), (8_000, 1.0)];
    let mut plan_points = Vec::new();
    for &(tick, v) in &pts {
        model.insert_point(AutoPoint {
            tick: Tick(tick),
            value: v,
            curve: PointCurve::Linear,
        });
        plan_points.push(point(tick, db_of(v), PointCurve::Linear));
    }
    let (mut e, _tx) = playing(plan(
        vec![left_track()],
        vec![lane(1, PlanTarget::MasterVolume, &plan_points)],
    ));
    let out = left(&mut e, 10_000, 64);
    for t in FADE..10_000 {
        let v = model.value_at(Tick(t as u64)).unwrap();
        let want = DC * gain(db_of(v));
        assert!(
            close(out[t], want, 4e-3),
            "Sample {t}: {} statt {want}",
            out[t]
        );
    }
}

#[test]
fn leaving_the_master_lane_ramps_back_to_the_master_stage() {
    let lanes = vec![lane(
        1,
        PlanTarget::MasterVolume,
        &[point(0, -20.0, PointCurve::Linear)],
    )];
    let (mut e, mut tx) = playing(plan(vec![left_track()], lanes));
    let a = left(&mut e, 4_000, 100);
    assert!(close(a[3_000], DC * gain(-20.0), 1e-4));
    // Ein Plan ohne Lane: die Stufe laeuft in 10 ms auf den festen Wert (0.5), ohne Sprung.
    tx.send(Command::SetMaster(0.5)).unwrap();
    tx.set_plan(plan(vec![left_track()], vec![])).unwrap();
    let b = left(&mut e, 4_000, 100);
    let all: Vec<f32> = a.iter().chain(b.iter()).copied().skip(FADE).collect();
    // Die Ueberblendung beim Plantausch dauert `PLAN_FADE_FRAMES`, der Rest ist die Rampe.
    assert!(close(b[3_000], DC * 0.5, 1e-4), "{}", b[3_000]);
    assert!(max_jump(&all) < 0.01, "Sprung {}", max_jump(&all));
}

/// Ein Limiter Platz, `param` 0 ist die Obergrenze in dBFS (-60 bis 0): normalisiert 1.0 ist
/// 0 dB, 0.5 sind -30 dB.
fn ceiling_scale() -> ParamScale {
    let d = ParamDescriptor::new(ParamId(0), "Ceiling", -60.0, 0.0, 0.0).unwrap();
    ParamScale::new(Arc::new(d), 0.0)
}

fn limiter_lane(target: PlanTarget, points: &[PlanPoint]) -> PlanLane {
    PlanLane {
        scale: Some(ceiling_scale()),
        ..lane(7, target, points)
    }
}

fn insert_target(kind: InsertKind) -> PlanTarget {
    PlanTarget::Insert {
        track: 0,
        slot: 0,
        param: 0,
        kind,
    }
}

fn limiter_on_plan_chain(tx: &mut CommandSender) {
    tx.send(Command::SetInsertKind {
        target: InsertTarget::Plan(0),
        slot: 0,
        kind: Some(InsertKind::Limiter),
    })
    .unwrap();
}

fn chain_track() -> PlanTrack {
    PlanTrack {
        inserts: Some(0),
        ..left_track()
    }
}

#[test]
fn an_insert_lane_sets_the_parameter_of_the_chain() {
    for block in BLOCKS {
        // 1.0 sind 0 dB, die 0.4 passieren. Bei Sample 20000 faellt die Obergrenze auf -30 dB.
        let lanes = vec![limiter_lane(
            insert_target(InsertKind::Limiter),
            &[
                point(0, 1.0, PointCurve::Hold),
                point(20_000, 0.5, PointCurve::Linear),
            ],
        )];
        let (mut e, mut tx) = playing(plan(vec![chain_track()], lanes));
        limiter_on_plan_chain(&mut tx);
        let out = left(&mut e, 40_000, block);
        assert!(
            close(out[15_000], DC, 1e-3),
            "Block {block}: {}",
            out[15_000]
        );
        let late = out[30_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
        assert!(close(late, gain(-30.0), 4e-3), "Block {block}: {late}");
    }
}

#[test]
fn an_insert_lane_for_another_kind_changes_nothing() {
    let lanes = vec![limiter_lane(
        insert_target(InsertKind::Delay),
        &[point(0, 0.5, PointCurve::Hold)],
    )];
    let (mut e, mut tx) = playing(plan(vec![chain_track()], lanes));
    limiter_on_plan_chain(&mut tx);
    let out = left(&mut e, 10_000, 128);
    assert!(close(out[9_000], DC, 1e-3), "{}", out[9_000]);
}

#[test]
fn an_insert_lane_wins_again_after_a_command_to_the_chain() {
    let lanes = vec![limiter_lane(
        insert_target(InsertKind::Limiter),
        &[point(0, 0.5, PointCurve::Hold)],
    )];
    let (mut e, mut tx) = playing(plan(vec![chain_track()], lanes));
    limiter_on_plan_chain(&mut tx);
    let out = left(&mut e, 20_000, 128);
    assert!(close(out[19_000], gain(-30.0), 4e-3), "{}", out[19_000]);
    // Ein Regler Befehl setzt die Obergrenze auf 0 dB, die Lane holt sie zurueck.
    tx.send(Command::SetInsertParam {
        target: InsertTarget::Plan(0),
        slot: 0,
        param: 0,
        value: 0.0,
    })
    .unwrap();
    let out = left(&mut e, 20_000, 128);
    assert!(close(out[19_000], gain(-30.0), 4e-3), "{}", out[19_000]);
}

#[test]
fn a_master_insert_lane_sets_the_parameter_of_the_master_chain() {
    let target = PlanTarget::MasterInsert {
        slot: 2,
        param: 0,
        kind: InsertKind::Limiter,
    };
    let lanes = vec![limiter_lane(
        target,
        &[
            point(0, 1.0, PointCurve::Hold),
            point(20_000, 0.5, PointCurve::Linear),
        ],
    )];
    let (mut e, mut tx) = playing(plan(vec![left_track()], lanes));
    tx.send(Command::SetInsertKind {
        target: InsertTarget::Master,
        slot: 2,
        kind: Some(InsertKind::Limiter),
    })
    .unwrap();
    let out = left(&mut e, 40_000, 128);
    assert!(close(out[15_000], DC, 1e-3), "{}", out[15_000]);
    let late = out[30_000..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    assert!(close(late, gain(-30.0), 4e-3), "{late}");
}

#[test]
fn an_insert_lane_on_a_track_without_a_chain_is_harmless() {
    let lanes = vec![limiter_lane(
        insert_target(InsertKind::Limiter),
        &[point(0, 0.5, PointCurve::Hold)],
    )];
    let (mut e, _tx) = playing(plan(vec![left_track()], lanes));
    let out = left(&mut e, 6_000, 128);
    assert!(close(out[5_000], DC, 1e-4), "{}", out[5_000]);
}

#[test]
fn lanes_beyond_the_cap_are_cut_but_the_first_ones_play() {
    // 64 Spuren mit je Pegel, Pan, Mute und Sends: weit ueber `PLAN_MAX_LANES`. Die ersten
    // gelten, der Rest faellt weg, die Engine rechnet weiter.
    let mut lanes = Vec::new();
    let mut id = 0;
    lanes.push(lane(
        id,
        PlanTarget::TrackVolume(0),
        &[point(0, -6.0, PointCurve::Linear)],
    ));
    for t in 1..64 {
        let sends = (0..10u8).map(|slot| PlanTarget::Send { track: t, slot });
        for target in [
            PlanTarget::TrackVolume(t),
            PlanTarget::TrackPan(t),
            PlanTarget::TrackMute(t),
        ]
        .into_iter()
        .chain(sends)
        {
            id += 1;
            lanes.push(lane(id, target, &[point(0, 0.0, PointCurve::Hold)]));
        }
    }
    let tracks = vec![left_track(); 64];
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    let mut p = plan(tracks, lanes);
    assert!(p.lanes.len() > rustdaw_engine::PLAN_MAX_LANES);
    p.normalize();
    assert_eq!(p.lanes.len(), rustdaw_engine::PLAN_MAX_LANES);
    tx.set_plan(p).unwrap();
    tx.send(Command::Play).unwrap();
    let out = left(&mut e, 4_000, 128);
    assert!(close(out[3_000], DC * gain(-6.0), 1e-4), "{}", out[3_000]);
}
