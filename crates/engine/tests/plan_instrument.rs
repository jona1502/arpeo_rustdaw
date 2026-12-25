//! Der Klang des eingebauten Instruments je Plan Spur (ADR 0077).

use rustdaw_dsp::player_table::player_params;
use rustdaw_dsp::sample_player::Sample;
use rustdaw_dsp::synth_table::{PARAMS, synth_params};
use rustdaw_engine::{
    Command, CommandSender, Engine, LiveNote, NOTE_RELEASE_SECONDS, NoteEvent, Plan,
    PlanInstrument, PlanTrack, PlanTrackValue, TempoTable, demo_engine,
};

use std::sync::{Arc, Weak};

const SR: usize = 48_000;

/// Alle Regler auf ihrer Vorgabe, dann die genannten.
fn sound(knobs: &[(&str, f32)]) -> Option<PlanInstrument> {
    let mut values: Vec<f32> = PARAMS.iter().map(|p| p.default).collect();
    for (name, value) in knobs {
        let at = PARAMS.iter().position(|p| p.name == *name).expect(name);
        values[at] = *value;
    }
    Some(PlanInstrument::Synth(synth_params(&values)))
}

/// Eine Spur mit den Noten `(Beginn, Ende, Tonhoehe)`, ein Tick ist ein Sample.
fn plan(id: u32, instrument: Option<PlanInstrument>, notes: &[(u64, u64, u8)]) -> Box<Plan> {
    let mut p = Plan::new(id, SR as u32);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = vec![PlanTrack {
        instrument,
        ..PlanTrack::default()
    }];
    for &(from, to, pitch) in notes {
        for (sample, on) in [(from, true), (to, false)] {
            p.notes.push(NoteEvent {
                sample,
                on,
                pitch,
                velocity: 1.0,
                track: 0,
            });
        }
    }
    Box::new(p)
}

fn playing(p: Box<Plan>) -> (Engine, CommandSender) {
    let (engine, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(p).unwrap();
    tx.send(Command::Play).unwrap();
    (engine, tx)
}

/// Der linke Kanal von `frames` Frames.
fn left(engine: &mut Engine, frames: usize) -> Vec<f32> {
    let mut out = vec![0.0; 2 * frames];
    for block in out.chunks_mut(2 * 128) {
        engine.render(block);
    }
    out.iter().step_by(2).copied().collect()
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |a, v| a.max(v.abs()))
}

fn step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

fn set(tx: &mut CommandSender, instrument: Option<PlanInstrument>) {
    let value = PlanTrackValue::Instrument(instrument);
    tx.send(Command::SetPlanTrack { track: 0, value }).unwrap();
}

const NOTES: [(u64, u64, u8); 3] = [(100, 20_000, 45), (5_000, 21_000, 52), (9_000, 9_500, 64)];

#[test]
fn the_default_sound_is_the_one_without_an_instrument() {
    let run = |instrument| left(&mut playing(plan(1, instrument, &NOTES)).0, 40_000);
    let without = run(None);
    assert!(peak(&without) > 0.05);
    assert_eq!(run(sound(&[])), without);
    assert_ne!(run(sound(&[("Osz 1", 2.0)])), without);
    let Some(PlanInstrument::Synth(p)) = sound(&[]) else {
        panic!("Synth");
    };
    assert_eq!(p.amp_env.release, NOTE_RELEASE_SECONDS);
}

#[test]
fn a_sound_from_the_first_plan_applies_from_the_first_sample() {
    // Ohne klingende Stimme gibt es keine Fahrt: gleich, ob der Klang vorher ein anderer war.
    let saw = sound(&[("Osz 1", 2.0), ("Cutoff", 900.0)]);
    let direct = left(&mut playing(plan(1, saw, &NOTES)).0, 30_000);
    let (mut engine, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(plan(1, sound(&[("Breite", 1.0)]), &NOTES))
        .unwrap();
    left(&mut engine, 4_096);
    set(&mut tx, saw);
    left(&mut engine, 4_096);
    tx.send(Command::Play).unwrap();
    assert_eq!(left(&mut engine, 30_000), direct);
}

#[test]
fn turning_a_knob_while_playing_neither_clicks_nor_ends_the_note() {
    let held = [(0, 90_000, 40)];
    let sine = [("Osz 1", 0.0), ("Mischung", 0.0), ("Sustain", 1.0)];
    let calm = {
        let (mut engine, _tx) = playing(plan(1, sound(&sine), &held));
        left(&mut engine, 24_000);
        step(&left(&mut engine, 24_000))
    };
    let turns = [
        ("Lautstärke", -30.0),
        ("Cutoff", 40.0),
        ("Mischung", 1.0),
        ("Breite", 1.0),
        ("Osz 1", 1.0),
        ("Filtertyp", 2.0),
    ];
    for (name, value) in turns {
        let (mut engine, mut tx) = playing(plan(1, sound(&sine), &held));
        left(&mut engine, 24_000);
        let mut out = left(&mut engine, 100);
        set(&mut tx, sound(&[&sine[..], &[(name, value)]].concat()));
        out.extend(left(&mut engine, 12_000));
        set(&mut tx, sound(&sine));
        out.extend(left(&mut engine, 12_000));
        let worst = step(&out);
        assert!(worst < 2.6 * calm, "{name}: Sprung {worst} statt {calm}");
        assert!(peak(&out[20_000..]) > 0.1, "{name}: die Note klingt weiter");
    }
}

#[test]
fn a_new_plan_with_another_sound_leaves_nothing_hanging() {
    let mono = sound(&[("Stimmen", 1.0), ("Gleiten", 80.0)]);
    let (mut engine, mut tx) = playing(plan(1, None, &NOTES));
    left(&mut engine, 6_000);
    set(&mut tx, mono);
    left(&mut engine, 1_000);
    tx.set_plan(plan(2, mono, &NOTES)).unwrap();
    left(&mut engine, 1_000);
    tx.set_plan(plan(3, None, &NOTES)).unwrap();
    left(&mut engine, 30_000);
    assert_eq!(peak(&left(&mut engine, 4_000)), 0.0);
}

#[test]
fn live_notes_use_the_sound_too_without_playing() {
    let run = |instrument| {
        let (mut engine, mut tx) = demo_engine(SR as f32);
        let mut live = engine.take_live_notes().expect("Ring");
        tx.set_plan(plan(1, instrument, &NOTES)).unwrap();
        left(&mut engine, 1_024);
        assert!(live.push(LiveNote::on(0, 45, 100)));
        left(&mut engine, 4_096)
    };
    let sub = run(sound(&[("Osz 1", 0.0), ("Mischung", 0.0)]));
    assert!(peak(&sub) > 0.05);
    assert_ne!(sub, run(None));
}

/// Der Sampler mit den ersten Werten der Tabelle: Abspielart, Grundton.
fn sampler(values: &[f32]) -> Option<PlanInstrument> {
    Some(PlanInstrument::Sampler(player_params(values)))
}

/// Eine Sekunde Sinus mit `hz`.
fn tone(hz: f32) -> Arc<Sample> {
    let step = std::f32::consts::TAU * hz / SR as f32;
    let x: Vec<f32> = (0..SR).map(|i| 0.5 * (step * i as f32).sin()).collect();
    Arc::new(Sample::new(&x, &x, 1.0, x.len()))
}

fn with_sample(mut p: Box<Plan>, sample: &Arc<Sample>) -> Box<Plan> {
    p.samples = vec![Some(Arc::clone(sample))];
    p
}

fn upward(x: &[f32]) -> usize {
    x.windows(2).filter(|w| w[0] < 0.0 && w[1] >= 0.0).count()
}

#[test]
fn a_sampler_plays_its_file_at_the_pitch_of_the_notes() {
    let file = tone(100.0);
    let notes = [(0, 24_000, 72)];
    let (mut engine, _tx) = playing(with_sample(plan(1, sampler(&[]), &notes), &file));
    let out = left(&mut engine, 25_000);
    // Eine Oktave ueber dem Grundton, die Datei endet nach der halben Zeit.
    assert!((98..=101).contains(&upward(&out[..24_000])));
    assert!(peak(&out[..20_000]) > 0.2);
    // Ohne Datei bleibt die Spur still, der Synth springt nicht ein.
    let (mut engine, _tx) = playing(plan(1, sampler(&[]), &notes));
    assert_eq!(peak(&left(&mut engine, 24_000)), 0.0);
}

#[test]
fn switching_between_synth_and_sampler_neither_clicks_nor_hangs() {
    let file = tone(110.0);
    let held = [(0, 60_000, 45), (30_000, 40_000, 57)];
    let sine = sound(&[("Osz 1", 0.0), ("Mischung", 0.0)]);
    let (mut engine, mut tx) = playing(with_sample(plan(1, sine, &held), &file));
    let mut out = left(&mut engine, 10_000);
    set(&mut tx, sampler(&[1.0, 57.0]));
    out.extend(left(&mut engine, 25_000));
    assert!(
        peak(&out[32_000..]) > 0.05,
        "der Sampler spielt die naechste Note"
    );
    set(&mut tx, sine);
    out.extend(left(&mut engine, 25_000));
    assert!(step(&out) < 0.03, "{}", step(&out));
    assert_eq!(peak(&left(&mut engine, 20_000)), 0.0);
}

/// Die Engine haelt ein Sample, solange der Plan es nennt, und gibt es mit einem Plan zurueck.
#[test]
fn samples_leave_the_engine_with_a_plan() {
    let (first, second) = (tone(100.0), tone(200.0));
    let old: Weak<Sample> = Arc::downgrade(&first);
    let notes = [(0, 10_000, 60), (20_500, 48_000, 60)];
    let (mut engine, mut tx) = playing(with_sample(plan(1, sampler(&[]), &notes), &first));
    drop(first);
    left(&mut engine, 4_000);
    for id in 2..6 {
        let next = with_sample(plan(id, sampler(&[]), &notes), &second);
        tx.set_plan(next).unwrap();
        left(&mut engine, 4_000);
        tx.reclaim();
    }
    assert_eq!(old.strong_count(), 0, "das alte Sample ist frei");
    assert!(peak(&left(&mut engine, 4_000)) > 0.1);
}
