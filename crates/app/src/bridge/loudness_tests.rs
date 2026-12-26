//! Lautheitsmesser in den Insert Plätzen (ADR 0076): Leser, Zurücksetzen und "Werte behalten".

use std::time::{Duration, Instant};

use rustdaw_dsp::rack::RackKind;
use rustdaw_engine::{AudioRegion, ClipAudio, INSERT_SLOTS, Plan, PlanTrack, TempoTable};

use super::*;
use crate::insert_sync::TrackInserts;
use crate::plan_link::{PlanOutbox, plan_channel};

const SR: u32 = 48_000;
const METER: InsertKind = InsertKind::Rack(RackKind::Loudness);
const KEEP: u8 = 3;
const TRACK: TrackId = TrackId(4);

/// Eine Spur mit einem Ton und einem Messer in Platz 2, dazu einer auf dem Master in Platz 1.
fn setup(master: bool) -> (BridgeCore, Engine, PlanOutbox) {
    let (mut core, engine) = BridgeCore::demo(SR as f32);
    let (out, inbox) = plan_channel();
    core.connect_plans(inbox);
    let mut slots = [None; INSERT_SLOTS];
    slots[2] = Some((METER, false));
    let track = TRACK;
    out.send_inserts(vec![TrackInserts { track, slots }]);
    if master {
        let mut slots = [None; INSERT_SLOTS];
        slots[1] = Some((METER, false));
        out.send_master(slots);
    }
    let tone = (0..10 * SR).map(|i| 0.5 * (i as f32 * 0.13).sin());
    let audio = Arc::new(ClipAudio::mono(tone.collect()));
    let mut plan = Plan::new(1, SR);
    plan.tempo = TempoTable::from_bpm(SR, 960, &[(0, 120.0)]);
    plan.tracks = vec![PlanTrack::default()];
    plan.regions = vec![AudioRegion {
        stream_slot: None,
        fade: Default::default(),
        start_sample: 0,
        len_samples: audio.len() as u64,
        source_offset_samples: 0,
        gain: 1.0,
        track: 0,
        audio,
    }];
    out.send_plan(Box::new(plan), vec![TRACK]);
    core.poll(&mut |_| {});
    (core, engine, out)
}

fn render(engine: &mut Engine, seconds: f32) {
    let mut block = vec![0.0f32; 2 * 480];
    for _ in 0..(seconds * 100.0) as usize {
        engine.render(&mut block);
    }
}

fn wait(what: &str, ok: impl Fn() -> bool) {
    let until = Instant::now() + Duration::from_secs(20);
    while !ok() {
        assert!(Instant::now() < until, "Zeit abgelaufen: {what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn peak(core: &BridgeCore, track: Option<TrackId>, slot: usize) -> f64 {
    let report = core.insert_loudness(track, slot);
    report.map_or(f64::NAN, |r| r.reading.true_peak_dbtp)
}

#[test]
fn a_meter_measures_its_slot_with_the_place_in_the_song() {
    let (mut core, mut engine, _out) = setup(false);
    assert!(
        core.insert_loudness(Some(TRACK), 1).is_none(),
        "leerer Platz"
    );
    assert!(core.insert_loudness(None, 1).is_none(), "kein Messer dort");
    core.send(Command::Play);
    render(&mut engine, 1.0);
    // Vor Fader und Master: genau der Pegel des Clips.
    wait("Messung", || {
        (peak(&core, Some(TRACK), 2) + 6.02).abs() < 0.1
    });
    wait("Verlauf", || {
        let report = core.insert_loudness(Some(TRACK), 2).unwrap();
        // Eine Sekunde sind bei 120 BPM 1920 Ticks, also 16 Punkte.
        report.trace.len() == 16 && report.trace[8].momentary > -12.0
    });
    let report = core.insert_loudness(Some(TRACK), 2).unwrap();
    assert!(report.peak_tick.is_some_and(|t| t < 1_920.0));
}

#[test]
fn start_and_jump_begin_anew_unless_the_values_are_kept() {
    let (mut core, mut engine, _out) = setup(true);
    let slot = |core: &BridgeCore| core.slot_loudness(Some(TRACK), 2).unwrap().resets();
    let master = |core: &BridgeCore| core.slot_loudness(None, 1).unwrap().resets();
    render(&mut engine, 0.1);
    let start = (slot(&core), master(&core));
    let after = |a: u64, b: u64| (start.0 + a, start.1 + b);
    core.send(Command::Play);
    assert_eq!((slot(&core), master(&core)), after(1, 1), "Start");
    core.send(Command::Play);
    assert_eq!((slot(&core), master(&core)), after(1, 1), "spielt schon");
    core.send(Command::Seek { tick: 960 });
    assert_eq!((slot(&core), master(&core)), after(2, 2), "Sprung");

    core.set_insert_param(TRACK, 2, METER, KEEP, 1.0);
    core.poll(&mut |_| {});
    render(&mut engine, 0.1);
    core.send(Command::Seek { tick: 0 });
    assert_eq!((slot(&core), master(&core)), after(2, 3), "Spur behält");
    core.set_master_insert_param(1, METER, KEEP, 1.0);
    core.poll(&mut |_| {});
    render(&mut engine, 0.1);
    core.send(Command::Stop);
    core.send(Command::Play);
    assert_eq!((slot(&core), master(&core)), after(2, 3), "beide behalten");

    // Der Knopf im Fenster gilt immer.
    core.reset_insert_loudness(Some(TRACK), 2);
    core.reset_insert_loudness(None, 1);
    assert_eq!((slot(&core), master(&core)), after(3, 4));
    core.set_insert_param(TRACK, 2, METER, KEEP, 0.0);
    core.poll(&mut |_| {});
    render(&mut engine, 0.1);
    // Klick auf eine Markierung.
    core.hold_loudness(true);
    core.send(Command::Seek { tick: 480 });
    core.hold_loudness(false);
    assert_eq!(slot(&core), start.0 + 3);
    core.send(Command::Seek { tick: 480 });
    assert_eq!(slot(&core), start.0 + 4);
}

#[test]
fn a_meter_on_the_master_reads_the_output_behind_the_master_volume() {
    let (mut core, mut engine, _out) = setup(true);
    core.send(Command::SetParam {
        param: MASTER_VOLUME,
        value: 0.5,
    });
    // Die Stufe blendet zur neuen Lautstärke, das geschieht hier in Stille.
    render(&mut engine, 0.1);
    core.send(Command::Play);
    let mut stage = MasterStage::new(core.master_gain(), SR as f32);
    let mut out = vec![0.0f32; 2 * SR as usize];
    for block in out.chunks_mut(2 * 480) {
        engine.render(block);
        stage.apply(block);
    }
    // Ohne die Rampe der Stufe am Anfang.
    let loud = out[2 * 4_800..].iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let want = 20.0 * f64::from(loud).log10();
    wait("Messung", || (peak(&core, None, 1) - want).abs() < 0.1);
}

#[test]
fn a_removed_meter_is_gone_and_a_new_engine_gets_a_new_one() {
    let (mut core, mut engine, out) = setup(false);
    core.send(Command::Play);
    render(&mut engine, 0.5);
    wait("Messung", || peak(&core, Some(TRACK), 2) > -7.0);
    out.send_inserts(vec![TrackInserts {
        track: TRACK,
        slots: [None; INSERT_SLOTS],
    }]);
    core.poll(&mut |_| {});
    render(&mut engine, 0.1);
    core.poll(&mut |_| {});
    assert!(core.insert_loudness(Some(TRACK), 2).is_none());
}

#[test]
fn the_values_survive_stop_and_the_return_to_the_start() {
    let (mut core, mut engine, _out) = setup(true);
    core.send(Command::Play);
    // Lang genug, dass die halb stillen Blöcke am Stop kaum zählen. In Stücken, die der Ring fasst.
    for _ in 0..9 {
        render(&mut engine, 1.0);
        std::thread::sleep(Duration::from_millis(100));
    }
    let values = |core: &BridgeCore| {
        [(Some(TRACK), 2), (None, 1)].map(|(track, slot)| {
            let r = core.insert_loudness(track, slot).unwrap().reading;
            (r.integrated_lufs, r.true_peak_dbtp)
        })
    };
    wait("Messung", || {
        values(&core).iter().all(|(i, _)| i.is_finite())
    });
    // Der Rest im Ring: alles, was bis hierhin gerendert ist, soll gemessen sein.
    std::thread::sleep(Duration::from_millis(300));
    let before = values(&core);
    let master = core.loudness().read();
    core.send(Command::Stop);
    core.send(Command::Seek { tick: 0 });
    render(&mut engine, 1.0);
    std::thread::sleep(Duration::from_millis(300));
    for ((i, peak), (was_i, was_peak)) in values(&core).into_iter().zip(before) {
        assert!((i - was_i).abs() <= 0.1, "{i} statt {was_i}");
        assert!((peak - was_peak).abs() < 0.05, "{peak} statt {was_peak}");
    }
    let after = core.loudness().read();
    assert!((after.integrated_lufs - master.integrated_lufs).abs() <= 0.1);
    assert!((after.true_peak_dbtp - master.true_peak_dbtp).abs() < 0.05);
}
