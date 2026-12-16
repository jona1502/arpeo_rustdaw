//! Hilfen fuer Frequenzgang Tests. Nur im Testbau vorhanden.

use crate::effect::Effect;

pub const SR: f32 = 48_000.0;

/// Sinus mit Amplitude 1 bei `freq`, `len` Samples lang.
pub fn sine(freq: f32, len: usize) -> Vec<f32> {
    (0..len)
        .map(|i| (std::f64::consts::TAU * freq as f64 * i as f64 / SR as f64).sin() as f32)
        .collect()
}

pub fn rms(x: &[f32]) -> f32 {
    (x.iter().map(|v| v * v).sum::<f32>() / x.len().max(1) as f32).sqrt()
}

pub fn to_db(ratio: f32) -> f32 {
    20.0 * ratio.max(1e-12).log10()
}

/// Misst die Verstaerkung in dB bei `freq`. Die erste Haelfte der
/// Messung faellt weg, damit Einschwingen und Glaettung abgeklungen sind.
pub fn gain_db_at(fx: &mut impl Effect, freq: f32) -> f32 {
    let n = 9600;
    let input = sine(freq, n);
    let mut l = input.clone();
    let mut r = input.clone();
    fx.process(&mut l, &mut r);
    to_db(rms(&l[n / 2..]) / rms(&input[n / 2..]))
}

/// Deterministisches weisses Rauschen von -1 bis 1 (xorshift).
pub fn noise(len: usize, seed: u32) -> Vec<f32> {
    let mut x = seed.max(1);
    (0..len)
        .map(|_| {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            (x as f32 / u32::MAX as f32) * 2.0 - 1.0
        })
        .collect()
}

/// Leistung von `x` bei `freq` (Goertzel, ohne Fenster).
pub fn power_at(x: &[f32], freq: f32) -> f32 {
    let w = std::f64::consts::TAU * freq as f64 / SR as f64;
    let coeff = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for &v in x {
        let s0 = v as f64 + coeff * s1 - s2;
        s2 = s1;
        s1 = s0;
    }
    ((s1 * s1 + s2 * s2 - coeff * s1 * s2) / (x.len() as f64).powi(2)) as f32
}

/// Frequenz mit dem kleinsten Verhaeltnis Ausgang zu Eingang zwischen
/// `lo` und `hi` (Suchschritt `step`), also die tiefste Kerbe.
pub fn notch_freq(input: &[f32], output: &[f32], lo: f32, hi: f32, step: f32) -> f32 {
    let mut best = (f32::MAX, lo);
    let mut f = lo;
    while f <= hi {
        let ratio = power_at(output, f) / power_at(input, f).max(1e-12);
        if ratio < best.0 {
            best = (ratio, f);
        }
        f += step;
    }
    best.1
}

/// Groesster Betrag zwischen zwei aufeinander folgenden Samples.
pub fn max_step(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0.0, f32::max)
}

/// Verarbeitet `input` auf beiden Kanaelen, ruft nach `at` Samples `change` auf und liefert den
/// linken Kanal. So laesst sich pruefen, ob eine Parameteraenderung mitten im Lauf springt.
pub fn run_with_change<E: Effect>(
    fx: &mut E,
    input: &[f32],
    at: usize,
    change: impl FnOnce(&mut E),
) -> Vec<f32> {
    let (mut l, mut r) = (input.to_vec(), input.to_vec());
    let at = at.min(l.len());
    let (l1, l2) = l.split_at_mut(at);
    let (r1, r2) = r.split_at_mut(at);
    fx.process(l1, r1);
    change(fx);
    fx.process(l2, r2);
    l
}
