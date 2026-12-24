//! Platzhalter.

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::amp::tests::{assert_no_clicks, default_level_change, render, scaled};
    use crate::rack::checks;
    use crate::testutil::{SR, gain_db_at, noise, rms, sine, to_db};

    /// Alles aus, dazu die genannten Regler.
    fn open(settings: &[(usize, f32)]) -> ChannelStrip {
        let mut fx = ChannelStrip::new(SR);
        fx.set_param(0, LOW_CUT_HZ.0);
        fx.set_param(12, 1.0);
        fx.set_param(14, 0.0);
        settings.iter().for_each(|(i, v)| fx.set_param(*i, *v));
        fx
    }

    fn at(settings: &[(usize, f32)], freq: f32) -> f32 {
        gain_db_at(&mut open(settings), freq)
    }

    /// Pegel am Ende eines Sinus mit `db` Spitze, gegen den Eingang.
    fn change_db(fx: &mut ChannelStrip, db: f32) -> f32 {
        let input = scaled(&sine(1_000.0, 24_000), db_to_lin(db));
        let out = render(fx, &input);
        to_db(rms(&out[19_200..]) / rms(&input[19_200..]))
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(ChannelStrip::new(sr)));
    }

    #[test]
    fn everything_off_is_transparent_and_without_latency() {
        let input = scaled(&noise(2_000, 5), 0.9);
        let out = render(&mut open(&[]), &input);
        for (a, b) in input.iter().zip(&out) {
            assert!((a - b).abs() < 1e-6);
        }
        assert_eq!(ChannelStrip::new(SR).latency_samples(), 0);
    }

    #[test]
    fn cut_filters_fall_by_12_db_per_octave() {
        let low = |f| at(&[(0, 200.0)], f);
        assert!((low(200.0) + 3.0).abs() < 0.3);
        assert!((low(50.0) - low(25.0) - 12.0).abs() < 1.0);
        let high = |f| at(&[(1, 3_000.0)], f);
        assert!((high(3_000.0) + 3.0).abs() < 0.3);
        assert!(high(12_000.0) < -23.0);
    }

    #[test]
    fn each_band_moves_its_own_range() {
        for (gain, freq, hz, probe) in [
            (3, 4, 150.0, 30.0),
            (5, 6, 800.0, 800.0),
            (7, 8, 4_000.0, 4_000.0),
            (9, 10, 5_000.0, 18_000.0),
        ] {
            let boosted = at(&[(gain, 10.0), (freq, hz)], probe);
            assert!((boosted - 10.0).abs() < 0.7, "{gain}: {boosted}");
            let far = if hz < 1_000.0 { 15_000.0 } else { 100.0 };
            assert!(at(&[(gain, 10.0), (freq, hz)], far).abs() < 0.5);
        }
    }

    #[test]
    fn gate_closes_below_its_threshold_only() {
        let gated = |db| change_db(&mut open(&[(2, -40.0)]), db);
        assert!(gated(-20.0).abs() < 0.1);
        assert!(
            (gated(-60.0) + GATE_RANGE_DB).abs() < 1.0,
            "{}",
            gated(-60.0)
        );
        assert!(change_db(&mut open(&[]), -90.0).abs() < 0.1);
    }

    #[test]
    fn compressor_follows_threshold_and_ratio() {
        let squeezed = |db| change_db(&mut open(&[(11, -30.0), (12, 4.0)]), db);
        // 20 dB ueber der Schwelle bei 4:1 sind 15 dB weniger, die Rueckstellung nimmt etwas weg.
        assert!((squeezed(-10.0) + 15.0).abs() < 1.5, "{}", squeezed(-10.0));
        assert!(squeezed(-40.0).abs() < 0.1);
    }

    #[test]
    fn default_keeps_the_level() {
        let change = default_level_change(&mut ChannelStrip::new(SR));
        assert!(change.abs() < 3.0, "{change}");
    }

    #[test]
    fn turning_controls_does_not_click() {
        assert_no_clicks(ChannelStrip::new, 0.02);
    }
}
