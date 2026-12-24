//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::rack::tuner::probe::{self, *};
    use crate::testutil::SR;

    #[test]
    fn passes_the_shared_checks() {
        checks::check(|sr| Box::new(Doubler::new(sr)));
    }

    #[test]
    fn the_jump_is_a_whole_number_of_periods() {
        for later in [false, true] {
            let mut fx = Doubler::new(48_000.0);
            let mut l: Vec<f32> = (0..9_600)
                .map(|i| (TAU * i as f32 / 210.0).sin() * 0.5)
                .collect();
            let mut r = l.clone();
            fx.process(&mut l, &mut r);
            let periods = fx.best_jump(1_500.0, later) / 210.0;
            assert!((periods - periods.round()).abs() < 0.005, "{periods}");
        }
    }

    #[test]
    fn doubler_detunes_each_side_for_good() {
        let x = voice(SR, 6.0, |_| 220.0);
        let mut fx = Doubler::new(SR);
        // Nur die Stimmen, 30 Cent, ohne Bewegung.
        for (i, v) in [(1, 30.0), (3, 0.0), (6, 0.0), (7, 0.0)] {
            fx.set_param(i, v);
        }
        let (l, r) = run(&mut fx, &x);
        for (out, want) in [(&l, -30.0), (&r, 30.0)] {
            for from in [48_000, 96_000, 192_000] {
                let part = &out[from..from + 96_000];
                let off = cents_off(part, SR, 220.0 * (want / 1_200.0_f64).exp2());
                println!("Doubler Soll {want:+} Cent, Fehler {off:.2} Cent");
                assert!(off.abs() < 1.5, "{want} ab {from}: {off}");
            }
            let quiet = out[24_000..]
                .chunks(2_400)
                .map(rms)
                .fold(f64::MAX, f64::min);
            assert!(db(quiet / rms(&x)) > -3.0, "Loch an der Naht: {quiet}");
        }
    }

    #[test]
    fn doubler_direct_signal_has_no_latency_and_width_zero_is_mono() {
        let mut x = vec![0.0; 9_600];
        x[0] = 1.0;
        let mut fx = Doubler::new(SR);
        let (l, _) = run(&mut fx, &x);
        assert_eq!((fx.latency_samples(), l[0]), (0, 1.0));
        assert!(l[1..480].iter().all(|v| v.abs() < 1e-6));
        assert!(l[480..].iter().any(|v| v.abs() > 0.05));
        let mut fx = Doubler::new(SR);
        for (i, v) in [(0, 2.0), (5, 0.0)] {
            fx.set_param(i, v);
        }
        let (l, r) = run(&mut fx, &voice(SR, 0.5, |_| 200.0));
        assert!(l.iter().zip(&r).all(|(a, b)| (a - b).abs() < 1e-5));
    }

    #[test]
    fn factory_settings_keep_the_level() {
        let gain = factory_gain_db(Box::new(Doubler::new(SR)));
        assert!(gain.abs() < 3.0, "{gain}");
    }

    #[test]
    fn moving_a_knob_does_not_click() {
        check_knobs(|| Box::new(Doubler::new(SR)));
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| {
            let mut fx = Doubler::new(sr);
            fx.set_param(0, 2.0);
            fx.set_param(1, 50.0);
            Box::new(fx)
        });
    }
}
