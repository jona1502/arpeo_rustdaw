//! Der Lautheitsmesser im Insert Platz (ADR 0076): er aendert nichts, und sein Abgriff kennt die
//! Stelle im Song.

use rustdaw_dsp::rack::RackKind;
use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, InsertKind, InsertTarget, MasterTap,
    Plan, PlanTrack, SongMark, TempoTable, demo_engine,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const METER: InsertKind = InsertKind::Rack(RackKind::Loudness);
/// Samples je Tick.
const SPT: f64 = 10.0;

/// Eine Spur je Eintrag mit Kette `i`, der Ton liegt auf der ersten.
fn plan(sound: Vec<f32>, outputs: &[Option<usize>]) -> Box<Plan> {
    let mut p = Plan::new(1, SR);
    p.tempo = TempoTable::constant(SPT);
    p.tracks = outputs
        .iter()
        .enumerate()
        .map(|(i, &output)| PlanTrack {
            inserts: Some(i),
            output,
            ..PlanTrack::default()
        })
        .collect();
    p.regions = vec![AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 0,
        len_samples: sound.len() as u64,
        source_offset_samples: 0,
        gain: 1.0,
        track: 0,
        audio: Arc::new(ClipAudio::mono(sound)),
    }];
    Box::new(p)
}

fn engine(plan: Box<Plan>) -> (Engine, CommandSender) {
    let (e, mut tx) = demo_engine(SR as f32);
    tx.collect_meters();
    tx.set_plan(plan).unwrap();
    (e, tx)
}

fn set(tx: &mut CommandSender, target: InsertTarget, slot: usize, kind: Option<InsertKind>) {
    tx.send(Command::SetInsertKind { target, slot, kind })
        .unwrap();
}

fn noise(n: usize) -> Vec<f32> {
    let mut seed = 7u32;
    (0..n)
        .map(|_| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed as f32 / u32::MAX as f32 - 0.5) * 0.4
        })
        .collect()
}

#[test]
fn inserting_bypassing_and_removing_a_meter_keeps_every_bit() {
    for target in [InsertTarget::Plan(0), InsertTarget::Master] {
        for block in [64usize, 500] {
            let run = |meter: bool| {
                let (mut e, mut tx) = engine(plan(noise(60_000), &[None]));
                // Ein zweiter Effekt haelt die Kette in Gang.
                set(&mut tx, target, 5, Some(InsertKind::Saturation));
                tx.send(Command::Play).unwrap();
                let mut out = vec![0.0f32; 2 * 40_000];
                for (i, b) in out.chunks_mut(2 * block).enumerate() {
                    if meter {
                        let bypass = |bypass| Command::SetInsertBypass {
                            target,
                            slot: 2,
                            bypass,
                        };
                        match i {
                            10 => set(&mut tx, target, 2, Some(METER)),
                            20 => tx.send(bypass(true)).unwrap(),
                            30 => tx.send(bypass(false)).unwrap(),
                            40 => set(&mut tx, target, 2, None),
                            50 => set(&mut tx, target, 2, Some(METER)),
                            _ => {}
                        }
                    }
                    e.render(b);
                }
                out.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
            };
            let (with, without) = (run(true), run(false));
            assert!(without.iter().any(|v| *v != 0));
            assert!(with == without, "{target:?} {block}");
        }
    }
}

/// Alles, was im Abgriff liegt, und seine Marken.
fn drain(tap: &mut MasterTap) -> (Vec<[f32; 2]>, Vec<SongMark>) {
    let mut buf = vec![0.0; 2 * 4_096];
    let mut frames = Vec::new();
    loop {
        let n = tap.read(&mut buf);
        frames.extend_from_slice(&buf.as_chunks::<2>().0[..n]);
        if n == 0 {
            break;
        }
    }
    let marks = std::iter::from_fn(|| tap.take_mark(u64::MAX)).collect();
    (frames, marks)
}

/// Die Stelle des Frames `frame` nach den Marken.
fn tick_of(marks: &[SongMark], frame: usize) -> Option<f64> {
    let mark = marks.iter().rev().find(|m| m.frame <= frame as u64)?;
    mark.tick_at(frame as u64)
}

#[test]
fn the_tap_of_a_meter_carries_the_signal_of_its_slot() {
    let sound = noise(20_000);
    let (mut e, mut tx) = engine(plan(sound.clone(), &[None]));
    set(&mut tx, InsertTarget::Plan(0), 3, Some(METER));
    let mut meters = tx.take_meters();
    assert_eq!(meters.len(), 1);
    let meter = &mut meters[0];
    assert_eq!((meter.target, meter.slot), (InsertTarget::Plan(0), 3));
    assert!(tx.take_meters().is_empty());
    tx.send(Command::Play).unwrap();
    let mut out = vec![0.0; 2 * 10_000];
    out.chunks_mut(2 * 333).for_each(|b| e.render(b));
    let (frames, _) = drain(&mut meter.tap);
    assert_eq!(frames.len(), 10_000);
    // Nach der Blende am Start genau das Signal des Clips, vor Fader und Master.
    for (i, frame) in frames.iter().enumerate().skip(2_000) {
        assert_eq!(*frame, [sound[i]; 2], "{i}");
    }
    assert!(!meter.tap.is_abandoned());
}

#[test]
fn every_tap_names_the_place_in_the_song_whatever_delays_the_signal() {
    const HIT: usize = 12_345;
    let mut sound = vec![0.0; 30_000];
    sound[HIT] = 0.5;
    // Spur 0 mit Limiter (Latenz) laeuft in Bus 1, der Messer sitzt dort hinter einem weiteren.
    let (mut e, mut tx) = engine(plan(sound, &[Some(1), None]));
    let bus = InsertTarget::Plan(1);
    set(&mut tx, InsertTarget::Plan(0), 0, Some(InsertKind::Limiter));
    set(&mut tx, bus, 1, Some(InsertKind::Limiter));
    set(&mut tx, bus, 4, Some(METER));
    set(&mut tx, InsertTarget::Master, 0, Some(InsertKind::Limiter));
    let mut meter = tx.take_meters().remove(0).tap;
    let mut master = e.take_master_tap().unwrap();
    // Zweimal ueber den Schlag, dazwischen ein Sprung mitten im Block.
    tx.send(Command::Play).unwrap();
    let mut out = vec![0.0; 2 * 15_000];
    out.chunks_mut(2 * 400).for_each(|b| e.render(b));
    tx.send(Command::Seek { tick: 1_000 }).unwrap();
    out.chunks_mut(2 * 400).for_each(|b| e.render(b));
    tx.send(Command::Stop).unwrap();
    out.chunks_mut(2 * 400).for_each(|b| e.render(b));
    for (tap, name) in [(&mut meter, "Bus"), (&mut master, "Master")] {
        let (frames, marks) = drain(tap);
        let loud = |f: &[f32; 2]| f[0].abs() > 0.05;
        let hits: Vec<usize> = (1..frames.len())
            .filter(|&i| loud(&frames[i]) && !loud(&frames[i - 1]))
            .collect();
        assert_eq!(hits.len(), 2, "{name}: {hits:?}");
        for hit in hits {
            let tick = tick_of(&marks, hit).unwrap();
            let want = HIT as f64 / SPT;
            assert!((tick - want).abs() <= 0.2, "{name}: {tick} statt {want}");
        }
        assert_eq!(tick_of(&marks, frames.len() - 1), None, "{name} steht");
        assert!(marks.len() < 10, "{name}: {marks:?}");
    }
}

#[test]
fn without_a_listener_no_meter_gets_a_ring() {
    let (mut e, mut tx) = demo_engine(SR as f32);
    set(&mut tx, InsertTarget::Master, 0, Some(METER));
    assert!(tx.take_meters().is_empty());
    e.render(&mut [0.0; 512]);
    assert_eq!(e.insert_kind(InsertTarget::Master, 0), Some(METER));
}

#[test]
fn a_removed_or_refused_meter_abandons_its_tap() {
    let (mut e, mut tx) = engine(plan(noise(1_000), &[None]));
    let target = InsertTarget::Plan(0);
    set(&mut tx, target, 0, Some(METER));
    // Im Platz steht schon einer: der zweite kommt zurueck.
    set(&mut tx, target, 0, Some(METER));
    let meters = tx.take_meters();
    e.render(&mut [0.0; 512]);
    tx.reclaim();
    let state = |i: usize| meters[i].tap.is_abandoned();
    assert_eq!((state(0), state(1)), (false, true));
    set(&mut tx, target, 0, None);
    e.render(&mut [0.0; 512]);
    tx.reclaim();
    assert!(state(0));
}

#[test]
fn the_switch_to_keep_the_values_reaches_the_reader() {
    let (mut e, mut tx) = engine(plan(noise(1_000), &[None]));
    let target = InsertTarget::Plan(0);
    set(&mut tx, target, 0, Some(METER));
    let meter = tx.take_meters().remove(0);
    let keeps = meter.keeps();
    let read = || keeps.load(std::sync::atomic::Ordering::Relaxed);
    assert!(!read());
    let count = RackKind::Loudness.params().len() as u8;
    for (value, want) in [(1.0, true), (0.0, false)] {
        tx.send(Command::SetInsertParam {
            target,
            slot: 0,
            param: count - 1,
            value,
        })
        .unwrap();
        e.render(&mut [0.0; 512]);
        assert_eq!(read(), want);
    }
}
