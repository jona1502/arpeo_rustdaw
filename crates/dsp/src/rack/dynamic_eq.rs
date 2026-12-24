//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::super::multiband::probe::{
        assert_no_clicks, assert_no_latency, gain_at, run, scaled, secs, tail_gain, tone,
    };
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, gain_db_at, noise};

    /// Alle Bereiche auf 0, die Gains stehen schon dort.
    fn neutral() -> DynamicEq {
        let mut eq = DynamicEq::new(SR);
        for band in 0..BANDS {
            eq.set_param(band * PER_BAND + 4, 0.0);
        }
        eq
    }

    /// Nur Band 3 bei 3 kHz bewegt sich, Schwelle -30 dB.
    fn one_band(range: f32) -> DynamicEq {
        let mut eq = neutral();
        eq.set_param(2 * PER_BAND + 4, range);
        eq
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(DynamicEq::new(sr)));
    }

    #[test]
    fn knobs_do_not_click() {
        assert_no_clicks(|| DynamicEq::new(SR));
    }

    #[test]
    fn neutral_returns_the_input_bit_for_bit() {
        let input = noise(4_000, 5);
        assert_eq!(run(&mut neutral(), &input), input);
        assert_no_latency(&mut neutral());
    }

    #[test]
    fn static_gain_is_exact_in_the_middle_and_gone_far_away() {
        for db in [12.0, -12.0] {
            let build = || {
                let mut eq = neutral();
                eq.set_param(2 * PER_BAND + 2, db);
                eq
            };
            assert!((gain_db_at(&mut build(), 3_000.0) - db).abs() < 0.2);
            assert!(gain_db_at(&mut build(), 150.0).abs() < 0.3);
        }
    }

    #[test]
    fn loud_tones_move_the_band_and_quiet_ones_do_not() {
        for range in [-10.0, 10.0] {
            let quiet = tone(3_000.0, -36.0, secs(0.6));
            let loud = tone(3_000.0, -8.0, secs(0.6));
            let q = tail_gain(&quiet, &run(&mut one_band(range), &quiet));
            let l = tail_gain(&loud, &run(&mut one_band(range), &loud));
            assert!(q.abs() < 0.1, "{range}: {q}");
            assert!((l - range).abs() < 0.3, "{range}: {l}");
        }
    }

    #[test]
    fn a_loud_neighbour_outside_the_band_is_ignored() {
        let n = secs(0.6);
        let input: Vec<f32> = tone(100.0, -6.0, n)
            .iter()
            .zip(tone(3_000.0, -40.0, n))
            .map(|(a, b)| a + b)
            .collect();
        let db = gain_at(&input, &run(&mut one_band(-12.0), &input), 3_000.0);
        assert!(db.abs() < 1.0, "{db}");
    }

    #[test]
    fn attack_and_release_set_the_pace() {
        let start = |ms| {
            let mut eq = one_band(-12.0);
            eq.set_param(ATTACK, ms);
            let input = tone(3_000.0, -6.0, secs(0.02));
            tail_gain(&input, &run(&mut eq, &input))
        };
        assert!(start(1.0) < -9.0 && start(200.0) > -2.5);
        let after = |ms| {
            let mut eq = one_band(-12.0);
            eq.set_param(RELEASE, ms);
            run(&mut eq, &tone(3_000.0, -6.0, secs(0.4)));
            let quiet = tone(3_000.0, -50.0, secs(0.2));
            tail_gain(&quiet, &run(&mut eq, &quiet))
        };
        assert!(after(20.0) > -0.5 && after(1_000.0) < -7.0);
    }

    #[test]
    fn default_keeps_the_level() {
        let input = scaled(&noise(secs(0.6), 3), -8.0);
        let db = tail_gain(&input, &run(&mut DynamicEq::new(SR), &input));
        assert!(db.abs() < 3.0, "{db}");
    }
}
