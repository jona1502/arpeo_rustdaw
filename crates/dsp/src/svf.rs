//! Zustandsvariablen Filter (Cytomic/Simper TPT) mit Tiefpass, Hochpass und Bandpass.

/// Filtertyp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterMode {
    LowPass,
    HighPass,
    BandPass,
}

/// Mono Filter, Grenzfrequenz darf pro Sample moduliert werden.
#[derive(Clone, Debug)]
pub struct Svf;

impl Svf {
    /// Neuer Filter, Tiefpass, 1 kHz, mittlere Resonanz.
    pub fn new(_sample_rate: f32) -> Self {
        Self
    }

    /// Waehlt den Filtertyp.
    pub fn set_mode(&mut self, _mode: FilterMode) {
        unimplemented!()
    }

    /// Setzt Grenzfrequenz in Hz und Resonanz von 0 bis 1.
    pub fn set_params(&mut self, _cutoff_hz: f32, _resonance: f32) {
        unimplemented!()
    }

    /// Setzt nur die Grenzfrequenz, fuer Modulation pro Sample.
    pub fn set_cutoff(&mut self, _cutoff_hz: f32) {
        unimplemented!()
    }

    /// Loescht den Zustand.
    pub fn reset(&mut self) {
        unimplemented!()
    }

    /// Filtert ein Sample.
    pub fn process(&mut self, _input: f32) -> f32 {
        unimplemented!()
    }

    /// Filtert einen Block in place bei konstanten Parametern.
    pub fn process_block(&mut self, _buf: &mut [f32]) {
        unimplemented!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    const SR: f32 = 48_000.0;

    /// Verstaerkung eines Sinus in dB nach dem Einschwingen.
    fn gain_db(mode: FilterMode, cutoff: f32, res: f32, hz: f32) -> f32 {
        let mut f = Svf::new(SR);
        f.set_mode(mode);
        f.set_params(cutoff, res);
        let n = 9600;
        let mut sum_in = 0.0f64;
        let mut sum_out = 0.0f64;
        for i in 0..n {
            let x = (i as f32 * hz / SR * TAU).sin();
            let y = f.process(x);
            if i >= n / 2 {
                sum_in += (x * x) as f64;
                sum_out += (y * y) as f64;
            }
        }
        10.0 * (sum_out / sum_in).log10() as f32
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn lowpass_passes_low_and_cuts_high() {
        assert!(gain_db(FilterMode::LowPass, 1000.0, 0.0, 100.0).abs() < 0.5);
        assert!(gain_db(FilterMode::LowPass, 1000.0, 0.0, 8000.0) < -30.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn highpass_passes_high_and_cuts_low() {
        assert!(gain_db(FilterMode::HighPass, 1000.0, 0.0, 10_000.0).abs() < 0.5);
        assert!(gain_db(FilterMode::HighPass, 1000.0, 0.0, 100.0) < -30.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bandpass_peaks_at_cutoff() {
        let at = gain_db(FilterMode::BandPass, 1000.0, 0.5, 1000.0);
        assert!(at > gain_db(FilterMode::BandPass, 1000.0, 0.5, 100.0) + 10.0);
        assert!(at > gain_db(FilterMode::BandPass, 1000.0, 0.5, 10_000.0) + 10.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn resonance_raises_gain_at_cutoff() {
        let low = gain_db(FilterMode::LowPass, 1000.0, 0.0, 1000.0);
        let high = gain_db(FilterMode::LowPass, 1000.0, 0.9, 1000.0);
        assert!(high > low + 10.0, "{low} {high}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn per_sample_cutoff_modulation_is_stable() {
        for mode in [
            FilterMode::LowPass,
            FilterMode::HighPass,
            FilterMode::BandPass,
        ] {
            let mut f = Svf::new(SR);
            f.set_mode(mode);
            f.set_params(1000.0, 1.0);
            let mut peak = 0.0f32;
            let mut seed = 1u32;
            for i in 0..48_000 {
                seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                // Sprunghafte Grenzfrequenz von 5 Hz bis ueber Nyquist.
                let cutoff = 5.0 + (seed >> 8) as f32 / 16_777_216.0 * 40_000.0;
                f.set_cutoff(cutoff);
                let x = if i % 2 == 0 { 1.0 } else { -1.0 };
                let y = f.process(x);
                assert!(y.is_finite(), "{mode:?} bei {i}");
                peak = peak.max(y.abs());
            }
            assert!(peak < 100.0, "{mode:?} {peak}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn invalid_input_does_not_poison_state() {
        let mut f = Svf::new(SR);
        f.set_params(f32::NAN, f32::NAN);
        f.process(f32::NAN);
        f.process(f32::INFINITY);
        f.set_params(1000.0, 0.3);
        let y = f.process(0.5);
        assert!(y.is_finite());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reset_clears_state() {
        let mut f = Svf::new(SR);
        for _ in 0..100 {
            f.process(1.0);
        }
        f.reset();
        let mut g = Svf::new(SR);
        assert_eq!(f.process(0.25), g.process(0.25));
    }
}
