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
