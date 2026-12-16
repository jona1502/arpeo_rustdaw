//! Biquad Filter nach dem RBJ Audio EQ Cookbook (transponierte Direktform II).

use crate::effect::Effect;

/// Filtertyp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    LowPass,
    HighPass,
    BandPass,
    Notch,
    Peak,
    LowShelf,
    HighShelf,
    AllPass,
}

/// Mono Biquad mit geglaetteten Koeffizienten.
pub struct Biquad {
    _kind: FilterKind,
}

impl Biquad {
    /// Neuer Filter, Koeffizienten stehen sofort auf dem Zielwert.
    pub fn new(_sr: f32, kind: FilterKind, _freq: f32, _q: f32, _gain_db: f32) -> Self {
        Self { _kind: kind }
    }

    /// Wechselt den Typ, der Uebergang wird geglaettet.
    pub fn set_kind(&mut self, _kind: FilterKind) {
        todo!("implemented in next commit")
    }

    /// Setzt Frequenz (Hz), Guete und Pegel (dB). Der Uebergang wird geglaettet.
    pub fn set_params(&mut self, _freq: f32, _q: f32, _gain_db: f32) {
        todo!("implemented in next commit")
    }

    /// Springt ohne Glaettung auf die Zielkoeffizienten.
    pub fn snap(&mut self) {
        todo!("implemented in next commit")
    }

    /// Loescht den Filterspeicher.
    pub fn reset(&mut self) {
        todo!("implemented in next commit")
    }

    /// Ungueltige Abtastraten werden ignoriert.
    pub fn set_sample_rate(&mut self, _sr: f32) {
        todo!("implemented in next commit")
    }

    /// Verarbeitet ein Sample.
    pub fn process_sample(&mut self, _x: f32) -> f32 {
        todo!("implemented in next commit")
    }

    /// Verarbeitet einen Puffer.
    pub fn process(&mut self, _buf: &mut [f32]) {
        todo!("implemented in next commit")
    }
}

/// Zwei Biquads mit gleichen Parametern fuer Links und Rechts.
pub struct StereoBiquad {
    _left: Biquad,
}

impl StereoBiquad {
    pub fn new(sr: f32, kind: FilterKind, freq: f32, q: f32, gain_db: f32) -> Self {
        Self {
            _left: Biquad::new(sr, kind, freq, q, gain_db),
        }
    }

    pub fn set_kind(&mut self, _kind: FilterKind) {
        todo!("implemented in next commit")
    }

    pub fn set_params(&mut self, _freq: f32, _q: f32, _gain_db: f32) {
        todo!("implemented in next commit")
    }

    pub fn snap(&mut self) {
        todo!("implemented in next commit")
    }
}

impl Effect for StereoBiquad {
    fn reset(&mut self) {
        todo!("implemented in next commit")
    }

    fn set_sample_rate(&mut self, _sr: f32) {
        todo!("implemented in next commit")
    }

    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {
        todo!("implemented in next commit")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, gain_db_at, rms, sine};

    const ALL: [FilterKind; 8] = [
        FilterKind::LowPass,
        FilterKind::HighPass,
        FilterKind::BandPass,
        FilterKind::Notch,
        FilterKind::Peak,
        FilterKind::LowShelf,
        FilterKind::HighShelf,
        FilterKind::AllPass,
    ];

    fn filter(kind: FilterKind, freq: f32, q: f32, gain_db: f32) -> StereoBiquad {
        StereoBiquad::new(SR, kind, freq, q, gain_db)
    }

    const BUTTER: f32 = std::f32::consts::FRAC_1_SQRT_2;

    #[test]
    #[ignore = "implemented in next commit"]
    fn lowpass_response() {
        let mut f = filter(FilterKind::LowPass, 1000.0, BUTTER, 0.0);
        assert!(gain_db_at(&mut f, 100.0).abs() < 0.5);
        assert!((gain_db_at(&mut f, 1000.0) + 3.0).abs() < 0.5);
        assert!(gain_db_at(&mut f, 10_000.0) < -20.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn highpass_response() {
        let mut f = filter(FilterKind::HighPass, 1000.0, BUTTER, 0.0);
        assert!(gain_db_at(&mut f, 10_000.0).abs() < 0.5);
        assert!((gain_db_at(&mut f, 1000.0) + 3.0).abs() < 0.5);
        assert!(gain_db_at(&mut f, 100.0) < -20.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bandpass_response() {
        let mut f = filter(FilterKind::BandPass, 1000.0, 1.0, 0.0);
        assert!(gain_db_at(&mut f, 1000.0).abs() < 0.5);
        assert!(gain_db_at(&mut f, 100.0) < -15.0);
        assert!(gain_db_at(&mut f, 10_000.0) < -15.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn notch_response() {
        let mut f = filter(FilterKind::Notch, 1000.0, 1.0, 0.0);
        assert!(gain_db_at(&mut f, 1000.0) < -30.0);
        assert!(gain_db_at(&mut f, 100.0).abs() < 1.0);
        assert!(gain_db_at(&mut f, 10_000.0).abs() < 1.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn peak_boosts_and_cuts_at_center() {
        let mut f = filter(FilterKind::Peak, 1000.0, 4.0, 6.0);
        assert!((gain_db_at(&mut f, 1000.0) - 6.0).abs() < 0.3);
        assert!(gain_db_at(&mut f, 100.0).abs() < 0.5);
        assert!(gain_db_at(&mut f, 10_000.0).abs() < 0.5);
        let mut f = filter(FilterKind::Peak, 1000.0, 4.0, -6.0);
        assert!((gain_db_at(&mut f, 1000.0) + 6.0).abs() < 0.3);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn low_shelf_response() {
        let mut f = filter(FilterKind::LowShelf, 1000.0, BUTTER, 6.0);
        assert!((gain_db_at(&mut f, 100.0) - 6.0).abs() < 0.7);
        assert!((gain_db_at(&mut f, 1000.0) - 3.0).abs() < 0.7);
        assert!(gain_db_at(&mut f, 10_000.0).abs() < 0.7);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn high_shelf_response() {
        let mut f = filter(FilterKind::HighShelf, 1000.0, BUTTER, -6.0);
        assert!((gain_db_at(&mut f, 10_000.0) + 6.0).abs() < 0.7);
        assert!((gain_db_at(&mut f, 1000.0) + 3.0).abs() < 0.7);
        assert!(gain_db_at(&mut f, 100.0).abs() < 0.7);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn allpass_keeps_level() {
        let mut f = filter(FilterKind::AllPass, 1000.0, 1.0, 0.0);
        for freq in [100.0, 1000.0, 10_000.0] {
            assert!(gain_db_at(&mut f, freq).abs() < 0.1, "freq {freq}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn extreme_params_stay_finite_and_bounded() {
        let bad = [
            0.0,
            -1.0,
            1.0,
            1e9,
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1e-30,
        ];
        let noise = sine(997.0, 2400);
        for kind in ALL {
            for &freq in &bad {
                for &q in &bad {
                    for &g in &[1e6, -1e6, f32::NAN] {
                        let mut f = filter(kind, freq, q, g);
                        let mut l = noise.clone();
                        let mut r = noise.clone();
                        f.process(&mut l, &mut r);
                        assert!(
                            l.iter()
                                .chain(r.iter())
                                .all(|v| v.is_finite() && v.abs() < 1e4),
                            "{kind:?} f={freq} q={q} g={g}"
                        );
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nan_input_gives_finite_output_and_recovers() {
        for kind in ALL {
            let mut f = filter(kind, 1000.0, 1.0, 6.0);
            let mut l = [0.5, f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 0.1, 0.2];
            let mut r = l;
            f.process(&mut l, &mut r);
            assert!(l.iter().chain(r.iter()).all(|v| v.is_finite()), "{kind:?}");
            let mut l = sine(1000.0, 4800);
            let mut r = l.clone();
            f.process(&mut l, &mut r);
            assert!(rms(&l) > 0.01 || kind == FilterKind::Notch, "{kind:?}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_clears_state() {
        let mut f = filter(FilterKind::LowPass, 200.0, 8.0, 0.0);
        let mut l = sine(200.0, 2000);
        let mut r = l.clone();
        f.process(&mut l, &mut r);
        assert!(rms(&l) > 0.1);
        f.reset();
        let mut l = [0.0; 256];
        let mut r = [0.0; 256];
        f.process(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|v| *v == 0.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn parameter_change_settles_on_new_response() {
        let mut f = filter(FilterKind::LowPass, 1000.0, BUTTER, 0.0);
        let _ = gain_db_at(&mut f, 100.0);
        f.set_params(5000.0, BUTTER, 0.0);
        let mut fresh = filter(FilterKind::LowPass, 5000.0, BUTTER, 0.0);
        let _ = gain_db_at(&mut f, 100.0);
        let a = gain_db_at(&mut f, 5000.0);
        let b = gain_db_at(&mut fresh, 5000.0);
        assert!((a - b).abs() < 0.1, "{a} vs {b}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn parameter_change_is_smooth() {
        let mut f = Biquad::new(SR, FilterKind::LowPass, 8000.0, BUTTER, 0.0);
        let mut warm = sine(200.0, 4800);
        f.process(&mut warm);
        f.set_params(300.0, BUTTER, 0.0);
        let mut x = sine(200.0, 2400);
        f.process(&mut x);
        let max_step = x
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0, f32::max);
        // Sinus 200 Hz hat maximal 2*pi*200/48000 = 0.026 pro Sample.
        assert!(max_step < 0.05, "step {max_step}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn rapid_parameter_sweep_stays_stable() {
        for kind in ALL {
            let mut f = Biquad::new(SR, kind, 1000.0, 10.0, 12.0);
            let input = sine(440.0, 9600);
            let mut peak = 0.0f32;
            for (i, x) in input.iter().enumerate() {
                if i % 3 == 0 {
                    let fr = if i % 2 == 0 { 30.0 } else { 20_000.0 };
                    f.set_params(fr, 10.0, 12.0);
                }
                let y = f.process_sample(*x);
                assert!(y.is_finite(), "{kind:?}");
                peak = peak.max(y.abs());
            }
            assert!(peak < 100.0, "{kind:?} peak {peak}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn channels_are_independent() {
        let mut f = filter(FilterKind::LowPass, 1000.0, BUTTER, 0.0);
        let mut l = sine(500.0, 1024);
        let mut r = [0.0; 1024];
        f.process(&mut l, &mut r);
        assert!(r.iter().all(|v| *v == 0.0));
        assert!(rms(&l) > 0.1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn unequal_lengths_do_not_panic() {
        let mut f = filter(FilterKind::Peak, 1000.0, 1.0, 3.0);
        let mut l = [0.1; 8];
        let mut r = [0.1; 3];
        f.process(&mut l, &mut r);
        f.process(&mut [], &mut r);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn invalid_sample_rate_is_ignored() {
        let mut f = filter(FilterKind::LowPass, 1000.0, BUTTER, 0.0);
        f.set_sample_rate(f32::NAN);
        f.set_sample_rate(0.0);
        f.set_sample_rate(-1.0);
        assert!(gain_db_at(&mut f, 100.0).abs() < 0.5);
        assert!(gain_db_at(&mut f, 10_000.0) < -20.0);
    }
}
