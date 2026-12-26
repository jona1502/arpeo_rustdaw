//! De Esser mit Detektor Band, Wideband und Split Modus und Hoermodus.
//!
//! Verfahren pro Sample: Je Kanal filtert ein Biquad das Eingangssignal zum Detektor Band
//! (Bandpass um die Mittenfrequenz mit Guete Q, oder Hochpass ab der Frequenz). Ein Spitzen
//! Detektor (sofortiger Anstieg, feste Abfallzeit von 2 ms) misst das Band, beide Kanaele sind
//! gekoppelt (der lautere zaehlt, es gibt eine gemeinsame Absenkung). Der Pegel ueber der
//! Schwelle wird mit hartem Knie durch das Verhaeltnis in eine Ziel Absenkung in dB verwandelt,
//! die mit Anstiegs und Rueckstellzeit geglaettet wird.
//!
//! Wideband senkt das ganze Signal ab. Split zerlegt das Signal mit einem Tiefpass 4. Ordnung
//! (zwei Butterworth Biquads, Linkwitz Riley) als Weiche in Tiefen `tief` und Hoehen
//! `ein - tief` und senkt nur die Hoehen ab: `aus = tief + (ein - tief) * gain`. Ohne
//! Absenkung ist das Ergebnis exakt das Eingangssignal, die Tiefen bleiben unberuehrt. Ein
//! Hochpass allein taugt nicht, seine Phasendrehung liesse die Subtraktion nur wenig absenken. Die Weiche liegt bei der Detektor Frequenz (Hochpass) oder
//! bei 0,7 mal der Mittenfrequenz (Bandpass), damit das Band selbst in den Hoehen liegt. Im
//! Hoermodus ist die Ausgabe das Detektor Band, sonst nichts.
//!
//! Alle Zustaende liegen im Konstruktor, danach gibt es keine Allokation.

use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Switched, ramp_len};
use std::f32::consts::FRAC_1_SQRT_2;

/// Abfallzeit des Spitzen Detektors in Sekunden.
const DETECTOR_RELEASE_SECS: f32 = 0.002;
/// Kleinster erkannter Pegel (-120 dB), schuetzt vor log10(0).
const MIN_LEVEL: f32 = 1e-6;
/// Faktor von dB auf den natuerlichen Logarithmus des Amplitudenfaktors.
const DB_TO_NEPER: f32 = std::f32::consts::LN_10 / 20.0;
/// Lage der Weiche im Split Modus relativ zur Mittenfrequenz des Bandpasses.
const SPLIT_FACTOR: f32 = 0.7;
/// Dauer jeder Blende beim Wechsel eines Wahlwerts in Sekunden.
const SWITCH_SECS: f32 = 0.008;
const MIN_SR: f32 = 8_000.0;
const MAX_SR: f32 = 768_000.0;

/// Form des Detektor Filters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetectorFilter {
    /// Bandpass um die Mittenfrequenz, Breite ueber die Guete.
    BandPass,
    /// Hochpass ab der Frequenz.
    HighPass,
}

/// Wirkung der Absenkung.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DeEsserMode {
    /// Das ganze Signal wird abgesenkt.
    Wideband,
    /// Nur das obere Band oberhalb der Weiche wird abgesenkt.
    Split,
}

/// Wertet nur endliche Werte aus und begrenzt sie auf den Bereich.
fn set_clamped(slot: &mut f32, value: f32, lo: f32, hi: f32) {
    if value.is_finite() {
        *slot = value.clamp(lo, hi);
    }
}

fn time_coef(ms: f32, sr: f32) -> f32 {
    1.0 - (-1.0 / (ms * 0.001 * sr)).exp()
}

/// Stereo De Esser mit Absenkungsanzeige.
pub struct DeEsser {
    sr: f32,
    freq_hz: f32,
    q: f32,
    /// Detektor Filter, Wirkung und Hoermodus.
    choice: Switched<(DetectorFilter, DeEsserMode, bool)>,
    /// Ob der Hoermodus vor der laufenden Blende an war.
    listened: bool,
    /// Ob die laufende Blende ueber Stille statt ueber das ganze Signal geht, `None` ohne Blende.
    muted: Option<bool>,
    /// Vor dem ersten Sample gelten neue Werte ohne Uebergang.
    primed: bool,
    threshold_db: f32,
    ratio: f32,
    attack_ms: f32,
    release_ms: f32,
    // Abgeleitete Koeffizienten
    attack_coef: f32,
    release_coef: f32,
    detector_decay: f32,
    // Zustand
    det_l: Biquad,
    det_r: Biquad,
    split_l: [Biquad; 2],
    split_r: [Biquad; 2],
    env: f32,
    /// Absenkung in dB (<= 0).
    gr: f32,
}

impl DeEsser {
    /// Neuer De Esser: Bandpass 6,5 kHz, Q 2, -30 dB, 4:1, 0,5 ms, 50 ms, Wideband.
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(MIN_SR, MAX_SR)
        } else {
            48_000.0
        };
        let det = || Biquad::new(sr, FilterKind::BandPass, 6500.0, 2.0, 0.0);
        let split = || {
            let lp = || {
                Biquad::new(
                    sr,
                    FilterKind::LowPass,
                    6500.0 * SPLIT_FACTOR,
                    FRAC_1_SQRT_2,
                    0.0,
                )
            };
            [lp(), lp()]
        };
        let mut d = Self {
            sr,
            freq_hz: 6500.0,
            q: 2.0,
            choice: Switched::new((DetectorFilter::BandPass, DeEsserMode::Wideband, false), 1),
            listened: false,
            muted: None,
            primed: false,
            threshold_db: -30.0,
            ratio: 4.0,
            attack_ms: 0.5,
            release_ms: 50.0,
            attack_coef: 0.0,
            release_coef: 0.0,
            detector_decay: 0.0,
            det_l: det(),
            det_r: det(),
            split_l: split(),
            split_r: split(),
            env: 0.0,
            gr: 0.0,
        };
        d.update_coefs();
        d.update_filters();
        d
    }

    /// Mittenfrequenz (Bandpass) oder Eckfrequenz (Hochpass) des Detektors in Hz (1000 bis 16000).
    pub fn set_frequency_hz(&mut self, hz: f32) {
        set_clamped(&mut self.freq_hz, hz, 1000.0, 16_000.0);
        self.update_filters();
    }

    /// Guete des Detektor Bandpasses (0,3 bis 10), im Hochpass ohne Wirkung.
    pub fn set_q(&mut self, q: f32) {
        set_clamped(&mut self.q, q, 0.3, 10.0);
        self.update_filters();
    }

    /// Form des Detektor Filters.
    pub fn set_filter(&mut self, filter: DetectorFilter) {
        let (_, mode, listen) = self.choice.wanted();
        self.choose((filter, mode, listen));
    }

    /// Schwelle in dB (-60 bis 0), gemessen am Pegel des Detektor Bandes.
    pub fn set_threshold_db(&mut self, db: f32) {
        set_clamped(&mut self.threshold_db, db, -60.0, 0.0);
    }

    /// Verhaeltnis 1:1 bis 100:1, bestimmt wie stark der Pegel ueber der Schwelle abgesenkt wird.
    pub fn set_ratio(&mut self, ratio: f32) {
        set_clamped(&mut self.ratio, ratio, 1.0, 100.0);
    }

    /// Anstiegszeit in Millisekunden (0,01 bis 50).
    pub fn set_attack_ms(&mut self, ms: f32) {
        set_clamped(&mut self.attack_ms, ms, 0.01, 50.0);
        self.update_coefs();
    }

    /// Rueckstellzeit in Millisekunden (1 bis 1000).
    pub fn set_release_ms(&mut self, ms: f32) {
        set_clamped(&mut self.release_ms, ms, 1.0, 1000.0);
        self.update_coefs();
    }

    /// Wirkung der Absenkung, siehe [`DeEsserMode`].
    pub fn set_mode(&mut self, mode: DeEsserMode) {
        let (filter, _, listen) = self.choice.wanted();
        self.choose((filter, mode, listen));
    }

    /// Hoermodus: die Ausgabe ist das Detektor Band, zum Einstellen der Frequenz.
    pub fn set_listen(&mut self, listen: bool) {
        let (filter, mode, _) = self.choice.wanted();
        self.choose((filter, mode, listen));
    }

    fn choose(&mut self, choice: (DetectorFilter, DeEsserMode, bool)) {
        self.choice.set(choice, !self.primed);
        if !self.primed {
            self.update_filters();
        }
    }

    /// Aktuelle Absenkung in dB als positive Zahl, fuer die Anzeige.
    pub fn gain_reduction_db(&self) -> f32 {
        let gr = -self.gr.min(0.0);
        if gr < 1e-6 { 0.0 } else { gr }
    }

    fn update_coefs(&mut self) {
        self.attack_coef = time_coef(self.attack_ms, self.sr);
        self.release_coef = time_coef(self.release_ms, self.sr);
        self.choice.set_len(ramp_len(SWITCH_SECS, self.sr));
        self.detector_decay = (-1.0 / (DETECTOR_RELEASE_SECS * self.sr)).exp();
    }

    fn update_filters(&mut self) {
        let (kind, q, split_hz) = match self.choice.get().0 {
            DetectorFilter::BandPass => (FilterKind::BandPass, self.q, self.freq_hz * SPLIT_FACTOR),
            DetectorFilter::HighPass => (FilterKind::HighPass, FRAC_1_SQRT_2, self.freq_hz),
        };
        for f in [&mut self.det_l, &mut self.det_r] {
            f.set_kind(kind);
            f.set_params(self.freq_hz, q, 0.0);
            if !self.primed {
                f.snap();
            }
        }
        for f in self.split_l.iter_mut().chain(self.split_r.iter_mut()) {
            f.set_params(split_hz, FRAC_1_SQRT_2, 0.0);
            if !self.primed {
                f.snap();
            }
        }
    }

    /// Verarbeitet ein Stereo Sample.
    fn tick(&mut self, in_l: f32, in_r: f32) -> (f32, f32) {
        let in_l = sanitize(in_l);
        let in_r = sanitize(in_r);
        self.primed = true;
        let (share, changed) = self.choice.tick();
        if changed {
            self.update_filters();
        }
        let (_, mode, listen) = self.choice.get();
        let band_l = self.det_l.process_sample(in_l);
        let band_r = self.det_r.process_sample(in_r);

        let peak = band_l.abs().max(band_r.abs());
        self.env = flush_denormal(peak.max(self.env * self.detector_decay));
        let level_db = 20.0 * self.env.max(MIN_LEVEL).log10();
        let over = (level_db - self.threshold_db).max(0.0);
        let target = -over * (1.0 - 1.0 / self.ratio);
        let coef = if target < self.gr {
            self.attack_coef
        } else {
            self.release_coef
        };
        self.gr = flush_denormal(self.gr + coef * (target - self.gr));
        let gain = (self.gr * DB_TO_NEPER).exp();

        let (out_l, out_r) = if listen {
            (band_l, band_r)
        } else {
            match mode {
                DeEsserMode::Wideband => (in_l * gain, in_r * gain),
                DeEsserMode::Split => {
                    let low_l = self.split_l[0].process_sample(in_l);
                    let low_l = self.split_l[1].process_sample(low_l);
                    let low_r = self.split_r[0].process_sample(in_r);
                    let low_r = self.split_r[1].process_sample(low_r);
                    (low_l + (in_l - low_l) * gain, low_r + (in_r - low_r) * gain)
                }
            }
        };
        if share >= 1.0 {
            self.listened = listen;
            self.muted = None;
            return (sanitize(out_l), sanitize(out_r));
        }
        // Wer das Band abhoert, soll beim Umschalten nicht kurz das ganze Signal hoeren.
        // Das gilt fuer die ganze Blende, sonst springt das Signal beim schnellen Hin und Her.
        let stays = self.listened && self.choice.wanted().2;
        let dry = if *self.muted.get_or_insert(stays) {
            0.0
        } else {
            1.0
        };
        let (in_l, in_r) = (in_l * dry, in_r * dry);
        (
            sanitize(in_l + (out_l - in_l) * share),
            sanitize(in_r + (out_r - in_r) * share),
        )
    }
}

impl Effect for DeEsser {
    fn reset(&mut self) {
        for f in [&mut self.det_l, &mut self.det_r]
            .into_iter()
            .chain(self.split_l.iter_mut())
            .chain(self.split_r.iter_mut())
        {
            f.reset();
        }
        self.env = 0.0;
        self.gr = 0.0;
        self.primed = false;
        self.choice.snap();
        self.muted = None;
        self.update_filters();
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if !(sr.is_finite() && (MIN_SR..=MAX_SR).contains(&sr)) {
            return;
        }
        self.sr = sr;
        for f in [&mut self.det_l, &mut self.det_r]
            .into_iter()
            .chain(self.split_l.iter_mut())
            .chain(self.split_r.iter_mut())
        {
            f.set_sample_rate(sr);
        }
        self.update_coefs();
        self.update_filters();
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (out_l, out_r) = self.tick(*l, *r);
            *l = out_l;
            *r = out_r;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, power_at, rms, sine, to_db, turn_click};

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
    fn below_threshold_passes_unchanged() {
        let n = 24_000;
        let mut d = de_esser();
        let high = scaled(7000.0, 0.001, n);
        let got = tail_gain_db(&high, &run(&mut d, &high));
        assert!(got.abs() < 0.1, "got {got}");
    }

    #[test]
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

    #[test]
    fn toggling_listen_quickly_does_not_click() {
        // Vor dem schnellen Hin und Her steht der Hoermodus auf an.
        for hz in [41.3, 223.7] {
            let click = turn_click(|| DeEsser::new(SR), |d, t| d.set_listen(t < 0.5), hz);
            assert!(click < 1.0, "{hz} Hz: {click}");
        }
    }
}
