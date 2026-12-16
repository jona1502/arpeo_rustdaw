//! Pegelregler mit dB Parameter und geglaettetem Uebergang.

use crate::effect::Effect;

/// Gain Stufe in dB. Pegelaenderungen laufen ueber einen Einpol Filter,
/// damit es keine Knackser (Zipper Noise) gibt.
pub struct Gain {
    _sr: f32,
}

impl Gain {
    /// Neue Stufe mit 0 dB.
    pub fn new(sr: f32) -> Self {
        Self { _sr: sr }
    }

    /// Setzt den Zielpegel in dB. NaN wird ignoriert.
    pub fn set_db(&mut self, _db: f32) {
        todo!("implemented in next commit")
    }

    /// Aktueller Zielpegel in dB.
    pub fn db(&self) -> f32 {
        todo!("implemented in next commit")
    }
}

impl Effect for Gain {
    fn reset(&mut self) {
        todo!("implemented in next commit")
    }

    fn set_sample_rate(&mut self, _sr: f32) {
        todo!("implemented in next commit")
    }

    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {
        todo!("implemented in next commit")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, gain_db_at, rms, sine, to_db};

    fn dc(gain: &mut Gain, n: usize) -> Vec<f32> {
        let mut l = vec![1.0; n];
        let mut r = vec![1.0; n];
        gain.process(&mut l, &mut r);
        l
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn unity_by_default() {
        let mut g = Gain::new(SR);
        assert!(gain_db_at(&mut g, 1000.0).abs() < 0.01);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn settles_on_target_level() {
        let mut g = Gain::new(SR);
        g.set_db(-6.0);
        let _ = dc(&mut g, 9600);
        assert!((gain_db_at(&mut g, 1000.0) + 6.0).abs() < 0.05);
        g.set_db(6.0);
        let _ = dc(&mut g, 9600);
        assert!((gain_db_at(&mut g, 1000.0) - 6.0).abs() < 0.05);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn level_change_has_no_step() {
        let mut g = Gain::new(SR);
        g.set_db(-40.0);
        let out = dc(&mut g, 9600);
        let max_step = out
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        // Ohne Glaettung waere der erste Sprung 0.99.
        assert!(max_step < 0.01, "step {max_step}");
        assert!((out[9599] - 0.01).abs() < 1e-3);
        assert!(out[0] > 0.9, "starts near old level");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn rises_monotonically() {
        let mut g = Gain::new(SR);
        g.set_db(-30.0);
        let _ = dc(&mut g, 9600);
        g.set_db(0.0);
        let out = dc(&mut g, 9600);
        assert!(out.windows(2).all(|w| w[1] >= w[0]));
        assert!((out[9599] - 1.0).abs() < 1e-3);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn extreme_values_are_safe() {
        let mut g = Gain::new(SR);
        for db in [f32::INFINITY, f32::NEG_INFINITY, 1e30, -1e30, f32::NAN] {
            g.set_db(db);
            let out = dc(&mut g, 4800);
            assert!(out.iter().all(|v| v.is_finite()), "db {db}");
            assert!(g.db().is_finite());
            assert!(out.iter().all(|v| v.abs() < 20.0));
        }
        g.set_db(f32::NEG_INFINITY);
        let _ = dc(&mut g, 48_000);
        assert_eq!(dc(&mut g, 16)[15], 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nan_input_gives_finite_output() {
        let mut g = Gain::new(SR);
        let mut l = [f32::NAN, f32::INFINITY, 0.5, f32::NEG_INFINITY];
        let mut r = l;
        g.process(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()));
        assert!((l[2] - 0.5).abs() < 1e-6);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_jumps_to_target() {
        let mut g = Gain::new(SR);
        g.set_db(-60.0);
        g.reset();
        let out = dc(&mut g, 4);
        assert!((out[0] - 0.001).abs() < 1e-5);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn both_channels_share_the_ramp() {
        let mut g = Gain::new(SR);
        g.set_db(-20.0);
        let mut l = sine(440.0, 512);
        let mut r = l.clone();
        g.process(&mut l, &mut r);
        assert_eq!(l, r);
        assert!(rms(&l) > 0.0 && to_db(rms(&l)).is_finite());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn unequal_lengths_do_not_panic() {
        let mut g = Gain::new(SR);
        let mut l = [1.0; 8];
        let mut r = [1.0; 3];
        g.process(&mut l, &mut r);
        g.process(&mut [], &mut r);
    }
}
