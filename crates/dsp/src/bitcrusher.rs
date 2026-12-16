//! Bitcrusher: Bittiefe und Abtastrate reduzieren.
//!
//! Platzhalter, die Umsetzung folgt im naechsten Commit.

use crate::effect::Effect;

/// Stereo Bitcrusher.
#[allow(dead_code)]
pub struct Bitcrusher {
    sample_rate: f32,
}

#[allow(unused_variables)]
impl Bitcrusher {
    /// Neuer Bitcrusher.
    pub fn new(sample_rate: f32) -> Self {
        Self { sample_rate }
    }
    /// Bittiefe, 1 bis 24.
    pub fn set_bits(&mut self, bits: f32) {}
    /// Ziel Abtastrate in Hz.
    pub fn set_rate_hz(&mut self, hz: f32) {}
    /// Mischung, 0 trocken bis 1 nur Effekt.
    pub fn set_mix(&mut self, mix: f32) {}
}

#[allow(unused_variables)]
impl Effect for Bitcrusher {
    fn reset(&mut self) {}
    fn set_sample_rate(&mut self, sr: f32) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {}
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
    #[ignore = "implemented in next commit"]
    fn mix_zero_is_dry() {
        let mut fx = crusher(2.0, 1000.0);
        fx.set_mix(0.0);
        let input = noise(4800, 7);
        let (l, r) = run(&mut fx, &input);
        assert_eq!(l, input);
        assert_eq!(r, input);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn high_resolution_and_full_rate_are_nearly_transparent() {
        let input = sine(440.0, 4800);
        let (l, r) = run(&mut crusher(24.0, 48_000.0), &input);
        for (a, b) in l.iter().zip(&input).chain(r.iter().zip(&input)) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn output_is_bounded_for_loud_input() {
        let loud: Vec<f32> = noise(4800, 9).iter().map(|v| v * 1000.0).collect();
        let (l, r) = run(&mut crusher(3.0, 8000.0), &loud);
        assert!(l.iter().chain(&r).all(|v| v.abs() <= 1.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nan_input_gives_finite_output() {
        let mut fx = crusher(4.0, 8000.0);
        let mut l = vec![f32::NAN; 256];
        let mut r = vec![f32::INFINITY; 256];
        fx.process(&mut l, &mut r);
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn reset_clears_the_held_sample() {
        let mut fx = crusher(8.0, 100.0);
        run(&mut fx, &[0.8; 480]);
        fx.reset();
        let (l, r) = run(&mut fx, &[0.0; 480]);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    }
}
