//! De Esser mit Detektor Band, Wideband und Split Modus und Hoermodus.
//!
//! Dies ist erst das Geruest, die Wirkung folgt im naechsten Commit.

use crate::effect::Effect;

/// Form des Detektor Filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetectorFilter {
    /// Bandpass um die Mittenfrequenz.
    BandPass,
    /// Hochpass ab der Frequenz.
    HighPass,
}

/// Wirkung der Absenkung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeEsserMode {
    /// Das ganze Signal wird abgesenkt.
    Wideband,
    /// Nur das obere Band wird abgesenkt.
    Split,
}

/// Stereo De Esser (Platzhalter).
pub struct DeEsser {
    sr: f32,
}

impl DeEsser {
    /// Neuer De Esser.
    pub fn new(sample_rate: f32) -> Self {
        Self { sr: sample_rate }
    }

    /// Mittenfrequenz des Detektors in Hz.
    pub fn set_frequency_hz(&mut self, _hz: f32) {}

    /// Guete des Detektor Bandpasses.
    pub fn set_q(&mut self, _q: f32) {}

    /// Form des Detektor Filters.
    pub fn set_filter(&mut self, _filter: DetectorFilter) {}

    /// Schwelle in dB.
    pub fn set_threshold_db(&mut self, _db: f32) {}

    /// Verhaeltnis.
    pub fn set_ratio(&mut self, _ratio: f32) {}

    /// Anstiegszeit in ms.
    pub fn set_attack_ms(&mut self, _ms: f32) {}

    /// Rueckstellzeit in ms.
    pub fn set_release_ms(&mut self, _ms: f32) {}

    /// Wirkung der Absenkung.
    pub fn set_mode(&mut self, _mode: DeEsserMode) {}

    /// Hoermodus: Ausgabe ist das Detektor Band.
    pub fn set_listen(&mut self, _listen: bool) {}

    /// Aktuelle Absenkung in dB als positive Zahl.
    pub fn gain_reduction_db(&self) -> f32 {
        0.0
    }
}

impl Effect for DeEsser {
    fn reset(&mut self) {}

    fn set_sample_rate(&mut self, sr: f32) {
        self.sr = sr;
    }

    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, power_at, rms, sine, to_db};

    fn de_esser() -> DeEsser {
        let mut d = DeEsser::new(SR);
        d.set_frequency_hz(7000.0);
        d.set_q(2.0);
        d.set_filter(DetectorFilter::BandPass);
        d.set_threshold_db(-30.0);
        d.set_ratio(8.0);
        d.set_attack_ms(0.2);
        d.set_release_ms(30.0);
        d.set_mode(DeEsserMode::Wideband);
        d
    }

    fn scaled(freq: f32, amp: f32, n: usize) -> Vec<f32> {
        sine(freq, n).iter().map(|x| x * amp).collect()
    }

    fn run(d: &mut DeEsser, input: &[f32]) -> Vec<f32> {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        d.process(&mut l, &mut r);
        l
    }

    /// Verstaerkung im letzten Fuenftel in dB.
    fn tail_gain_db(input: &[f32], out: &[f32]) -> f32 {
        let t = input.len() * 4 / 5;
        to_db(rms(&out[t..]) / rms(&input[t..]))
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reduces_sibilance_more_than_a_low_tone() {
        let n = 24_000;
        let mut d = de_esser();
        let high = scaled(7000.0, 0.3, n);
        let high_gain = tail_gain_db(&high, &run(&mut d, &high));
        let mut d = de_esser();
        let low = scaled(300.0, 0.3, n);
        let low_gain = tail_gain_db(&low, &run(&mut d, &low));
        assert!(high_gain < -6.0, "7 kHz: {high_gain}");
        assert!(low_gain > -0.5, "300 Hz: {low_gain}");
        assert!(d.gain_reduction_db() < 0.5);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn below_threshold_passes_unchanged() {
        let n = 24_000;
        let mut d = de_esser();
        let high = scaled(7000.0, 0.001, n);
        let got = tail_gain_db(&high, &run(&mut d, &high));
        assert!(got.abs() < 0.1, "got {got}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn high_pass_detector_reduces_highs_only() {
        let n = 24_000;
        let mut d = de_esser();
        d.set_filter(DetectorFilter::HighPass);
        d.set_frequency_hz(5000.0);
        let high = scaled(9000.0, 0.3, n);
        let high_gain = tail_gain_db(&high, &run(&mut d, &high));
        let mut d = de_esser();
        d.set_filter(DetectorFilter::HighPass);
        d.set_frequency_hz(5000.0);
        let low = scaled(300.0, 0.3, n);
        let low_gain = tail_gain_db(&low, &run(&mut d, &low));
        assert!(high_gain < -6.0, "9 kHz: {high_gain}");
        assert!(low_gain > -0.5, "300 Hz: {low_gain}");
    }

    fn mixed(n: usize) -> Vec<f32> {
        let low = scaled(300.0, 0.3, n);
        let high = scaled(7000.0, 0.3, n);
        low.iter().zip(&high).map(|(a, b)| a + b).collect()
    }

    fn band_gain_db(input: &[f32], out: &[f32], freq: f32) -> f32 {
        let t = input.len() / 2;
        10.0 * (power_at(&out[t..], freq) / power_at(&input[t..], freq)).log10()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn split_mode_leaves_lows_untouched() {
        let n = 24_000;
        let input = mixed(n);

        let mut d = de_esser();
        d.set_mode(DeEsserMode::Split);
        let out = run(&mut d, &input);
        let low = band_gain_db(&input, &out, 300.0);
        let high = band_gain_db(&input, &out, 7000.0);
        assert!(low.abs() < 0.3, "300 Hz im Split Modus: {low}");
        assert!(high < -6.0, "7 kHz im Split Modus: {high}");

        let mut d = de_esser();
        d.set_mode(DeEsserMode::Wideband);
        let out = run(&mut d, &input);
        let low = band_gain_db(&input, &out, 300.0);
        assert!(low < -3.0, "Wideband senkt alles ab: {low}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn listen_mode_outputs_the_detector_band() {
        let n = 24_000;
        let mut d = de_esser();
        d.set_listen(true);
        let high = scaled(7000.0, 0.3, n);
        let got = tail_gain_db(&high, &run(&mut d, &high));
        assert!(got.abs() < 1.0, "Mittenfrequenz geht durch: {got}");

        let mut d = de_esser();
        d.set_listen(true);
        let low = scaled(300.0, 0.3, n);
        let got = tail_gain_db(&low, &run(&mut d, &low));
        assert!(got < -30.0, "300 Hz liegt ausserhalb des Bandes: {got}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn releases_after_the_burst() {
        let mut d = de_esser();
        let mut input = scaled(7000.0, 0.3, 4800);
        input.extend(vec![0.0; 9600]);
        let mut l = input.clone();
        let mut r = input.clone();
        d.process(&mut l[..4800], &mut r[..4800]);
        assert!(d.gain_reduction_db() > 6.0);
        d.process(&mut l[4800..], &mut r[4800..]);
        assert!(d.gain_reduction_db() < 0.1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn non_finite_input_gives_finite_output() {
        for listen in [false, true] {
            for mode in [DeEsserMode::Wideband, DeEsserMode::Split] {
                let mut d = de_esser();
                d.set_mode(mode);
                d.set_listen(listen);
                let mut l = vec![f32::NAN, f32::INFINITY, -f32::INFINITY, 0.5, 0.0, 0.5];
                let mut r = l.clone();
                d.process(&mut l, &mut r);
                assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
                let mut l = scaled(7000.0, 0.5, 100);
                let mut r = l.clone();
                d.process(&mut l, &mut r);
                assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn setters_ignore_non_finite_and_clamp() {
        let n = 24_000;
        let high = scaled(7000.0, 0.3, n);
        let mut d = de_esser();
        d.set_frequency_hz(f32::NAN);
        d.set_q(f32::NAN);
        d.set_threshold_db(f32::NAN);
        d.set_ratio(f32::NAN);
        d.set_attack_ms(f32::NAN);
        d.set_release_ms(f32::NAN);
        let got = tail_gain_db(&high, &run(&mut d, &high));
        assert!(got < -6.0, "NaN darf nichts aendern: {got}");

        d.set_frequency_hz(1e9);
        d.set_q(1e9);
        d.set_threshold_db(-1e9);
        d.set_ratio(1e9);
        d.set_attack_ms(-1e9);
        d.set_release_ms(-1e9);
        let out = run(&mut d, &high);
        assert!(out.iter().all(|x| x.is_finite()));
    }
}
