//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> Imager {
        let mut fx = Imager::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    const NEUTRAL: [f32; PARAMS.len()] = [1.0, 1.0, 600.0, 0.0, 20.0, 0.0];

    /// Verstaerkung der Seite in dB bei `freq`.
    fn side_db(values: [f32; PARAMS.len()], freq: f32) -> f32 {
        let input = sine(freq, 24_000);
        let mut l = input.clone();
        let mut r: Vec<f32> = input.iter().map(|v| -v).collect();
        build(values).process(&mut l, &mut r);
        let side: Vec<f32> = l.iter().zip(&r).map(|(a, b)| 0.5 * (a - b)).collect();
        to_db(rms(&side[12_000..]) / rms(&input[12_000..]))
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Imager::new(sr)));
    }

    #[test]
    fn neutral_settings_change_nothing() {
        let (a, b) = (noise(9_600, 1), noise(9_600, 2));
        let (mut l, mut r) = (a.clone(), b.clone());
        build(NEUTRAL).process(&mut l, &mut r);
        for (x, y) in l.iter().chain(&r).zip(a.iter().chain(&b)) {
            assert!((x - y).abs() < 1e-6);
        }
    }

    #[test]
    fn the_mono_sum_survives_every_width_rotation_and_mono_range() {
        for values in [
            [0.0, 2.0, 900.0, 45.0, 200.0, 0.0],
            [2.0, 0.0, 300.0, -30.0, 20.0, 0.0],
            [1.7, 0.4, 5_000.0, 10.0, 500.0, 0.0],
        ] {
            let (a, b) = (noise(9_600, 3), noise(9_600, 4));
            let (mut l, mut r) = (a.clone(), b.clone());
            build(values).process(&mut l, &mut r);
            for i in 0..a.len() {
                assert!((l[i] + r[i] - a[i] - b[i]).abs() < 2e-6, "{values:?} {i}");
            }
        }
    }

    #[test]
    fn low_and_high_width_act_on_their_own_range() {
        let values = [0.5, 2.0, 600.0, 0.0, 20.0, 0.0];
        // Der sanfte Uebergang wirkt bei 40 Hz noch mit knapp 1 dB.
        assert!((side_db(values, 40.0) + 6.0).abs() < 1.0);
        assert!((side_db(values, 9_000.0) - 6.0).abs() < 0.3);
    }

    #[test]
    fn below_the_mono_frequency_the_side_is_gone() {
        let values = [1.0, 1.0, 600.0, 0.0, 120.0, 0.0];
        assert!(side_db(values, 40.0) < -36.0);
        assert!((side_db(values, 120.0) + 3.0).abs() < 0.3);
        assert!(side_db(values, 1_000.0).abs() < 0.1);
    }

    #[test]
    fn full_rotation_puts_the_centre_on_one_side() {
        let input = sine(440.0, 4_800);
        for (angle, loud_left) in [(45.0, true), (-45.0, false)] {
            let (mut l, mut r) = (input.clone(), input.clone());
            build([1.0, 1.0, 600.0, angle, 20.0, 0.0]).process(&mut l, &mut r);
            let (loud, quiet) = if loud_left { (&l, &r) } else { (&r, &l) };
            assert!(rms(quiet) < 1e-5 && rms(loud) > 1.0);
        }
    }

    #[test]
    fn defaults_keep_the_level() {
        let (mut l, mut r) = (noise(24_000, 5), noise(24_000, 6));
        let before = rms(&l);
        Imager::new(SR).process(&mut l, &mut r);
        assert!(to_db(rms(&l) / before).abs() < 3.0);
    }

    #[test]
    fn changes_glide() {
        let input = sine(100.0, 9_600);
        let out = run_with_change(&mut build(NEUTRAL), &input, 4_920, |fx| {
            fx.set_param(3, 45.0);
            fx.set_param(5, -12.0);
        });
        assert!(max_step(&out) < 0.03, "{}", max_step(&out));
    }
}
