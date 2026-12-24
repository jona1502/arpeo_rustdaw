//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::amp::tests::{
        assert_no_clicks, default_level_change, harmonic_db, measured_latency, render, scaled,
    };
    use crate::rack::checks;
    use crate::testutil::{SR, noise, sine};

    const OPTO: f32 = 0.0;
    const BUS: f32 = 2.0;
    const TUBE: f32 = 3.0;

    /// Ohne Farbe und Ausgleich, Schwelle -30 dB.
    fn comp(kind: f32, settings: &[(usize, f32)]) -> VintageComp {
        let mut fx = VintageComp::new(SR);
        for (i, v) in [(0, kind), (1, -30.0), (5, 0.0), (6, 0.0)] {
            fx.set_param(i, v);
        }
        settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
        fx
    }

    /// Spielt `secs` lang einen Sinus mit `db` Spitze und liefert die Absenkung am Ende.
    fn play(fx: &mut VintageComp, db: f32, secs: f32) -> f32 {
        let tone = scaled(&sine(1_000.0, (secs * SR) as usize), db_to_lin(db));
        render(fx, &tone);
        fx.gain_reduction_db()
    }

    /// Zeit in ms, bis die Absenkung in Stille auf `share` gefallen ist.
    fn release_ms(fx: &mut VintageComp, share: f32) -> f32 {
        let start = fx.gain_reduction_db();
        let mut ms = 0.0;
        while fx.gain_reduction_db() > start * share && ms < 4_000.0 {
            play(fx, -200.0, 0.002);
            ms += 2.0;
        }
        ms
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(VintageComp::new(sr)));
    }

    #[test]
    fn below_the_threshold_only_the_latency_remains() {
        for kind in 0..4 {
            let mut fx = comp(kind as f32, &[(1, 0.0)]);
            let input = scaled(&noise(2_000, 5), 0.05);
            let out = render(&mut fx, &input);
            for (a, b) in input.iter().zip(&out[fx.latency_samples()..]) {
                assert!((a - b).abs() < 1e-6);
            }
        }
        let mut fx = VintageComp::new(SR);
        assert_eq!((measured_latency(&mut fx), fx.latency_samples()), (31, 31));
    }

    #[test]
    fn mix_blends_the_delayed_input_without_comb_filtering() {
        let mut fx = comp(FET, &[(7, 0.0)]);
        let input = scaled(&noise(2_000, 5), 0.5);
        let out = render(&mut fx, &input);
        for (a, b) in input.iter().zip(&out[31..]) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn ratios_reduce_as_the_curve_says() {
        // 20 dB ueber der Schwelle, weit ausserhalb des Knies.
        for (choice, ratio) in RATIOS.into_iter().enumerate() {
            let mut fx = comp(BUS, &[(2, choice as f32)]);
            let got = play(&mut fx, -10.0, 0.25);
            let want = 20.0 * (1.0 - 1.0 / ratio);
            assert!((got - want).abs() < 0.7, "{ratio}: {got} {want}");
        }
    }

    #[test]
    fn fet_attacks_far_faster_than_opto() {
        // Anteil der Absenkung nach 1 ms gegen den eingeschwungenen Wert, beide ganz schnell.
        let share = |kind| {
            let mut fx = comp(kind, &[(3, 0.0)]);
            let early = play(&mut fx, -10.0, 0.001);
            early / play(&mut fx, -10.0, 0.2)
        };
        assert!(share(FET) > 0.8, "{}", share(FET));
        assert!(share(OPTO) < 0.2, "{}", share(OPTO));
    }

    #[test]
    fn opto_releases_in_two_stages_that_depend_on_the_program() {
        let after = |secs, share| {
            let mut fx = comp(OPTO, &[]);
            play(&mut fx, -10.0, secs);
            release_ms(&mut fx, share)
        };
        // Nach langer Absenkung geht der erste Teil schnell, der Rest dauert viel laenger.
        let (first, rest) = (after(1.5, 0.6), after(1.5, 0.2));
        assert!(first < 120.0, "{first}");
        assert!(rest > 10.0 * first, "{first} {rest}");
        // Nach einem kurzen Stoss ist der traege Speicher leer.
        assert!(after(0.03, 0.2) < 0.3 * rest);
    }

    #[test]
    fn bus_release_slows_down_for_dense_material() {
        let after = |secs| {
            let mut fx = comp(BUS, &[(3, 0.2), (4, 0.2)]);
            play(&mut fx, -10.0, secs);
            release_ms(&mut fx, 0.3)
        };
        assert!(
            after(2.0) > 2.0 * after(0.05),
            "{} {}",
            after(2.0),
            after(0.05)
        );
    }

    #[test]
    fn tube_ratio_grows_with_the_level() {
        let slope = |low: f32, high: f32| {
            let at = |db| play(&mut comp(TUBE, &[(2, 4.0)]), db, 0.3);
            (at(high) - at(low)) / (high - low)
        };
        let (gentle, steep) = (slope(-29.0, -26.0), slope(-9.0, -6.0));
        assert!(gentle < 0.3, "{gentle}");
        assert!(steep > 0.7, "{steep}");
    }

    #[test]
    fn colour_adds_harmonics_and_all_buttons_adds_more() {
        let third =
            |settings: &[(usize, f32)]| harmonic_db(&mut comp(FET, settings), 1_000.0, 0.25, 3);
        let clean = third(&[(1, 0.0), (5, 0.0)]);
        let dirty = third(&[(1, 0.0), (5, 1.0)]);
        assert!(clean < -90.0, "{clean}");
        assert!(dirty > -40.0, "{dirty}");
        assert!(third(&[(1, 0.0), (5, 1.0), (2, ALL_BUTTONS)]) > dirty + 3.0);
        // Die Roehre faerbt vorwiegend gerade.
        let tube = |n| harmonic_db(&mut comp(TUBE, &[(1, 0.0), (5, 1.0)]), 1_000.0, 0.25, n);
        assert!(tube(2) > tube(3));
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut VintageComp::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(VintageComp::new, 0.03);
    }
}
