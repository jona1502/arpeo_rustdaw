//! Die Werksketten (ADR 0073) in der echten Insert Kette der Engine: etwa so laut wie das Signal
//! ohne sie und ohne Übersteuerung.
#![cfg(feature = "gui")]

mod signals;

use rustdaw_analysis::loudness;
use rustdaw_app::insert_model::insert_kind;
use rustdaw_engine::{InsertChain, InsertFx};
use rustdaw_ui::fx_chains::{Chain, FactoryChain, factory};
use rustdaw_ui::fx_params::FxKind;
use rustdaw_ui::fx_presets::values_of;

use signals::{SR, signal_for};

const SECONDS: usize = 4;

/// Der Ausgang der Kette, um ihre Latenz zurückgeschoben.
fn through(chain: &Chain, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let mut inserts = InsertChain::new(SR);
    for (slot, effect) in chain.effects.iter().enumerate() {
        let kind = FxKind::from_name(&effect.effect).expect("Effekt");
        inserts.install(slot, Box::new(InsertFx::new(insert_kind(kind), SR)));
        for (index, value) in (0..).zip(values_of(kind, &effect.values)) {
            assert!(inserts.set_param(slot, index, value), "{}", effect.effect);
        }
    }
    let latency = inserts.latency();
    let mut left = input.to_vec();
    left.resize(input.len() + latency, 0.0);
    let mut right = left.clone();
    for (l, r) in left.chunks_mut(256).zip(right.chunks_mut(256)) {
        inserts.process(l, r);
    }
    (left.split_off(latency), right.split_off(latency))
}

/// Eine Zeile zum Ergebnis und ob es passt.
fn check(factory: &FactoryChain) -> (String, bool) {
    let input = signal_for(factory.name, SECONDS);
    let before = loudness(&input, &input, SR as u32);
    let (left, right) = through(&factory.chain(), &input);
    let after = loudness(&left, &right, SR as u32);
    let change = after.integrated_lufs - before.integrated_lufs;
    let line = format!(
        "{}: {:.1} LUFS, danach {change:+.1} dB, Spitze {:.1} dBTP",
        factory.name, before.integrated_lufs, after.true_peak_dbtp
    );
    // Mastering darf lauter machen, dafür ist es da.
    let level = factory.name == "Mastering" || change.abs() <= 3.0;
    (
        line,
        level && change.is_finite() && after.true_peak_dbtp <= 0.0,
    )
}

#[test]
fn factory_chains_keep_the_level_and_never_clip() {
    let results: Vec<(String, bool)> = std::thread::scope(|s| {
        let threads: Vec<_> = factory().iter().map(|f| s.spawn(|| check(f))).collect();
        threads.into_iter().map(|t| t.join().unwrap()).collect()
    });
    let mut wrong = Vec::new();
    for (line, good) in results {
        println!("{line}");
        if !good {
            wrong.push(line);
        }
    }
    assert!(wrong.is_empty(), "{wrong:#?}");
}
