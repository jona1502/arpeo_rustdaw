//! Stereo Kompressor (Feed Forward) mit weichem Knie, Sidechain und Parallelmix.
//!
//! Verfahren pro Sample: Das Schluesselsignal (bei `Effect::process` das
//! Eingangssignal selbst, bei `Compressor::process_sidechain` ein externes
//! Signal) laeuft optional durch einen Hochpass und in den Detektor (Spitze
//! oder Effektivwert). Der Pegel beider Kanaele wird nach dem Link Faktor
//! gemischt, in dB umgerechnet und durch die statische Kennlinie (Schwelle,
//! Verhaeltnis, Knie) in eine Ziel Absenkung verwandelt. Diese wird in dB
//! mit Anstiegs und Rueckstellzeit geglaettet, als Verstaerkung auf das
//! Signal angewendet und mit dem Trockensignal gemischt.
//!
//! Alle Zustaende liegen im Konstruktor, danach gibt es keine Allokation.

use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

/// Ab diesem Verhaeltnis gilt die Kennlinie als unendlich steil (Limiting).
const RATIO_INF: f32 = 100.0;
/// Fensterzeit des Effektivwert Detektors in Sekunden.
const RMS_SECS: f32 = 0.010;
/// Glaettung von Mix und Ausgleich in Sekunden.
const SMOOTH_SECS: f32 = 0.005;
/// Kleinster erkannter Pegel (-120 dB), schuetzt vor log10(0).
const MIN_LEVEL: f32 = 1e-6;
/// Groesster erkannter Schluesselpegel (+100 dB). Haelt den Effektivwert endlich und
/// laesst den Detektor nach einer riesigen Spitze schnell wieder arbeiten.
const MAX_KEY: f32 = 1e5;
/// Faktor von dB auf den natuerlichen Logarithmus des Amplitudenfaktors.
const DB_TO_NEPER: f32 = std::f32::consts::LN_10 / 20.0;
/// Absenkung in dB, ab der die automatische Rueckstellung ganz langsam ist.
const AUTO_FULL_DB: f32 = 12.0;
/// Faktoren auf die Rueckstellzeit bei kurzem Stoss und bei dichtem Material.
const AUTO_FAST: f32 = 0.3;
const AUTO_SLOW: f32 = 2.0;
/// Der gleitende Mittelwert der Absenkung ist so viel traeger als die Rueckstellzeit.
const AUTO_AVG_FACTOR: f32 = 4.0;
const MIN_SR: f32 = 8_000.0;
const MAX_SR: f32 = 768_000.0;

/// Art der Pegelerkennung im Detektor.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DetectorMode {
    /// Momentaner Spitzenpegel.
    Peak,
    /// Effektivwert ueber ein kurzes Fenster, ein Sinus zeigt seinen Scheitelwert.
    Rms,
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

/// Stereo Kompressor mit Gain Reduction Anzeige und externem Sidechain.
pub struct Compressor {
    sr: f32,
    threshold_db: f32,
    ratio: f32,
    knee_db: f32,
    attack_ms: f32,
    release_ms: f32,
    auto_release: bool,
    makeup_db: f32,
    auto_makeup: bool,
    mix_target: f32,
    /// Ob schon ein Frame lief. Bis dahin gelten neue Werte sofort.
    primed: bool,
    link: f32,
    detector: DetectorMode,
    hpf_hz: f32,
    // Abgeleitete Koeffizienten
    attack_coef: f32,
    release_coef: f32,
    avg_coef: f32,
    rms_coef: f32,
    smooth_coef: f32,
    // Geglaettete Ausgangsparameter
    mix: f32,
    makeup_target: f32,
    makeup: f32,
    // Detektor Zustand
    hpf_l: Biquad,
    hpf_r: Biquad,
    ms_l: f32,
    ms_r: f32,
    // Absenkung in dB (<= 0) und ihr gleitender Mittelwert (>= 0), je Kanal
    gr_l: f32,
    gr_r: f32,
    avg_l: f32,
    avg_r: f32,
}

impl Compressor {
    /// Neuer Kompressor: -18 dB, 2:1, 6 dB Knie, 10 ms, 100 ms, Spitzenpegel.
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(MIN_SR, MAX_SR)
        } else {
            48_000.0
        };
        let hpf = || Biquad::new(sr, FilterKind::HighPass, 100.0, FRAC_1_SQRT_2, 0.0);
        let mut c = Self {
            sr,
            threshold_db: -18.0,
            ratio: 2.0,
            knee_db: 6.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            auto_release: false,
            makeup_db: 0.0,
            auto_makeup: false,
            mix_target: 1.0,
            primed: false,
            link: 1.0,
            detector: DetectorMode::Peak,
            hpf_hz: 0.0,
            attack_coef: 0.0,
            release_coef: 0.0,
            avg_coef: 0.0,
            rms_coef: 0.0,
            smooth_coef: 0.0,
            mix: 1.0,
            makeup_target: 1.0,
            makeup: 1.0,
            hpf_l: hpf(),
            hpf_r: hpf(),
            ms_l: 0.0,
            ms_r: 0.0,
            gr_l: 0.0,
            gr_r: 0.0,
            avg_l: 0.0,
            avg_r: 0.0,
        };
        c.update_coefs();
        c.update_makeup();
        c.snap();
        c
    }

    /// Schwelle in dB, begrenzt auf -80 bis 0.
    pub fn set_threshold_db(&mut self, db: f32) {
        set_clamped(&mut self.threshold_db, db, -80.0, 0.0);
        self.update_makeup();
    }

    /// Verhaeltnis 1:1 bis 100:1, ab 100 gilt es als unendlich (Limiting).
    pub fn set_ratio(&mut self, ratio: f32) {
        set_clamped(&mut self.ratio, ratio, 1.0, RATIO_INF);
        self.update_makeup();
    }

    /// Kniebreite in dB, 0 ist hartes Knie.
    pub fn set_knee_db(&mut self, db: f32) {
        set_clamped(&mut self.knee_db, db, 0.0, 48.0);
        self.update_makeup();
    }

    /// Anstiegszeit in Millisekunden (0,01 bis 500).
    pub fn set_attack_ms(&mut self, ms: f32) {
        set_clamped(&mut self.attack_ms, ms, 0.01, 500.0);
        self.update_coefs();
    }

    /// Rueckstellzeit in Millisekunden (1 bis 5000).
    pub fn set_release_ms(&mut self, ms: f32) {
        set_clamped(&mut self.release_ms, ms, 1.0, 5000.0);
        self.update_coefs();
    }

    /// Programmabhaengige Rueckstellzeit ein oder aus. Eingeschaltet ist die
    /// Rueckstellung bei kurzen Stoessen schneller und bei anhaltend starker
    /// Absenkung langsamer als die eingestellte Zeit.
    pub fn set_auto_release(&mut self, on: bool) {
        self.auto_release = on;
    }

    /// Ausgleichsverstaerkung in dB (-24 bis 36), wirkt nur auf das bearbeitete Signal.
    pub fn set_makeup_db(&mut self, db: f32) {
        set_clamped(&mut self.makeup_db, db, -24.0, 36.0);
        self.update_makeup();
    }

    /// Automatischen Ausgleich ein oder aus. Er hebt so an, wie ein Signal bei
    /// 0 dBFS abgesenkt wuerde, und kommt zum manuellen Ausgleich hinzu.
    pub fn set_auto_makeup(&mut self, on: bool) {
        self.auto_makeup = on;
        self.update_makeup();
    }

    /// Anteil des bearbeiteten Signals, 0 trocken bis 1 voll bearbeitet.
    pub fn set_mix(&mut self, mix: f32) {
        set_clamped(&mut self.mix_target, mix, 0.0, 1.0);
        if !self.primed {
            self.mix = self.mix_target;
        }
    }

    /// Kopplung der Kanaele, 0 getrennt bis 1 gemeinsame Absenkung.
    pub fn set_stereo_link(&mut self, link: f32) {
        set_clamped(&mut self.link, link, 0.0, 1.0);
    }

    /// Wahl zwischen Spitzen und Effektivwert Erkennung.
    pub fn set_detector(&mut self, mode: DetectorMode) {
        self.detector = mode;
    }

    /// Hochpass im Detektor in Hz (20 bis 2000), 0 oder weniger schaltet ihn aus.
    pub fn set_sidechain_hpf_hz(&mut self, hz: f32) {
        if !hz.is_finite() {
            return;
        }
        if hz <= 0.0 {
            self.hpf_hz = 0.0;
            return;
        }
        self.hpf_hz = hz.clamp(20.0, 2000.0);
        self.hpf_l.set_params(self.hpf_hz, FRAC_1_SQRT_2, 0.0);
        self.hpf_r.set_params(self.hpf_hz, FRAC_1_SQRT_2, 0.0);
        self.hpf_l.snap();
        self.hpf_r.snap();
    }

    /// Uebernimmt die geglaetteten Parameter (Mix, Ausgleich) ohne Uebergang.
    pub fn snap(&mut self) {
        self.mix = self.mix_target;
        self.makeup = self.makeup_target;
    }

    /// Aktuelle Pegelabsenkung in dB als positive Zahl (staerkerer Kanal), fuer die Anzeige.
    pub fn gain_reduction_db(&self) -> f32 {
        let gr = -self.gr_l.min(self.gr_r).min(0.0);
        if gr < 1e-6 { 0.0 } else { gr }
    }

    /// Bearbeitet das Signal, der Detektor hoert auf das Schluesselsignal
    /// `sc_left`/`sc_right`. Die kuerzeste der vier Laengen zaehlt, der Rest
    /// bleibt unveraendert.
    pub fn process_sidechain(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        sc_left: &[f32],
        sc_right: &[f32],
    ) {
        for (((l, r), kl), kr) in left
            .iter_mut()
            .zip(right.iter_mut())
            .zip(sc_left)
            .zip(sc_right)
        {
            let (out_l, out_r) = self.tick(*l, *r, *kl, *kr);
            *l = out_l;
            *r = out_r;
        }
    }

    fn update_coefs(&mut self) {
        self.attack_coef = time_coef(self.attack_ms, self.sr);
        self.release_coef = time_coef(self.release_ms, self.sr);
        self.avg_coef = time_coef(self.release_ms * AUTO_AVG_FACTOR, self.sr);
        self.rms_coef = time_coef(RMS_SECS * 1000.0, self.sr);
        self.smooth_coef = time_coef(SMOOTH_SECS * 1000.0, self.sr);
    }

    fn update_makeup(&mut self) {
        let auto = if self.auto_makeup {
            -self.static_gr_db(0.0)
        } else {
            0.0
        };
        self.makeup_target = (((self.makeup_db + auto) * DB_TO_NEPER).exp()).min(1000.0);
        if !self.primed {
            self.makeup = self.makeup_target;
        }
    }

    /// Statische Kennlinie: Absenkung in dB (<= 0) fuer einen Pegel in dB.
    fn static_gr_db(&self, level_db: f32) -> f32 {
        let slope = if self.ratio >= RATIO_INF {
            -1.0
        } else {
            1.0 / self.ratio - 1.0
        };
        let over = level_db - self.threshold_db;
        let knee = self.knee_db;
        if 2.0 * over < -knee {
            0.0
        } else if knee > 0.0 && 2.0 * over <= knee {
            let x = over + knee * 0.5;
            slope * x * x / (2.0 * knee)
        } else {
            slope * over
        }
    }

    /// Erkannter Pegel (linear) eines Kanals.
    fn detect(mode: DetectorMode, ms: &mut f32, rms_coef: f32, key: f32) -> f32 {
        // Ohne Grenze liesse ein riesiger, endlicher Schluessel key * key ueberlaufen, der
        // Mittelwert wuerde unendlich und im naechsten Sample NaN.
        let key = key.abs().min(MAX_KEY);
        match mode {
            DetectorMode::Peak => key,
            DetectorMode::Rms => {
                *ms = flush_denormal(*ms + rms_coef * (key * key - *ms));
                ms.sqrt() * SQRT_2
            }
        }
    }

    /// Glaettet die Absenkung eines Kanals zum Ziel und fuehrt den Mittelwert nach.
    fn smooth(&self, gr: f32, avg: f32, target: f32) -> (f32, f32) {
        let coef = if target < gr {
            self.attack_coef
        } else if self.auto_release {
            let depth = (avg / AUTO_FULL_DB).clamp(0.0, 1.0);
            let factor = AUTO_FAST + (AUTO_SLOW - AUTO_FAST) * depth;
            time_coef(self.release_ms * factor, self.sr)
        } else {
            self.release_coef
        };
        let gr = flush_denormal(gr + coef * (target - gr));
        let avg = flush_denormal(avg + self.avg_coef * (-gr - avg));
        (gr, avg)
    }

    fn target_for(&self, level: f32) -> f32 {
        let db = 20.0 * level.max(MIN_LEVEL).log10();
        self.static_gr_db(db)
    }

    /// Verarbeitet ein Stereo Sample mit dem Schluesselsignal `kl`/`kr`.
    fn tick(&mut self, in_l: f32, in_r: f32, kl: f32, kr: f32) -> (f32, f32) {
        let in_l = sanitize(in_l);
        let in_r = sanitize(in_r);
        let (kl, kr) = if self.hpf_hz > 0.0 {
            (self.hpf_l.process_sample(kl), self.hpf_r.process_sample(kr))
        } else {
            (sanitize(kl), sanitize(kr))
        };

        let mode = self.detector;
        let lvl_l = Self::detect(mode, &mut self.ms_l, self.rms_coef, kl);
        let lvl_r = Self::detect(mode, &mut self.ms_r, self.rms_coef, kr);
        let peak = lvl_l.max(lvl_r);
        let lin_l = lvl_l + self.link * (peak - lvl_l);
        let lin_r = lvl_r + self.link * (peak - lvl_r);

        let target_l = self.target_for(lin_l);
        let target_r = self.target_for(lin_r);
        (self.gr_l, self.avg_l) = self.smooth(self.gr_l, self.avg_l, target_l);
        (self.gr_r, self.avg_r) = self.smooth(self.gr_r, self.avg_r, target_r);

        self.primed = true;
        self.mix += self.smooth_coef * (self.mix_target - self.mix);
        self.makeup += self.smooth_coef * (self.makeup_target - self.makeup);
        let gain_l = (self.gr_l * DB_TO_NEPER).exp() * self.makeup;
        let gain_r = (self.gr_r * DB_TO_NEPER).exp() * self.makeup;

        let out_l = in_l * (1.0 - self.mix) + in_l * gain_l * self.mix;
        let out_r = in_r * (1.0 - self.mix) + in_r * gain_r * self.mix;
        (sanitize(out_l), sanitize(out_r))
    }
}

impl Effect for Compressor {
    fn reset(&mut self) {
        self.hpf_l.reset();
        self.hpf_r.reset();
        self.ms_l = 0.0;
        self.ms_r = 0.0;
        self.gr_l = 0.0;
        self.gr_r = 0.0;
        self.avg_l = 0.0;
        self.avg_r = 0.0;
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if !(sr.is_finite() && (MIN_SR..=MAX_SR).contains(&sr)) {
            return;
        }
        self.sr = sr;
        self.hpf_l.set_sample_rate(sr);
        self.hpf_r.set_sample_rate(sr);
        self.update_coefs();
        self.reset();
    }

    /// Bearbeitet beide Kanaele, das Eingangssignal dient als Schluessel.
    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let (out_l, out_r) = self.tick(*l, *r, *l, *r);
            *l = out_l;
            *r = out_r;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, rms, sine, to_db};

    const DC: f32 = 0.5;

    fn db_to_lin(db: f32) -> f32 {
        10f32.powf(db / 20.0)
    }

    /// Erwartete Absenkung (<= 0) der statischen Kennlinie.
    fn static_gr(level_db: f32, thr: f32, ratio: f32, knee: f32) -> f32 {
        let slope = if ratio >= 100.0 { 0.0 } else { 1.0 / ratio } - 1.0;
        let over = level_db - thr;
        if 2.0 * over < -knee {
            0.0
        } else if knee > 0.0 && 2.0 * over.abs() <= knee {
            slope * (over + knee / 2.0).powi(2) / (2.0 * knee)
        } else {
            slope * over
        }
    }

    fn fast(thr: f32, ratio: f32, knee: f32) -> Compressor {
        let mut c = Compressor::new(SR);
        c.set_threshold_db(thr);
        c.set_ratio(ratio);
        c.set_knee_db(knee);
        c.set_attack_ms(0.5);
        c.set_release_ms(20.0);
        c.snap();
        c
    }

    /// Schickt `n` Samples Gleichspannung durch und liefert das letzte Paar.
    fn dc(c: &mut Compressor, l: f32, r: f32, n: usize) -> (f32, f32) {
        let mut a = vec![l; n];
        let mut b = vec![r; n];
        c.process(&mut a, &mut b);
        (a[n - 1], b[n - 1])
    }

    fn sine_gain_db(c: &mut Compressor, amp: f32) -> f32 {
        let n = 24_000;
        let input: Vec<f32> = sine(1000.0, n).iter().map(|x| x * amp).collect();
        let mut l = input.clone();
        let mut r = input.clone();
        c.process(&mut l, &mut r);
        to_db(rms(&l[n - 4800..]) / rms(&input[n - 4800..]))
    }

    #[test]
    fn static_curve_rms_sine() {
        for knee in [0.0, 10.0] {
            for level in [-40.0, -30.0, -24.0, -20.0, -16.0, -10.0, -5.0, 0.0] {
                let mut c = fast(-20.0, 4.0, knee);
                c.set_detector(DetectorMode::Rms);
                let got = sine_gain_db(&mut c, db_to_lin(level));
                let want = static_gr(level, -20.0, 4.0, knee);
                assert!(
                    (got - want).abs() < 0.3,
                    "knee {knee} level {level}: got {got}, want {want}"
                );
            }
        }
    }

    #[test]
    fn static_curve_peak_dc_is_exact() {
        for knee in [0.0, 6.0, 12.0] {
            for level in [-40.0, -26.0, -20.0, -14.0, -8.0, -2.0] {
                let mut c = fast(-20.0, 3.0, knee);
                c.set_detector(DetectorMode::Peak);
                let x = db_to_lin(level);
                let (out, _) = dc(&mut c, x, x, 9600);
                let got = to_db(out / x);
                let want = static_gr(level, -20.0, 3.0, knee);
                assert!(
                    (got - want).abs() < 0.05,
                    "knee {knee} level {level}: got {got}, want {want}"
                );
                assert!((c.gain_reduction_db() + want).abs() < 0.05);
            }
        }
    }

    #[test]
    fn infinite_ratio_limits_to_threshold() {
        let mut c = fast(-20.0, 100.0, 0.0);
        let x = db_to_lin(-6.0);
        let (out, _) = dc(&mut c, x, x, 9600);
        assert!((to_db(out) + 20.0).abs() < 0.2, "out {}", to_db(out));
    }

    #[test]
    fn attack_reaches_63_percent_in_time_constant() {
        let mut c = Compressor::new(SR);
        c.set_threshold_db(-30.0);
        c.set_ratio(100.0);
        c.set_attack_ms(20.0);
        c.set_release_ms(100.0);
        c.snap();
        let target = static_gr(to_db(DC), -30.0, 100.0, 0.0).abs();
        dc(&mut c, DC, DC, 960);
        let got = c.gain_reduction_db();
        assert!(
            (got / target - 0.632).abs() < 0.03,
            "got {got}, target {target}"
        );
        dc(&mut c, DC, DC, 9600);
        assert!((c.gain_reduction_db() / target - 1.0).abs() < 0.01);
    }

    #[test]
    fn release_falls_to_37_percent_in_time_constant() {
        let mut c = Compressor::new(SR);
        c.set_threshold_db(-30.0);
        c.set_ratio(100.0);
        c.set_attack_ms(1.0);
        c.set_release_ms(50.0);
        c.snap();
        dc(&mut c, DC, DC, 9600);
        let start = c.gain_reduction_db();
        assert!(start > 20.0);
        dc(&mut c, 0.0, 0.0, 2400);
        let got = c.gain_reduction_db();
        assert!(
            (got / start - 0.368).abs() < 0.03,
            "got {got}, start {start}"
        );
    }

    #[test]
    fn auto_release_depends_on_program() {
        let build = || {
            let mut c = Compressor::new(SR);
            c.set_threshold_db(-30.0);
            c.set_ratio(100.0);
            c.set_attack_ms(1.0);
            c.set_release_ms(50.0);
            c.set_auto_release(true);
            c.snap();
            c
        };
        // Lange, dichte Passage: Rueckstellung langsamer als eingestellt
        let mut c = build();
        dc(&mut c, DC, DC, 48_000);
        let start = c.gain_reduction_db();
        dc(&mut c, 0.0, 0.0, 2400);
        assert!(c.gain_reduction_db() / start > 0.5);
        // Kurzer Stoss: Rueckstellung schneller als eingestellt
        let mut c = build();
        dc(&mut c, DC, DC, 240);
        let start = c.gain_reduction_db();
        assert!(start > 5.0);
        dc(&mut c, 0.0, 0.0, 2400);
        assert!(c.gain_reduction_db() / start < 0.2);
    }

    #[test]
    fn ratio_one_is_unity() {
        for knee in [0.0, 12.0] {
            let mut c = fast(-30.0, 1.0, knee);
            let input = sine(440.0, 4800);
            let mut l = input.clone();
            let mut r = input.clone();
            c.process(&mut l, &mut r);
            for (a, b) in l.iter().zip(&input) {
                assert!((a - b).abs() < 1e-5);
            }
            assert!(c.gain_reduction_db() < 1e-3);
        }
    }

    #[test]
    fn mix_zero_is_dry() {
        let mut c = fast(-40.0, 10.0, 0.0);
        c.set_makeup_db(12.0);
        c.set_mix(0.0);
        c.snap();
        let input = sine(440.0, 4800);
        let mut l = input.clone();
        let mut r = input.clone();
        c.process(&mut l, &mut r);
        for (a, b) in l.iter().zip(&input) {
            assert!((a - b).abs() < 1e-6);
        }
    }

    #[test]
    fn mix_blends_dry_and_wet() {
        let mut c = fast(-30.0, 100.0, 0.0);
        c.set_mix(0.5);
        c.snap();
        let (out, _) = dc(&mut c, DC, DC, 9600);
        let wet = db_to_lin(-30.0);
        assert!((out - 0.5 * (DC + wet)).abs() < 0.005, "out {out}");
    }

    #[test]
    fn makeup_is_applied() {
        let mut c = fast(0.0, 4.0, 0.0);
        c.set_makeup_db(6.0);
        c.snap();
        let (out, _) = dc(&mut c, 0.1, 0.1, 4800);
        assert!((to_db(out / 0.1) - 6.0).abs() < 0.05);
    }

    #[test]
    fn auto_makeup_restores_full_scale() {
        let mut c = fast(-20.0, 4.0, 0.0);
        c.set_auto_makeup(true);
        c.snap();
        let (out, _) = dc(&mut c, 1.0, 1.0, 9600);
        assert!(to_db(out).abs() < 0.2, "out {}", to_db(out));
    }

    #[test]
    fn stereo_link_one_gives_equal_gain() {
        let mut c = fast(-20.0, 8.0, 0.0);
        c.set_stereo_link(1.0);
        let (l, r) = dc(&mut c, 0.5, 0.01, 9600);
        let gl = l / 0.5;
        let gr = r / 0.01;
        assert!(gl < 0.5, "left not compressed: {gl}");
        assert!((gl - gr).abs() < 1e-5, "gains {gl} vs {gr}");
    }

    #[test]
    fn stereo_link_zero_is_independent_and_half_is_between() {
        let mut c = fast(-20.0, 8.0, 0.0);
        c.set_stereo_link(0.0);
        let (_, r) = dc(&mut c, 0.5, 0.01, 9600);
        assert!((r - 0.01).abs() < 1e-5, "right touched: {r}");
        let mut c = fast(-20.0, 8.0, 0.0);
        c.set_stereo_link(0.5);
        let (_, r) = dc(&mut c, 0.5, 0.01, 9600);
        assert!(r < 0.0099 && r > 0.002, "half link: {r}");
    }

    #[test]
    fn sidechain_key_ducks_main() {
        let mut c = fast(-10.0, 100.0, 0.0);
        let mut main_alone = vec![0.1; 9600];
        let mut r = vec![0.1; 9600];
        c.process(&mut main_alone, &mut r);
        assert!(
            (main_alone[9599] - 0.1).abs() < 1e-5,
            "main alone compressed"
        );
        assert!(c.gain_reduction_db() < 0.01);

        let mut c = fast(-10.0, 100.0, 0.0);
        let mut l = vec![0.1; 9600];
        let mut r = vec![0.1; 9600];
        let key = vec![1.0; 9600];
        c.process_sidechain(&mut l, &mut r, &key, &key);
        let want = 0.1 * db_to_lin(static_gr(0.0, -10.0, 100.0, 0.0));
        assert!(
            (l[9599] - want).abs() < 0.002,
            "ducked {} want {want}",
            l[9599]
        );
        assert!(c.gain_reduction_db() > 9.0);
    }

    #[test]
    fn sidechain_hpf_reduces_low_frequency_triggering() {
        let run = |hpf: f32| {
            let mut c = fast(-20.0, 4.0, 0.0);
            c.set_detector(DetectorMode::Rms);
            c.set_sidechain_hpf_hz(hpf);
            c.snap();
            let key: Vec<f32> = sine(40.0, 24_000).iter().map(|x| x * 0.5).collect();
            let mut l = vec![0.01; 24_000];
            let mut r = vec![0.01; 24_000];
            c.process_sidechain(&mut l, &mut r, &key, &key);
            c.gain_reduction_db()
        };
        let open = run(0.0);
        let filtered = run(150.0);
        assert!(open > 5.0, "open {open}");
        assert!(filtered < 1.0, "filtered {filtered}");
    }

    #[test]
    fn non_finite_input_gives_finite_output() {
        let mut c = fast(-20.0, 4.0, 6.0);
        c.set_detector(DetectorMode::Rms);
        c.set_sidechain_hpf_hz(100.0);
        let mut l = vec![0.5, f32::NAN, f32::INFINITY, -1.0, f32::NEG_INFINITY, 0.3];
        let mut r = vec![f32::NAN, 0.2, 0.2, f32::INFINITY, 0.1, 0.1];
        let key = vec![f32::NAN, f32::INFINITY, 0.5, 0.5, f32::NAN, 0.5];
        c.process_sidechain(&mut l, &mut r, &key, &key);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        assert!(c.gain_reduction_db().is_finite());
        let (a, b) = dc(&mut c, 0.1, 0.1, 480);
        assert!(a.is_finite() && b.is_finite() && a > 0.0);
    }

    #[test]
    fn rms_detector_recovers_from_a_huge_key_sample() {
        // Ein endlicher, aber riesiger Schluessel laesst key * key ueberlaufen.
        let rms_comp = || {
            let mut c = fast(-20.0, 4.0, 0.0);
            c.set_detector(DetectorMode::Rms);
            c
        };
        let want = sine_gain_db(&mut rms_comp(), db_to_lin(-5.0));
        for huge in [2e19_f32, -1e30, f32::MAX] {
            let mut c = rms_comp();
            let mut l = vec![huge];
            let mut r = vec![huge];
            c.process(&mut l, &mut r);
            assert!(c.gain_reduction_db().is_finite());
            let got = sine_gain_db(&mut c, db_to_lin(-5.0));
            assert!(
                (got - want).abs() < 0.3,
                "key {huge}: got {got} dB, want {want} dB"
            );
        }
    }

    #[test]
    fn reset_clears_state() {
        let mut c = fast(-30.0, 100.0, 0.0);
        c.set_detector(DetectorMode::Rms);
        dc(&mut c, DC, DC, 9600);
        assert!(c.gain_reduction_db() > 10.0);
        c.reset();
        assert_eq!(c.gain_reduction_db(), 0.0);
        let (a, _) = dc(&mut c, 0.001, 0.001, 1);
        assert!((a - 0.001).abs() < 1e-6);
    }

    #[test]
    fn invalid_parameters_are_ignored_or_clamped() {
        let reference = |f: &dyn Fn(&mut Compressor)| {
            let mut c = fast(-20.0, 4.0, 6.0);
            f(&mut c);
            c.snap();
            dc(&mut c, 0.7, 0.2, 4800)
        };
        let base = reference(&|_| {});
        let bad = reference(&|c| {
            for v in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                c.set_threshold_db(v);
                c.set_ratio(v);
                c.set_knee_db(v);
                c.set_attack_ms(v);
                c.set_release_ms(v);
                c.set_makeup_db(v);
                c.set_mix(v);
                c.set_stereo_link(v);
                c.set_sidechain_hpf_hz(v);
                c.set_sample_rate(v);
            }
        });
        assert_eq!(base, bad);
        // Ausserhalb des Bereichs wird begrenzt
        let low = reference(&|c| c.set_ratio(0.1));
        let one = reference(&|c| c.set_ratio(1.0));
        assert_eq!(low, one);
        let high = reference(&|c| c.set_ratio(1e9));
        let inf = reference(&|c| c.set_ratio(100.0));
        assert_eq!(high, inf);
        let m = reference(&|c| c.set_mix(5.0));
        let m1 = reference(&|c| c.set_mix(1.0));
        assert_eq!(m, m1);
        let k = reference(&|c| c.set_stereo_link(-3.0));
        let k0 = reference(&|c| c.set_stereo_link(0.0));
        assert_eq!(k, k0);
        // Extreme Werte bleiben endlich
        let (a, b) = reference(&|c| {
            c.set_threshold_db(-1e9);
            c.set_attack_ms(-5.0);
            c.set_release_ms(1e12);
            c.set_makeup_db(1e9);
        });
        assert!(a.is_finite() && b.is_finite());
    }

    #[test]
    fn unequal_lengths_and_empty_buffers_do_not_panic() {
        let mut c = fast(-20.0, 4.0, 0.0);
        c.process(&mut [], &mut []);
        let mut l = vec![0.5; 100];
        let mut r = vec![0.5; 60];
        c.process(&mut l, &mut r);
        assert_eq!(l[99], 0.5);
        let mut l = vec![0.5; 100];
        let mut r = vec![0.5; 100];
        let key = vec![0.5; 40];
        c.process_sidechain(&mut l, &mut r, &key, &key[..30]);
        assert_eq!(l[99], 0.5);
        assert_eq!(r[99], 0.5);
    }

    #[test]
    fn sample_rate_change_keeps_timing() {
        let mut c = Compressor::new(SR);
        c.set_sample_rate(96_000.0);
        c.set_threshold_db(-30.0);
        c.set_ratio(100.0);
        c.set_attack_ms(20.0);
        c.snap();
        let target = static_gr(to_db(DC), -30.0, 100.0, 0.0).abs();
        dc(&mut c, DC, DC, 1920);
        assert!((c.gain_reduction_db() / target - 0.632).abs() < 0.03);
    }
}
