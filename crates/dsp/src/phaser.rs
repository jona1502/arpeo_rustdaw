//! Phaser aus 4, 6, 8 oder 12 Allpass Stufen mit Rueckkopplung.
//!
//! Platzhalter, die Umsetzung folgt im naechsten Commit.

use crate::effect::Effect;

/// Stereo Phaser mit LFO und Rueckkopplung.
#[allow(dead_code)]
pub struct Phaser {
    sample_rate: f32,
}

#[allow(unused_variables)]
impl Phaser {
    /// Legt den Phaser fuer `max_sample_rate` an.
    pub fn new(sample_rate: f32, max_sample_rate: f32) -> Self {
        Self { sample_rate }
    }
    /// LFO Rate in Hz.
    pub fn set_rate_hz(&mut self, hz: f32) {}
    /// Modulationstiefe, 0 bis 1.
    pub fn set_depth(&mut self, depth: f32) {}
    /// Mittenfrequenz der Kerben in Hz.
    pub fn set_center_hz(&mut self, hz: f32) {}
    /// Rueckkopplung, -0.95 bis 0.95.
    pub fn set_feedback(&mut self, feedback: f32) {}
    /// Mischung, 0 trocken bis 1 nur Effekt.
    pub fn set_mix(&mut self, mix: f32) {}
    /// Phasenversatz des rechten LFO, 0 bis 1 (1 = halber Zyklus).
    pub fn set_stereo_offset(&mut self, offset: f32) {}
    /// Zahl der Stufen, 4, 6, 8 oder 12.
    pub fn set_stages(&mut self, stages: usize) {}
    /// Aktuelle Zahl der Stufen.
    pub fn stages(&self) -> usize {
        0
    }
}

#[allow(unused_variables)]
impl Effect for Phaser {
    fn reset(&mut self) {}
    fn set_sample_rate(&mut self, sr: f32) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, gain_db_at, noise, notch_freq, sine};

    fn run(fx: &mut Phaser, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        fx.process(&mut l, &mut r);
        (l, r)
    }

    fn static_phaser(stages: usize) -> Phaser {
        let mut fx = Phaser::new(SR, SR);
        fx.set_stages(stages);
        fx.set_depth(0.0);
        fx.set_feedback(0.0);
        fx.set_mix(0.5);
        fx.set_center_hz(1000.0);
        fx
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mix_zero_is_dry() {
        let mut fx = Phaser::new(SR, SR);
        fx.set_mix(0.0);
        let input = noise(4800, 7);
        let (l, r) = run(&mut fx, &input);
        assert_eq!(l, input);
        assert_eq!(r, input);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn stage_count_is_limited_to_allowed_values() {
        let mut fx = Phaser::new(SR, SR);
        for (asked, got) in [
            (4, 4),
            (6, 6),
            (8, 8),
            (12, 12),
            (1, 4),
            (5, 4),
            (7, 6),
            (99, 12),
        ] {
            fx.set_stages(asked);
            assert_eq!(fx.stages(), got, "asked {asked}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn notches_appear_in_the_frequency_response() {
        for (stages, notches) in [(4, 2), (8, 4), (12, 6)] {
            let mut fx = static_phaser(stages);
            let mut dips = 0;
            let mut prev_below = false;
            let mut f = 40.0f32;
            while f < 12_000.0 {
                let below = gain_db_at(&mut fx, f) < -12.0;
                if below && !prev_below {
                    dips += 1;
                }
                prev_below = below;
                f *= 1.04;
            }
            assert_eq!(dips, notches, "{stages} stages");
            // Weit unterhalb der Kerben bleibt das Signal unveraendert.
            assert!(gain_db_at(&mut fx, 20.0).abs() < 1.0);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn centre_frequency_moves_the_notches() {
        let probe = |center: f32| {
            let mut fx = static_phaser(4);
            fx.set_center_hz(center);
            let input = noise(24_000, 5);
            let (out, _) = run(&mut fx, &input);
            notch_freq(&input[12_000..], &out[12_000..], 50.0, 20_000.0, 20.0)
        };
        let low = probe(500.0);
        let high = probe(2000.0);
        assert!(high > low * 2.0, "{low} Hz, {high} Hz");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn notches_move_with_the_lfo() {
        let mut fx = Phaser::new(SR, SR);
        fx.set_stages(4);
        fx.set_feedback(0.0);
        fx.set_mix(0.5);
        fx.set_center_hz(1000.0);
        fx.set_depth(1.0);
        fx.set_rate_hz(1.0);
        let input = noise(48_000, 11);
        let (out, _) = run(&mut fx, &input);
        // Sinus Phase 0.25 (Sample 12000): Frequenz oben, Phase 0.75: unten.
        let win = |c: usize| c - 2048..c + 2048;
        let high = notch_freq(&input[win(12_000)], &out[win(12_000)], 50.0, 20_000.0, 20.0);
        let low = notch_freq(&input[win(36_000)], &out[win(36_000)], 50.0, 20_000.0, 20.0);
        assert!(high > low * 2.0, "low {low} Hz, high {high} Hz");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn stereo_offset_decorrelates_the_channels() {
        let input = noise(24_000, 13);
        let diff = |offset: f32| {
            let mut fx = Phaser::new(SR, SR);
            fx.set_depth(1.0);
            fx.set_rate_hz(2.0);
            fx.set_stereo_offset(offset);
            let (l, r) = run(&mut fx, &input);
            l.iter().zip(&r).map(|(a, b)| (a - b).abs()).sum::<f32>() / l.len() as f32
        };
        assert_eq!(diff(0.0), 0.0);
        assert!(diff(0.5) > 0.05);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn feedback_deepens_the_resonance() {
        let peak = |fb: f32| {
            let mut fx = static_phaser(4);
            fx.set_feedback(fb);
            let mut best = f32::MIN;
            let mut f = 100.0f32;
            while f < 8000.0 {
                best = best.max(gain_db_at(&mut fx, f));
                f *= 1.05;
            }
            best
        };
        assert!(peak(0.8) > peak(0.0) + 3.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn output_is_finite_and_bounded() {
        for stages in [4, 12] {
            for fb in [-0.95, 0.95] {
                let mut fx = Phaser::new(SR, SR);
                fx.set_stages(stages);
                fx.set_feedback(fb);
                fx.set_depth(1.0);
                fx.set_rate_hz(8.0);
                let (l, r) = run(&mut fx, &sine(300.0, 48_000));
                assert!(l.iter().chain(&r).all(|v| v.is_finite()));
                let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
                assert!(peak < 25.0, "{stages} stages fb {fb}: {peak}");
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nan_input_gives_finite_output() {
        let mut fx = Phaser::new(SR, SR);
        fx.set_feedback(0.9);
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
        let mut a = Phaser::new(SR, SR);
        let mut b = Phaser::new(SR, SR);
        b.set_rate_hz(f32::NAN);
        b.set_depth(f32::INFINITY);
        b.set_center_hz(f32::NAN);
        b.set_feedback(f32::NAN);
        b.set_mix(f32::NAN);
        b.set_stereo_offset(f32::NAN);
        b.set_sample_rate(f32::NAN);
        assert_eq!(run(&mut a, &input), run(&mut b, &input));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_clears_state() {
        let mut fx = Phaser::new(SR, SR);
        fx.set_feedback(0.9);
        run(&mut fx, &noise(4800, 5));
        fx.reset();
        let (l, r) = run(&mut fx, &vec![0.0; 4800]);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    }
}
