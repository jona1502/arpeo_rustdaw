#[cfg(test)]
mod tests {
    use super::*;
    use crate::eq_curve::{BandKind, BandSetting};

    fn near(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    fn band(kind: BandKind, freq: f32, q: f32, gain_db: f32, enabled: bool) -> BandSetting {
        BandSetting {
            kind,
            freq,
            q,
            gain_db,
            enabled,
        }
    }

    #[test]
    fn frequency_axis_is_logarithmic_from_20_hz_to_20_khz() {
        let w = 640.0;
        assert!(near(x_of_freq(20.0, w), 0.0, 1e-3));
        assert!(near(x_of_freq(20_000.0, w), w, 1e-2));
        // Eine Dekade ist ein Drittel der Breite.
        assert!(near(x_of_freq(200.0, w), w / 3.0, 1e-2));
        assert!(near(x_of_freq(2000.0, w), 2.0 * w / 3.0, 1e-2));
        // Ausserhalb und kaputt wird geklemmt.
        assert_eq!(x_of_freq(1.0, w), 0.0);
        assert_eq!(x_of_freq(100_000.0, w), w);
        assert_eq!(x_of_freq(f32::NAN, w), 0.0);
    }

    #[test]
    fn frequency_and_pixel_map_both_ways() {
        let w = 640.0;
        for hz in [20.0, 33.0, 100.0, 440.0, 1000.0, 7500.0, 20_000.0] {
            let back = freq_of_x(x_of_freq(hz, w), w);
            assert!(near(back, hz, hz * 1e-3), "{hz} {back}");
        }
        for x in [0.0, 1.0, 100.0, 320.0, 639.0, 640.0] {
            assert!(near(x_of_freq(freq_of_x(x, w), w), x, 1e-2), "{x}");
        }
        assert!(near(freq_of_x(-50.0, w), 20.0, 1e-3));
        assert!(near(freq_of_x(9999.0, w), 20_000.0, 1.0));
    }

    #[test]
    fn gain_axis_has_zero_in_the_middle_and_plus_at_the_top() {
        let h = 300.0;
        assert!(near(y_of_gain(0.0, h), 150.0, 1e-3));
        assert!(near(y_of_gain(DB_VIEW, h), 0.0, 1e-3));
        assert!(near(y_of_gain(-DB_VIEW, h), h, 1e-3));
        assert!(near(y_of_gain(100.0, h), 0.0, 1e-3), "geklemmt");
        for db in [-24.0, -7.5, 0.0, 3.0, 24.0] {
            assert!(near(gain_of_y(y_of_gain(db, h), h), db, 1e-3));
        }
        assert!(near(gain_of_y(-40.0, h), DB_VIEW, 1e-3));
        assert!(near(gain_of_y(900.0, h), -DB_VIEW, 1e-3));
    }

    #[test]
    fn spectrum_axis_runs_from_floor_at_the_bottom_to_top_at_the_top() {
        let h = 300.0;
        assert!(near(y_of_spec(SPEC_MAX_DB, h), 0.0, 1e-3));
        assert!(near(y_of_spec(SPEC_MIN_DB, h), h, 1e-3));
        assert!(near(y_of_spec(-1000.0, h), h, 1e-3));
        assert!(near(y_of_spec(f32::NAN, h), h, 1e-3));
    }

    #[test]
    fn dragging_a_node_gives_frequency_and_gain_clamped_to_the_view() {
        let (w, h) = (640.0, 300.0);
        let e = node_to_params(x_of_freq(1000.0, w), y_of_gain(6.0, h), w, h);
        assert!(near(e.freq, 1000.0, 1.0));
        assert!(near(e.gain_db, 6.0, 1e-2));
        let far = node_to_params(-100.0, -100.0, w, h);
        assert!(near(far.freq, 20.0, 1e-3));
        assert!(near(far.gain_db, DB_VIEW, 1e-3));
        let far = node_to_params(5000.0, 5000.0, w, h);
        assert!(near(far.freq, 20_000.0, 1.0));
        assert!(near(far.gain_db, -DB_VIEW, 1e-3));
        let bad = node_to_params(f32::NAN, f32::NAN, w, h);
        assert!(bad.freq.is_finite() && bad.gain_db.is_finite());
    }

    #[test]
    fn q_follows_the_wheel_and_the_alt_drag_in_the_knob_range() {
        assert!(q_after_wheel(1.0, 1.0) > 1.0);
        assert!(q_after_wheel(1.0, -1.0) < 1.0);
        assert!(near(q_after_wheel(1.0, 0.0), 1.0, 1e-6));
        assert!(near(q_after_wheel(19.9, 5.0), 20.0, 1e-4));
        assert!(near(q_after_wheel(0.11, -9.0), 0.1, 1e-4));
        assert_eq!(q_after_wheel(1.0, f32::NAN), 1.0);
        // Nach oben ziehen macht schmaler, nach unten breiter.
        assert!(q_after_drag(1.0, -30.0) > 1.0);
        assert!(q_after_drag(1.0, 30.0) < 1.0);
        assert!(near(q_after_drag(1.0, 0.0), 1.0, 1e-6));
        assert!(near(q_after_drag(1.0, -10_000.0), 20.0, 1e-4));
        assert!(near(q_after_drag(1.0, 10_000.0), 0.1, 1e-4));
    }

    #[test]
    fn hit_test_takes_the_nearest_node_within_the_radius() {
        let (w, h) = (640.0, 300.0);
        let bands = [
            band(BandKind::LowShelf, 100.0, 0.7, 0.0, true),
            band(BandKind::Peak, 1000.0, 1.0, 6.0, true),
            band(BandKind::Peak, 1100.0, 1.0, 6.0, false),
            band(BandKind::HighShelf, 8000.0, 0.7, -3.0, true),
        ];
        let at = |i: usize| {
            (
                x_of_freq(bands[i].freq, w),
                y_of_gain(bands[i].gain_db, h),
            )
        };
        let (x, y) = at(1);
        assert_eq!(hit_node(&bands, (x, y), w, h), Some(1));
        assert_eq!(hit_node(&bands, (x + 3.0, y - 3.0), w, h), Some(1));
        // Ein abgeschaltetes Band bleibt greifbar, damit man es wieder einschalten kann.
        let (x, y) = at(2);
        assert_eq!(hit_node(&bands, (x + 1.0, y), w, h), Some(2));
        let (x, y) = at(3);
        assert_eq!(hit_node(&bands, (x, y), w, h), Some(3));
        assert_eq!(hit_node(&bands, (x, y + NODE_HIT_RADIUS * 2.0), w, h), None);
        assert_eq!(hit_node(&[], (10.0, 10.0), w, h), None);
    }

    #[test]
    fn bins_map_to_log_columns_with_the_peak_in_the_right_one() {
        let sr = 48_000.0;
        let mut bins = vec![-100.0f32; 2049];
        // Bin 96 liegt bei 1125 Hz.
        bins[96] = -20.0;
        let mut cols = vec![0.0f32; 512];
        bins_to_columns(&bins, sr, &mut cols);
        let (at, max) = cols
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .unwrap();
        assert!(near(*max, -20.0, 1e-3));
        let want = (x_of_freq(1125.0, 512.0)).floor() as usize;
        assert!(at.abs_diff(want) <= 1, "{at} {want}");
    }

    #[test]
    fn low_columns_narrower_than_a_bin_interpolate_instead_of_gapping() {
        let sr = 48_000.0;
        // Rampe ueber die Bins: unten gibt es mehr Spalten als Bins.
        let bins: Vec<f32> = (0..2049).map(|i| -100.0 + i as f32 * 0.01).collect();
        let mut cols = vec![0.0f32; 1024];
        bins_to_columns(&bins, sr, &mut cols);
        assert!(cols.iter().all(|v| v.is_finite()));
        // Monoton steigend, keine Spruenge nach unten.
        for w in cols.windows(2) {
            assert!(w[1] >= w[0] - 1e-3, "{w:?}");
        }
        assert!(cols[0] >= -100.0 && *cols.last().unwrap() <= -79.0);
    }

    #[test]
    fn bad_bins_give_the_floor() {
        let mut cols = vec![1.0f32; 16];
        bins_to_columns(&[], 48_000.0, &mut cols);
        assert!(cols.iter().all(|&v| v == SPEC_MIN_DB));
        bins_to_columns(&[f32::NAN; 2049], 48_000.0, &mut cols);
        assert!(cols.iter().all(|&v| v == SPEC_MIN_DB));
        bins_to_columns(&[-10.0; 2049], f32::NAN, &mut cols);
        assert!(cols.iter().all(|&v| v == SPEC_MIN_DB));
    }

    #[test]
    fn smoothing_attacks_fast_and_releases_slowly() {
        let mut s = SpectrumSmoother::new(1);
        let up = [-20.0];
        s.update(&up, 0.1);
        let gap = -20.0 - SPEC_MIN_DB;
        assert!(s.levels()[0] > SPEC_MIN_DB + 0.9 * gap, "{}", s.levels()[0]);
        for _ in 0..30 {
            s.update(&up, 0.1);
        }
        assert!(near(s.levels()[0], -20.0, 0.1));
        // Loslassen: nach 0,1 s noch fast oben, nach 2 s fast unten.
        let down = [SPEC_MIN_DB];
        s.update(&down, 0.1);
        assert!(s.levels()[0] > -20.0 - 0.25 * gap);
        for _ in 0..19 {
            s.update(&down, 0.1);
        }
        assert!(s.levels()[0] < SPEC_MIN_DB + 0.05 * gap, "{}", s.levels()[0]);
    }

    #[test]
    fn smoothing_is_frame_rate_independent() {
        let mut a = SpectrumSmoother::new(1);
        let mut b = SpectrumSmoother::new(1);
        for _ in 0..10 {
            a.update(&[-30.0], 0.1);
        }
        for _ in 0..100 {
            b.update(&[-30.0], 0.01);
        }
        assert!(near(a.levels()[0], b.levels()[0], 0.01));
    }

    #[test]
    fn smoothing_ignores_bad_input() {
        let mut s = SpectrumSmoother::new(2);
        s.update(&[f32::NAN, -30.0], 0.1);
        assert!(s.levels().iter().all(|v| v.is_finite()));
        s.update(&[-30.0, -30.0], f32::NAN);
        s.update(&[-30.0, -30.0], -1.0);
        assert!(s.levels().iter().all(|v| v.is_finite()));
        // Eine andere Laenge aendert nichts und stuerzt nicht.
        s.update(&[-30.0], 0.1);
    }

    #[test]
    fn peak_hold_stays_then_falls_and_never_drops_below_the_level() {
        let mut s = SpectrumSmoother::new(1);
        for _ in 0..20 {
            s.update(&[-20.0], 0.05);
        }
        let top = s.peaks()[0];
        assert!(near(top, s.levels()[0], 1.0) || top >= s.levels()[0]);
        // Stille: waehrend der Haltezeit bleibt die Spitze, danach faellt sie.
        let hold_steps = (PEAK_HOLD_S / 0.05) as usize - 4;
        for _ in 0..hold_steps {
            s.update(&[SPEC_MIN_DB], 0.05);
        }
        assert!(near(s.peaks()[0], top, 1e-3), "gehalten");
        for _ in 0..200 {
            s.update(&[SPEC_MIN_DB], 0.05);
        }
        assert!(s.peaks()[0] < top - 20.0, "gefallen");
        assert!(s.peaks()[0] >= s.levels()[0]);
    }

    #[test]
    fn reset_drops_everything_to_the_floor() {
        let mut s = SpectrumSmoother::new(3);
        s.update(&[-10.0, -10.0, -10.0], 0.5);
        s.reset();
        assert!(s.levels().iter().all(|&v| v == SPEC_MIN_DB));
        assert!(s.peaks().iter().all(|&v| v == SPEC_MIN_DB));
    }

    #[test]
    fn tooltip_shows_frequency_gain_and_q() {
        let b = band(BandKind::Peak, 1500.0, 1.0, 3.0, true);
        let t = tooltip("Peak 2", &b);
        assert_eq!(t, "Peak 2  1.50 kHz  +3.0 dB  Q 1.00");
        let b = band(BandKind::LowShelf, 100.0, 0.707, -6.5, true);
        assert_eq!(tooltip("Low Shelf", &b), "Low Shelf  100 Hz  -6.5 dB  Q 0.71");
        let off = band(BandKind::Peak, 1500.0, 1.0, 0.0, false);
        assert!(tooltip("Peak 1", &off).ends_with("(aus)"));
    }
}
