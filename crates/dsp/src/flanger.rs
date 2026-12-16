//! Flanger: kurze, modulierte Verzoegerung mit Rueckkopplung (auch negativ).
//!
//! Platzhalter, die Umsetzung folgt im naechsten Commit.

use crate::effect::Effect;

/// Stereo Flanger mit optionalem Tempo Sync der LFO Rate.
#[allow(dead_code)]
pub struct Flanger {
    sample_rate: f32,
}

#[allow(unused_variables)]
impl Flanger {
    /// Legt Puffer fuer `max_sample_rate` an.
    pub fn new(sample_rate: f32, max_sample_rate: f32) -> Self {
        Self { sample_rate }
    }
    /// LFO Rate in Hz.
    pub fn set_rate_hz(&mut self, hz: f32) {}
    /// Modulationstiefe, 0 bis 1.
    pub fn set_depth(&mut self, depth: f32) {}
    /// Mittlere Verzoegerung in Millisekunden.
    pub fn set_delay_ms(&mut self, ms: f32) {}
    /// Rueckkopplung, -0.95 bis 0.95.
    pub fn set_feedback(&mut self, feedback: f32) {}
    /// Mischung, 0 trocken bis 1 nur Effekt.
    pub fn set_mix(&mut self, mix: f32) {}
    /// Phasenversatz des rechten LFO, 0 bis 1 (1 = halber Zyklus).
    pub fn set_stereo_offset(&mut self, offset: f32) {}
    /// LFO Rate zum Tempo: ein Zyklus dauert `beats` Schlaege.
    pub fn set_sync(&mut self, bpm: f32, beats: f32) {}
    /// Schaltet das Tempo Sync ab, die freie Rate gilt wieder.
    pub fn clear_sync(&mut self) {}
    /// Wirksame LFO Rate in Hz.
    pub fn rate_hz(&self) -> f32 {
        0.0
    }
}

#[allow(unused_variables)]
impl Effect for Flanger {
    fn reset(&mut self) {}
    fn set_sample_rate(&mut self, sr: f32) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, gain_db_at, noise, notch_freq, sine};

    fn run(fx: &mut Flanger, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        fx.process(&mut l, &mut r);
        (l, r)
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mix_zero_is_dry() {
        let mut fx = Flanger::new(SR, SR);
        fx.set_mix(0.0);
        let input = noise(4800, 7);
        let (l, r) = run(&mut fx, &input);
        assert_eq!(l, input);
        assert_eq!(r, input);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn output_is_finite_and_bounded() {
        for fb in [-0.95, -0.5, 0.5, 0.95] {
            let mut fx = Flanger::new(SR, SR);
            fx.set_feedback(fb);
            fx.set_depth(1.0);
            fx.set_rate_hz(3.0);
            let (l, r) = run(&mut fx, &sine(440.0, 48_000));
            let peak = l.iter().chain(r.iter()).fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
            assert!(peak < 10.0, "fb {fb}: peak {peak}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn moderate_feedback_stays_below_two() {
        let mut fx = Flanger::new(SR, SR);
        fx.set_feedback(0.5);
        let input: Vec<f32> = sine(300.0, 48_000).iter().map(|v| v * 0.8).collect();
        let (l, _) = run(&mut fx, &input);
        assert!(l.iter().all(|v| v.abs() <= 2.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nan_input_gives_finite_output() {
        let mut fx = Flanger::new(SR, SR);
        let mut l = vec![f32::NAN; 512];
        let mut r = vec![f32::INFINITY; 512];
        fx.process(&mut l, &mut r);
        let (l2, r2) = run(&mut fx, &sine(440.0, 2048));
        assert!(
            l.iter()
                .chain(&r)
                .chain(&l2)
                .chain(&r2)
                .all(|v| v.is_finite())
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nan_params_are_ignored() {
        let input = noise(4800, 3);
        let mut a = Flanger::new(SR, SR);
        let mut b = Flanger::new(SR, SR);
        b.set_rate_hz(f32::NAN);
        b.set_depth(f32::INFINITY);
        b.set_delay_ms(f32::NAN);
        b.set_feedback(f32::NAN);
        b.set_mix(f32::NAN);
        b.set_stereo_offset(f32::NAN);
        b.set_sync(f32::NAN, 1.0);
        b.set_sample_rate(f32::NAN);
        assert_eq!(run(&mut a, &input), run(&mut b, &input));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn comb_notch_moves_with_the_lfo() {
        let mut fx = Flanger::new(SR, SR);
        fx.set_mix(0.5);
        fx.set_feedback(0.0);
        fx.set_delay_ms(3.0);
        fx.set_depth(0.5);
        fx.set_rate_hz(1.0);
        let input = noise(48_000, 11);
        let (out, _) = run(&mut fx, &input);
        // Die Sinus Phase 0.25 (Sample 12000) hat die laengste Verzoegerung,
        // Phase 0.75 (Sample 36000) die kuerzeste. Erwartet: erste Kerbe bei
        // 1/(2*4.35 ms) = 115 Hz und 1/(2*1.65 ms) = 303 Hz.
        let win = |c: usize| c - 2048..c + 2048;
        let slow = notch_freq(&input[win(12_000)], &out[win(12_000)], 60.0, 200.0, 2.0);
        let fast = notch_freq(&input[win(36_000)], &out[win(36_000)], 200.0, 450.0, 2.0);
        assert!(fast > slow * 1.5, "slow {slow} Hz, fast {fast} Hz");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn feedback_sign_swaps_comb_peaks() {
        // Feste Verzoegerung 2 ms: Spitzen bei 500 Hz (positiv) oder 250 Hz (negativ).
        for (fb, peak_at_500) in [(0.7, true), (-0.7, false)] {
            let mut fx = Flanger::new(SR, SR);
            fx.set_depth(0.0);
            fx.set_delay_ms(2.0);
            fx.set_mix(1.0);
            fx.set_feedback(fb);
            let g500 = gain_db_at(&mut fx, 500.0);
            let g250 = gain_db_at(&mut fx, 250.0);
            if peak_at_500 {
                assert!(g500 - g250 > 6.0, "fb {fb}: {g500} vs {g250}");
            } else {
                assert!(g250 - g500 > 6.0, "fb {fb}: {g500} vs {g250}");
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn tempo_sync_sets_rate() {
        let mut fx = Flanger::new(SR, SR);
        fx.set_rate_hz(0.5);
        assert!((fx.rate_hz() - 0.5).abs() < 1e-6);
        fx.set_sync(120.0, 2.0);
        assert!((fx.rate_hz() - 1.0).abs() < 1e-6);
        fx.set_sync(60.0, 4.0);
        assert!((fx.rate_hz() - 0.25).abs() < 1e-6);
        fx.clear_sync();
        assert!((fx.rate_hz() - 0.5).abs() < 1e-6);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_clears_state() {
        let mut fx = Flanger::new(SR, SR);
        fx.set_feedback(0.9);
        run(&mut fx, &noise(4800, 5));
        fx.reset();
        let (l, r) = run(&mut fx, &vec![0.0; 4800]);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    }
}
