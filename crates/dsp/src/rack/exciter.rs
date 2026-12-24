//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, power_at, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> Exciter {
        let mut fx = Exciter::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    /// Letzte 0,5 s des Ausgangs, gerade Frequenzen gehen darin auf.
    fn settled(values: [f32; PARAMS.len()], input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        build(values).process(&mut l, &mut r);
        l.split_off(l.len() - 24_000)
    }

    /// Pegel von `freq` in dB, 0 dB ist ein Sinus mit Amplitude 1.
    fn level(x: &[f32], freq: f32) -> f32 {
        to_db((4.0 * power_at(x, freq)).sqrt())
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Exciter::new(sr)));
    }

    #[test]
    fn without_amount_or_mix_nothing_changes() {
        let input = noise(9_600, 1);
        for values in [
            [4_000.0, 0.0, 0.0, 0.5, 1.0, 0.0],
            [4_000.0, 1.0, 1.0, 0.5, 0.0, 0.0],
        ] {
            let (mut l, mut r) = (input.clone(), input.clone());
            build(values).process(&mut l, &mut r);
            assert_eq!(l, input);
        }
    }

    #[test]
    fn color_chooses_even_or_odd_harmonics() {
        let input = sine(5_000.0, 36_000);
        let even = settled([3_000.0, 1.0, 0.0, 0.0, 1.0, 0.0], &input);
        let odd = settled([3_000.0, 1.0, 0.0, 1.0, 1.0, 0.0], &input);
        assert!(level(&even, 10_000.0) > -8.0, "{}", level(&even, 10_000.0));
        assert!(level(&even, 15_000.0) < -45.0, "{}", level(&even, 15_000.0));
        assert!(level(&odd, 15_000.0) > -8.0, "{}", level(&odd, 15_000.0));
        assert!(level(&odd, 10_000.0) < -45.0, "{}", level(&odd, 10_000.0));
    }

    #[test]
    fn mids_only_act_when_chosen() {
        let input = sine(2_000.0, 36_000);
        let off = settled([4_000.0, 0.0, 0.0, 0.0, 1.0, 0.0], &input);
        let on = settled([4_000.0, 0.0, 1.0, 0.0, 1.0, 0.0], &input);
        assert!(level(&off, 4_000.0) < -90.0);
        assert!(level(&on, 4_000.0) > -10.0, "{}", level(&on, 4_000.0));
    }

    #[test]
    fn aliases_stay_far_below_the_tone() {
        for (corner, freq, color) in [
            (1_500.0, 10_000.0, 1.0),
            (1_500.0, 12_500.0, 1.0),
            (1_500.0, 15_000.0, 1.0),
            (1_500.0, 14_000.0, 0.0),
            (12_000.0, 9_000.0, 1.0),
            (12_000.0, 11_000.0, 0.0),
        ] {
            let out = settled([corner, 1.0, 1.0, color, 1.0, 0.0], &sine(freq, 36_000));
            // Alles, was unter 20 kHz nicht der Ton oder sein echter Oberton ist.
            for bin in 1..100 {
                let f = bin as f32 * 200.0;
                if (f - freq).abs() > 1.0 && (f - 2.0 * freq).abs() > 1.0 {
                    assert!(level(&out, f) < -50.0, "{freq}: {f} Hz {}", level(&out, f));
                }
            }
        }
    }

    #[test]
    fn harmonics_follow_the_input_level() {
        let values = [3_000.0, 1.0, 0.0, 0.0, 1.0, 0.0];
        let quiet: Vec<f32> = sine(5_000.0, 36_000).iter().map(|v| v * 0.01).collect();
        let loud = level(&settled(values, &sine(5_000.0, 36_000)), 10_000.0);
        assert!((loud - level(&settled(values, &quiet), 10_000.0) - 40.0).abs() < 0.2);
    }

    #[test]
    fn defaults_brighten_but_keep_the_level() {
        let input = noise(36_000, 3);
        let out = settled(PARAMS.map(|p| p.default), &input);
        let change = to_db(rms(&out) / rms(&input));
        assert!(change > 0.0 && change < 3.0, "{change}");
    }

    #[test]
    fn changes_glide() {
        let input = sine(200.0, 9_600);
        let out = run_with_change(
            &mut build([1_500.0, 0.0, 0.0, 0.0, 1.0, 0.0]),
            &input,
            4_860,
            |fx| {
                fx.set_param(1, 1.0);
                fx.set_param(2, 1.0);
                fx.set_param(5, -6.0);
            },
        );
        assert!(max_step(&out) < 0.04, "{}", max_step(&out));
    }
}
