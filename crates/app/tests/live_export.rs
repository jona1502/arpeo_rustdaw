//! Ein Effekt, dessen Latenz einem Regler folgt (ADR 0074), im Offline Render.

#[path = "../../engine/tests/switched/mod.rs"]
mod switched;

use rustdaw_app::offline::render_aligned;
use rustdaw_engine::{Command, InsertTarget, demo_engine};

const SR: u32 = 48_000;

/// Export und Einfrieren schneiden genau die Latenz ab, die nach dem Umschalten gilt.
#[test]
fn a_switched_effect_gives_the_same_file_in_both_positions() {
    let file = |live: f32| {
        let (mut engine, mut tx) = demo_engine(SR as f32);
        let target = InsertTarget::Master;
        tx.install(target, 0, switched::switched()).unwrap();
        tx.send(Command::SetInsertParam {
            target,
            slot: 0,
            param: switched::LIVE,
            value: live,
        })
        .unwrap();
        tx.send(Command::Play).unwrap();
        let file = render_aligned(&mut engine, SR, 20_000);
        (engine.latency_samples(), file.left, file.right)
    };
    let (exact, live) = (file(0.0), file(1.0));
    assert_eq!(exact.0, live.0 + switched::LATE);
    assert!(exact.1.iter().any(|v| v.abs() > 0.1));
    assert!(exact.1 == live.1 && exact.2 == live.2);
}
