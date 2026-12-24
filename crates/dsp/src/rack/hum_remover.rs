//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, power_at, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> HumRemover {
        let mut fx = HumRemover::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    const DEFAULT: [f32; PARAMS.len()] = [0.0, 0.0, 7.0, 40.0, 25.0];

    /// Verstaerkung in dB je Ton, alle in einem Lauf. Gemessen in den 0,2 s nach 1,3 s
    /// Einschwingen, darin gehen Vielfache von 5 Hz auf.
    fn gains_db(values: [f32; PARAMS.len()], freqs: &[f32]) -> Vec<f32> {
        let mut input = vec![0.0; 72_000];
        for f in freqs {
            for (v, s) in input.iter_mut().zip(sine(*f, 72_000)) {
                *v += 0.1 * s;
            }
        }
        let (mut l, mut r) = (input.clone(), input.clone());
        build(values).process(&mut l, &mut r);
        let db =
            |f: &f32| to_db((power_at(&l[62_400..], *f) / power_at(&input[62_400..], *f)).sqrt());
        freqs.iter().map(db).collect()
    }

    fn gain_db(values: [f32; PARAMS.len()], freq: f32) -> f32 {
        gains_db(values, &[freq])[0]
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(HumRemover::new(sr)));
    }

    #[test]
    fn hum_and_its_harmonics_fall_by_the_chosen_depth() {
        let hum: Vec<f32> = (1..=8).map(|n| 50.0 * n as f32).collect();
        for (freq, gain) in hum.iter().zip(gains_db(DEFAULT, &hum)) {
            assert!((gain + 40.0).abs() < 1.0, "{freq}: {gain}");
        }
        let gain = gain_db([1.0, 0.0, 7.0, 20.0, 25.0], 120.0);
        assert!((gain + 20.0).abs() < 0.5, "{gain}");
    }

    #[test]
    fn tones_between_the_harmonics_and_above_stay() {
        let tones = [40.0, 75.0, 110.0, 440.0, 450.0, 1_000.0];
        for (freq, gain) in tones.iter().zip(gains_db(DEFAULT, &tones)) {
            assert!(gain.abs() < 0.3, "{freq}: {gain}");
        }
    }

    #[test]
    fn the_number_of_harmonics_limits_the_range() {
        let values = [0.0, 0.0, 2.0, 40.0, 25.0];
        let gains = gains_db(values, &[150.0, 200.0]);
        assert!(gains[0] < -39.0 && gains[1].abs() < 0.2, "{gains:?}");
    }

    #[test]
    fn fine_tuning_follows_a_shifted_mains_frequency() {
        assert!(gain_db([1.0, 0.0, 7.0, 40.0, 25.0], 57.0) > -3.0);
        assert!(gain_db([1.0, -3.0, 7.0, 40.0, 25.0], 57.0) < -39.0);
    }

    #[test]
    fn a_higher_q_narrows_the_notch() {
        let wide = gain_db([0.0, 0.0, 0.0, 40.0, 5.0], 55.0);
        let narrow = gain_db([0.0, 0.0, 0.0, 40.0, 50.0], 55.0);
        assert!(wide < -2.0 && narrow > -0.2, "{wide} {narrow}");
    }

    #[test]
    fn zero_depth_changes_nothing() {
        let input = noise(9_600, 1);
        let (mut l, mut r) = (input.clone(), input.clone());
        build([0.0, 0.0, 15.0, 0.0, 25.0]).process(&mut l, &mut r);
        assert_eq!(l, input);
    }

    #[test]
    fn defaults_keep_the_level() {
        let input = noise(24_000, 2);
        let (mut l, mut r) = (input.clone(), input.clone());
        HumRemover::new(SR).process(&mut l, &mut r);
        assert!(to_db(rms(&l) / rms(&input)).abs() < 0.5);
    }

    #[test]
    fn changes_glide_and_arrive_at_the_new_frequency() {
        let input = sine(60.0, 48_000);
        let out = run_with_change(&mut build(DEFAULT), &input, 9_720, |fx| {
            fx.set_param(0, 1.0);
            fx.set_param(4, 10.0);
        });
        assert!(max_step(&out) < 0.02, "{}", max_step(&out));
        assert!(to_db(rms(&out[43_200..])) < -40.0);
    }
}
