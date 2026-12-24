//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::amp::tests::{
        assert_no_clicks, default_level_change, harmonic_db, measured_latency, render, scaled,
    };
    use crate::rack::checks;
    use crate::testutil::{SR, gain_db_at, noise, rms, sine, to_db};

    fn console(character: f32, drive: f32, crosstalk: f32) -> Console {
        let mut fx = Console::new(SR);
        fx.set_param(0, character);
        fx.set_param(1, drive);
        fx.set_param(2, crosstalk);
        fx
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Console::new(sr)));
    }

    #[test]
    fn without_drive_and_crosstalk_only_the_latency_remains() {
        for character in [0.0, 1.0, 2.0] {
            let mut fx = console(character, 0.0, 0.0);
            let input = scaled(&noise(2_000, 5), 0.5);
            let out = render(&mut fx, &input);
            for (a, b) in input.iter().zip(&out[fx.latency_samples()..]) {
                assert!((a - b).abs() < 1e-6);
            }
        }
        let mut fx = Console::new(SR);
        assert_eq!(measured_latency(&mut fx), fx.latency_samples());
        assert_eq!(fx.latency_samples(), 31);
    }

    #[test]
    fn characters_differ_in_harmonics() {
        let level = |c, n| harmonic_db(&mut console(c, 0.8, 0.0), 500.0, 0.25, n);
        // Warm: der zweite Oberton fuehrt. Dicht: der dritte. Klar: beide am leisesten.
        assert!(level(1.0, 2) > level(1.0, 3) + 3.0);
        assert!(level(2.0, 3) > level(2.0, 2) + 3.0);
        assert!(level(0.0, 3) < level(2.0, 3) - 6.0);
        assert!(level(0.0, 2) < level(1.0, 2) - 6.0);
        assert!(level(1.0, 2) > -40.0, "{}", level(1.0, 2));
    }

    #[test]
    fn warm_tilts_the_response_gently() {
        let at = |f| gain_db_at(&mut console(1.0, 0.5, 0.0), f);
        let mid = at(900.0);
        assert!((0.3..2.0).contains(&(at(40.0) - mid)), "{}", at(40.0) - mid);
        assert!((-2.0..-0.3).contains(&(at(16_000.0) - mid)));
    }

    #[test]
    fn crosstalk_reaches_the_other_channel_and_rises_with_frequency() {
        let other = |freq, amount| {
            let mut fx = console(0.0, 0.0, amount);
            let mut l = sine(freq, 4_800);
            let mut r = vec![0.0; 4_800];
            fx.process(&mut l, &mut r);
            to_db(rms(&r[2_400..]) / rms(&l[2_400..]))
        };
        assert!(other(200.0, 0.0) < -100.0);
        let (low, high) = (other(200.0, 1.0), other(10_000.0, 1.0));
        assert!((low + 30.5).abs() < 1.0, "{low}");
        assert!((high - low - 5.5).abs() < 1.5, "{high}");
    }

    #[test]
    fn hiss_only_appears_when_noise_free_is_off() {
        let floor = |quiet| {
            let mut fx = Console::new(SR);
            fx.set_param(3, quiet);
            rms(&render(&mut fx, &vec![0.0; 4_800]))
        };
        assert_eq!(floor(1.0), 0.0);
        let hiss = to_db(floor(0.0));
        assert!((-95.0..-75.0).contains(&hiss), "{hiss}");
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut Console::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(Console::new, 0.02);
    }
}
