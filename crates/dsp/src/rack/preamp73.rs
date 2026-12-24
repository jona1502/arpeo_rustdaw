//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::amp::tests::{
        assert_no_clicks, default_level_change, harmonic_db, measured_latency, render, scaled,
    };
    use crate::rack::checks;
    use crate::testutil::{SR, gain_db_at, noise};

    /// Ohne Drive, dazu die genannten Regler.
    fn clean(settings: &[(usize, f32)]) -> Preamp73 {
        let mut fx = Preamp73::new(SR);
        fx.set_param(6, 0.0);
        settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
        fx
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Preamp73::new(sr)));
    }

    #[test]
    fn without_drive_the_input_comes_back_after_the_latency() {
        let mut fx = clean(&[]);
        let input = scaled(&noise(3_000, 5), 0.5);
        let out = render(&mut fx, &input);
        let lag = fx.latency_samples();
        assert_eq!(lag, 31);
        for (a, b) in input.iter().zip(&out[lag..]) {
            assert!((a - b).abs() < 1e-5, "{a} {b}");
        }
        assert_eq!(measured_latency(&mut Preamp73::new(SR)), lag);
    }

    #[test]
    fn high_pass_falls_by_18_db_per_octave() {
        for (choice, hz) in [(2.0, 80.0), (3.0, 160.0), (4.0, 300.0)] {
            let at = |f| gain_db_at(&mut clean(&[(0, choice)]), f);
            assert!((at(hz) + 3.0).abs() < 0.7, "{hz}: {}", at(hz));
            let slope = at(hz / 2.0) - at(hz / 4.0);
            assert!((slope - 18.0).abs() < 1.5, "{hz}: {slope}");
            assert!(at(hz * 8.0).abs() < 0.3);
        }
    }

    #[test]
    fn bands_boost_and_cut_at_their_frequencies() {
        let at = |s: &[(usize, f32)], f| gain_db_at(&mut clean(s), f);
        assert!((at(&[(1, 2.0), (2, 12.0)], 30.0) - 12.0).abs() < 1.0);
        assert!(at(&[(1, 2.0), (2, 12.0)], 2_000.0).abs() < 0.5);
        for (choice, hz) in MID_HZ.into_iter().enumerate() {
            let gain = at(&[(3, choice as f32), (4, -9.0)], hz);
            assert!((gain + 9.0).abs() < 0.3, "{hz}: {gain}");
        }
        assert!((at(&[(5, 10.0)], 20_000.0) - 10.0).abs() < 2.0);
        assert!(at(&[(5, 10.0)], 1_000.0).abs() < 0.5);
    }

    #[test]
    fn drive_adds_mostly_odd_harmonics_and_hits_lows_first() {
        let level = |f, n, drive| harmonic_db(&mut clean(&[(6, drive)]), f, 0.25, n);
        assert!(level(1_000.0, 3, 0.0) < -90.0);
        let (second, third) = (level(1_000.0, 2, 0.8), level(1_000.0, 3, 0.8));
        assert!((-40.0..-15.0).contains(&third), "{third}");
        assert!(second < third - 3.0 && second > -60.0, "{second} {third}");
        assert!(level(50.0, 3, 0.4) > level(1_000.0, 3, 0.4) + 6.0);
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut Preamp73::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(Preamp73::new, 0.02);
    }
}
