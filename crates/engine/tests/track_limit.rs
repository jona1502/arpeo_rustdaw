//! Das Spurlimit von 128 Plan Spuren (Issue #298): jede Spur hat Fader, Inserts und Meter, die
//! Bitmasken und Tabellen sind nicht auf 64 Spuren ausgelegt, und ein Plan mit wenigen Spuren
//! raeumt die Spuren auf, die er nicht mehr hat.
//!
//! Die Quellen sind Gleichspannung (je Spur ein anderer Pegel), die Spuren stehen auf Pan -1, das
//! Signal liegt also nur links. Die Pegel bleiben weit unter der Decke der Begrenzer.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, INSERT_SLOTS, InsertKind, InsertTarget,
    MeterReader, MonitorInput, PLAN_MIX_TRACKS, PLAN_NOTE_TRACKS, Plan, PlanTrack, TempoTable,
    demo_engine,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const LONG: u64 = 2_000_000;

fn level(i: usize) -> f32 {
    0.001 * (1 + i % 7) as f32
}

fn gain(i: usize) -> f32 {
    if i.is_multiple_of(2) { 1.0 } else { 0.5 }
}

fn region(track: usize, level: f32) -> AudioRegion {
    AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 0,
        len_samples: LONG,
        source_offset_samples: 0,
        gain: 1.0,
        track,
        audio: Arc::new(ClipAudio::mono(vec![level; LONG as usize])),
    }
}

/// Plan mit `tracks` Spuren, jede mit einem Bereich, einem Pegel und einer Kette `i`.
fn plan(id: u32, tracks: usize, chains: bool) -> Box<Plan> {
    let mut p = Plan::new(id, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = (0..tracks)
        .map(|i| PlanTrack {
            pan: -1.0,
            gain: gain(i),
            inserts: (chains && i < PLAN_MIX_TRACKS).then_some(i),
            ..PlanTrack::default()
        })
        .collect();
    p.regions = (0..tracks).map(|i| region(i, level(i))).collect();
    Box::new(p)
}

/// Summe der Pegel nach dem Fader der ersten `tracks` Spuren.
fn expected(tracks: usize) -> f32 {
    (0..tracks).map(|i| level(i) * gain(i)).sum()
}

fn engine(p: Box<Plan>) -> (Engine, CommandSender) {
    let (e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(p).unwrap();
    tx.send(Command::Play).unwrap();
    (e, tx)
}

/// Rendert `frames` Frames in Bloecken zu 128 und liefert die linke Seite der letzten 32 Frames.
fn render_left(e: &mut Engine, frames: usize) -> f32 {
    let mut out = vec![0.0f32; 2 * 128];
    for _ in 0..frames / 128 {
        e.render(&mut out);
    }
    out.as_chunks::<2>()
        .0
        .iter()
        .rev()
        .take(32)
        .map(|f| f[0])
        .sum::<f32>()
        / 32.0
}

fn limiter_on_every_chain(e: &mut Engine, tx: &mut CommandSender, chains: usize) {
    let mut scratch = vec![0.0f32; 2 * 128];
    for chain in 0..chains {
        let cmd = Command::SetInsertKind {
            target: InsertTarget::Plan(chain),
            slot: chain % INSERT_SLOTS,
            kind: Some(InsertKind::Limiter),
        };
        while tx.send(cmd).is_err() {
            e.render(&mut scratch);
        }
    }
}

#[test]
fn the_limit_is_128_tracks_and_every_table_follows_it() {
    assert_eq!(PLAN_MIX_TRACKS, 128);
    assert_eq!(PLAN_NOTE_TRACKS, PLAN_MIX_TRACKS);
}

#[test]
fn all_128_tracks_mix_through_fader_inserts_and_meters() {
    let (mut e, mut tx) = engine(plan(1, PLAN_MIX_TRACKS, true));
    limiter_on_every_chain(&mut e, &mut tx, PLAN_MIX_TRACKS);
    let meters: MeterReader = e.meters();
    // Drei Sekunden: der geglaettete RMS der Meter (300 ms) steht dann auf 0,01 Promille.
    let got = render_left(&mut e, 3 * SR as usize);
    let want = expected(PLAN_MIX_TRACKS);
    assert!((got - want).abs() < 1e-3 * want, "{got} statt {want}");
    assert!(
        (0..PLAN_MIX_TRACKS).all(|i| e.insert_running(InsertTarget::Plan(i))),
        "jede Kette rechnet"
    );
    for i in 0..PLAN_MIX_TRACKS {
        let m = meters.plan_track(i).expect("Meter jeder Spur");
        let want = level(i) * gain(i);
        assert!(
            (m.peak_l - want).abs() < 1e-4 && m.peak_r == 0.0,
            "Spur {i}: Spitze {} statt {want}",
            m.peak_l
        );
        assert!((m.rms_l - want).abs() < 1e-3 * want.max(1e-3), "Spur {i}");
    }
}

#[test]
fn a_live_fader_and_mute_reach_the_last_track() {
    use rustdaw_engine::PlanTrackValue;
    let last = PLAN_MIX_TRACKS - 1;
    let (mut e, mut tx) = engine(plan(1, PLAN_MIX_TRACKS, false));
    let all = render_left(&mut e, 4_800);
    tx.send(Command::SetPlanTrack {
        track: last,
        value: PlanTrackValue::Mute(true),
    })
    .unwrap();
    let muted = render_left(&mut e, 4_800);
    let own = level(last) * gain(last);
    assert!((all - muted - own).abs() < 1e-4, "{all} {muted} {own}");
}

#[test]
fn tracks_beyond_the_mixer_still_play_with_their_fixed_values() {
    let (mut e, _tx) = engine(plan(1, PLAN_MIX_TRACKS + 2, true));
    let got = render_left(&mut e, 9_600);
    let want = expected(PLAN_MIX_TRACKS + 2);
    assert!((got - want).abs() < 1e-3 * want, "{got} statt {want}");
}

#[test]
fn a_bus_at_the_last_index_collects_every_other_track() {
    let last = PLAN_MIX_TRACKS - 1;
    let mut p = plan(1, PLAN_MIX_TRACKS, false);
    p.regions.retain(|r| r.track != last);
    for t in &mut p.tracks[..last] {
        t.output = Some(last);
    }
    p.tracks[last].gain = 0.5;
    let (mut e, _tx) = engine(p);
    let got = render_left(&mut e, 9_600);
    let want = 0.5 * expected(last);
    assert!((got - want).abs() < 1e-3 * want, "{got} statt {want}");
}

#[test]
fn a_plan_with_fewer_tracks_clears_the_ones_it_lost_and_they_come_back() {
    let (mut e, mut tx) = engine(plan(1, PLAN_MIX_TRACKS, true));
    limiter_on_every_chain(&mut e, &mut tx, PLAN_MIX_TRACKS);
    let meters = e.meters();
    let full = render_left(&mut e, 9_600);
    assert!((full - expected(PLAN_MIX_TRACKS)).abs() < 1e-3 * full);

    tx.set_plan(plan(2, 8, true)).unwrap();
    let small = render_left(&mut e, 4 * SR as usize);
    assert!((small - expected(8)).abs() < 1e-3 * small, "{small}");
    for i in 0..PLAN_MIX_TRACKS {
        let m = meters.take_plan_track(i).unwrap();
        if i < 8 {
            assert!(m.rms_l > 0.0, "Spur {i} spielt");
        } else {
            // Der Nachklang der Meter ist nach vier Sekunden (mehr als 13 Zeitkonstanten) weg.
            assert!(m.rms_l < 1e-5 && m.rms_r < 1e-5, "Spur {i}: {m:?}");
        }
    }
    // Die ersten Stuecke nach dem Wechsel haben die Meter der verlorenen Spuren auf 0 gebracht,
    // ihre Spitzen kommen nicht wieder.
    let _ = render_left(&mut e, 1_280);
    for i in 8..PLAN_MIX_TRACKS {
        assert_eq!(meters.take_plan_track(i).unwrap().peak_l, 0.0, "Spur {i}");
    }

    tx.set_plan(plan(3, PLAN_MIX_TRACKS, true)).unwrap();
    let again = render_left(&mut e, 9_600);
    assert!(
        (again - expected(PLAN_MIX_TRACKS)).abs() < 1e-3 * again,
        "{again}"
    );
}

/// Plan ohne Signal: ein Bereich mit Stille (ein Plan ohne Bereiche laesst das Testmuster
/// spielen), nur der Eingang des Monitorings klingt.
fn silent_plan(id: u32, tracks: usize) -> Box<Plan> {
    let mut p = plan(id, tracks, false);
    p.regions = vec![region(0, 0.0)];
    p
}

/// Ein Eingang mit `level` auf beiden Kanaelen, `blocks` mal 128 Frames, dazu Ausgang.
fn monitored(e: &mut Engine, input: &mut MonitorInput, blocks: usize, level: f32) -> f32 {
    let block = vec![level; 2 * 128];
    input.push(&vec![level; 2 * 1024], 2);
    let mut out = vec![0.0f32; 2 * 128];
    for _ in 0..blocks {
        input.push(&block, 2);
        e.render(&mut out);
    }
    out.as_chunks::<2>().0.iter().map(|f| f[0]).sum::<f32>() / 128.0
}

#[test]
fn the_monitor_mask_reaches_buses_past_the_first_64() {
    let (mut e, _tx) = engine(silent_plan(1, PLAN_MIX_TRACKS));
    let (mut input, ctl) = e.take_monitor().unwrap();
    for track in [64, PLAN_MIX_TRACKS - 1] {
        ctl.set_track(track, true);
        let got = monitored(&mut e, &mut input, 100, 0.1);
        let want = 0.1 * gain(track);
        assert!(
            (got - want).abs() < 1e-3,
            "Spur {track}: {got} statt {want}"
        );
        ctl.set_track(track, false);
        let silent = monitored(&mut e, &mut input, 200, 0.1);
        assert!(silent.abs() < 1e-4, "Spur {track} aus: {silent}");
    }
}

#[test]
fn monitoring_a_track_the_plan_does_not_have_leaves_nothing_behind() {
    let (mut e, mut tx) = engine(silent_plan(1, 8));
    let (mut input, ctl) = e.take_monitor().unwrap();
    ctl.set_track(100, true);
    // Die Spur gibt es im Plan nicht, ihr Fader steht auf 0: still.
    let got = monitored(&mut e, &mut input, 50, 0.1);
    assert!(got.abs() < 1e-6, "{got}");
    ctl.set_track(100, false);
    // Ein Plan, der die Spur hat, hoert von dem alten Eingang nichts.
    tx.set_plan(silent_plan(2, PLAN_MIX_TRACKS)).unwrap();
    let got = monitored(&mut e, &mut input, 100, 0.0);
    assert!(got.abs() < 1e-6, "{got}");
}

#[test]
fn the_instruments_of_the_high_tracks_play() {
    use rustdaw_engine::NoteEvent;
    let mut p = plan(1, PLAN_MIX_TRACKS, false);
    p.regions.clear();
    let at = |sample: u64, on: bool, track: usize| NoteEvent {
        sample,
        on,
        pitch: 69,
        velocity: 1.0,
        track,
    };
    // Spur 5 zuerst, danach die letzte, ein Instrument ohne Spur im Plan bleibt still.
    p.notes = vec![
        at(0, true, 5),
        at(9_600, false, 5),
        at(19_200, true, PLAN_MIX_TRACKS - 1),
        at(28_800, false, PLAN_MIX_TRACKS - 1),
        at(19_200, true, PLAN_MIX_TRACKS),
        at(28_800, false, PLAN_MIX_TRACKS),
    ];
    let (mut e, _tx) = engine(p);
    let meters = e.meters();
    let _ = render_left(&mut e, 19_000);
    let mid = |i| meters.take_plan_track(i).unwrap().peak_l;
    assert!(mid(5) > 0.001, "Spur 5 klingt");
    assert_eq!(mid(PLAN_MIX_TRACKS - 1), 0.0, "die letzte noch nicht");
    let _ = render_left(&mut e, 20_000);
    assert!(mid(PLAN_MIX_TRACKS - 1) > 0.001, "die letzte klingt");
    // Danach klingen beide aus, nichts haengt.
    let _ = render_left(&mut e, 2 * SR as usize);
    let _ = (mid(5), mid(PLAN_MIX_TRACKS - 1));
    let _ = render_left(&mut e, 4_800);
    assert_eq!(mid(5), 0.0);
    assert_eq!(mid(PLAN_MIX_TRACKS - 1), 0.0);
}
