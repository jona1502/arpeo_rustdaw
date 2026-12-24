//! Pruefungen, die jeder Effekt des Racks bestehen muss.

use super::{Map, RackEffect, Unit};
use crate::testutil::{max_step, noise, sine};

/// Prueft Tabelle, Regler an allen Grenzen, wilde Eingaben, `reset`, Latenz und alle Abtastraten.
pub fn check(build: impl Fn(f32) -> Box<dyn RackEffect>) {
    let params = build(48_000.0).params();
    assert!(!params.is_empty() && params.len() <= 40);
    assert!(params.iter().filter(|p| p.latency).count() <= 1);
    for p in params {
        assert!(
            p.min < p.max && p.accept(p.default) == Some(p.default),
            "{p:?}"
        );
        assert!(p.map != Map::Log || p.min > 0.0, "{p:?}");
    }
    for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
        check_latency(&build, sr);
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

/// Nur ein Regler mit [`Param::latency`] aendert die Latenz, und nie ueber den Hoechstwert.
///
/// [`Param::latency`]: super::Param::latency
fn check_latency(build: &impl Fn(f32) -> Box<dyn RackEffect>, sr: f32) {
    let mut fx = build(sr);
    let max = fx.max_latency_samples();
    for (i, p) in fx.params().iter().enumerate() {
        for value in [p.min, p.max, p.default] {
            let before = fx.latency_samples();
            fx.set_param(i, value);
            let now = fx.latency_samples();
            assert!(now == before || p.latency, "{} aendert die Latenz", p.name);
            assert!(now <= max, "{}: {now} statt hoechstens {max}", p.name);
            fx.process(&mut [0.1; 64], &mut [0.1; 64]);
            fx.reset();
            assert_eq!((fx.latency_samples(), fx.max_latency_samples()), (now, max));
        }
    }
}

/// Dreht jeden Regler mitten im Ton von unten nach oben und zurueck. Der Ausgang darf dabei weder
/// springen noch viel lauter werden, als es alte und neue Stellung im Dauerton sind. Die Haelfte
/// mehr ist erlaubt, weil Stellungen dazwischen selbst lauter sein koennen. Die Toene liegen bei
/// 100 Hz und, bei Reglern in Hertz, auf beiden Enden des Reglers. Ein Regler, der die Latenz
/// aendert, darf springen, das glaettet die Engine.
pub fn turn_every_knob(build: impl Fn() -> Box<dyn RackEffect>) {
    const TURN: usize = 7_200;
    let peak = |x: &[f32]| x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    let params = build().params().iter().enumerate();
    for (index, p) in params.filter(|(_, p)| !p.latency) {
        let mut freqs = vec![100.0];
        if p.unit == Unit::Hz && p.min >= 20.0 {
            freqs.extend([p.min.max(50.0), p.max.min(8_000.0)]);
        }
        for freq in freqs {
            for (from, to) in [(p.min, p.max), (p.max, p.min)] {
                let mut fx = build();
                fx.set_param(index, from);
                let mut l: Vec<f32> = sine(freq, 14_400).iter().map(|v| v * 0.3).collect();
                // Ungleiche Seiten, damit auch Regler fuer die Breite etwas zu tun haben.
                let mut r: Vec<f32> = l.iter().map(|v| v * 0.5).collect();
                let dry = (max_step(&l), peak(&l));
                fx.process(&mut l[..TURN], &mut r[..TURN]);
                fx.set_param(index, to);
                fx.process(&mut l[TURN..], &mut r[TURN..]);
                let (before, after) = (&l[4_800..TURN], &l[12_000..]);
                let step = max_step(before).max(max_step(after)).max(dry.0);
                let mut top = peak(before).max(peak(after)).max(dry.1);
                let (moved, loud) = (max_step(&l[TURN - 1..]), peak(&l[TURN..]));
                if loud >= 1.5 * top {
                    // Vielleicht ist eine Stellung dazwischen selbst so laut.
                    for part in [0.2f32, 0.4, 0.6, 0.8] {
                        let mut fx = build();
                        fx.set_param(
                            index,
                            match p.map {
                                Map::Log => p.min * (p.max / p.min).powf(part),
                                _ => p.min + (p.max - p.min) * part,
                            },
                        );
                        let mut l: Vec<f32> = sine(freq, 14_400).iter().map(|v| v * 0.3).collect();
                        let mut r: Vec<f32> = l.iter().map(|v| v * 0.5).collect();
                        fx.process(&mut l, &mut r);
                        top = top.max(peak(&l[4_800..]));
                    }
                }
                assert!(
                    moved < 1.5 * step + 0.002 && loud < 1.5 * top,
                    "{} {from} auf {to} bei {freq} Hz: Sprung {moved} statt {step}, Spitze {loud} statt {top}",
                    p.name
                );
            }
        }
    }
}
