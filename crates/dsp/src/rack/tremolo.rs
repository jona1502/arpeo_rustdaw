//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, rms, run_with_change, sine, to_db};

    /// Verstaerkung beider Kanaele ueber `len` Samples, gemessen an einem Gleichsignal.
    fn gains(values: [f32; PARAMS.len()], len: usize) -> (Vec<f32>, Vec<f32>) {
        let (mut l, mut r) = (vec![1.0; len], vec![1.0; len]);
        build(values).process(&mut l, &mut r);
        (l, r)
    }

    fn build(values: [f32; PARAMS.len()]) -> Tremolo {
        let mut fx = Tremolo::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    fn range(x: &[f32]) -> (f32, f32) {
        x.iter()
            .fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(*v), hi.max(*v)))
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Tremolo::new(sr)));
    }

    #[test]
    fn zero_depth_changes_nothing() {
        let input = noise(4_800, 1);
        for kind in [0.0, 1.0] {
            let (mut l, mut r) = (input.clone(), input.clone());
            build([kind, 5.0, 0.0, 0.0, 90.0]).process(&mut l, &mut r);
            assert!(l.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-6));
            assert!(r.iter().zip(&input).all(|(a, b)| (a - b).abs() < 1e-6));
        }
    }

    #[test]
    fn depth_sets_the_lowest_level_in_every_shape() {
        for shape in 0..4 {
            let (l, _) = gains([0.0, 4.0, 0.75, shape as f32, 0.0], 48_000);
            let (lo, hi) = range(&l);
            assert!(
                (lo - 0.25).abs() < 0.03 && (hi - 1.0).abs() < 0.03,
                "{lo} {hi}"
            );
        }
    }

    #[test]
    fn the_rate_counts_cycles_per_second() {
        let (l, _) = gains([0.0, 7.0, 1.0, 0.0, 0.0], 96_000);
        let rises = l.windows(2).filter(|w| w[0] < 0.5 && w[1] >= 0.5).count();
        assert!((13..=14).contains(&rises), "{rises}");
    }

    #[test]
    fn an_offset_of_180_degrees_alternates_the_channels() {
        let (l, r) = gains([0.0, 4.0, 1.0, 0.0, 180.0], 48_000);
        for (a, b) in l.iter().zip(&r) {
            assert!((a + b - 1.0).abs() < 0.01, "{a} {b}");
        }
    }

    #[test]
    fn panorama_moves_the_signal_and_keeps_its_power() {
        let (l, r) = gains([1.0, 2.0, 1.0, 0.0, 0.0], 48_000);
        for (a, b) in l.iter().zip(&r) {
            assert!((a * a + b * b - 2.0).abs() < 0.02, "{a} {b}");
        }
        assert!(range(&l).0 < 0.02 && range(&r).0 < 0.02);
    }

    #[test]
    fn defaults_keep_the_level() {
        let (l, _) = gains(PARAMS.map(|p| p.default), 48_000);
        assert!(to_db(rms(&l)).abs() < 3.0);
    }

    #[test]
    fn edges_and_changes_do_not_click() {
        let input = sine(100.0, 14_400);
        let out = run_with_change(
            &mut build([0.0, 10.0, 1.0, 2.0, 0.0]),
            &input,
            7_300,
            |fx| {
                fx.set_param(0, 1.0);
                fx.set_param(3, 3.0);
                fx.set_param(4, 90.0);
            },
        );
        assert!(max_step(&out) < 0.04, "{}", max_step(&out));
    }
}
