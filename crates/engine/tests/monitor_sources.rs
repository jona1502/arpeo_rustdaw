//! Eingang je Spur beim Mithoeren (ADR 0027, Nachtrag Eingang je Spur): jede ueberwachte Plan Spur
//! hoert die Kanaele ihrer Wahl, alle aus demselben Block des Geraets.

use rustdaw_engine::{
    Command, Engine, MONITOR_CHANNELS, MonitorControl, MonitorInput, PLAN_FADE_FRAMES, Plan,
    PlanTrack, TempoTable, demo_engine,
};

const SR: u32 = 48_000;
const TOL: f32 = 1e-4;

/// Zwei Spuren, die erste ganz links, die zweite ganz rechts.
fn setup() -> (Engine, MonitorInput, MonitorControl) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    let (input, ctl) = e.take_monitor().expect("erster Abruf");
    tx.send(Command::SetMaster(1.0)).unwrap();
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = [-1.0, 1.0]
        .map(|pan| PlanTrack {
            pan,
            ..PlanTrack::default()
        })
        .to_vec();
    tx.set_plan(Box::new(p)).unwrap();
    let mut out = vec![0.0f32; 2 * (e.latency_samples() + PLAN_FADE_FRAMES as usize + 64)];
    e.render(&mut out);
    (e, input, ctl)
}

/// Schickt zwoelf Bloecke des Frames `frame` und liefert das letzte Frame der Ausgabe.
fn run(e: &mut Engine, input: &mut MonitorInput, frame: &[f32]) -> [f32; 2] {
    let mut last = [0.0; 2];
    for _ in 0..12 {
        input.push(&frame.repeat(256), frame.len());
        let mut out = vec![0.0f32; 2 * 256];
        e.render(&mut out);
        last = [out[2 * 255], out[2 * 255 + 1]];
    }
    last
}

#[test]
fn two_tracks_hear_two_different_inputs() {
    let (mut e, mut input, ctl) = setup();
    ctl.set_source(0, 2, 2);
    ctl.set_source(1, 1, 1);
    ctl.set_track(0, true);
    ctl.set_track(1, true);
    let out = run(&mut e, &mut input, &[0.05, 0.1, 0.2, 0.3]);
    assert!((out[0] - 0.2).abs() < TOL, "Eingang 3 links: {out:?}");
    assert!((out[1] - 0.1).abs() < TOL, "Eingang 2 rechts: {out:?}");
}

#[test]
fn an_input_the_device_does_not_have_is_silent() {
    let (mut e, mut input, ctl) = setup();
    ctl.set_track(0, true);
    for source in [5, MONITOR_CHANNELS as u16, u16::MAX] {
        ctl.set_source(0, source, source);
        let out = run(&mut e, &mut input, &[0.3, 0.3]);
        assert!(out[0].abs() < TOL, "{source}: {out:?}");
    }
    // Eine Spur ohne Bus gibt es nicht, das bleibt ohne Folge.
    ctl.set_source(usize::MAX, 0, 0);
}

#[test]
fn a_device_wider_than_the_ring_keeps_its_first_channels() {
    let (mut e, mut input, ctl) = setup();
    ctl.set_track(0, true);
    let last = MONITOR_CHANNELS as u16 - 1;
    ctl.set_source(0, last, last);
    let mut frame = vec![0.0; MONITOR_CHANNELS + 8];
    frame[MONITOR_CHANNELS - 1] = 0.25;
    let out = run(&mut e, &mut input, &frame);
    assert!((out[0] - 0.25).abs() < TOL, "{out:?}");
}
