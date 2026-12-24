//! Studio Effekte in Insert Ketten: Regler, Latenz und Bypass.

use rustdaw_dsp::rack::RackKind;
use rustdaw_engine::{InsertChain, InsertFx, InsertKind};

const SR: f32 = 48_000.0;

fn chain(kind: RackKind) -> InsertChain {
    let mut chain = InsertChain::new(SR);
    chain.install(0, Box::new(InsertFx::new(InsertKind::Rack(kind), SR)));
    chain
}

fn music(n: usize) -> Vec<f32> {
    let tone = |f: f32, i: usize| (std::f32::consts::TAU * f * i as f32 / SR).sin();
    (0..n)
        .map(|i| 0.2 * tone(220.0, i) + 0.1 * tone(3_300.0, i))
        .collect()
}

#[test]
fn every_kind_takes_exactly_its_own_parameters() {
    for &kind in RackKind::ALL {
        let mut chain = chain(kind);
        let count = InsertKind::Rack(kind).param_count();
        assert_eq!(usize::from(count), kind.params().len());
        for (i, p) in (0..).zip(kind.params()) {
            assert!(chain.set_param(0, i, p.max), "{kind:?} {i}");
        }
        assert!(!chain.set_param(0, count, 0.5), "{kind:?}");
        let mut out = (music(4_800), music(4_800));
        chain.process(&mut out.0, &mut out.1);
        assert!(
            out.0.iter().chain(&out.1).all(|v| v.is_finite()),
            "{kind:?}"
        );
    }
}

#[test]
fn a_bypassed_kind_is_dry_and_keeps_its_latency() {
    for &kind in RackKind::ALL {
        let mut chain = chain(kind);
        let latency = kind.build(SR).latency_samples();
        assert_eq!(chain.latency(), latency, "{kind:?}");
        chain.set_bypass(0, true);
        let len = latency + 9_600;
        let input = music(len);
        let mut out = (input.clone(), input.clone());
        for (l, r) in out.0.chunks_mut(256).zip(out.1.chunks_mut(256)) {
            chain.process(l, r);
        }
        // Bis zur Ueberblendung nach dem Einsetzen darf es abweichen, danach ist es bitgleich.
        let from = latency + 4_800;
        for side in [&out.0, &out.1] {
            assert_eq!(
                side[from..],
                input[from - latency..len - latency],
                "{kind:?}"
            );
        }
    }
}
