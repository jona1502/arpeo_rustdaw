//! Offline Render Tests fuer das Eingangs Monitoring (ADR 0027): das Eingangssignal geht in den
//! Bus der ueberwachten Plan Spur, also ueber deren Fader, Mute und Pan.

use rustdaw_engine::{
    Command, Engine, MonitorControl, MonitorInput, PLAN_FADE_FRAMES, Plan, PlanTrack, TempoTable,
    demo_engine,
};

const SR: u32 = 48_000;
const TOL: f32 = 1e-4;

fn plan(tracks: Vec<PlanTrack>) -> Box<Plan> {
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = tracks;
    Box::new(p)
}

fn left() -> PlanTrack {
    PlanTrack {
        pan: -1.0,
        ..PlanTrack::default()
    }
}

/// Engine mit Plan, Master 1, steht, mit Eingang und Schalter fuer das Monitoring.
fn setup(tracks: Vec<PlanTrack>) -> (Engine, MonitorInput, MonitorControl) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    let (input, ctl) = e.take_monitor().expect("erster Abruf");
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(plan(tracks)).unwrap();
    let mut out = vec![0.0f32; 2 * (e.latency_samples() + PLAN_FADE_FRAMES as usize + 64)];
    e.render(&mut out);
    (e, input, ctl)
}

/// Schreibt `frames` Frames Gleichspannung `level` in den Eingang und rendert so viele Frames,
/// liefert die letzten.
fn run(e: &mut Engine, input: &mut MonitorInput, level: f32, frames: usize) -> [f32; 2] {
    let mut last = [0.0; 2];
    for _ in 0..frames / 256 {
        input.push(&[level; 2 * 256], 2);
        let mut out = vec![0.0f32; 2 * 256];
        e.render(&mut out);
        last = [out[2 * 255], out[2 * 255 + 1]];
    }
    last
}

#[test]
fn a_monitored_track_plays_the_input_through_its_fader_and_pan() {
    let (mut e, mut input, ctl) = setup(vec![left()]);
    ctl.set_track(0, true);
    let out = run(&mut e, &mut input, 0.3, 256 * 12);
    assert!((out[0] - 0.3).abs() < TOL, "{out:?}");
    assert!(out[1].abs() < TOL, "Pan links: {out:?}");
}

#[test]
fn an_unmonitored_track_stays_silent() {
    let (mut e, mut input, _ctl) = setup(vec![left()]);
    let out = run(&mut e, &mut input, 0.3, 256 * 12);
    assert!(out[0].abs() < TOL && out[1].abs() < TOL, "{out:?}");
}

#[test]
fn a_muted_track_does_not_play_its_monitor() {
    let muted = PlanTrack {
        mute: true,
        ..left()
    };
    let (mut e, mut input, ctl) = setup(vec![muted]);
    ctl.set_track(0, true);
    let out = run(&mut e, &mut input, 0.3, 256 * 12);
    assert!(out[0].abs() < TOL, "{out:?}");
}

#[test]
fn switching_off_stops_the_sound() {
    let (mut e, mut input, ctl) = setup(vec![left()]);
    ctl.set_track(0, true);
    run(&mut e, &mut input, 0.3, 256 * 12);
    ctl.set_track(0, false);
    // Die Fader Rampe und der Rest im Ring: nach einigen Stuecken ist es still.
    let out = run(&mut e, &mut input, 0.3, 256 * 40);
    assert!(out[0].abs() < TOL, "{out:?}");
}
