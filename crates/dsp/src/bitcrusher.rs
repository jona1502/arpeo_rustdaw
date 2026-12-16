//! Bitcrusher: Bittiefe und Abtastrate reduzieren, mit Mischung.
//!
//! Die Bittiefe wird durch Runden auf `2^(bits-1)` Stufen pro Vorzeichen
//! erzeugt (1 Bit ergibt -1, 0, 1). Die Abtastraten Reduktion halten den
//! Wert, bis ein Phasenzaehler (Zielrate durch Abtastrate) einen Schritt
//! voll hat, ohne Filter. Das erzeugt absichtlich Spiegelungen. Der Eingang
//! wird auf +-1 begrenzt, damit die Quantisierung definiert bleibt.
//!
//! Bittiefe und Zielrate wirken sofort, nur die Mischung wird geglaettet.
//! Es gibt keinen Puffer, nach der Konstruktion allokiert nichts.

use crate::effect::Effect;
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, clamp_finite, coef};

/// Zeitkonstante der Mischungs Glaettung in Sekunden.
const SMOOTH_SECS: f32 = 0.005;
const MIN_SR: f32 = 8_000.0;
const MAX_SR: f32 = 768_000.0;

/// Stereo Bitcrusher.
pub struct Bitcrusher {
    sample_rate: f32,
    smooth_k: f32,
    primed: bool,
    bits: f32,
    levels: f32,
    rate_hz: f32,
    phase: f32,
    held_l: f32,
    held_r: f32,
    mix: Smoothed,
}

impl Bitcrusher {
    /// Neuer Bitcrusher: 8 Bit, 12 kHz, Mischung 1.
    pub fn new(sample_rate: f32) -> Self {
        let sr = clamp_finite(48_000.0, sample_rate, MIN_SR, MAX_SR);
        let mut fx = Self {
            sample_rate: sr,
            smooth_k: coef(SMOOTH_SECS, sr),
            primed: false,
            bits: 8.0,
            levels: 128.0,
            rate_hz: 12_000.0,
            phase: 1.0,
            held_l: 0.0,
            held_r: 0.0,
            mix: Smoothed::new(1.0),
        };
        fx.set_bits(8.0);
        fx
    }

    /// Bittiefe, 1 bis 24 (auch gebrochene Werte).
    pub fn set_bits(&mut self, bits: f32) {
        self.bits = clamp_finite(self.bits, bits, 1.0, 24.0);
        self.levels = (self.bits - 1.0).exp2();
    }

    /// Ziel Abtastrate in Hz, 100 bis 192000. Werte ueber der Abtastrate
    /// lassen das Signal ungehalten durch.
    pub fn set_rate_hz(&mut self, hz: f32) {
        self.rate_hz = clamp_finite(self.rate_hz, hz, 100.0, 192_000.0);
    }

    /// Mischung, 0 trocken bis 1 nur Effekt.
    pub fn set_mix(&mut self, mix: f32) {
        self.mix.set(mix, 0.0, 1.0, !self.primed);
    }
}

impl Effect for Bitcrusher {
    fn reset(&mut self) {
        self.phase = 1.0;
        self.held_l = 0.0;
        self.held_r = 0.0;
        self.primed = false;
        self.mix.snap();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        self.sample_rate = clamp_finite(self.sample_rate, sr, MIN_SR, MAX_SR);
        self.smooth_k = coef(SMOOTH_SECS, self.sample_rate);
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let step = (self.rate_hz / self.sample_rate).min(1.0);
        let levels = self.levels;
        let quantize = |x: f32| (x.clamp(-1.0, 1.0) * levels).round() / levels;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let in_l = sanitize(*l);
            let in_r = sanitize(*r);
            let mix = self.mix.next(self.smooth_k);
            if self.phase >= 1.0 {
                self.phase -= 1.0;
                self.held_l = quantize(in_l);
                self.held_r = quantize(in_r);
            }
            self.phase += step;
            *l = sanitize(in_l * (1.0 - mix) + self.held_l * mix);
            *r = sanitize(in_r * (1.0 - mix) + self.held_r * mix);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, noise, sine};

    fn run(fx: &mut Bitcrusher, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        fx.process(&mut l, &mut r);
        (l, r)
    }

    fn crusher(bits: f32, rate_hz: f32) -> Bitcrusher {
        let mut fx = Bitcrusher::new(SR);
        fx.set_bits(bits);
        fx.set_rate_hz(rate_hz);
        fx.set_mix(1.0);
        fx
    }

    #[test]
    fn mix_zero_is_dry() {
        let mut fx = crusher(2.0, 1000.0);
        fx.set_mix(0.0);
        let input = noise(4800, 7);
        let (l, r) = run(&mut fx, &input);
        assert_eq!(l, input);
        assert_eq!(r, input);
    }

    #[test]
    fn bit_depth_limits_the_number_of_levels() {
        let input: Vec<f32> = sine(100.0, 48_000).iter().map(|v| v * 0.9).collect();
        for bits in [2.0f32, 4.0, 8.0] {
            let (l, _) = run(&mut crusher(bits, 48_000.0), &input);
            let step = 1.0 / 2.0f32.powf(bits - 1.0);
            for v in &l {
                let k = v / step;
                assert!((k - k.round()).abs() < 1e-3, "{bits} bits: {v}");
            }
            let mut distinct: Vec<i32> = l.iter().map(|v| (v / step).round() as i32).collect();
            distinct.sort_unstable();
            distinct.dedup();
            assert!(distinct.len() <= (1usize << bits as u32) + 1, "{bits} bits");
            assert!(distinct.len() > 2);
        }
    }

    #[test]
    fn high_resolution_and_full_rate_are_nearly_transparent() {
        let input = sine(440.0, 4800);
        let (l, r) = run(&mut crusher(24.0, 48_000.0), &input);
        for (a, b) in l.iter().zip(&input).chain(r.iter().zip(&input)) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn rate_reduction_holds_samples() {
        let input = noise(4800, 5);
        let (l, _) = run(&mut crusher(24.0, 12_000.0), &input);
        for chunk in l.chunks(4) {
            assert!(chunk.iter().all(|v| *v == chunk[0]), "{chunk:?}");
        }
        // Zwischen den Gruppen aendert sich der Wert.
        assert_ne!(l[0], l[4]);
    }

    #[test]
    fn output_is_bounded_for_loud_input() {
        let loud: Vec<f32> = noise(4800, 9).iter().map(|v| v * 1000.0).collect();
        let (l, r) = run(&mut crusher(3.0, 8000.0), &loud);
        assert!(l.iter().chain(&r).all(|v| v.abs() <= 1.0));
    }

    #[test]
    fn nan_input_gives_finite_output() {
        let mut fx = crusher(4.0, 8000.0);
        let mut l = vec![f32::NAN; 256];
        let mut r = vec![f32::INFINITY; 256];
        fx.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
    }

    #[test]
    fn nan_params_are_ignored() {
        let input = noise(4800, 3);
        let mut a = Bitcrusher::new(SR);
        let mut b = Bitcrusher::new(SR);
        b.set_bits(f32::NAN);
        b.set_rate_hz(f32::INFINITY);
        b.set_mix(f32::NAN);
        b.set_sample_rate(f32::NAN);
        assert_eq!(run(&mut a, &input), run(&mut b, &input));
    }

    #[test]
    fn reset_clears_the_held_sample() {
        let mut fx = crusher(8.0, 100.0);
        run(&mut fx, &[0.8; 480]);
        fx.reset();
        let (l, r) = run(&mut fx, &[0.0; 480]);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    }
}
