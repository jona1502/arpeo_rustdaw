//! Offline Render Tests fuer Live Noten (ADR 0045): Noten aus dem Ring klingen auf dem
//! Instrument der Ziel Spur, auch bei stehendem Transport, ueber deren Fader und Pan.

use rustdaw_engine::{
    Command, Engine, LiveNote, LiveNoteInput, PLAN_FADE_FRAMES, Plan, PlanTrack, TempoTable,
    demo_engine,
};

const SR: u32 = 48_000;
const BLOCK: usize = 256;

fn left() -> PlanTrack {
    PlanTrack {
        pan: -1.0,
        ..PlanTrack::default()
    }
}

fn right() -> PlanTrack {
    PlanTrack {
        pan: 1.0,
        ..PlanTrack::default()
    }
}

/// Engine mit Plan, Master 1, steht, mit dem Live Noten Eingang.
fn setup(tracks: Vec<PlanTrack>) -> (Engine, LiveNoteInput) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    let input = e.take_live_notes().expect("erster Abruf");
    tx.send(Command::SetMaster(1.0)).unwrap();
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = tracks;
    tx.set_plan(Box::new(p)).unwrap();
    let mut out = vec![0.0f32; 2 * (e.latency_samples() + PLAN_FADE_FRAMES as usize + 64)];
    e.render(&mut out);
    (e, input)
}

/// Rendert `blocks` Stuecke und gibt den Spitzenwert links und rechts des letzten zurueck.
fn peaks(e: &mut Engine, blocks: usize) -> [f32; 2] {
    let mut last = [0.0f32; 2];
    for _ in 0..blocks {
        let mut out = vec![0.0f32; 2 * BLOCK];
        e.render(&mut out);
        last = [0.0, 0.0];
        for f in out.as_chunks::<2>().0 {
            last[0] = last[0].max(f[0].abs());
            last[1] = last[1].max(f[1].abs());
        }
    }
    last
}

/// Rendert 40 Stuecke nach dem Ereignis, damit Limiter Latenz und Anschwellen durch sind.
fn settle(e: &mut Engine) -> [f32; 2] {
    peaks(e, 40)
}

#[test]
fn a_live_note_sounds_on_the_target_track_while_stopped() {
    let (mut e, mut input) = setup(vec![left(), right()]);
    assert_eq!(settle(&mut e), [0.0, 0.0], "ohne Note still");
    input.push(LiveNote::on(1, 60, 100));
    let [l, r] = settle(&mut e);
    assert!(r > 0.01, "Spur 1 ist rechts: {l} {r}");
    assert!(l < 1e-4, "nichts links: {l} {r}");
}

#[test]
fn the_fader_and_mute_of_the_track_apply() {
    let (mut loud, mut a) = setup(vec![left()]);
    let (mut quiet, mut b) = setup(vec![PlanTrack {
        gain: 0.25,
        ..left()
    }]);
    let (mut muted, mut c) = setup(vec![PlanTrack {
        mute: true,
        ..left()
    }]);
    for input in [&mut a, &mut b, &mut c] {
        input.push(LiveNote::on(0, 64, 100));
    }
    let (l, q, m) = (
        settle(&mut loud)[0],
        settle(&mut quiet)[0],
        settle(&mut muted)[0],
    );
    assert!(l > 0.01, "{l}");
    assert!((q / l - 0.25).abs() < 0.03, "Gain 0.25: {q} gegen {l}");
    assert_eq!(m, 0.0, "Mute");
}

#[test]
fn a_note_off_rings_out_and_all_off_silences_the_track() {
    let (mut e, mut input) = setup(vec![left(), right()]);
    input.push(LiveNote::on(0, 60, 100));
    input.push(LiveNote::on(0, 64, 100));
    input.push(LiveNote::on(1, 67, 100));
    assert!(settle(&mut e)[0] > 0.01);
    input.push(LiveNote::off(0, 60));
    input.push(LiveNote::off(0, 64));
    input.push(LiveNote::all_off(1));
    // Release 0,15 s und die Latenz des Begrenzers sind nach 40 Stuecken lang vorbei.
    assert_eq!(settle(&mut e), [0.0, 0.0], "alles aus");
}

#[test]
fn all_off_cuts_only_its_own_track() {
    let (mut e, mut input) = setup(vec![left(), right()]);
    input.push(LiveNote::on(0, 60, 100));
    input.push(LiveNote::on(1, 60, 100));
    assert!(settle(&mut e).iter().all(|p| *p > 0.01));
    input.push(LiveNote::all_off(0));
    let [l, r] = settle(&mut e);
    assert!(l < 1e-4 && r > 0.01, "{l} {r}");
}

#[test]
fn a_note_for_a_track_without_plan_entry_is_ignored() {
    let (mut e, mut input) = setup(vec![left()]);
    input.push(LiveNote::on(5, 60, 100));
    input.push(LiveNote::off(5, 60));
    input.push(LiveNote::all_off(99));
    assert_eq!(settle(&mut e), [0.0, 0.0]);
}

#[test]
fn a_flood_of_events_is_played_without_a_hanging_note() {
    let (mut e, mut input) = setup(vec![left()]);
    for round in 0..8 {
        for p in 0..100u8 {
            input.push(LiveNote::on(0, p, 100));
        }
        for p in 0..100u8 {
            input.push(LiveNote::off(0, p));
        }
        peaks(&mut e, 2 + round);
    }
    assert_eq!(settle(&mut e), [0.0, 0.0]);
}
