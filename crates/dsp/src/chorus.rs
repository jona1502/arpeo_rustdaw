//! Stereo Chorus: mehrere modulierte Verzoegerungen pro Seite.
//!
//! Platzhalter, die Umsetzung folgt im naechsten Commit.

use crate::effect::Effect;

/// Stereo Chorus mit zwei oder drei Stimmen pro Seite.
#[allow(dead_code)]
pub struct Chorus {
    sample_rate: f32,
}

#[allow(unused_variables)]
impl Chorus {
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
    /// Rueckkopplung, -0.8 bis 0.8.
    pub fn set_feedback(&mut self, feedback: f32) {}
    /// Mischung, 0 trocken bis 1 nur Effekt.
    pub fn set_mix(&mut self, mix: f32) {}
    /// Stereo Breite, 0 mono bis 1 voll gespreizt.
    pub fn set_spread(&mut self, spread: f32) {}
    /// Stimmen pro Seite, 2 oder 3.
    pub fn set_voices(&mut self, voices: usize) {}
    /// Aktuelle Zahl der Stimmen pro Seite.
    pub fn voices(&self) -> usize {
        0
    }
}

#[allow(unused_variables)]
impl Effect for Chorus {
    fn reset(&mut self) {}
    fn set_sample_rate(&mut self, sr: f32) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, noise, rms, sine};

    fn run(fx: &mut Chorus, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        fx.process(&mut l, &mut r);
        (l, r)
    }

    /// Effektivwert in aufeinanderfolgenden 20 ms Fenstern nach dem Einschwingen.
    fn windowed_rms(x: &[f32]) -> Vec<f32> {
        x[9600..].chunks(960).map(rms).collect()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mix_zero_is_dry() {
        let mut fx = Chorus::new(SR, SR);
        fx.set_mix(0.0);
        let input = noise(4800, 7);
        let (l, r) = run(&mut fx, &input);
        assert_eq!(l, input);
        assert_eq!(r, input);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn output_is_finite_and_bounded() {
        for voices in [2, 3] {
            for fb in [-0.8, 0.0, 0.8] {
                let mut fx = Chorus::new(SR, SR);
                fx.set_voices(voices);
                fx.set_feedback(fb);
                fx.set_depth(1.0);
                fx.set_rate_hz(5.0);
                let (l, r) = run(&mut fx, &sine(440.0, 48_000));
                assert!(l.iter().chain(&r).all(|v| v.is_finite()));
                let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(peak < 6.0, "voices {voices} fb {fb}: peak {peak}");
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn without_feedback_output_stays_below_input_peak_times_two() {
        let mut fx = Chorus::new(SR, SR);
        fx.set_feedback(0.0);
        let (l, r) = run(&mut fx, &noise(48_000, 9));
        assert!(l.iter().chain(&r).all(|v| v.abs() <= 2.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nan_input_gives_finite_output() {
        let mut fx = Chorus::new(SR, SR);
        let mut l = vec![f32::NAN; 512];
        let mut r = vec![f32::NEG_INFINITY; 512];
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
        let mut a = Chorus::new(SR, SR);
        let mut b = Chorus::new(SR, SR);
        b.set_rate_hz(f32::NAN);
        b.set_depth(f32::INFINITY);
        b.set_delay_ms(f32::NAN);
        b.set_feedback(f32::NAN);
        b.set_mix(f32::NAN);
        b.set_spread(f32::NAN);
        b.set_sample_rate(f32::NAN);
        assert_eq!(run(&mut a, &input), run(&mut b, &input));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn modulation_varies_the_delay() {
        let input = sine(1500.0, 48_000);
        let spread = |depth: f32| {
            let mut fx = Chorus::new(SR, SR);
            fx.set_voices(2);
            fx.set_mix(1.0);
            fx.set_feedback(0.0);
            fx.set_spread(0.0);
            fx.set_rate_hz(2.0);
            fx.set_depth(depth);
            let (l, _) = run(&mut fx, &input);
            let w = windowed_rms(&l);
            let max = w.iter().cloned().fold(f32::MIN, f32::max);
            let min = w.iter().cloned().fold(f32::MAX, f32::min);
            max - min
        };
        assert!(spread(0.0) < 0.01, "static: {}", spread(0.0));
        assert!(spread(1.0) > 0.1, "modulated: {}", spread(1.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn spread_widens_the_stereo_image() {
        let input = sine(440.0, 24_000);
        let diff = |spread: f32| {
            let mut fx = Chorus::new(SR, SR);
            fx.set_mix(1.0);
            fx.set_spread(spread);
            let (l, r) = run(&mut fx, &input);
            l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum::<f32>() / l.len() as f32
        };
        assert_eq!(diff(0.0), 0.0);
        assert!(diff(1.0) > 0.01);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn voices_are_limited_to_two_or_three() {
        let mut fx = Chorus::new(SR, SR);
        fx.set_voices(1);
        assert_eq!(fx.voices(), 2);
        fx.set_voices(9);
        assert_eq!(fx.voices(), 3);
        fx.set_voices(2);
        assert_eq!(fx.voices(), 2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_clears_state() {
        let mut fx = Chorus::new(SR, SR);
        fx.set_feedback(0.8);
        run(&mut fx, &noise(4800, 5));
        fx.reset();
        let (l, r) = run(&mut fx, &vec![0.0; 4800]);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    }
}
