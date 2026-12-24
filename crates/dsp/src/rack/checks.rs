//! Pruefungen, die jeder Effekt des Racks bestehen muss.

use super::{Map, RackEffect};
use crate::testutil::{noise, sine};

/// Prueft Tabelle, Regler an allen Grenzen, wilde Eingaben, `reset` und alle Abtastraten.
pub fn check(build: impl Fn(f32) -> Box<dyn RackEffect>) {
    let params = build(48_000.0).params();
    assert!(!params.is_empty() && params.len() <= 32);
    for p in params {
        assert!(
            p.min < p.max && p.accept(p.default) == Some(p.default),
            "{p:?}"
        );
        assert!(p.map != Map::Log || p.min > 0.0, "{p:?}");
    }
    for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
        for extreme in 0..4 {
            let mut fx = build(sr);
            assert_eq!(fx.latency_samples(), build(sr).latency_samples());
            for (i, p) in params.iter().enumerate() {
                let value = match extreme {
                    0 => p.min,
                    1 => p.max,
                    2 => [1e9, -1e9][i % 2],
                    _ => [f32::NAN, f32::INFINITY][i % 2],
                };
                fx.set_param(i, value);
            }
            fx.set_param(params.len(), 0.5);
            let mut l = noise(9_600, 7);
            let mut r = sine(220.0, 9_600);
            (l[100], r[200], l[300]) = (f32::NAN, f32::INFINITY, 1e30);
            let mut done = 0;
            for len in [1, 7, 64, 256, 1_500].into_iter().cycle() {
                let end = (done + len).min(l.len());
                fx.process(&mut l[done..end], &mut r[done..end]);
                done = end;
                if done == l.len() {
                    break;
                }
            }
            assert!(l.iter().chain(&r).all(|v| v.is_finite()), "{sr} {extreme}");
            // Nach dem Loeschen klingt der Effekt wie ein neuer mit denselben Reglern.
            fx.reset();
            // Laenger als die Latenz, sonst bliebe ein alter Puffer unbemerkt.
            let mut loud = false;
            for _ in 0..(fx.latency_samples() + 4_800).div_ceil(512) {
                let mut quiet = ([0.0; 512], [0.0; 512]);
                fx.process(&mut quiet.0, &mut quiet.1);
                loud |= quiet.0.iter().chain(&quiet.1).any(|v| v.abs() > 1e-3);
            }
            assert!(!loud, "{sr} {extreme}: Rest nach reset");
        }
    }
}
