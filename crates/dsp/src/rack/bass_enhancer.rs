//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, power_at, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> BassEnhancer {
        let mut fx = BassEnhancer::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    /// Ausgang im eingeschwungenen Zustand, 1 s lang, damit jede ganze Frequenz aufgeht.
    fn settled(values: [f32; PARAMS.len()], input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        build(values).process(&mut l, &mut r);
        l.split_off(l.len() - 48_000)
    }

    /// Pegel von `freq` in dB, 0 dB ist ein Sinus mit Amplitude 1.
    fn level(x: &[f32], freq: f32) -> f32 {
        to_db((4.0 * power_at(x, freq)).sqrt())
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(BassEnhancer::new(sr)));
    }

    #[test]
    fn neutral_settings_change_nothing() {
        let input = noise(9_600, 1);
        let (mut l, mut r) = (input.clone(), input.clone());
        build([90.0, 0.0, 1.0, 0.0, 0.0]).process(&mut l, &mut r);
        assert!(l.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-6));
    }

    #[test]
    fn a_low_note_gains_its_second_to_fifth_harmonic() {
        let out = settled([90.0, 1.0, 1.0, 0.0, 0.0], &sine(50.0, 72_000));
        for (n, floor) in [(2.0, -8.0), (3.0, -8.0), (4.0, -12.0), (5.0, -15.0)] {
            assert!(
                level(&out, 50.0 * n) > floor,
                "{n}: {}",
                level(&out, 50.0 * n)
            );
        }
        // Weitere Vielfache bleiben klein, Toene dazwischen gibt es nicht.
        assert!(level(&out, 300.0) < -20.0, "{}", level(&out, 300.0));
        for freq in [75.0, 125.0, 275.0, 990.0] {
            assert!(level(&out, freq) < -60.0, "{freq}: {}", level(&out, freq));
        }
    }

    #[test]
    fn the_amount_of_harmonics_follows_the_input_level() {
        let quiet: Vec<f32> = sine(50.0, 72_000).iter().map(|v| v * 0.01).collect();
        let values = [90.0, 1.0, 1.0, 0.0, 0.0];
        let loud = level(&settled(values, &sine(50.0, 72_000)), 100.0);
        assert!((loud - level(&settled(values, &quiet), 100.0) - 40.0).abs() < 0.2);
    }

    #[test]
    fn the_original_bass_can_be_removed_while_its_harmonics_stay() {
        let out = settled([120.0, 1.0, 0.0, 0.0, 0.0], &sine(50.0, 72_000));
        assert!(level(&out, 50.0) < -13.0, "{}", level(&out, 50.0));
        assert!(level(&out, 150.0) > -8.0, "{}", level(&out, 150.0));
        let high = settled([120.0, 0.0, 0.0, 0.0, 0.0], &sine(2_000.0, 72_000));
        assert!(level(&high, 2_000.0).abs() < 0.1);
    }

    #[test]
    fn the_sub_is_one_octave_below_the_note() {
        let out = settled([90.0, 0.0, 1.0, 1.0, 0.0], &sine(80.0, 72_000));
        assert!(level(&out, 40.0) > -8.0, "{}", level(&out, 40.0));
        assert!(level(&out, 120.0) < level(&out, 40.0) - 15.0);
    }

    #[test]
    fn highs_stay_untouched() {
        let out = settled([90.0, 1.0, 1.0, 1.0, 0.0], &sine(3_000.0, 72_000));
        assert!((rms(&out) / rms(&sine(3_000.0, 48_000)) - 1.0).abs() < 1e-3);
    }

    #[test]
    fn defaults_keep_the_level() {
        let input: Vec<f32> = [(55.0, 0.4), (220.0, 0.2), (1_760.0, 0.1)]
            .into_iter()
            .fold(vec![0.0; 72_000], |acc, (f, g)| {
                acc.iter()
                    .zip(sine(f, 72_000))
                    .map(|(a, s)| a + g * s)
                    .collect()
            });
        let out = settled(PARAMS.map(|p| p.default), &input);
        assert!(to_db(rms(&out) / rms(&input)).abs() < 3.0);
    }

    #[test]
    fn changes_glide() {
        let input: Vec<f32> = sine(60.0, 19_200).iter().map(|v| v * 0.5).collect();
        let values = [90.0, 0.0, 1.0, 0.0, 0.0];
        let out = run_with_change(&mut build(values), &input, 9_700, |fx| {
            fx.set_param(1, 1.0);
            fx.set_param(2, 0.0);
            fx.set_param(3, 1.0);
        });
        assert!(max_step(&out) < 0.05, "{}", max_step(&out));
    }
}
