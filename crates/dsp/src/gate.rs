//! Noise Gate und Expander mit Hold, Hysterese, Detektor Filtern und externem Schluessel.
//!
//! Verfahren pro Sample: Das Schluesselsignal (bei `Effect::process` das Eingangssignal
//! selbst, bei `Gate::process_sidechain` ein externes Signal) laeuft optional durch Hoch und
//! Tiefpass in einen Spitzen Detektor (sofortiger Anstieg, feste Abfallzeit von 5 ms), beide
//! Kanaele werden gekoppelt (der lautere zaehlt). Der Pegel in dB steuert einen Zustand
//! offen/zu: Ueber der Schwelle oeffnet das Gate. Es schliesst erst, wenn der Pegel
//! `Hysterese` dB unter die Schwelle gefallen ist und die Haltezeit ohne Unterbrechung
//! abgelaufen ist. Die Absenkung folgt dem Ziel in dB mit konstanter Steigung: `attack` und
//! `release` sind die Zeit, in der ein Weg von 80 dB (die groesste Tiefe) zurueckgelegt wird,
//! eine kleinere Tiefe braucht entsprechend weniger. Offen ist das Ziel 0 dB. Geschlossen ist
//! es bei Verhaeltnis 100 oder mehr die ganze Tiefe (hartes Gate), darunter die Kennlinie des
//! Expanders `(Pegel - Schwelle) * (Verhaeltnis - 1)`, hoechstens die Tiefe.
//!
//! Alle Zustaende liegen im Konstruktor, danach gibt es keine Allokation.

use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use std::f32::consts::FRAC_1_SQRT_2;

/// Ab diesem Verhaeltnis ist das Gate hart (volle Tiefe).
const RATIO_HARD: f32 = 100.0;
/// Groesste Tiefe in dB, zugleich der Bezugsweg fuer Anstiegs und Rueckstellzeit.
const MAX_RANGE_DB: f32 = 80.0;
/// Abfallzeit des Spitzen Detektors in Sekunden.
const DETECTOR_RELEASE_SECS: f32 = 0.005;
/// Kleinster erkannter Pegel (-120 dB), schuetzt vor log10(0).
const MIN_LEVEL: f32 = 1e-6;
/// Faktor von dB auf den natuerlichen Logarithmus des Amplitudenfaktors.
const DB_TO_NEPER: f32 = std::f32::consts::LN_10 / 20.0;
const MIN_SR: f32 = 8_000.0;
const MAX_SR: f32 = 768_000.0;

/// Wertet nur endliche Werte aus und begrenzt sie auf den Bereich.
fn set_clamped(slot: &mut f32, value: f32, lo: f32, hi: f32) {
    if value.is_finite() {
        *slot = value.clamp(lo, hi);
    }
}

/// Stereo Gate und Expander mit Anzeige von Zustand und Absenkung.
pub struct Gate {
    sr: f32,
    threshold_db: f32,
    range_db: f32,
    ratio: f32,
    attack_ms: f32,
    hold_ms: f32,
    release_ms: f32,
    hysteresis_db: f32,
    hpf_hz: f32,
    lpf_hz: f32,
    // Abgeleitete Werte
    attack_step: f32,
    soft_step: f32,
    release_step: f32,
    hold_samples: u32,
    detector_decay: f32,
    // Detektor Zustand
    hpf_l: Biquad,
    hpf_r: Biquad,
    lpf_l: Biquad,
    lpf_r: Biquad,
    env: f32,
    // Zustand: offen, verbleibende Haltezeit, Absenkung in dB (>= 0)
    open: bool,
    hold_left: u32,
    reduction_db: f32,
    /// Der letzte Verlauf in Stuecken von [`PART_SECS`], das aelteste zuerst.
    parts: [Past; PARTS],
    part_samples: u32,
    part_left: u32,
    /// Das laufende Stueck.
    part: Past,
    /// Alle Stuecke vor [`RISE_PARTS`] zusammen.
    before: Past,
    /// So lange gilt ein Regler noch als gerade gedreht, in Samples.
    turned: u32,
    /// Die Absenkung geht wegen eines gedrehten Reglers zurueck, nicht wegen eines Anschlags.
    soft: bool,
    /// Ob schon ein Frame lief. Bis dahin steht das Gate ganz zu, egal wie tief.
    primed: bool,
}

/// So lange nach dem Drehen oeffnet das Gate fuer einen anliegenden Ton weich, in Sekunden.
const TURNED_SECS: f32 = 0.05;
/// Laenge eines Stuecks des Verlaufs in Sekunden und ihre Zahl, zusammen 70 ms. Das reicht ueber
/// tiefe Toene und die Schwebung eines Akkords.
const PART_SECS: f32 = 0.005;
const PARTS: usize = 14;
/// Die juengsten Stuecke zaehlen nicht: so lange, 10 ms, darf ein Anschlag ansteigen.
const RISE_PARTS: usize = 2;
/// Kuerzester Anstieg dabei in Millisekunden.
const SOFT_ATTACK_MS: f32 = 20.0;

/// Hoechster Pegel und hoechste Schwelle in dB, solange das Gate zu war.
#[derive(Clone, Copy)]
struct Past {
    level: f32,
    threshold: f32,
}

impl Past {
    const NONE: Self = Self {
        level: f32::NEG_INFINITY,
        threshold: f32::NEG_INFINITY,
    };

    fn max(self, other: Self) -> Self {
        Self {
            level: self.level.max(other.level),
            threshold: self.threshold.max(other.threshold),
        }
    }
}

impl Gate {
    /// Ob die Schwelle zum Signal kam und nicht das Signal zur Schwelle: sie hat sich seit eben
    /// weiter gesenkt, als der Pegel gestiegen ist. Bei stehender Schwelle also nie.
    fn threshold_came(&self, level_db: f32) -> bool {
        let sunk = self.before.threshold - self.threshold_db;
        sunk > (level_db - self.before.level).max(0.0)
    }

    /// Vergisst den Verlauf.
    fn forget(&mut self) {
        self.parts = [Past::NONE; PARTS];
        self.part = Past::NONE;
        self.before = Past::NONE;
    }

    /// Schreibt den Verlauf fort.
    fn remember(&mut self, level: f32) {
        if !self.open {
            let threshold = self.threshold_db;
            self.part = self.part.max(Past { level, threshold });
        }
        self.part_left = self.part_left.saturating_sub(1);
        if self.part_left == 0 {
            self.part_left = self.part_samples;
            self.parts.rotate_left(1);
            self.parts[PARTS - 1] = self.part;
            self.part = Past::NONE;
            let old = self.parts.iter().take(PARTS - RISE_PARTS);
            self.before = old.fold(Past::NONE, |a, &b| a.max(b));
        }
    }

    /// Setzt einen Wert der Kennlinie und merkt sich, dass er sich bewegt hat.
    fn turn(&mut self, slot: fn(&mut Self) -> &mut f32, value: f32, lo: f32, hi: f32) {
        let before = *slot(self);
        set_clamped(slot(self), value, lo, hi);
        if self.primed && *slot(self) != before {
            self.turned = (TURNED_SECS * self.sr) as u32;
        }
    }

    /// Neues Gate: -40 dB, 80 dB Tiefe, hart, 1 ms, 50 ms Hold, 100 ms, 3 dB Hysterese.
    /// Es startet geschlossen.
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(MIN_SR, MAX_SR)
        } else {
            48_000.0
        };
        let hpf = || Biquad::new(sr, FilterKind::HighPass, 100.0, FRAC_1_SQRT_2, 0.0);
        let lpf = || Biquad::new(sr, FilterKind::LowPass, 10_000.0, FRAC_1_SQRT_2, 0.0);
        let mut g = Self {
            sr,
            threshold_db: -40.0,
            range_db: MAX_RANGE_DB,
            ratio: RATIO_HARD,
            attack_ms: 1.0,
            hold_ms: 50.0,
            release_ms: 100.0,
            hysteresis_db: 3.0,
            hpf_hz: 0.0,
            lpf_hz: 0.0,
            attack_step: 0.0,
            soft_step: 0.0,
            release_step: 0.0,
            hold_samples: 0,
            detector_decay: 0.0,
            hpf_l: hpf(),
            hpf_r: hpf(),
            lpf_l: lpf(),
            lpf_r: lpf(),
            env: 0.0,
            open: false,
            hold_left: 0,
            reduction_db: MAX_RANGE_DB,
            parts: [Past::NONE; PARTS],
            part_samples: 1,
            part_left: 1,
            part: Past::NONE,
            before: Past::NONE,
            turned: 0,
            soft: false,
            primed: false,
        };
        g.update_coefs();
        g.reduction_db = g.range_db;
        g
    }

    /// Schwelle in dB, begrenzt auf -80 bis 0.
    pub fn set_threshold_db(&mut self, db: f32) {
        set_clamped(&mut self.threshold_db, db, -80.0, 0.0);
    }

    /// Tiefe in dB (0 bis 80): so weit senkt das geschlossene Gate ab.
    pub fn set_range_db(&mut self, db: f32) {
        self.turn(|g| &mut g.range_db, db, 0.0, MAX_RANGE_DB);
        if !self.primed {
            self.reduction_db = self.range_db;
        }
    }

    /// Verhaeltnis des Expanders, 1 bis 100. Ab 100 ist das Gate hart.
    pub fn set_ratio(&mut self, ratio: f32) {
        self.turn(|g| &mut g.ratio, ratio, 1.0, RATIO_HARD);
    }

    /// Anstiegszeit in Millisekunden (0,01 bis 500) fuer einen Weg von 80 dB.
    pub fn set_attack_ms(&mut self, ms: f32) {
        set_clamped(&mut self.attack_ms, ms, 0.01, 500.0);
        self.update_coefs();
    }

    /// Haltezeit in Millisekunden (0 bis 2000).
    pub fn set_hold_ms(&mut self, ms: f32) {
        set_clamped(&mut self.hold_ms, ms, 0.0, 2000.0);
        self.update_coefs();
    }

    /// Rueckstellzeit in Millisekunden (1 bis 5000) fuer einen Weg von 80 dB.
    pub fn set_release_ms(&mut self, ms: f32) {
        set_clamped(&mut self.release_ms, ms, 1.0, 5000.0);
        self.update_coefs();
    }

    /// Hysterese in dB (0 bis 24): das Gate schliesst erst so weit unter der Schwelle.
    pub fn set_hysteresis_db(&mut self, db: f32) {
        set_clamped(&mut self.hysteresis_db, db, 0.0, 24.0);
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
        for f in [&mut self.hpf_l, &mut self.hpf_r] {
            f.set_params(self.hpf_hz, FRAC_1_SQRT_2, 0.0);
            f.snap();
        }
    }

    /// Tiefpass im Detektor in Hz (200 bis 20000), 0 oder weniger schaltet ihn aus.
    pub fn set_sidechain_lpf_hz(&mut self, hz: f32) {
        if !hz.is_finite() {
            return;
        }
        if hz <= 0.0 {
            self.lpf_hz = 0.0;
            return;
        }
        self.lpf_hz = hz.clamp(200.0, 20_000.0);
        for f in [&mut self.lpf_l, &mut self.lpf_r] {
            f.set_params(self.lpf_hz, FRAC_1_SQRT_2, 0.0);
            f.snap();
        }
    }

    /// Ob das Gate offen ist (fuer die Anzeige).
    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Aktuelle Absenkung in dB als positive Zahl, 0 bei vollstaendig offenem Gate.
    pub fn gain_reduction_db(&self) -> f32 {
        if self.reduction_db < 1e-6 {
            0.0
        } else {
            self.reduction_db
        }
    }

    /// Bearbeitet das Signal, der Detektor hoert auf das Schluesselsignal
    /// `sc_left`/`sc_right`. Die kuerzeste der vier Laengen zaehlt, der Rest bleibt
    /// unveraendert.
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
        let per_ms = self.sr * 0.001;
        self.attack_step = MAX_RANGE_DB / (self.attack_ms * per_ms);
        self.soft_step = MAX_RANGE_DB / (SOFT_ATTACK_MS * per_ms);
        self.release_step = MAX_RANGE_DB / (self.release_ms * per_ms);
        self.hold_samples = (self.hold_ms * per_ms).round() as u32;
        self.part_samples = ((PART_SECS * self.sr) as u32).max(1);
        self.detector_decay = (-1.0 / (DETECTOR_RELEASE_SECS * self.sr)).exp();
    }

    /// Verarbeitet ein Stereo Sample mit dem Schluesselsignal `kl`/`kr`.
    fn tick(&mut self, in_l: f32, in_r: f32, kl: f32, kr: f32) -> (f32, f32) {
        let in_l = sanitize(in_l);
        let in_r = sanitize(in_r);
        let (mut kl, mut kr) = (sanitize(kl), sanitize(kr));
        if self.hpf_hz > 0.0 {
            kl = self.hpf_l.process_sample(kl);
            kr = self.hpf_r.process_sample(kr);
        }
        if self.lpf_hz > 0.0 {
            kl = self.lpf_l.process_sample(kl);
            kr = self.lpf_r.process_sample(kr);
        }

        // Spitzen Detektor: sofort hoch, mit fester Zeit herunter.
        let peak = kl.abs().max(kr.abs());
        self.env = flush_denormal(peak.max(self.env * self.detector_decay));
        let level_db = 20.0 * self.env.max(MIN_LEVEL).log10();

        self.turned = self.turned.saturating_sub(1);
        let came = !self.open && self.threshold_came(level_db);
        // Zustand offen/zu mit Hysterese und Haltezeit.
        if self.open {
            if level_db >= self.threshold_db - self.hysteresis_db {
                self.hold_left = self.hold_samples;
            } else if self.hold_left > 0 {
                self.hold_left -= 1;
            } else {
                self.open = false;
            }
        } else if level_db > self.threshold_db {
            self.open = true;
            // Was hier entschieden ist, gilt fuer die ganze Bewegung.
            self.soft = came;
            if !came {
                // Der naechste Vergleich soll nicht den Anlauf dieses Anschlags sehen.
                self.forget();
            }
        }

        // Ziel der Absenkung (>= 0 dB) und Weg dorthin mit fester Steigung.
        let target = if self.open {
            0.0
        } else if self.ratio >= RATIO_HARD {
            self.range_db
        } else {
            ((self.threshold_db - level_db) * (self.ratio - 1.0)).clamp(0.0, self.range_db)
        };
        self.primed = true;
        if !self.open {
            // Tiefe und Verhaeltnis bewegen nur das geschlossene Gate.
            self.soft = came || self.turned > 0;
        }
        self.remember(level_db);
        self.reduction_db = if target < self.reduction_db {
            let step = if self.soft {
                self.attack_step.min(self.soft_step)
            } else {
                self.attack_step
            };
            (self.reduction_db - step).max(target)
        } else {
            (self.reduction_db + self.release_step).min(target)
        };

        let gain = (-self.reduction_db * DB_TO_NEPER).exp();
        (sanitize(in_l * gain), sanitize(in_r * gain))
    }
}

impl Effect for Gate {
    /// Loescht den Zustand, das Gate ist danach geschlossen.
    fn reset(&mut self) {
        for f in [
            &mut self.hpf_l,
            &mut self.hpf_r,
            &mut self.lpf_l,
            &mut self.lpf_r,
        ] {
            f.reset();
        }
        self.env = 0.0;
        self.open = false;
        self.hold_left = 0;
        self.forget();
        self.part_left = self.part_samples;
        self.turned = 0;
        self.soft = false;
        self.primed = false;
        self.reduction_db = self.range_db;
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if !(sr.is_finite() && (MIN_SR..=MAX_SR).contains(&sr)) {
            return;
        }
        self.sr = sr;
        for f in [
            &mut self.hpf_l,
            &mut self.hpf_r,
            &mut self.lpf_l,
            &mut self.lpf_r,
        ] {
            f.set_sample_rate(sr);
        }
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
    use crate::testutil::{SR, noise, rms, sine, to_db, turn_click};
    use std::f32::consts::TAU;

    fn db_to_lin(db: f32) -> f32 {
        10f32.powf(db / 20.0)
    }

    /// Hartes Gate: -30 dB, 40 dB Tiefe, schnelle Zeiten, ohne Hold und Hysterese.
    fn gate() -> Gate {
        let mut g = Gate::new(SR);
        g.set_threshold_db(-30.0);
        g.set_range_db(40.0);
        g.set_ratio(100.0);
        g.set_attack_ms(0.1);
        g.set_hold_ms(0.0);
        g.set_release_ms(5.0);
        g.set_hysteresis_db(0.0);
        g
    }

    fn tone(amp_db: f32, n: usize) -> Vec<f32> {
        let a = db_to_lin(amp_db);
        sine(1000.0, n).iter().map(|x| x * a).collect()
    }

    fn run(g: &mut Gate, input: &[f32]) -> Vec<f32> {
        let mut l = input.to_vec();
        let mut r = input.to_vec();
        g.process(&mut l, &mut r);
        l
    }

    /// Pegel des Ausgangs gegen den Eingang im letzten Viertel, in dB.
    fn tail_gain_db(input: &[f32], out: &[f32]) -> f32 {
        let t = input.len() * 3 / 4;
        to_db(rms(&out[t..]) / rms(&input[t..]))
    }

    #[test]
    fn closes_below_threshold_and_attenuates_by_range() {
        let mut g = gate();
        let input = tone(-60.0, 24_000);
        let out = run(&mut g, &input);
        assert!(!g.is_open());
        let got = tail_gain_db(&input, &out);
        assert!((got + 40.0).abs() < 0.5, "got {got}");
        assert!((g.gain_reduction_db() - 40.0).abs() < 0.01);
    }

    #[test]
    fn opens_above_threshold() {
        let mut g = gate();
        let input = tone(-10.0, 24_000);
        let out = run(&mut g, &input);
        assert!(g.is_open());
        let got = tail_gain_db(&input, &out);
        assert!(got.abs() < 0.1, "got {got}");
    }

    #[test]
    fn hold_keeps_the_gate_open() {
        let mut g = gate();
        g.set_hold_ms(50.0);
        run(&mut g, &tone(-6.0, 4800));
        assert!(g.is_open());
        // 2000 Samples Stille (42 ms) liegen innerhalb von Hold plus Detektor Abfall.
        run(&mut g, &vec![0.0; 2000]);
        assert!(g.is_open(), "Hold muss das Gate offen halten");
        run(&mut g, &vec![0.0; 3000]);
        assert!(!g.is_open(), "nach Hold muss es schliessen");

        let mut g = gate();
        run(&mut g, &tone(-6.0, 4800));
        run(&mut g, &vec![0.0; 2000]);
        assert!(!g.is_open(), "ohne Hold schliesst es sofort");
    }

    /// Anzahl der Wechsel offen/zu bei einer Amplitude, die um -30 dB mit +-2 dB schwankt.
    fn transitions(hysteresis_db: f32) -> usize {
        let mut g = gate();
        g.set_hysteresis_db(hysteresis_db);
        g.set_release_ms(10.0);
        let n = 24_000;
        let input: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / SR;
                let db = -30.0 + 2.0 * (std::f32::consts::TAU * 20.0 * t).sin();
                db_to_lin(db) * (std::f32::consts::TAU * 1000.0 * t).sin()
            })
            .collect();
        let mut count = 0;
        let mut last = g.is_open();
        for chunk in input.chunks(16) {
            let mut l = chunk.to_vec();
            let mut r = chunk.to_vec();
            g.process(&mut l, &mut r);
            if g.is_open() != last {
                count += 1;
                last = g.is_open();
            }
        }
        count
    }

    #[test]
    fn hysteresis_prevents_chatter() {
        assert!(transitions(0.0) >= 6, "ohne Hysterese flattert das Gate");
        assert_eq!(transitions(6.0), 1, "mit Hysterese oeffnet es nur einmal");
    }

    /// Erster Index, ab dem `f` wahr wird, beim Durchlaufen von `n` Samples.
    fn first_index(g: &mut Gate, input: &[f32], f: impl Fn(&Gate) -> bool) -> usize {
        for (i, &x) in input.iter().enumerate() {
            let (mut l, mut r) = ([x], [x]);
            g.process(&mut l, &mut r);
            if f(g) {
                return i;
            }
        }
        usize::MAX
    }

    #[test]
    fn attack_time_is_the_full_range_travel() {
        let mut g = gate();
        g.set_range_db(80.0);
        g.set_attack_ms(10.0);
        let loud = vec![0.5; 4800];
        let t1 = first_index(&mut g, &loud, |g| g.gain_reduction_db() < 79.0);
        let mut g2 = gate();
        g2.set_range_db(80.0);
        g2.set_attack_ms(10.0);
        let t2 = first_index(&mut g2, &loud, |g| g.gain_reduction_db() < 1.0);
        let got = t2 - t1;
        // 78 dB von 80 dB in 10 ms sind 468 Samples.
        assert!((got as i32 - 468).abs() < 20, "got {got}");
    }

    #[test]
    fn release_time_is_the_full_range_travel() {
        let mut g = gate();
        g.set_range_db(80.0);
        g.set_release_ms(20.0);
        run(&mut g, &vec![0.5; 4800]);
        assert!(g.is_open());
        let silence = vec![0.0; 9600];
        let t1 = first_index(&mut g, &silence, |g| g.gain_reduction_db() > 1.0);
        let mut g2 = gate();
        g2.set_range_db(80.0);
        g2.set_release_ms(20.0);
        run(&mut g2, &vec![0.5; 4800]);
        let t2 = first_index(&mut g2, &silence, |g| g.gain_reduction_db() >= 79.0);
        let got = t2 - t1;
        // 78 dB von 80 dB in 20 ms sind 936 Samples.
        assert!((got as i32 - 936).abs() < 40, "got {got}");
    }

    #[test]
    fn external_key_opens_the_gate() {
        let n = 12_000;
        let quiet = tone(-60.0, n);
        let loud = tone(-6.0, n);
        let silent = vec![0.0; n];

        let mut g = gate();
        let (mut l, mut r) = (quiet.clone(), quiet.clone());
        g.process_sidechain(&mut l, &mut r, &loud, &loud);
        assert!(g.is_open());
        let got = tail_gain_db(&quiet, &l);
        assert!(got.abs() < 0.1, "Schluessel laut: {got}");

        let mut g = gate();
        let (mut l, mut r) = (loud.clone(), loud.clone());
        g.process_sidechain(&mut l, &mut r, &silent, &silent);
        assert!(!g.is_open());
        let got = tail_gain_db(&loud, &l);
        assert!((got + 40.0).abs() < 0.5, "Schluessel still: {got}");
    }

    #[test]
    fn expander_ratio_follows_the_curve() {
        let mut g = gate();
        g.set_range_db(80.0);
        g.set_ratio(2.0);
        // -40 dB Gleichspannung, 10 dB unter der Schwelle: bei 2:1 um 10 dB leiser.
        let out = run(&mut g, &vec![db_to_lin(-40.0); 9600]);
        let got = to_db(out[9599] / db_to_lin(-40.0));
        assert!((got + 10.0).abs() < 0.3, "got {got}");
        assert!(!g.is_open());
    }

    #[test]
    fn sidechain_filters_shape_the_detector() {
        let n = 12_000;
        let low: Vec<f32> = sine(50.0, n).iter().map(|x| x * 0.5).collect();
        let quiet = tone(-60.0, n);

        let mut g = gate();
        let (mut l, mut r) = (quiet.clone(), quiet.clone());
        g.process_sidechain(&mut l, &mut r, &low, &low);
        assert!(g.is_open(), "ohne Filter oeffnet der tiefe Schluessel");

        let mut g = gate();
        g.set_sidechain_hpf_hz(2000.0);
        let (mut l, mut r) = (quiet.clone(), quiet.clone());
        g.process_sidechain(&mut l, &mut r, &low, &low);
        assert!(!g.is_open(), "Hochpass im Detektor sperrt 50 Hz");

        let high: Vec<f32> = sine(5000.0, n).iter().map(|x| x * 0.5).collect();
        let mut g = gate();
        g.set_sidechain_lpf_hz(500.0);
        let (mut l, mut r) = (quiet.clone(), quiet.clone());
        g.process_sidechain(&mut l, &mut r, &high, &high);
        assert!(!g.is_open(), "Tiefpass im Detektor sperrt 5 kHz bei 500 Hz");
    }

    #[test]
    fn non_finite_input_gives_finite_output() {
        let mut g = gate();
        let mut l = vec![f32::NAN, f32::INFINITY, -f32::INFINITY, 0.5, 0.0, 0.5];
        let mut r = l.clone();
        let key = vec![f32::NAN; 6];
        g.process_sidechain(&mut l, &mut r, &key, &key);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
        g.process(&mut l, &mut r);
        assert!(l.iter().chain(r.iter()).all(|x| x.is_finite()));
    }

    #[test]
    fn setters_ignore_non_finite_and_clamp() {
        let mut g = gate();
        g.set_threshold_db(f32::NAN);
        g.set_range_db(f32::INFINITY);
        g.set_ratio(f32::NAN);
        g.set_attack_ms(f32::NAN);
        g.set_hold_ms(f32::NAN);
        g.set_release_ms(f32::NAN);
        g.set_hysteresis_db(f32::NAN);
        g.set_sidechain_hpf_hz(f32::NAN);
        g.set_sidechain_lpf_hz(f32::NAN);
        let input = tone(-60.0, 24_000);
        let out = run(&mut g, &input);
        assert!(!g.is_open());
        let got = tail_gain_db(&input, &out);
        assert!((got + 40.0).abs() < 0.5, "NaN darf nichts aendern: {got}");

        g.set_range_db(1e9);
        let out = run(&mut g, &input);
        let got = tail_gain_db(&input, &out);
        assert!(
            (got + 80.0).abs() < 0.5,
            "Tiefe wird auf 80 dB begrenzt: {got}"
        );
        g.set_threshold_db(1e9);
        g.set_ratio(-5.0);
        g.set_hysteresis_db(-5.0);
        let out = run(&mut g, &tone(-0.5, 4800));
        assert!(out.iter().all(|x| x.is_finite()));
    }

    /// Liegt der Ton schon an, reisst ein Dreh an der Schwelle das Gate nicht mitten in der Welle
    /// auf, auch nicht bei kuerzestem Anstieg.
    #[test]
    fn turning_a_knob_opens_softly() {
        type Knob = (&'static str, fn(&mut Gate, f32));
        let knobs: [Knob; 2] = [
            ("Schwelle", |g, t| g.set_threshold_db(-60.0 + 60.0 * t)),
            ("Tiefe", |g, t| g.set_range_db(80.0 * t)),
        ];
        for hz in [41.3, 223.7] {
            for (name, set) in knobs {
                let make = || {
                    let mut g = Gate::new(SR);
                    g.set_attack_ms(0.5);
                    g.set_release_ms(200.0);
                    g.set_threshold_db(0.0);
                    g
                };
                let click = turn_click(make, set, hz);
                assert!(click < 1.0, "{name}, {hz} Hz: {click}");
            }
        }
    }

    /// Ein Anschlag oeffnet so schnell wie eingestellt, auch kurz nach dem Drehen.
    #[test]
    fn a_hit_right_after_turning_still_opens_fast() {
        let hit = |turn: bool| {
            let mut g = Gate::new(SR);
            g.set_threshold_db(if turn { -30.0 } else { -40.0 });
            g.process(&mut [0.0; 480], &mut [0.0; 480]);
            g.set_threshold_db(-40.0);
            let (mut l, mut r) = ([0.5; 96], [0.5; 96]);
            g.process(&mut l, &mut r);
            l
        };
        assert_eq!(hit(true), hit(false));
        assert!(hit(true)[60] > 0.49);
    }

    /// Schlaege im Takt oeffnen so schnell wie eingestellt, auch waehrend sich die Schwelle
    /// staendig bewegt, hart und als Expander.
    #[test]
    fn hits_stay_fast_while_the_threshold_moves() {
        // Alle 125 ms ein Schlag, der in 20 ms auf ein Zehntel faellt.
        let input: Vec<f32> = (0..48_000)
            .map(|i| {
                let t = (i % 6_000) as f32 / SR;
                0.5 * 10f32.powf(-t / 0.02) * (TAU * 200.0 * t).cos()
            })
            .collect();
        for ratio in [4.0, 100.0] {
            let play = |moving: bool| {
                let mut g = Gate::new(SR);
                g.set_attack_ms(0.5);
                g.set_hold_ms(5.0);
                g.set_release_ms(20.0);
                g.set_ratio(ratio);
                let (mut l, mut r) = (input.clone(), input.clone());
                for (n, (l, r)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
                    let sway = if moving { (n as f32 * 0.3).sin() } else { 0.0 };
                    g.set_threshold_db(-30.0 + sway);
                    g.process(l, r);
                }
                l
            };
            let (still, moving) = (play(false), play(true));
            for hit in 1..8 {
                // 0,5 bis 1,5 ms nach dem Schlag.
                let part = hit * 6_000 + 24..hit * 6_000 + 72;
                let (a, b) = (rms(&moving[part.clone()]), rms(&still[part]));
                assert!(a > 0.9 * b, "Ratio {ratio}, Schlag {hit}: {a} statt {b}");
            }
        }
    }

    /// Dasselbe mit weichem Einsatz, tiefem Ton und Uebersprechen zwischen den Schlaegen: der Pegel
    /// waechst dann von Sample zu Sample nur wenig.
    #[test]
    fn hits_with_a_soft_onset_stay_fast_while_the_threshold_moves() {
        let mut found = Vec::new();
        for hz in [50.0, 200.0, 1_000.0] {
            for onset in [0.001, 0.003, 0.01] {
                for floor in [0.0, 0.01, 0.02] {
                    for ratio in [4.0, 100.0] {
                        let input: Vec<f32> = (0..48_000)
                            .map(|i| {
                                let t = (i % 6_000) as f32 / SR;
                                let level = 0.5 * 10f32.powf(-t / 0.02) * (t / onset).min(1.0);
                                level * (TAU * hz * t).sin()
                                    + floor * (TAU * 307.0 * i as f32 / SR).sin()
                            })
                            .collect();
                        let play = |moving: bool| {
                            let mut g = Gate::new(SR);
                            g.set_attack_ms(0.5);
                            g.set_hold_ms(5.0);
                            g.set_release_ms(20.0);
                            g.set_ratio(ratio);
                            let (mut l, mut r) = (input.clone(), input.clone());
                            let blocks = l.chunks_mut(64).zip(r.chunks_mut(64));
                            for (n, (l, r)) in blocks.enumerate() {
                                let sway = if moving { (n as f32 * 0.3).sin() } else { 0.0 };
                                g.set_threshold_db(-30.0 + sway);
                                g.process(l, r);
                            }
                            l
                        };
                        let (still, moving) = (play(false), play(true));
                        for hit in 1..8 {
                            // Die ersten 6 ms.
                            let part = hit * 6_000..hit * 6_000 + 288;
                            let share = rms(&moving[part.clone()]) / rms(&still[part]);
                            if share < 0.9 {
                                found.push((hz, onset, floor, ratio, hit, share));
                            }
                        }
                    }
                }
            }
        }
        assert!(found.is_empty(), "{} Schlaege: {found:?}", found.len());
    }

    /// Stehende Klaenge schwanken von selbst: Schwebung, Akkord, Tremolo, Rauschen. Kommt die
    /// Schwelle zu ihnen herunter, mit einem Sprung oder in Schritten, oeffnet das Gate trotzdem
    /// weich.
    #[test]
    fn lowering_the_threshold_onto_moving_sounds_opens_softly() {
        const LEN: usize = 24_000;
        let tones = |list: &[(f32, f32)]| -> Vec<f32> {
            (0..LEN)
                .map(|i| {
                    let t = i as f32 / SR;
                    let tone =
                        |(n, &(hz, a)): (usize, &(f32, f32))| a * (TAU * hz * t + n as f32).sin();
                    list.iter().enumerate().map(tone).sum()
                })
                .collect()
        };
        let mut tremolo = tones(&[(220.0, 0.3)]);
        for (i, v) in tremolo.iter_mut().enumerate() {
            *v *= 0.75 + 0.25 * (TAU * 6.0 * i as f32 / SR).sin();
        }
        // Rauschen mit gaussscher Verteilung, dumpf, damit ein Knick darin auffaellt.
        let mut hiss = vec![0.0; LEN];
        for seed in 1..=12 {
            let more = noise(LEN, seed);
            hiss.iter_mut().zip(more).for_each(|(h, n)| *h += 0.3 * n);
        }
        for _ in 0..2 {
            let mut low = 0.0;
            for v in &mut hiss {
                low += (*v - low) * 0.02;
                *v = low;
            }
        }
        let sounds = [
            ("55 + 82,4 Hz", tones(&[(55.0, 0.15), (82.4, 0.15)])),
            ("100 + 103 Hz", tones(&[(100.0, 0.15), (103.0, 0.15)])),
            ("Akkord", tones(&[(110.0, 0.1), (138.6, 0.1), (164.8, 0.1)])),
            ("Tremolo", tremolo),
            ("Rauschen", hiss),
        ];
        let bend = |x: &[f32]| {
            let bends = x.windows(3).map(|w| (w[2] - 2.0 * w[1] + w[0]).abs());
            bends.fold(0.0, f32::max)
        };
        // Hart, als Expander, ohne Haltezeit und Hysterese, mit Filter im Detektor.
        type Setup = (&'static str, fn(&mut Gate));
        let setups: [Setup; 4] = [
            ("hart", |_| {}),
            ("Ratio 4", |g| g.set_ratio(4.0)),
            ("ohne Halten", |g| {
                g.set_hold_ms(0.0);
                g.set_hysteresis_db(0.0);
                g.set_release_ms(200.0);
            }),
            ("Hochpass", |g| g.set_sidechain_hpf_hz(80.0)),
        ];
        let mut found = Vec::new();
        for (sound, input) in &sounds {
            let peak = input.iter().fold(0.03f32, |a, v| a.max(v.abs()));
            let limit = 4.0 * bend(input) + 0.02 * peak;
            for (setup, set) in setups {
                for step in [60.0, 1.0, 0.3] {
                    for turn in (150..210).step_by(5) {
                        let mut g = Gate::new(SR);
                        g.set_attack_ms(0.5);
                        g.set_hold_ms(5.0);
                        g.set_release_ms(20.0);
                        set(&mut g);
                        let (mut l, mut r) = (input.clone(), input.clone());
                        // Danach steht die Schwelle, ein eigenes Oeffnen des Gates zaehlt nicht.
                        let end = turn + 20 + (30.0 / step) as usize;
                        for (n, (l, r)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
                            let turned = (n + 1).saturating_sub(turn) as f32;
                            g.set_threshold_db(-(turned * step).min(60.0));
                            g.process(l, r);
                        }
                        let part = turn * 64 - 2..end * 64;
                        let click = bend(&l[part.clone()]).max(bend(&r[part])) / limit;
                        if click > 1.0 {
                            found
                                .push(format!("{sound}, {setup}, {step} dB ab {turn}: {click:.1}"));
                        }
                    }
                }
            }
        }
        assert!(found.is_empty(), "{} mal: {found:#?}", found.len());
    }

    /// Auch kurz nach einem Dreh und ueber Uebersprechen oeffnet ein Anschlag so schnell wie
    /// eingestellt.
    #[test]
    fn a_hit_above_a_floor_right_after_turning_opens_fast() {
        for ms in [1, 5, 15, 40] {
            let hit = |from: f32| {
                let mut g = Gate::new(SR);
                g.set_attack_ms(0.5);
                g.set_threshold_db(from);
                let floor = |i: usize| 0.003 * (TAU * 307.0 * i as f32 / SR).sin();
                let mut l: Vec<f32> = (0..4_800).map(floor).collect();
                let mut r = l.clone();
                g.process(&mut l, &mut r);
                g.set_threshold_db(-30.0);
                let mut l: Vec<f32> = (0..48 * ms).map(floor).collect();
                let mut r = l.clone();
                g.process(&mut l, &mut r);
                let (mut l, mut r) = ([0.5; 96], [0.5; 96]);
                g.process(&mut l, &mut r);
                l
            };
            assert!(hit(-20.0)[60] > 0.49, "{ms} ms: {}", hit(-20.0)[60]);
        }
    }
}
