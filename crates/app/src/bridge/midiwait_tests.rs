//! Aufnahme vom Tastaturklavier während des Vorzählers (ADR 0027, Nachtrag Vorzähler): echte
//! Engine ohne Gerät, Abspielkopf und Durchlauf wie in der Oberfläche, Zeit in Blöcken der
//! Engine gerechnet.

use std::time::{Duration, Instant};

use rustdaw_engine::{Plan, TempoTable};
use rustdaw_model::{Note, Tick, TimeSig};
use rustdaw_ui::piano_roll::notes::Grid;
use rustdaw_ui::piano_roll::typing::{RecordSession, clip_clamped, clip_local, is_recording};
use rustdaw_ui::song::playhead::PlayheadClock;
use rustdaw_ui::timeline::viewport::Snap;

use super::*;

const SR: u32 = 48_000;
const BLOCK: usize = 480;
/// Ein Block in Sekunden.
const BLOCK_S: f64 = 0.01;
/// 120 bpm: eine Sekunde sind 1920 Ticks.
const SEC: f64 = 1920.0;
const LEN: Tick = Tick(4 * 3840);

/// Spielt mit 2 s Vorzähler. `keys` sind Anschlag und Loslassen in Sekunden seit Play, Ergebnis
/// sind die aufgenommenen Noten nach Tonhöhe (die n-te Taste hat die Tonhöhe `60 + n`).
fn record(keys: &[(f64, f64)]) -> Vec<Note> {
    let (mut core, mut engine) = BridgeCore::demo(SR as f32);
    let mut plan = Plan::new(1, SR);
    plan.tempo = TempoTable::from_bpm(SR, 960, &[(0, 120.0)]);
    plan.count_in_frames = 2 * u64::from(SR);
    core.tx.set_plan(Box::new(plan)).unwrap();
    let grid = Grid {
        snap: Snap::Div(16),
        meter: TimeSig::COMMON,
        phase: Tick::ZERO,
    };
    let t0 = Instant::now();
    let mut clock = PlayheadClock::new(t0);
    let mut session: Option<RecordSession> = None;
    let mut block = vec![0.0f32; 2 * BLOCK];
    let mut last = None;
    core.send(Command::Play);
    clock.apply_event(
        &Event::Transport {
            playing: true,
            bpm: 120.0,
        },
        t0,
    );
    for i in 1..=300 {
        engine.render(&mut block);
        let now = t0 + Duration::from_secs_f64(f64::from(i) * BLOCK_S);
        let at = core.position.read();
        if last != Some(at.tick) {
            last = Some(at.tick);
            clock.apply_event(
                &Event::Position {
                    tick: at.tick,
                    plan: at.plan,
                },
                now,
            );
        }
        // Wie `Shell::sync_typing`.
        let held = core.position_held();
        clock.set_held(held, now);
        let playhead = clock.now_tick(now);
        if is_recording(true, !held, true, true) {
            session
                .get_or_insert_with(|| RecordSession::new(Vec::new()))
                .advance(clip_clamped(playhead, Tick::ZERO, LEN), LEN, grid);
        }
        let due = |seconds: f64| (seconds / BLOCK_S).round() as u32 == i;
        for (n, &(down, up)) in keys.iter().enumerate() {
            let pitch = 60 + n as u8;
            let Some(session) = session.as_mut() else {
                continue;
            };
            if due(down) {
                let at = clip_local(playhead, Tick::ZERO, LEN);
                session.note_on(pitch, 100, at, LEN, grid, false);
            }
            if due(up) {
                session.note_off(pitch, clip_clamped(playhead, Tick::ZERO, LEN), LEN, grid);
            }
        }
    }
    let end = clip_clamped(clock.now_tick(t0 + Duration::from_secs(3)), Tick::ZERO, LEN);
    let mut notes = session
        .and_then(|s| s.finish(end, LEN, grid))
        .map_or_else(Vec::new, |(_, after)| after);
    notes.sort_by_key(|n| n.pitch);
    notes
}

#[test]
fn keys_pressed_during_the_count_in_are_not_recorded() {
    // 1,5 s bevor der Song beginnt: bisher landete die Note am Anfang des Clips.
    assert_eq!(record(&[(0.5, 1.0)]), Vec::new());
}

#[test]
fn a_key_right_after_the_count_in_is_recorded_where_it_was_played() {
    let notes = record(&[(2.1, 2.4)]);
    let start = notes.first().expect("a note").start.0 as f64;
    let played = 0.1 * SEC;
    // Höchstens zwei Blöcke daneben.
    assert!(
        (start - played).abs() <= 2.0 * BLOCK_S * SEC,
        "played at tick {played}, recorded at {start} (off by {:.1} ms)",
        (start - played) / SEC * 1000.0
    );
}
