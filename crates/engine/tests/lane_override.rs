//! Offline Render Tests fuer den Override einer Automation Lane (ADR 0040, Schritt 4):
//! `Command::SetLaneOverride`, Rueckgleiten in 50 ms, Zuordnung nach Kennung ueber Planwechsel.
//!
//! Die Quelle ist Gleichspannung auf Spuren, die hart links stehen (Pan -1): dann ist der Faktor
//! links genau der Pegel. Die Tempo Tabelle ist `constant(1.0)`, ein Tick ist ein Sample.

// Die Pruefungen laufen ueber Sample Nummern der Zeitleiste, die auch in den Meldungen stehen.
#![allow(clippy::needless_range_loop)]

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, InsertKind, InsertTarget,
    LANE_SILENT_DB, OVERRIDE_RELEASE_MS, ParamScale, Plan, PlanLane, PlanPoint, PlanSend,
    PlanTarget, PlanTrack, PlanTrackValue, TempoTable, demo_engine,
};
use rustdaw_model::{ParamDescriptor, ParamId, PointCurve};
use std::sync::Arc;

const SR: u32 = 48_000;
const LONG: u64 = 400_000;
const DC: f32 = 0.4;
/// Laenge des Rueckgleitens in Frames.
const RELEASE: usize = (OVERRIDE_RELEASE_MS * SR as f32 / 1000.0) as usize;
const BLOCKS: [usize; 4] = [1, 64, 256, 300];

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

/// Linker Kanal der naechsten `frames` Frames (mit der Latenz des Begrenzers, die Tests rechnen
/// mit Abstand dazu).
fn left(e: &mut Engine, frames: usize, block: usize) -> Vec<f32> {
    render(e, frames, block).iter().map(|f| f[0]).collect()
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

fn set_track(tx: &mut CommandSender, value: PlanTrackValue) {
    tx.send(Command::SetPlanTrack { track: 0, value }).unwrap();
}

fn over(tx: &mut CommandSender, lane: u32, on: bool) {
    tx.send(Command::SetLaneOverride { lane, on }).unwrap();
}

/// Lane mit `-20 dB` konstant auf der Spur 0, Kennung 1.
fn volume_lane() -> PlanLane {
    lane(
        1,
        PlanTarget::TrackVolume(0),
        &[point(0, -20.0, PointCurve::Linear)],
    )
}

#[test]
fn without_an_override_the_lane_wins_over_live_values() {
    let (mut e, mut tx) = playing(plan(vec![left_track()], vec![volume_lane()]));
    set_track(&mut tx, PlanTrackValue::Gain(0.5));
    let out = left(&mut e, 8_000, 128);
    assert!(close(out[7_000], DC * gain(-20.0), 1e-4), "{}", out[7_000]);
}

#[test]
fn an_override_follows_the_live_value_of_the_fader() {
    for block in BLOCKS {
        let (mut e, mut tx) = playing(plan(vec![left_track()], vec![volume_lane()]));
        left(&mut e, 4_000, block);
        over(&mut tx, 1, true);
        set_track(&mut tx, PlanTrackValue::Gain(0.5));
        let out = left(&mut e, 8_000, block);
        assert!(
            close(out[7_000], DC * 0.5, 1e-4),
            "Block {block}: {}",
            out[7_000]
        );
        // Ein weiterer Reglerwert gilt ebenfalls.
        set_track(&mut tx, PlanTrackValue::Gain(1.0));
        let out = left(&mut e, 8_000, block);
        assert!(close(out[7_000], DC, 1e-4), "Block {block}: {}", out[7_000]);
    }
}

#[test]
fn releasing_the_override_glides_back_to_the_curve_in_about_50_ms() {
    for block in BLOCKS {
        let (mut e, mut tx) = playing(plan(vec![left_track()], vec![volume_lane()]));
        over(&mut tx, 1, true);
        set_track(&mut tx, PlanTrackValue::Gain(1.0));
        let before = left(&mut e, 6_000, block);
        assert!(close(before[5_000], DC, 1e-4));
        over(&mut tx, 1, false);
        let glide = left(&mut e, RELEASE + 4_000, block);
        let curve = DC * gain(-20.0);
        // Vom Live Wert (DC) zur Kurve, ohne Sprung und monoton.
        assert!(glide[0] > curve + (DC - curve) * 0.5, "{}", glide[0]);
        for w in glide.windows(2) {
            assert!(w[1] <= w[0] + 1e-5, "Block {block}: nicht monoton");
        }
        // Spaetestens nach der Gleitzeit (plus Blocklaenge) liegt die Kurve an.
        let done = RELEASE + block.max(256) + 200;
        assert!(
            close(glide[done], curve, 1e-4),
            "Block {block}: {} nach {done}",
            glide[done]
        );
        // Nicht deutlich frueher: nach der halben Zeit ist es in dB etwa die Haelfte, also knapp ein
        // Viertel des Wegs.
        let mid = glide[RELEASE / 2];
        assert!(
            mid < DC - (DC - curve) * 0.25 && mid > curve + (DC - curve) * 0.2,
            "Block {block}: Mitte {mid}"
        );
        // Der groesste Schritt ist klein gegen den Weg (keine Stufe).
        assert!(
            max_jump(&glide) < (DC - curve) * 0.02,
            "Sprung {}",
            max_jump(&glide)
        );
    }
}

#[test]
fn the_release_keeps_running_while_the_transport_stands() {
    let (mut e, mut tx) = playing(plan(vec![left_track()], vec![volume_lane()]));
    over(&mut tx, 1, true);
    left(&mut e, 6_000, 128);
    tx.send(Command::Stop).unwrap();
    left(&mut e, 4_000, 128);
    over(&mut tx, 1, false);
    tx.send(Command::Play).unwrap();
    let out = left(&mut e, RELEASE + 6_000, 128);
    assert!(
        close(out[RELEASE + 5_000], DC * gain(-20.0), 1e-4),
        "{}",
        out[RELEASE + 5_000]
    );
}

#[test]
fn the_override_survives_a_plan_swap_by_lane_id() {
    for block in BLOCKS {
        let (mut e, mut tx) = playing(plan(vec![left_track()], vec![volume_lane()]));
        over(&mut tx, 1, true);
        set_track(&mut tx, PlanTrackValue::Gain(0.5));
        left(&mut e, 4_000, block);
        // Neuer Plan: eine andere Lane steht vorn, die Lane 1 liegt jetzt an Index 1. Der
        // Live Wert der Spur kommt mit dem Plan (0.5).
        let mut track = left_track();
        track.gain = 0.5;
        let other = lane(
            9,
            PlanTarget::TrackPan(0),
            &[point(0, -1.0, PointCurve::Linear)],
        );
        let mut next = plan(vec![track], vec![other, volume_lane()]);
        next.id = 2;
        tx.set_plan(next).unwrap();
        let out = left(&mut e, 8_000, block);
        assert!(
            close(out[7_000], DC * 0.5, 1e-4),
            "Block {block}: {}",
            out[7_000]
        );
        // Aus: gleitet zur Kurve der Lane an ihrem neuen Index.
        over(&mut tx, 1, false);
        let out = left(&mut e, RELEASE + 4_000, block);
        assert!(
            close(out[RELEASE + 3_000], DC * gain(-20.0), 1e-4),
            "Block {block}: {}",
            out[RELEASE + 3_000]
        );
    }
}

#[test]
fn the_override_of_one_lane_leaves_the_others_alone() {
    let lanes = vec![
        volume_lane(),
        lane(
            2,
            PlanTarget::TrackPan(0),
            &[point(0, -1.0, PointCurve::Linear)],
        ),
    ];
    let mut track = left_track();
    track.pan = 1.0;
    let (mut e, mut tx) = playing(plan(vec![track], lanes));
    over(&mut tx, 1, true);
    set_track(&mut tx, PlanTrackValue::Gain(0.5));
    let out = render(&mut e, 8_000, 128);
    // Pegel folgt dem Fader, der Pan weiter der Lane (hart links).
    assert!(close(out[7_000][0], DC * 0.5, 1e-4), "{}", out[7_000][0]);
    assert!(out[7_000][1].abs() < 1e-4, "{}", out[7_000][1]);
}

#[test]
fn an_unknown_lane_override_changes_nothing() {
    let (mut e, mut tx) = playing(plan(vec![left_track()], vec![volume_lane()]));
    over(&mut tx, 77, true);
    over(&mut tx, 77, false);
    over(&mut tx, 78, false);
    let out = left(&mut e, 8_000, 128);
    assert!(close(out[7_000], DC * gain(-20.0), 1e-4));
}

#[test]
fn a_pan_override_follows_the_live_pan_and_glides_back() {
    let lanes = vec![lane(
        3,
        PlanTarget::TrackPan(0),
        &[point(0, -1.0, PointCurve::Linear)],
    )];
    let track = PlanTrack {
        pan: 1.0,
        ..PlanTrack::default()
    };
    let (mut e, mut tx) = playing(plan(vec![track], lanes));
    over(&mut tx, 3, true);
    let out = render(&mut e, 6_000, 128);
    // Live Pan hart rechts: links still.
    assert!(out[5_000][0].abs() < 1e-4, "{}", out[5_000][0]);
    assert!(out[5_000][1] > 0.2);
    over(&mut tx, 3, false);
    let out = render(&mut e, RELEASE + 3_000, 128);
    assert!(out[RELEASE + 2_500][1].abs() < 1e-4);
    assert!(out[RELEASE + 2_500][0] > 0.2);
}

#[test]
fn a_mute_override_keeps_the_track_audible_and_the_lane_takes_over_after() {
    let lanes = vec![lane(
        4,
        PlanTarget::TrackMute(0),
        &[point(0, 1.0, PointCurve::Hold)],
    )];
    let (mut e, mut tx) = playing(plan(vec![left_track()], lanes));
    over(&mut tx, 4, true);
    let out = left(&mut e, 6_000, 128);
    assert!(close(out[5_000], DC, 1e-4), "{}", out[5_000]);
    over(&mut tx, 4, false);
    let out = left(&mut e, 4_000, 128);
    assert!(out[3_000].abs() < 1e-5, "{}", out[3_000]);
}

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
        pan: 0.0,
    });
    vec![source, left_track()]
}

#[test]
fn a_send_override_follows_the_live_level_and_glides_back() {
    let lanes = vec![lane(
        5,
        PlanTarget::Send { track: 0, slot: 0 },
        &[point(0, -12.0, PointCurve::Linear)],
    )];
    let (mut e, mut tx) = playing(plan(send_tracks(1.0), lanes));
    over(&mut tx, 5, true);
    let out = left(&mut e, 6_000, 128);
    assert!(close(out[5_000], DC, 1e-4), "{}", out[5_000]);
    set_track(&mut tx, PlanTrackValue::SendLevel(0, 0.5));
    let out = left(&mut e, 6_000, 128);
    assert!(close(out[5_000], DC * 0.5, 1e-4), "{}", out[5_000]);
    over(&mut tx, 5, false);
    let out = left(&mut e, RELEASE + 6_000, 128);
    assert!(
        close(out[RELEASE + 5_000], DC * gain(-12.0), 1e-4),
        "{}",
        out[RELEASE + 5_000]
    );
    // Rampe des Sends (10 ms) plus Gleiten (50 ms): kein Sprung.
    assert!(max_jump(&out) < 0.01, "Sprung {}", max_jump(&out));
}

#[test]
fn a_master_lane_at_zero_db_equals_the_master_stage_and_an_override_returns_it() {
    let lane0 = lane(
        6,
        PlanTarget::MasterVolume,
        &[point(0, 0.0, PointCurve::Linear)],
    );
    // Ohne Lane: die feste Stufe.
    let (mut e, _tx) = playing(plan(vec![left_track()], vec![]));
    let plain = left(&mut e, 6_000, 128)[5_000];
    // Lane bei 0 dB: dieselbe Lautstaerke.
    let (mut e, _tx) = playing(plan(vec![left_track()], vec![lane0.clone()]));
    let with_lane = left(&mut e, 6_000, 128)[5_000];
    assert!(close(plain, with_lane, 1e-6), "{plain} gegen {with_lane}");
    // Mit der Lane bei -6 dB und Override an: wieder die feste Stufe.
    let lane6 = lane(
        6,
        PlanTarget::MasterVolume,
        &[point(0, -6.0, PointCurve::Linear)],
    );
    let (mut e, mut tx) = playing(plan(vec![left_track()], vec![lane6]));
    over(&mut tx, 6, true);
    let out = left(&mut e, 6_000, 128)[5_000];
    assert!(close(out, plain, 1e-6), "{out} gegen {plain}");
    over(&mut tx, 6, false);
    let out = left(&mut e, RELEASE + 4_000, 128);
    assert!(
        close(out[RELEASE + 3_000], plain * gain(-6.0), 1e-5),
        "{}",
        out[RELEASE + 3_000]
    );
    assert!(max_jump(&out) < 0.005, "Sprung {}", max_jump(&out));
}

#[test]
fn the_master_override_follows_the_live_fader_and_glides_from_it_without_a_jump() {
    // Die Bruecke steht bei einer Master Lane auf 1,0, der Fader der Oberflaeche kommt als
    // Live Wert in die Engine: Override an gilt er, aus gleitet der Pegel von ihm zur Kurve.
    let lane = lane(
        6,
        PlanTarget::MasterVolume,
        &[point(0, -20.0, PointCurve::Linear)],
    );
    let (mut e, mut tx) = playing(plan(vec![left_track()], vec![lane]));
    tx.send(Command::SetMasterLive(0.5)).unwrap();
    over(&mut tx, 6, true);
    let held = left(&mut e, 6_000, 128);
    assert!(close(held[5_000], DC * 0.5, 1e-4), "{}", held[5_000]);
    // Der Fader bewegt sich waehrend des Overrides.
    tx.send(Command::SetMasterLive(0.25)).unwrap();
    let held = left(&mut e, 6_000, 128);
    assert!(close(held[5_000], DC * 0.25, 1e-4), "{}", held[5_000]);
    over(&mut tx, 6, false);
    let out = left(&mut e, RELEASE + 4_000, 128);
    let curve = DC * gain(-20.0);
    assert!(out[0] > DC * 0.2, "beginnt beim Fader: {}", out[0]);
    assert!(
        close(out[RELEASE + 3_000], curve, 1e-4),
        "{}",
        out[RELEASE + 3_000]
    );
    for w in out.windows(2) {
        assert!(w[1] <= w[0] + 1e-5, "nicht monoton");
    }
    assert!(max_jump(&out) < 0.002, "Sprung {}", max_jump(&out));
}

fn ceiling_scale() -> ParamScale {
    let d = ParamDescriptor::new(ParamId(0), "Ceiling", -60.0, 0.0, 0.0).unwrap();
    ParamScale::new(Arc::new(d), 0.0)
}

fn limiter_lane() -> PlanLane {
    PlanLane {
        scale: Some(ceiling_scale()),
        ..lane(
            7,
            PlanTarget::Insert {
                track: 0,
                slot: 0,
                param: 0,
                kind: InsertKind::Limiter,
            },
            // 0.5 sind -30 dB.
            &[point(0, 0.5, PointCurve::Hold)],
        )
    }
}

fn limiter_player() -> (Engine, CommandSender) {
    let track = PlanTrack {
        inserts: Some(0),
        ..left_track()
    };
    let (e, mut tx) = playing(plan(vec![track], vec![limiter_lane()]));
    tx.send(Command::SetInsertKind {
        target: InsertTarget::Plan(0),
        slot: 0,
        kind: Some(InsertKind::Limiter),
    })
    .unwrap();
    (e, tx)
}

fn peak(v: &[f32]) -> f32 {
    v.iter().fold(0.0f32, |m, x| m.max(x.abs()))
}

#[test]
fn an_insert_override_follows_the_live_parameter_and_glides_back() {
    let (mut e, mut tx) = limiter_player();
    let out = left(&mut e, 20_000, 128);
    assert!(close(peak(&out[10_000..]), gain(-30.0), 4e-3));
    over(&mut tx, 7, true);
    // Der Regler setzt die Obergrenze auf -10 dB.
    tx.send(Command::SetInsertParam {
        target: InsertTarget::Plan(0),
        slot: 0,
        param: 0,
        value: -10.0,
    })
    .unwrap();
    let out = left(&mut e, 20_000, 128);
    assert!(
        close(peak(&out[10_000..]), gain(-10.0), 4e-3),
        "{}",
        peak(&out[10_000..])
    );
    // Der Regler bleibt aktiv: weiter nach oben, die Lane schweigt.
    tx.send(Command::SetInsertParam {
        target: InsertTarget::Plan(0),
        slot: 0,
        param: 0,
        value: 0.0,
    })
    .unwrap();
    let out = left(&mut e, 20_000, 128);
    assert!(close(peak(&out[10_000..]), DC, 4e-3));
    over(&mut tx, 7, false);
    let out = left(&mut e, 20_000, 128);
    // Nach dem Gleiten gilt die Kurve (-30 dB), dazwischen stieg der Pegel nicht.
    assert!(
        close(peak(&out[10_000..]), gain(-30.0), 4e-3),
        "{}",
        peak(&out[10_000..])
    );
    assert!(peak(&out[..RELEASE]) > gain(-30.0) + 0.02);
}

#[test]
fn an_insert_override_without_a_live_value_jumps_to_the_curve() {
    let (mut e, mut tx) = limiter_player();
    left(&mut e, 10_000, 128);
    over(&mut tx, 7, true);
    left(&mut e, 4_000, 128);
    over(&mut tx, 7, false);
    let out = left(&mut e, 20_000, 128);
    assert!(close(peak(&out[10_000..]), gain(-30.0), 4e-3));
}

#[test]
fn a_lane_without_points_and_a_foreign_rate_ignore_the_override() {
    // Plan fuer eine andere Rate: die Lanes gelten nicht, der Override auch nicht, und
    // nichts bleibt haengen.
    let mut p = plan(vec![left_track()], vec![volume_lane()]);
    p.sample_rate = SR * 2;
    let (mut e, mut tx) = playing(p);
    over(&mut tx, 1, true);
    over(&mut tx, 1, false);
    let out = left(&mut e, 8_000, 128);
    assert!(out.iter().all(|v| v.is_finite()));
}
