//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> Plate {
        let mut fx = Plate::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    /// Antwort auf einen Impuls, nur Hall.
    fn impulse(decay: f32, predelay: f32, damping: f32, len: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![0.0; len], vec![0.0; len]);
        (l[0], r[0]) = (1.0, 1.0);
        build([decay, predelay, damping, 20.0, 1.0, 1.0]).process(&mut l, &mut r);
        (l, r)
    }

    /// Abklingzeit in Sekunden aus der Energie, die nach jedem Zeitpunkt noch kommt.
    fn decay_secs(x: &[f32]) -> f32 {
        let mut left: Vec<f64> = x.iter().map(|v| f64::from(*v).powi(2)).collect();
        for i in (0..left.len() - 1).rev() {
            left[i] += left[i + 1];
        }
        let at = |db: f64| {
            let goal = left[0] * 10f64.powf(db / 10.0);
            left.iter().position(|v| *v <= goal).unwrap() as f32
        };
        2.0 * (at(-35.0) - at(-5.0)) / SR
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Plate::new(sr)));
    }

    #[test]
    fn mix_zero_is_the_dry_signal() {
        let input = noise(9_600, 1);
        let mut values = PARAMS.map(|p| p.default);
        values[5] = 0.0;
        let (mut l, mut r) = (input.clone(), input.clone());
        build(values).process(&mut l, &mut r);
        assert_eq!(l, input);
    }

    #[test]
    fn the_tail_decays_in_the_chosen_time() {
        for decay in [400.0, 800.0, 1_500.0] {
            let (l, _) = impulse(decay, 0.0, 0.0, (decay * 48.0) as usize);
            let measured = decay_secs(&l) * 1_000.0;
            assert!((measured / decay - 1.0).abs() < 0.1, "{decay}: {measured}");
        }
    }

    #[test]
    fn damping_shortens_the_highs_only() {
        let (l, _) = impulse(1_000.0, 0.0, 0.6, 48_000);
        let band = |freq: f32| {
            let mut f = Biquad::new(SR, FilterKind::BandPass, freq, 4.0, 0.0);
            decay_secs(&l.iter().map(|v| f.process_sample(*v)).collect::<Vec<_>>())
        };
        // Bei 6 kHz bleiben 1 - 0,85 * 0,6 = 49 Prozent der Zeit.
        let (low, high) = (band(300.0), band(6_000.0));
        assert!((low - 1.0).abs() < 0.15, "{low}");
        assert!((high - 0.49).abs() < 0.1, "{high}");
    }

    #[test]
    fn the_tail_is_dense_after_a_few_milliseconds() {
        // Anteil der Werte ausserhalb der Standardabweichung, bei dichtem Rauschen 0,317.
        let (l, _) = impulse(2_000.0, 0.0, 0.0, 24_000);
        for from in [3_840, 9_600, 19_200] {
            let part = &l[from..from + 960];
            let sigma = rms(part);
            let share = part.iter().filter(|v| v.abs() > sigma).count() as f32 / 960.0;
            assert!(share / 0.317 > 0.8, "ab {from}: {share}");
        }
    }

    #[test]
    fn predelay_shifts_the_onset_and_counts_as_silent_gap() {
        let onset = |ms: f32| {
            let (l, _) = impulse(1_000.0, ms, 0.0, 19_200);
            l.iter().position(|v| v.abs() > 1e-5).unwrap()
        };
        // Die Bewegung der Leitungen steht 150 ms spaeter etwas anders.
        assert!(onset(150.0).abs_diff(onset(0.0) + 7_200) <= 8);
        let fx = build([1_000.0, 150.0, 0.0, 20.0, 1.0, 1.0]);
        assert!(fx.silent_gap_ms() * 48.0 > onset(150.0) as f32);
    }

    #[test]
    fn width_goes_from_mono_to_independent_sides() {
        let (l, r) = impulse(1_000.0, 0.0, 0.0, 24_000);
        let product: f32 = l.iter().zip(&r).map(|(a, b)| a * b).sum();
        let similar = product / (rms(&l) * rms(&r) * 24_000.0);
        assert!(similar.abs() < 0.25, "{similar}");
        let mut fx = build([1_000.0, 0.0, 0.0, 20.0, 0.0, 1.0]);
        let (mut l, mut r) = (noise(9_600, 1), noise(9_600, 2));
        fx.process(&mut l, &mut r);
        assert_eq!(l, r);
    }

    #[test]
    fn the_high_pass_keeps_bass_out_of_the_tail() {
        let level = |cut: f32| {
            let (mut l, mut r) = (sine(60.0, 48_000), sine(60.0, 48_000));
            build([1_000.0, 0.0, 0.0, cut, 1.0, 1.0]).process(&mut l, &mut r);
            rms(&l[24_000..])
        };
        assert!(to_db(level(500.0) / level(20.0)) < -30.0);
    }

    #[test]
    fn the_wet_level_does_not_depend_on_the_decay() {
        let level = |decay: f32| {
            let (mut l, mut r) = (noise(72_000, 3), noise(72_000, 4));
            build([decay, 0.0, 0.0, 20.0, 1.0, 1.0]).process(&mut l, &mut r);
            rms(&l[48_000..])
        };
        let ratio = to_db(level(300.0) / level(1_500.0));
        assert!(ratio.abs() < 1.5, "{ratio}");
    }

    #[test]
    fn defaults_keep_the_level() {
        let input = noise(48_000, 5);
        let (mut l, mut r) = (input.clone(), noise(48_000, 6));
        Plate::new(SR).process(&mut l, &mut r);
        let change = to_db(rms(&l[24_000..]) / rms(&input[24_000..]));
        assert!((0.0..3.0).contains(&change), "{change}");
    }

    #[test]
    fn changes_do_not_click() {
        let input: Vec<f32> = sine(100.0, 48_000).iter().map(|v| v * 0.5).collect();
        let mut values = PARAMS.map(|p| p.default);
        values[5] = 0.5;
        let out = run_with_change(&mut build(values), &input, 24_000, |fx| {
            fx.set_param(0, 6_000.0);
            fx.set_param(1, 60.0);
            fx.set_param(2, 1.0);
            fx.set_param(4, 0.0);
            fx.set_param(5, 0.2);
        });
        assert!(max_step(&out) < 0.03, "{}", max_step(&out));
    }
}
