//! Zustandsvariablen Filter (Cytomic/Simper TPT) mit Tiefpass, Hochpass und Bandpass.
//!
//! Die TPT Form bleibt auch bei Modulation der Grenzfrequenz pro Sample stabil.

use std::f32::consts::PI;

/// Filtertyp.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterMode {
    LowPass,
    HighPass,
    BandPass,
}

/// Mono Filter, Grenzfrequenz darf pro Sample moduliert werden.
#[derive(Clone, Debug)]
pub struct Svf {
    sample_rate: f32,
    mode: FilterMode,
    cutoff: f32,
    resonance: f32,
    /// Daempfung 1/Q.
    k: f32,
    a1: f32,
    a2: f32,
    a3: f32,
    ic1: f32,
    ic2: f32,
}

/// Kleinste Daempfung, begrenzt die Resonanz knapp unter Selbstoszillation.
const MIN_K: f32 = 0.02;

impl Svf {
    /// Neuer Filter, Tiefpass, 1 kHz, mittlere Resonanz.
    pub fn new(sample_rate: f32) -> Self {
        let mut f = Self {
            sample_rate: if sample_rate > 1.0 {
                sample_rate
            } else {
                44_100.0
            },
            mode: FilterMode::LowPass,
            cutoff: 1000.0,
            resonance: 0.0,
            k: 2.0,
            a1: 0.0,
            a2: 0.0,
            a3: 0.0,
            ic1: 0.0,
            ic2: 0.0,
        };
        f.set_params(1000.0, 0.3);
        f
    }

    /// Waehlt den Filtertyp.
    pub fn set_mode(&mut self, mode: FilterMode) {
        self.mode = mode;
    }

    /// Setzt Grenzfrequenz in Hz und Resonanz von 0 bis 1.
    pub fn set_params(&mut self, cutoff_hz: f32, resonance: f32) {
        self.resonance = if resonance.is_finite() {
            resonance.clamp(0.0, 1.0)
        } else {
            0.0
        };
        // Quadratische Kennlinie, damit die obere Haelfte feiner regelbar ist.
        let r = 1.0 - self.resonance;
        self.k = (2.0 * r * r).max(MIN_K);
        self.set_cutoff(cutoff_hz);
    }

    /// Setzt nur die Grenzfrequenz, fuer Modulation pro Sample.
    pub fn set_cutoff(&mut self, cutoff_hz: f32) {
        let hz = if cutoff_hz.is_finite() {
            cutoff_hz
        } else {
            1000.0
        };
        self.cutoff = hz.clamp(5.0, self.sample_rate * 0.49);
        let g = (PI * self.cutoff / self.sample_rate).tan();
        self.a1 = 1.0 / (1.0 + g * (g + self.k));
        self.a2 = g * self.a1;
        self.a3 = g * self.a2;
    }

    /// Loescht den Zustand.
    pub fn reset(&mut self) {
        self.ic1 = 0.0;
        self.ic2 = 0.0;
    }

    /// Filtert ein Sample.
    pub fn process(&mut self, input: f32) -> f32 {
        let x = if input.is_finite() { input } else { 0.0 };
        let v3 = x - self.ic2;
        let v1 = self.a1 * self.ic1 + self.a2 * v3;
        let v2 = self.ic2 + self.a2 * self.ic1 + self.a3 * v3;
        self.ic1 = 2.0 * v1 - self.ic1;
        self.ic2 = 2.0 * v2 - self.ic2;
        // Denormale und entgleiste Zustaende abfangen.
        if !(self.ic1.is_finite() && self.ic2.is_finite()) {
            self.reset();
        } else {
            if self.ic1.abs() < 1e-20 {
                self.ic1 = 0.0;
            }
            if self.ic2.abs() < 1e-20 {
                self.ic2 = 0.0;
            }
        }
        match self.mode {
            FilterMode::LowPass => v2,
            FilterMode::BandPass => v1,
            FilterMode::HighPass => x - self.k * v1 - v2,
        }
    }

    /// Filtert einen Block in place bei konstanten Parametern.
    pub fn process_block(&mut self, buf: &mut [f32]) {
        for s in buf.iter_mut() {
            *s = self.process(*s);
        }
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
    fn lowpass_passes_low_and_cuts_high() {
        assert!(gain_db(FilterMode::LowPass, 1000.0, 0.0, 100.0).abs() < 0.5);
        assert!(gain_db(FilterMode::LowPass, 1000.0, 0.0, 8000.0) < -30.0);
    }

    #[test]
    fn highpass_passes_high_and_cuts_low() {
        assert!(gain_db(FilterMode::HighPass, 1000.0, 0.0, 10_000.0).abs() < 0.5);
        assert!(gain_db(FilterMode::HighPass, 1000.0, 0.0, 100.0) < -30.0);
    }

    #[test]
    fn bandpass_peaks_at_cutoff() {
        let at = gain_db(FilterMode::BandPass, 1000.0, 0.5, 1000.0);
        assert!(at > gain_db(FilterMode::BandPass, 1000.0, 0.5, 100.0) + 10.0);
        assert!(at > gain_db(FilterMode::BandPass, 1000.0, 0.5, 10_000.0) + 10.0);
    }

    #[test]
    fn resonance_raises_gain_at_cutoff() {
        let low = gain_db(FilterMode::LowPass, 1000.0, 0.0, 1000.0);
        let high = gain_db(FilterMode::LowPass, 1000.0, 0.9, 1000.0);
        assert!(high > low + 10.0, "{low} {high}");
    }

    #[test]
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
