//! Leitmelodie am Platz eines Effekts (ADR 0075): der Pruef Effekt zieht von jedem Sample die
//! Note ab, die er dort kennt. Traegt das Signal dieselben Noten als Pegel, bleibt genau 0.

mod note_probe;

use std::sync::Arc;

use note_probe::{LATE, LEVEL, SOURCE, probe};
use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, Guide, InsertKind, InsertTarget, Plan,
    PlanTrack, TempoTable, demo_engine,
};

const SR: u32 = 48_000;
const SONG: usize = 60_000;
const VOICE: InsertTarget = InsertTarget::Plan(0);

/// Kurze Noten mit Pausen, jede anders lang.
fn notes() -> Vec<(u64, u64, u8)> {
    let mut at = 700;
    (0..40u8)
        .map(|i| {
            let len = 500 + 97 * u64::from(i);
            let note = (at, at + len, 40 + (i * 7) % 30);
            at += len + 211 * u64::from(i % 3);
            note
        })
        .take_while(|n| n.1 < SONG as u64)
        .collect()
}

/// Traegt zu jeder Zeit die Note als Pegel.
fn voice() -> Vec<f32> {
    let mut x = vec![0.0; SONG];
    for (from, to, pitch) in notes() {
        x[from as usize..to as usize].fill(f32::from(pitch) * LEVEL);
    }
    x
}

/// Spur 0 singt links, Spur 1 gibt die Noten vor und ist stumm.
fn plan(id: u32) -> Plan {
    let mut p = Plan::new(id, SR);
    p.tempo = TempoTable::constant(1.0);
    let track = |mute, chain| PlanTrack {
        pan: -1.0,
        mute,
        inserts: Some(chain),
        ..PlanTrack::default()
    };
    p.tracks = vec![track(false, 0), track(true, 1), track(false, 2)];
    p.regions = vec![AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 0,
        len_samples: SONG as u64,
        source_offset_samples: 0,
        gain: 1.0,
        track: 0,
        audio: Arc::new(ClipAudio::mono(voice())),
    }];
    p.guides = vec![
        Guide::new(9, SR, Vec::new()),
        Guide::new(SOURCE, SR, notes()),
    ];
    p.song_end = Some(SONG as u64);
    p
}

fn denoise(tx: &mut CommandSender, target: InsertTarget, slot: usize) {
    let kind = Some(InsertKind::Denoise);
    tx.send(Command::SetInsertKind { target, slot, kind })
        .unwrap();
    tx.send(Command::SetInsertParam {
        target,
        slot,
        param: 0,
        value: 0.0,
    })
    .unwrap();
}

fn start(p: Plan, more: impl Fn(&mut CommandSender)) -> (Engine, CommandSender) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    more(&mut tx);
    tx.set_plan(Box::new(p)).unwrap();
    tx.send(Command::Play).unwrap();
    e.prepare();
    (e, tx)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<f32> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.iter().map(|f| f[0]).collect()
}

/// Frames, in denen etwas uebrig bleibt.
fn rests(out: &[f32]) -> usize {
    out.iter().filter(|v| v.abs() > 0.2 * LEVEL).count()
}

/// Ein Sprung blendet ueber und stoert so viele Frames.
const JUMP: usize = 80;

#[test]
fn the_notes_meet_the_voice_on_the_sample() {
    for late in [0, LATE] {
        for block in [1, 37, 256, 1_000] {
            let (mut e, _tx) = start(plan(1), |tx| {
                tx.install(VOICE, 0, probe(late)).unwrap();
            });
            let out = render(&mut e, 40_000, block);
            assert!(rests(&out) <= JUMP, "{late} {block}: {}", rests(&out));
        }
    }
    // Ohne Melodie bliebe die Stimme stehen.
    let mut empty = plan(1);
    empty.guides.pop();
    let (mut e, _tx) = start(empty, |tx| tx.install(VOICE, 0, probe(0)).unwrap());
    assert!(rests(&render(&mut e, 40_000, 256)) > 20_000);
}

#[test]
fn latency_before_the_effect_is_counted() {
    type Turn = fn(&mut CommandSender);
    let cases: [(&str, Turn); 3] = [
        ("davor in der Kette", |tx| {
            denoise(tx, VOICE, 0);
            tx.install(VOICE, 1, probe(LATE)).unwrap();
        }),
        ("dahinter und auf einer anderen Spur", |tx| {
            denoise(tx, VOICE, 1);
            denoise(tx, InsertTarget::Plan(2), 0);
            tx.install(VOICE, 0, probe(LATE)).unwrap();
        }),
        ("auf dem Master", |tx| {
            denoise(tx, VOICE, 0);
            denoise(tx, InsertTarget::Master, 0);
            tx.install(InsertTarget::Master, 1, probe(LATE)).unwrap();
        }),
    ];
    for (name, more) in cases {
        let (mut e, _tx) = start(plan(1), more);
        let out = render(&mut e, 40_000, 333);
        assert!(rests(&out) <= JUMP, "{name}: {}", rests(&out));
    }
}

#[test]
fn a_bus_hears_its_notes_as_late_as_its_voice() {
    let mut p = plan(1);
    p.tracks[0].output = Some(2);
    let (mut e, _tx) = start(p, |tx| {
        denoise(tx, VOICE, 0);
        tx.install(InsertTarget::Plan(2), 0, probe(LATE)).unwrap();
    });
    // Der Bus teilt die Stimme auf seine Mitte auf.
    let out = render(&mut e, 40_000, 256);
    assert!(rests(&out) <= JUMP, "{}", rests(&out));
}

#[test]
fn loop_song_end_and_seek_move_the_notes_along() {
    for block in [64, 1_000] {
        let mut p = plan(1);
        p.loop_range = Some((3_000, 10_007));
        let (mut e, mut tx) = start(p, |tx| {
            tx.install(VOICE, 0, probe(LATE)).unwrap();
            tx.send(Command::SetLoop { on: true }).unwrap();
        });
        let out = render(&mut e, 80_000, block);
        assert!(rests(&out) <= 13 * JUMP, "Schleife: {}", rests(&out));
        tx.send(Command::SetLoop { on: false }).unwrap();
        let out = render(&mut e, 80_000, block);
        assert!(rests(&out) <= 4 * JUMP, "Songende: {}", rests(&out));
        for tick in [20_000, 500, 41_234] {
            tx.send(Command::Seek { tick }).unwrap();
            let out = render(&mut e, 5_000, block);
            assert!(rests(&out) <= 2 * JUMP, "Sprung: {}", rests(&out));
        }
        tx.send(Command::Stop).unwrap();
        let out = render(&mut e, 5_000, block);
        assert!(rests(&out) <= JUMP, "Stop: {}", rests(&out));
    }
}

#[test]
fn a_new_tempo_and_another_order_keep_the_place() {
    let (mut e, mut tx) = start(plan(1), |tx| {
        tx.install(VOICE, 0, probe(LATE)).unwrap();
    });
    render(&mut e, 20_000, 256);
    // Doppelte Samples je Tick: Noten und Stimme liegen anders, der Tick bleibt.
    let mut next = plan(2);
    next.tempo = TempoTable::constant(2.0);
    next.guides.reverse();
    tx.set_plan(Box::new(next)).unwrap();
    let out = render(&mut e, 15_000, 256);
    // Bis zur Latenz klingt noch Material aus dem alten Plan.
    assert!(rests(&out[LATE + 700..]) <= JUMP);
}

#[test]
fn a_lost_source_leaves_the_voice_alone() {
    let (mut e, mut tx) = start(plan(1), |tx| {
        tx.install(VOICE, 0, probe(0)).unwrap();
    });
    render(&mut e, 10_000, 256);
    let mut gone = plan(2);
    gone.guides.clear();
    tx.set_plan(Box::new(gone)).unwrap();
    assert!(rests(&render(&mut e, 20_000, 256)) > 10_000);
}

#[test]
fn a_singer_who_hears_the_song_late_gets_the_notes_late() {
    let mut p = plan(1);
    // Inhalt auf der stummen Spur, sonst spielte das Testmuster.
    p.regions[0].track = 1;
    let (mut e, mut tx) = demo_engine(SR as f32);
    let (mut input, ctl) = e.take_monitor().unwrap();
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.install(VOICE, 0, probe(0)).unwrap();
    // Eine andere Spur macht den Ausgang langsamer.
    denoise(&mut tx, InsertTarget::Plan(2), 0);
    tx.set_plan(Box::new(p)).unwrap();
    ctl.set_track(0, true);
    e.prepare();
    let latency = e.latency_samples();
    tx.send(Command::Play).unwrap();
    let mut out = Vec::new();
    for _ in 0..40 {
        input.push(&[0.0; 2 * 256], 2);
        out.extend(render(&mut e, 256, 256));
    }
    let first = out.iter().position(|v| v.abs() > 0.2 * LEVEL).unwrap();
    // Einmal vom Song bis zum Ohr, einmal vom Mikrofon bis zum Ausgang.
    let want = notes()[0].0 as usize + 2 * latency;
    assert_eq!(first, want, "Latenz {latency}");
}

/// "I" bleibt nach der Aufnahme an: der Clip klingt dann wie ohne und wie im Export.
#[test]
fn a_clip_on_a_monitored_track_keeps_its_notes() {
    let (mut e, mut tx) = demo_engine(SR as f32);
    let (mut input, ctl) = e.take_monitor().unwrap();
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.install(VOICE, 0, probe(0)).unwrap();
    denoise(&mut tx, InsertTarget::Plan(2), 0);
    tx.set_plan(Box::new(plan(1))).unwrap();
    ctl.set_track(0, true);
    e.prepare();
    assert!(e.latency_samples() > 0);
    tx.send(Command::Play).unwrap();
    let mut out = Vec::new();
    for _ in 0..150 {
        input.push(&[0.0; 2 * 256], 2);
        out.extend(render(&mut e, 256, 256));
    }
    assert!(rests(&out) <= JUMP, "{}", rests(&out));
}
