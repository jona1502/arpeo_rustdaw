//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, gain_db_at, max_step, noise, rms, run_with_change, sine, to_db};

    fn build(values: [f32; PARAMS.len()]) -> AutoFilter {
        let mut fx = AutoFilter::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    /// Stehendes Filter ohne LFO und Huellkurve.
    fn still(kind: f32, freq: f32, resonance: f32) -> [f32; PARAMS.len()] {
        [kind, freq, resonance, 1.0, 0.0, 0.0, 5.0, 100.0, 1.0]
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(AutoFilter::new(sr)));
    }

    #[test]
    fn mix_zero_is_the_dry_signal() {
        let input = noise(4_800, 1);
        let mut values = PARAMS.map(|p| p.default);
        values[8] = 0.0;
        let (mut l, mut r) = (input.clone(), input.clone());
        build(values).process(&mut l, &mut r);
        assert_eq!(l, input);
    }

    #[test]
    fn each_kind_keeps_its_own_range() {
        // Bei Resonanz 0,35 ist der Verlust im Durchlassbereich unter 1 dB.
        let gain = |kind, freq| gain_db_at(&mut build(still(kind, 1_000.0, 0.35)), freq);
        assert!(gain(0.0, 100.0).abs() < 1.0 && gain(0.0, 10_000.0) < -30.0);
        assert!(gain(1.0, 10_000.0).abs() < 1.0 && gain(1.0, 100.0) < -30.0);
        assert!(gain(2.0, 1_000.0).abs() < 0.3);
        assert!(gain(2.0, 100.0) < -15.0 && gain(2.0, 10_000.0) < -15.0);
    }

    #[test]
    fn resonance_lifts_the_cutoff_against_the_passband() {
        let peak = |res| {
            gain_db_at(&mut build(still(0.0, 1_000.0, res)), 1_000.0)
                - gain_db_at(&mut build(still(0.0, 1_000.0, res)), 100.0)
        };
        assert!(peak(0.0) < -3.0);
        assert!(peak(1.0) > 20.0, "{}", peak(1.0));
        assert!(gain_db_at(&mut build(still(2.0, 1_000.0, 1.0)), 1_000.0).abs() < 1.0);
    }

    #[test]
    fn the_lfo_opens_and_closes_the_filter_at_its_rate() {
        let mut values = still(0.0, 1_000.0, 0.0);
        (values[3], values[4]) = (4.0, 1.0);
        let (mut l, mut r) = (sine(2_000.0, 48_000), sine(2_000.0, 48_000));
        build(values).process(&mut l, &mut r);
        let levels: Vec<f32> = l.chunks(480).map(rms).collect();
        let hi = levels.iter().copied().fold(0.0, f32::max);
        let lo = levels.iter().copied().fold(1.0, f32::min);
        assert!(to_db(hi / lo) > 25.0, "{}", to_db(hi / lo));
        let mid = (hi * lo).sqrt();
        let rises = levels
            .windows(2)
            .filter(|w| w[0] < mid && w[1] >= mid)
            .count();
        assert_eq!(rises, 4);
    }

    #[test]
    fn the_envelope_opens_or_closes_with_the_level() {
        let gain = |amount: f32, level: f32| {
            let mut values = still(0.0, 500.0, 0.0);
            values[5] = amount;
            let input: Vec<f32> = sine(1_000.0, 24_000).iter().map(|v| v * level).collect();
            let (mut l, mut r) = (input.clone(), input.clone());
            build(values).process(&mut l, &mut r);
            to_db(rms(&l[12_000..]) / rms(&input[12_000..]))
        };
        assert!(gain(1.0, 0.8) > gain(1.0, 0.01) + 6.0);
        assert!(gain(-1.0, 0.8) < gain(-1.0, 0.01) - 20.0);
    }

    #[test]
    fn defaults_keep_the_level_of_music() {
        let input: Vec<f32> = [(60.0, 0.3), (220.0, 0.25), (880.0, 0.15), (3_520.0, 0.08)]
            .into_iter()
            .fold(vec![0.0; 48_000], |acc, (f, g)| {
                acc.iter()
                    .zip(sine(f, 48_000))
                    .map(|(a, s)| a + g * s)
                    .collect()
            });
        let (mut l, mut r) = (input.clone(), input.clone());
        AutoFilter::new(SR).process(&mut l, &mut r);
        let change = to_db(rms(&l) / rms(&input));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn changes_of_kind_and_frequency_do_not_click() {
        let input = sine(200.0, 9_600);
        let out = run_with_change(&mut build(still(0.0, 2_000.0, 0.0)), &input, 4_860, |fx| {
            fx.set_param(0, 1.0);
            fx.set_param(0, 2.0);
            fx.set_param(1, 200.0);
            fx.set_param(2, 0.5);
        });
        assert!(max_step(&out) < 0.04, "{}", max_step(&out));
    }
}
