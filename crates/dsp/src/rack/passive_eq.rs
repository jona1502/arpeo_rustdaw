//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::amp::tests::{
        assert_no_clicks, default_level_change, harmonic_db, measured_latency, render, scaled,
    };
    use crate::rack::checks;
    use crate::testutil::{SR, gain_db_at, noise};

    /// Alles auf 0, dazu die genannten Regler.
    fn flat(settings: &[(usize, f32)]) -> PassiveEq {
        let mut fx = PassiveEq::new(SR);
        for i in [1, 2, 4, 7, 8] {
            fx.set_param(i, 0.0);
        }
        settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
        fx
    }

    fn at(settings: &[(usize, f32)], freq: f32) -> f32 {
        gain_db_at(&mut flat(settings), freq)
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(PassiveEq::new(sr)));
    }

    #[test]
    fn flat_settings_only_delay() {
        let mut fx = flat(&[]);
        let input = scaled(&noise(2_000, 5), 0.5);
        let out = render(&mut fx, &input);
        for (a, b) in input.iter().zip(&out[fx.latency_samples()..]) {
            assert!((a - b).abs() < 1e-6);
        }
        assert_eq!(measured_latency(&mut PassiveEq::new(SR)), 31);
        assert_eq!(fx.latency_samples(), 31);
    }

    #[test]
    fn boost_and_cut_together_keep_the_bass_and_carve_a_dip_above() {
        let both = |f| at(&[(1, 14.0), (2, 12.0)], f);
        assert!(both(30.0) > 1.0, "{}", both(30.0));
        assert!(both(300.0) < -3.0, "{}", both(300.0));
        assert!(both(6_000.0).abs() < 0.5);
        // Allein wirkt jeder Regler nur in seine Richtung.
        assert!(at(&[(1, 14.0)], 30.0) > 11.0);
        assert!(at(&[(2, 12.0)], 30.0) < -9.0);
    }

    #[test]
    fn width_changes_the_high_bell_but_not_its_peak() {
        let bell = |width, f| at(&[(3, 3.0), (4, 10.0), (5, width)], f);
        assert!((bell(0.0, 8_000.0) - 10.0).abs() < 0.3);
        assert!((bell(1.0, 8_000.0) - 10.0).abs() < 0.3);
        assert!(bell(1.0, 3_000.0) > bell(0.0, 3_000.0) + 3.0);
    }

    #[test]
    fn high_cut_works_apart_from_the_boost() {
        let cut = |f| at(&[(6, 0.0), (7, 12.0)], f);
        assert!(cut(15_000.0) < -8.0, "{}", cut(15_000.0));
        assert!(cut(200.0).abs() < 0.5);
    }

    #[test]
    fn tube_adds_mostly_even_harmonics() {
        let level = |tube, n| harmonic_db(&mut flat(&[(8, tube)]), 500.0, 0.25, n);
        assert!(level(0.0, 2) < -90.0);
        assert!((-40.0..-12.0).contains(&level(1.0, 2)), "{}", level(1.0, 2));
        assert!(level(1.0, 2) > level(1.0, 3) + 3.0);
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut PassiveEq::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(PassiveEq::new, 0.02);
    }
}
