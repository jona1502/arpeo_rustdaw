//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::amp::tests::{
        assert_no_clicks, default_level_change, harmonic_db, measured_latency, render, scaled,
    };
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, sine, to_db};

    /// Ohne Gleichlauf Schwankung, dazu die genannten Regler.
    fn steady(settings: &[(usize, f32)]) -> Tape {
        let mut fx = Tape::new(SR);
        fx.set_param(3, 0.0);
        fx.set_param(4, 0.0);
        settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
        fx
    }

    /// Verstaerkung in dB bei `freq` fuer einen Sinus mit -12 dB.
    fn gain_at(settings: &[(usize, f32)], freq: f32) -> f32 {
        let input = scaled(&sine(freq, 9_600), 0.25);
        let out = render(&mut steady(settings), &input);
        to_db(rms(&out[4_800..]) / rms(&input[4_800..]))
    }

    /// Groesste Abweichung der Tonhoehe in Cent, aus den Abstaenden der Nulldurchgaenge.
    fn pitch_swing_cents(wow: f32, flutter: f32) -> f32 {
        let mut fx = steady(&[(3, wow), (4, flutter)]);
        let out = render(&mut fx, &scaled(&sine(3_000.0, 40_000), 0.25));
        let crossings: Vec<f32> = out
            .windows(2)
            .enumerate()
            .skip(2_000)
            .filter(|(_, w)| w[0] <= 0.0 && w[1] > 0.0)
            .map(|(i, w)| i as f32 - 2_000.0 + w[0] / (w[0] - w[1]))
            .collect();
        // Am Anfang bewegen sich alle Schwingungen am schnellsten. Ueber 50 Perioden gemittelt, sonst zaehlt das Rauschen der Interpolation.
        crossings
            .windows(51)
            .map(|w| (1_200.0 * ((w[50] - w[0]) / 800.0).log2()).abs())
            .fold(0.0, f32::max)
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Tape::new(sr)));
    }

    #[test]
    fn latency_is_measured_and_fixed_and_dry_is_untouched() {
        let mut fx = steady(&[(1, 2.0)]);
        let lag = fx.latency_samples();
        assert!(measured_latency(&mut fx).abs_diff(lag) <= 1);
        let mut dry = steady(&[(6, 0.0)]);
        let input = scaled(&noise(2_000, 5), 0.5);
        let out = render(&mut dry, &input);
        for (a, b) in input.iter().zip(&out[lag..]) {
            assert!((a - b).abs() < 1e-6);
        }
        dry.set_sample_rate(96_000.0);
        assert_eq!(dry.latency_samples(), lag);
    }

    #[test]
    fn speeds_differ_in_head_bump_and_top_end() {
        let at = |speed, f| gain_at(&[(1, speed)], f) - gain_at(&[(1, speed)], 1_000.0);
        for (speed, s) in SPEEDS.iter().enumerate() {
            let bump = at(speed as f32, s.bump_hz);
            assert!((bump - s.bump_db).abs() < 0.8, "{speed}: {bump}");
        }
        assert!(at(0.0, 14_000.0) < at(1.0, 14_000.0) - 2.0);
        assert!(at(1.0, 14_000.0) < at(2.0, 14_000.0) - 0.5);
        assert!(at(2.0, 10_000.0) > -2.0, "{}", at(2.0, 10_000.0));
    }

    #[test]
    fn input_drives_the_tape_and_highs_saturate_first() {
        let third = |db, f| harmonic_db(&mut steady(&[(0, db)]), f, 0.25, 3);
        assert!(third(18.0, 500.0) > third(0.0, 500.0) + 10.0);
        assert!(third(18.0, 500.0) > -30.0, "{}", third(18.0, 500.0));
        // Ein lauter hoher Ton wird staerker gestaucht als ein tiefer.
        let squash = |f| {
            let level = |x: f32| {
                let out = render(&mut steady(&[(0, 9.0)]), &scaled(&sine(f, 9_600), x));
                to_db(rms(&out[4_800..]))
            };
            level(0.05) + 20.0 - level(0.5)
        };
        assert!(squash(6_000.0) > squash(300.0) + 1.0);
    }

    #[test]
    fn less_bias_widens_the_loop_and_distorts_quiet_signals() {
        let third = |bias| harmonic_db(&mut steady(&[(2, bias)]), 500.0, 0.05, 3);
        assert!(
            third(0.0) > third(1.0) + 15.0,
            "{} {}",
            third(0.0),
            third(1.0)
        );
    }

    #[test]
    fn the_curve_shows_hysteresis() {
        // Auf dem Weg nach oben liegt der Ausgang tiefer als auf dem Weg nach unten.
        let mut c = Channel::new(SR, 60);
        let m = Magnet::new(1.0, MAX_LOOP);
        let loop_: Vec<f32> = sine(100.0, 960)
            .iter()
            .map(|x| c.magnetise(*x, &m))
            .collect();
        let (up, down) = (loop_[480], loop_[720]);
        assert!(down - up > 0.02, "{up} {down}");
    }

    #[test]
    fn wow_and_flutter_bend_the_pitch_a_little() {
        assert!(pitch_swing_cents(0.0, 0.0) < 0.2);
        let (wow, flutter) = (pitch_swing_cents(1.0, 0.0), pitch_swing_cents(0.0, 1.0));
        assert!((3.0..12.0).contains(&wow), "{wow}");
        assert!((2.0..8.0).contains(&flutter), "{flutter}");
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut Tape::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(Tape::new, 0.02);
    }
}
