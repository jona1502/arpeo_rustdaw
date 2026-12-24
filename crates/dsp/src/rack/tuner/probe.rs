//! Messungen fuer die Tests der Tonhoehen Effekte.

use crate::rack::{Map, RackEffect};
use crate::testutil::{SR, noise};
use std::f64::consts::TAU;

/// Formanten eines "a" in Hz.
const FORMANTS: [(f64, f64); 3] = [(700.0, 110.0), (1_220.0, 130.0), (2_600.0, 200.0)];

/// Gesungener Vokal: Obertoene unter einer festen Huellkurve. `freq` haengt von der Zeit in s ab.
pub fn voice(sr: f32, secs: f32, freq: impl Fn(f64) -> f64) -> Vec<f32> {
    let mut phase = 0.0f64;
    let mut levels = (0.0, Vec::new());
    (0..(sr * secs) as usize)
        .map(|i| {
            let f = freq(i as f64 / f64::from(sr));
            phase = (phase + f / f64::from(sr)).fract();
            if f != levels.0 {
                levels = (f, partials(sr, f));
            }
            // cos(k p) aus den zwei vorigen.
            let base = (TAU * phase).cos();
            let (mut before, mut now) = (1.0, base);
            let mut sum = 0.0;
            for level in &levels.1 {
                sum += level * now;
                (before, now) = (now, 2.0 * base * now - before);
            }
            (0.12 * sum) as f32
        })
        .collect()
}

/// Pegel der Teiltoene einer Stimme mit Grundton `f`.
fn partials(sr: f32, f: f64) -> Vec<f64> {
    let top = (f64::from(sr).min(16_000.0) * 0.45 / f) as usize;
    (1..=top.min(60))
        .map(|k| {
            let h = f * k as f64;
            let shape = FORMANTS
                .iter()
                .map(|(c, w)| 1.0 / (1.0 + ((h - c) / w).powi(2)));
            (shape.sum::<f64>() + 0.03) / (k as f64).sqrt()
        })
        .collect()
}

pub fn run(fx: &mut impl RackEffect, x: &[f32]) -> (Vec<f32>, Vec<f32>) {
    let (mut l, mut r) = (x.to_vec(), x.to_vec());
    for (l, r) in l.chunks_mut(64).zip(r.chunks_mut(64)) {
        fx.process(l, r);
    }
    (l, r)
}

/// Pegel eines Tons mit Hann Fenster, 1 ist ein Sinus mit Amplitude 1.
pub fn level_at(x: &[f32], sr: f32, freq: f64) -> f64 {
    let n = x.len() as f64;
    let turn = |f: f64| f.sin_cos();
    let ((step_s, step_c), (hann_s, hann_c)) = (turn(TAU * freq / f64::from(sr)), turn(TAU / n));
    let ((mut s, mut c), (mut hs, mut hc)) = ((0.0, 1.0), (0.0, 1.0));
    let (mut re, mut im) = (0.0, 0.0);
    for &v in x {
        let v = f64::from(v) * (0.5 - 0.5 * hc);
        re += v * c;
        im += v * s;
        (s, c) = (s * step_c + c * step_s, c * step_c - s * step_s);
        (hs, hc) = (hs * hann_c + hc * hann_s, hc * hann_c - hs * hann_s);
    }
    4.0 * re.hypot(im) / n
}

/// Fehler in Cent: Lage der Spitze um `freq`, erst grob, dann in Schritten von 1 Cent gesucht.
pub fn cents_off(x: &[f32], sr: f32, freq: f64) -> f64 {
    let at = |c: i32| level_at(x, sr, freq * (f64::from(c) / 1_200.0).exp2());
    let peak = |mut steps: Vec<i32>| {
        steps.sort_by_cached_key(|&c| (at(c) * 1e9) as i64);
        steps.last().copied().unwrap_or(0)
    };
    let rough = peak((-7..=7).map(|c| c * 9).collect());
    let best = peak((rough - 9..=rough + 9).collect());
    let (a, b, c) = (at(best - 1), at(best), at(best + 1));
    f64::from(best) + 0.5 * (a - c) / (a - 2.0 * b + c)
}

pub fn note_hz(semis: f64) -> f64 {
    440.0 * ((semis - 69.0) / 12.0).exp2()
}

/// Schwerpunkt der Huellkurve um den ersten Formanten aus den Pegeln der Teiltoene.
pub fn first_formant(x: &[f32], sr: f32, f0: f64, range: (f64, f64)) -> f64 {
    let (mut sum, mut weight) = (0.0, 0.0);
    for k in 1..60 {
        let f = f0 * f64::from(k);
        if f > range.0 && f < range.1 {
            let p = (level_at(x, sr, f) * f64::from(k).sqrt()).powi(2);
            sum += p * f;
            weight += p;
        }
    }
    sum / weight
}

pub fn db(x: f64) -> f64 {
    20.0 * x.max(1e-12).log10()
}

pub fn rms(x: &[f32]) -> f64 {
    (x.iter().map(|v| f64::from(v * v)).sum::<f64>() / x.len() as f64).sqrt()
}

/// Anteil, der nicht auf Vielfachen von `f0` liegt, in dB.
pub fn off_grid_db(x: &[f32], sr: f32, f0: f64) -> f64 {
    let power = |f: f64| level_at(x, sr, f).powi(2);
    let on: f64 = (1..12).map(|k| power(f0 * f64::from(k))).sum();
    let off: f64 = (1..12).map(|k| power(f0 * (f64::from(k) + 0.5))).sum();
    10.0 * (off / on).log10()
}

/// Bewegt jeden Regler im Lauf und prueft, dass nichts knackt. Stetige springen vom Anfang ans
/// Ende, eine Wahl geht den ersten und letzten Schritt hin und zurueck.
pub fn check_knobs(build: impl Fn() -> Box<dyn RackEffect>) {
    let x: Vec<f32> = (0..18_000)
        .map(|i| (0.3 * (TAU * 220.0 * f64::from(i) / f64::from(SR)).sin()) as f32)
        .collect();
    for (i, p) in build().params().iter().enumerate() {
        let moves: Vec<(f32, f32)> = match p.map {
            Map::Choice(names) => [1, names.len() - 1]
                .into_iter()
                .map(|n| n as f32)
                .flat_map(|n| [(n - 1.0, n), (n, n - 1.0)])
                .collect(),
            _ => vec![(p.min, p.max)],
        };
        for (from, to) in moves {
            let mut fx = build();
            fx.set_param(i, from);
            let (mut l, mut r) = (x.clone(), x.clone());
            for (n, (l, r)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
                if n == 125 {
                    fx.set_param(i, to);
                }
                fx.process(l, r);
            }
            let bend = |x: &[f32]| {
                x.windows(3)
                    .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
                    .fold(0.0, f32::max)
            };
            for side in [&l, &r] {
                // Ruhig vorher und nachher gegen die 100 ms nach dem Wechsel.
                let calm = bend(&side[4_800..7_998]).max(bend(&side[14_400..]));
                let worst = bend(&side[7_998..12_800]);
                assert!(
                    worst < 0.003 + 2.0 * calm,
                    "{} {from} -> {to}: {worst:.4} gegen {calm:.4}",
                    p.name
                );
            }
        }
    }
}

/// Spielt eine Instanz ein, setzt sie zurueck und vergleicht sie weit ueber die Latenz hinaus
/// mit einer frischen.
pub fn check_reset<T: RackEffect>(build: impl Fn() -> T) {
    let x = voice(SR, 0.7, |t| 110.0 + 200.0 * t);
    for before in [voice(SR, 0.4, |_| 331.0), noise(9_000, 5)] {
        let mut used = build();
        run(&mut used, &before);
        used.reset();
        assert!(x.len() > 4 * used.latency_samples());
        assert!(
            run(&mut used, &x) == run(&mut build(), &x),
            "Rest nach reset"
        );
    }
}

/// Pegel einer Stimme nach dem Effekt gegen vorher in dB.
pub fn factory_gain_db(mut fx: Box<dyn RackEffect>) -> f64 {
    let x = voice(SR, 0.8, |t| 180.0 + 20.0 * t);
    let (mut l, mut r) = (x.clone(), x.clone());
    fx.process(&mut l, &mut r);
    db(rms(&l[14_400..]) / rms(&x[14_400..]))
}

/// Zeigt mittlere und groesste Zeit eines Blocks von 64 Samples. Je Block zaehlt der kleinste
/// Wert aus mehreren gleichen Laeufen, das nimmt Stoerungen durch das System heraus.
///
/// `cargo test --release -p rustdaw-dsp --lib -- --ignored --nocapture block_load`
pub fn block_load(build: impl Fn(f32) -> Box<dyn RackEffect>) {
    for sr in [48_000.0, 192_000.0] {
        let x = voice(sr, 1.0, |t| 90.0 + 300.0 * t);
        let budget = 64.0 / f64::from(sr) * 1e6;
        let mut best = vec![f64::MAX; x.len() / 64];
        for _ in 0..15 {
            let mut fx = build(sr);
            let (mut l, mut r) = (x.clone(), x.clone());
            for ((l, r), best) in l.chunks_mut(64).zip(r.chunks_mut(64)).zip(&mut best) {
                let start = std::time::Instant::now();
                fx.process(l, r);
                *best = best.min(start.elapsed().as_secs_f64() * 1e6);
            }
        }
        let mean = best.iter().sum::<f64>() / best.len() as f64;
        let max = best.iter().copied().fold(0.0, f64::max);
        println!("{sr} Hz: Mittel {mean:.1} us, groesster Block {max:.1} us von {budget:.0} us");
    }
}
