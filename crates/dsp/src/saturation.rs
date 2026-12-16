//! Saettigung mit vier Kennlinien, Klangregler und 2x Oversampling.
//!
//! Platzhalter, die Umsetzung folgt im naechsten Commit.

use crate::effect::Effect;

/// Kennlinie der Saettigung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaturationMode {
    /// Weiches Begrenzen mit tanh.
    Soft,
    /// Hartes Begrenzen bei +-1.
    Hard,
    /// Unsymmetrisch, roehrenartig.
    Tube,
    /// Faltung am Rand statt Begrenzung.
    Fold,
}

/// Kennlinie ohne Verstaerkung und ohne Filter.
#[allow(unused_variables, dead_code)]
fn shape(mode: SaturationMode, x: f32) -> f32 {
    x
}

/// Stereo Saettigung.
#[allow(dead_code)]
pub struct Saturation {
    sample_rate: f32,
}

#[allow(unused_variables)]
impl Saturation {
    /// Legt die Saettigung fuer `max_sample_rate` an.
    pub fn new(sample_rate: f32, max_sample_rate: f32) -> Self {
        Self { sample_rate }
    }
    /// Waehlt die Kennlinie.
    pub fn set_mode(&mut self, mode: SaturationMode) {}
    /// Vorverstaerkung in dB, 0 bis 40.
    pub fn set_drive_db(&mut self, db: f32) {}
    /// Ausgangspegel in dB, -24 bis 12.
    pub fn set_output_db(&mut self, db: f32) {}
    /// Mischung, 0 trocken bis 1 nur Effekt.
    pub fn set_mix(&mut self, mix: f32) {}
    /// Grenzfrequenz des Tiefpasses nach der Kennlinie in Hz.
    pub fn set_tone_hz(&mut self, hz: f32) {}
    /// Schaltet das 2x Oversampling ein oder aus.
    pub fn set_oversampling(&mut self, on: bool) {}
}

#[allow(unused_variables)]
impl Effect for Saturation {
    fn reset(&mut self) {}
    fn set_sample_rate(&mut self, sr: f32) {}
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, noise, power_at, rms, sine};

    fn run(fx: &mut Saturation, input: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        fx.process(&mut l, &mut r);
        (l, r)
    }

    fn plain(mode: SaturationMode, drive_db: f32, oversampling: bool) -> Saturation {
        let mut fx = Saturation::new(SR, SR);
        fx.set_mode(mode);
        fx.set_drive_db(drive_db);
        fx.set_output_db(0.0);
        fx.set_mix(1.0);
        fx.set_tone_hz(20_000.0);
        fx.set_oversampling(oversampling);
        fx
    }

    fn db(ratio: f32) -> f32 {
        20.0 * ratio.max(1e-12).log10()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn shapers_have_the_expected_curves() {
        assert!((shape(SaturationMode::Soft, 0.01) - 0.01).abs() < 1e-4);
        assert!((shape(SaturationMode::Soft, 100.0) - 1.0).abs() < 1e-6);
        assert_eq!(shape(SaturationMode::Hard, 3.0), 1.0);
        assert_eq!(shape(SaturationMode::Hard, -3.0), -1.0);
        assert_eq!(shape(SaturationMode::Hard, 0.25), 0.25);
        assert_eq!(shape(SaturationMode::Tube, 0.0), 0.0);
        assert!((shape(SaturationMode::Tube, 0.001) - 0.001).abs() < 1e-5);
        // Das positive Ende wird staerker begrenzt als das negative.
        assert!(shape(SaturationMode::Tube, 2.0).abs() < shape(SaturationMode::Tube, -2.0).abs());
        assert!((shape(SaturationMode::Fold, 0.5) - 0.5).abs() < 1e-6);
        assert!((shape(SaturationMode::Fold, 1.5) - 0.5).abs() < 1e-6);
        assert!((shape(SaturationMode::Fold, -1.5) + 0.5).abs() < 1e-6);
        assert!(shape(SaturationMode::Fold, 2.0).abs() < 1e-6);
        assert!((shape(SaturationMode::Fold, 3.0) + 1.0).abs() < 1e-6);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn mix_zero_is_dry() {
        let mut fx = plain(SaturationMode::Hard, 30.0, true);
        fx.set_mix(0.0);
        let input = noise(4800, 7);
        let (l, r) = run(&mut fx, &input);
        assert_eq!(l, input);
        assert_eq!(r, input);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn soft_mode_is_linear_for_small_signals() {
        for os in [false, true] {
            let mut fx = plain(SaturationMode::Soft, 0.0, os);
            let input: Vec<f32> = sine(1000.0, 9600).iter().map(|v| v * 0.01).collect();
            let (l, _) = run(&mut fx, &input);
            let ratio = rms(&l[4800..]) / rms(&input[4800..]);
            assert!((ratio - 1.0).abs() < 0.02, "oversampling {os}: {ratio}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn drive_raises_the_small_signal_gain() {
        let mut fx = plain(SaturationMode::Soft, 12.0, false);
        let input: Vec<f32> = sine(1000.0, 9600).iter().map(|v| v * 0.001).collect();
        let (l, _) = run(&mut fx, &input);
        let gain_db = db(rms(&l[4800..]) / rms(&input[4800..]));
        assert!((gain_db - 12.0).abs() < 0.3, "{gain_db}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn hard_clip_is_bounded_by_the_output_level() {
        // Auch mit Oversampling darf das Filter nicht ueber die Grenze schwingen.
        for os in [false, true] {
            let mut fx = plain(SaturationMode::Hard, 30.0, os);
            fx.set_output_db(-6.0);
            let limit = 10.0f32.powf(-6.0 / 20.0);
            let (l, r) = run(&mut fx, &sine(1000.0, 9600));
            let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak <= limit * 1.001, "oversampling {os}: {peak} > {limit}");
            assert!(peak > limit * 0.95, "clipping must reach the limit: {peak}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn all_modes_stay_bounded_and_finite() {
        for mode in [
            SaturationMode::Soft,
            SaturationMode::Hard,
            SaturationMode::Tube,
            SaturationMode::Fold,
        ] {
            let mut fx = plain(mode, 40.0, true);
            let loud: Vec<f32> = noise(9600, 21).iter().map(|v| v * 4.0).collect();
            let (l, r) = run(&mut fx, &loud);
            assert!(l.iter().chain(&r).all(|v| v.is_finite()));
            let peak = l.iter().chain(&r).fold(0.0f32, |m, v| m.max(v.abs()));
            assert!(peak < 2.0, "{mode:?}: {peak}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn odd_harmonics_appear_for_a_sine() {
        let mut fx = plain(SaturationMode::Soft, 20.0, true);
        let (l, _) = run(&mut fx, &sine(1000.0, 14_400));
        let tail = &l[4800..];
        let p1 = power_at(tail, 1000.0);
        let p2 = power_at(tail, 2000.0);
        let p3 = power_at(tail, 3000.0);
        assert!(p3 > p1 * 1e-3, "third harmonic too weak");
        assert!(p3 > p2 * 100.0, "even harmonics should stay far below odd");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn tube_mode_adds_even_harmonics_without_dc() {
        let input: Vec<f32> = sine(1000.0, 14_400).iter().map(|v| v * 0.5).collect();
        let mut soft = plain(SaturationMode::Soft, 12.0, true);
        let mut tube = plain(SaturationMode::Tube, 12.0, true);
        let (s, _) = run(&mut soft, &input);
        let (t, _) = run(&mut tube, &input);
        let (s, t) = (&s[4800..], &t[4800..]);
        assert!(power_at(t, 2000.0) > power_at(s, 2000.0) * 100.0);
        let dc = t.iter().sum::<f32>() / t.len() as f32;
        assert!(dc.abs() < 0.01, "dc {dc}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn oversampling_reduces_aliasing_at_high_drive() {
        // 7300 Hz, hart angesteuert: die 5. Harmonische (36.5 kHz) spiegelt
        // sich ohne Oversampling auf 11.5 kHz, keine Harmonische des Tons.
        let input: Vec<f32> = sine(7300.0, 9600).iter().map(|v| v * 0.5).collect();
        let alias_db = |os: bool| {
            let mut fx = plain(SaturationMode::Soft, 30.0, os);
            let (l, _) = run(&mut fx, &input);
            db(power_at(&l[4800..], 11_500.0).sqrt())
        };
        let (off, on) = (alias_db(false), alias_db(true));
        assert!(on < off - 10.0, "without {off} dB, with {on} dB");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn tone_lowpass_darkens_the_output() {
        let input: Vec<f32> = sine(8000.0, 9600).iter().map(|v| v * 0.1).collect();
        let level = |tone: f32| {
            let mut fx = plain(SaturationMode::Soft, 0.0, false);
            fx.set_tone_hz(tone);
            let (l, _) = run(&mut fx, &input);
            rms(&l[4800..])
        };
        assert!(level(1000.0) < level(20_000.0) * 0.2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nan_input_gives_finite_output() {
        let mut fx = plain(SaturationMode::Tube, 20.0, true);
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
        let mut a = Saturation::new(SR, SR);
        let mut b = Saturation::new(SR, SR);
        b.set_drive_db(f32::NAN);
        b.set_output_db(f32::INFINITY);
        b.set_mix(f32::NAN);
        b.set_tone_hz(f32::NAN);
        b.set_sample_rate(f32::NAN);
        assert_eq!(run(&mut a, &input), run(&mut b, &input));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_clears_state() {
        let mut fx = plain(SaturationMode::Tube, 20.0, true);
        run(&mut fx, &noise(4800, 5));
        fx.reset();
        let (l, r) = run(&mut fx, &vec![0.0; 4800]);
        assert!(l.iter().chain(&r).all(|v| *v == 0.0));
    }
}
