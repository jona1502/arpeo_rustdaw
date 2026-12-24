//! Effektketten (ADR 0073) knacksen nicht: beim Laden, Ersetzen, Undo und Redo während der
//! Wiedergabe, über denselben Abgleich und dieselbe Engine wie in der App, und im Dauerlauf.
#![cfg(feature = "gui")]

mod signals;

use std::f32::consts::TAU;
use std::sync::Arc;

use rustdaw_app::insert_model::insert_kind;
use rustdaw_app::insert_sync::{InsertMirror, SlotState, TrackInserts};
use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, INSERT_SLOTS, InsertChain, InsertFx,
    Plan, PlanTrack, TempoTable, demo_engine,
};
use rustdaw_model::TrackId;
use rustdaw_ui::fx_chains::{Chain, factory};
use rustdaw_ui::fx_params::FxKind;
use rustdaw_ui::fx_presets::values_of;
use signals::{SR, signal_for};

const TRACK: TrackId = TrackId(1);
const BLOCK: usize = 256;

/// Wie sehr das Signal an seiner schlimmsten Stelle knackst, mit der Stelle: die dritte Ableitung
/// eines Frames gegen das Stärkste in den 25 ms davor und danach, ohne die nächsten 0,2 ms. Das ist
/// mehr als eine Periode eines Basses, seine Wellenform zählt also nicht. Ein Ton, Rauschen und ein
/// Anschlag liegen bei 1 bis 2, ein Sprung weit darüber.
fn worst_click(signal: &[f32]) -> (f32, usize) {
    // Darunter hört es niemand: ein Sprung um -80 dB.
    const FLOOR: f32 = 1e-4;
    let bend: Vec<f32> = signal
        .windows(4)
        .map(|w| (w[3] - 3.0 * w[2] + 3.0 * w[1] - w[0]).abs())
        .collect();
    let chunk = 12;
    let peaks: Vec<f32> = bend
        .chunks(chunk)
        .map(|c| c.iter().copied().fold(0.0, f32::max))
        .collect();
    let mut worst = (0.0, 0);
    for (i, &peak) in peaks.iter().enumerate() {
        let around = |range: std::ops::Range<usize>| {
            peaks
                .get(range)
                .unwrap_or(&[])
                .iter()
                .copied()
                .fold(0.0, f32::max)
        };
        let before = around(i.saturating_sub(100)..i.saturating_sub(1));
        let after = around((i + 2).min(peaks.len())..(i + 101).min(peaks.len()));
        let score = peak / before.max(after).max(FLOOR);
        if score > worst.0 {
            worst = (score, i * chunk);
        }
    }
    worst
}

/// Ein gehaltener Ton durch die Engine der App, die Plätze gehen durch [`InsertMirror`].
struct Song {
    engine: Engine,
    tx: CommandSender,
    mirror: InsertMirror,
}

impl Song {
    fn new() -> Self {
        let (mut engine, mut tx) = demo_engine(SR);
        tx.send(Command::SetMaster(1.0)).unwrap();
        let n = 40 * SR as usize;
        let tone = |i: usize| 0.25 * (TAU * 220.0 * i as f32 / SR).sin();
        let mut plan = Plan::new(1, SR as u32);
        plan.tempo = TempoTable::constant(1.0);
        plan.tracks = vec![PlanTrack::default()];
        plan.regions = vec![AudioRegion {
            stream_slot: None,
            fade: Default::default(),
            start_sample: 0,
            len_samples: n as u64,
            source_offset_samples: 0,
            gain: 1.0,
            track: 0,
            audio: Arc::new(ClipAudio::mono((0..n).map(tone).collect())),
        }];
        let mut mirror = InsertMirror::new();
        mirror.assign(&mut plan, &[TRACK]);
        tx.set_plan(Box::new(plan)).unwrap();
        mirror.delivered(&[TRACK]);
        tx.send(Command::Play).unwrap();
        let mut warm = vec![0.0; 2 * 24_000];
        engine.render(&mut warm);
        Self { engine, tx, mirror }
    }

    fn load(&mut self, chain: &Chain) {
        let mut slots: [SlotState; INSERT_SLOTS] = [None; INSERT_SLOTS];
        let kinds = chain.effects.iter().map(|e| {
            let kind = FxKind::from_name(&e.effect).unwrap();
            (kind, insert_kind(kind), e)
        });
        for (slot, (_, kind, effect)) in kinds.clone().enumerate() {
            slots[slot] = Some((kind, effect.bypass));
        }
        let track = TrackInserts {
            track: TRACK,
            slots,
        };
        self.mirror.set_model(vec![track]);
        for (slot, (fx, kind, effect)) in kinds.enumerate() {
            for (param, value) in (0..).zip(values_of(fx, &effect.values)) {
                self.mirror.set_param(TRACK, slot, kind, param, value);
            }
        }
        self.mirror.reconcile(&mut self.tx, None);
    }

    fn play(&mut self, frames: usize) -> Vec<f32> {
        let mut out = vec![0.0; 2 * frames];
        for block in out.chunks_mut(2 * BLOCK) {
            self.engine.render(block);
        }
        out.as_chunks::<2>().0.iter().map(|f| f[0]).collect()
    }
}

fn single(effect: &str) -> Chain {
    let mut chain = factory()[0].chain();
    chain.effects.truncate(1);
    chain.effects[0].effect = effect.into();
    chain.effects[0].values.clear();
    chain
}

/// Spielt die Schritte nacheinander und sammelt, was dabei knackst.
fn clicks(what: &str, steps: &[&Chain]) -> Vec<String> {
    let mut song = Song::new();
    let mut found = Vec::new();
    for (i, chain) in steps.iter().enumerate() {
        // Etwas vom Stand davor gehört dazu, sonst fehlt der Sprung selbst.
        let mut heard = song.play(1_111);
        song.load(chain);
        heard.extend(song.play(24_000));
        let (score, at) = worst_click(&heard);
        println!("{what}, Schritt {i}: {score:.1} bei {at}");
        if score > LIMIT {
            found.push(format!("{what}, Schritt {i}: {score:.1} bei {at}"));
        }
    }
    found
}

/// Mehr darf es nicht sein: in einem leisen Umfeld ein Sprung von -66 dB, 54 dB unter dem Ton. Hart
/// geschaltet kommen einzelne Effekte auf mehrere hundert.
const LIMIT: f32 = 10.0;

#[test]
fn the_detector_hears_a_small_jump_but_no_tone_and_no_hit() {
    let tone = |i: usize| 0.25 * (TAU * 220.0 * i as f32 / SR).sin();
    let clean: Vec<f32> = (0..9_600).map(tone).collect();
    assert!(worst_click(&clean).0 < 2.0);
    let mut jump = clean;
    jump.iter_mut().skip(4_800).for_each(|v| *v += 0.002);
    assert!(worst_click(&jump).0 > LIMIT, "{:?}", worst_click(&jump));
}

#[test]
fn loading_replacing_undo_and_redo_never_click() {
    let empty = Chain::default();
    let mut found = Vec::new();
    for f in factory() {
        let chain = f.chain();
        let other = factory()[(usize::from(f.name == "Gesang Pop")) + 1].chain();
        // Laden, Undo, Redo, durch eine andere ersetzen, Undo.
        let steps = [&chain, &empty, &chain, &other, &chain];
        found.extend(clicks(f.name, &steps));
    }
    assert!(found.is_empty(), "{found:#?}");
}

#[test]
fn inserting_and_removing_one_effect_never_clicks() {
    let empty = Chain::default();
    let mut found = Vec::new();
    let mut names: Vec<&str> = Vec::new();
    for (name, _) in factory().iter().flat_map(|f| f.effects) {
        if !names.contains(name) {
            names.push(name);
        }
    }
    for name in names {
        found.extend(clicks(name, &[&single(name), &empty]));
    }
    assert!(found.is_empty(), "{found:#?}");
}

/// Jede Werkskette über 30 Sekunden, ohne Optimierung kürzer.
#[test]
fn factory_chains_run_without_a_click() {
    let seconds = if cfg!(debug_assertions) { 3 } else { 30 };
    let results: Vec<_> = std::thread::scope(|s| {
        let run = |f: &rustdaw_ui::fx_chains::FactoryChain| {
            let input = signal_for(f.name, seconds);
            let mut inserts = InsertChain::new(SR);
            for (slot, effect) in f.chain().effects.iter().enumerate() {
                let kind = FxKind::from_name(&effect.effect).unwrap();
                inserts.install(slot, Box::new(InsertFx::new(insert_kind(kind), SR)));
                for (index, value) in (0..).zip(values_of(kind, &effect.values)) {
                    inserts.set_param(slot, index, value);
                }
            }
            let (mut left, mut right) = (input.clone(), input.clone());
            for (l, r) in left.chunks_mut(BLOCK).zip(right.chunks_mut(BLOCK)) {
                inserts.process(l, r);
            }
            assert!(left.iter().chain(&right).all(|v| v.is_finite()));
            let (l, r) = (worst_click(&left), worst_click(&right));
            let worst = if l.0 > r.0 { l } else { r };
            (f.name, worst_click(&input), worst)
        };
        let threads: Vec<_> = factory().iter().map(|f| s.spawn(move || run(f))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let mut found = Vec::new();
    for (name, before, after) in results {
        println!("{name}: Eingang {before:.1?}, Ausgang {after:.1?}");
        if after.0 > 3.0 {
            found.push(format!("{name}: {after:?}"));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
}
