//! Senkt Rauschen und Raum einer Stimme mit einem Regler, ohne Verzoegerung.
//!
//! Acht Baender messen getrennt vom Klangweg, wie laut es in ihrem Bereich ist. Jedes lernt sein
//! Grundrauschen als leisesten Wert der letzten 3 Sekunden. Liegt der Pegel nur wenig darueber,
//! senkt das Band ab, liegt er deutlich darueber, bleibt es offen. So verschwindet Rauschen in
//! Pausen ganz und waehrend der Stimme dort, wo sie gerade nichts zu sagen hat. Mit der Staerke
//! wachsen Tiefe und Abstand, dadurch werden auch leise Hallfahnen kuerzer.
//!
//! Den Klang formt eine Reihe von Kuhschwanz Stufen 2. Ordnung, eine an jeder Grenze zweier Baender.
//! Jede traegt nur den Unterschied zwischen ihren Nachbarn. Senken alle Baender gleich stark, ist
//! der Frequenzgang flach, und ohne Absenkung kommt der Eingang unveraendert heraus. Die Stufen
//! mischen die drei Ausgaenge eines festen Zustandsfilters, im Lauf aendern sich also nur Faktoren.
//!
//! Ab einem Bandpegel von -35 dB bleibt ein Band immer offen, laute Toene bleiben also auch bei
//! langem Halten. Liegt ein Ton knapp darueber, senken die Nachbarbaender seinen Rand um hoechstens
//! etwa 2 dB. Ein leiser Ton, der laenger als 3 Sekunden steht, gilt dagegen als Rauschen. Nach dem Start und nach `reset` braucht das Lernen etwa eine Zehntelsekunde.

use super::util::{Knobs, Steps, aim, db_gain, follow, smoothstep, valid_rate};
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, coef, ramp_len};
use std::f32::consts::{FRAC_1_SQRT_2, SQRT_2};

const AMOUNT: usize = 0;
const OUTPUT: usize = 1;

const BANDS: usize = 8;
/// Mitte der Baender, aussen die Eckfrequenzen von Tiefpass und Hochpass.
const FREQS: [f32; BANDS] = [
    90.0, 180.0, 360.0, 720.0, 1_440.0, 2_880.0, 5_760.0, 10_000.0,
];
const DETECTOR_Q: f32 = 1.4;
/// Mittelwert, dessen Minimum das Grundrauschen ist.
const FLOOR_SECS: f32 = 0.06;
/// Mittelwert fuer das Oeffnen: kurz, bei schmalen tiefen Baendern laenger, damit Rauschen ruhig
/// bleibt. Anteil und Zahl der Perioden.
const FAST_SECS: f32 = 0.003;
const FAST_PERIODS: f32 = 2.5;
const OPEN_SECS: f32 = 0.002;
const CLOSE_SECS: f32 = 0.08;
/// Das Minimum gilt fuer die letzten Fenster zu je einer halben Sekunde.
const WINDOWS: usize = 6;
const WINDOW_SECS: f32 = 0.5;
/// So lange wird nach digitaler Stille nichts gelernt, die Mittelwerte schwingen erst ein.
const SETTLE_SECS: f32 = 0.1;
/// Leiser als -100 dB ist digitale Stille und kein Rauschen.
const SILENCE_POWER: f32 = 1e-10;
/// Ab diesem Pegel in dB ist ein Band immer offen, egal was es gelernt hat.
const ALWAYS_OPEN_DB: f32 = -35.0;
/// Das Minimum liegt etwa so weit unter dem Mittel des Rauschens.
const BIAS_DB: f32 = 2.5;
/// Groesste Tiefe je Band.
const MAX_DEPTH_DB: f32 = 24.0;
/// Bis zu diesem Abstand ueber dem Rauschen wird voll gesenkt, bei Staerke 0 und 1.
const MARGIN_DB: (f32, f32) = (5.0, 14.0);
/// Weg von voller Absenkung bis offen.
const OPEN_SPAN_DB: f32 = 10.0;

/// Regler von [`NoiseFader`].
pub const PARAMS: [Param; 2] = [
    Param::percent("Stärke", 0.4),
    Param::linear("Output", (-12.0, 12.0), 0.0, Unit::Db),
];

/// Kuhschwanz 2. Ordnung mit fester Eckfrequenz (Butterworth). Darunter ist die Verstaerkung 1,
/// darueber `root * root`.
#[derive(Clone, Copy)]
struct Shelf {
    a1: f32,
    a2: f32,
    a3: f32,
    z1: f32,
    z2: f32,
}

impl Shelf {
    fn new(sr: f32, hz: f32) -> Self {
        let g = (std::f32::consts::PI * hz.min(sr * 0.45) / sr).tan();
        let a1 = 1.0 / (1.0 + g * (g + SQRT_2));
        Self {
            a1,
            a2: g * a1,
            a3: g * g * a1,
            z1: 0.0,
            z2: 0.0,
        }
    }

    fn run(&mut self, x: f32, root: f32) -> f32 {
        let v = x - self.z2;
        let band = self.a1 * self.z1 + self.a2 * v;
        let low = self.z2 + self.a2 * self.z1 + self.a3 * v;
        self.z1 = sanitize(2.0 * band - self.z1);
        self.z2 = sanitize(2.0 * low - self.z2);
        let band = SQRT_2 * band;
        // Als Abweichung vom Eingang, damit 1 ihn unveraendert laesst.
        x + (root - 1.0) * band + (root * root - 1.0) * (x - band - low)
    }
}

struct Band {
    detectors: [Biquad; 2],
    fast_coef: f32,
    /// Quadratsumme seit dem letzten Schritt.
    sum: f32,
    fast: f32,
    slow: f32,
    /// Leisester Mittelwert je Fenster, das aktuelle liegt an `NoiseFader::window`.
    minima: [f32; WINDOWS],
    /// Absenkung in dB, 0 oder negativ.
    reduction: f32,
}

/// Rauschminderung mit einem Hauptregler.
pub struct NoiseFader {
    sr: f32,
    steps: Steps,
    knobs: Knobs<2>,
    bands: [Band; BANDS],
    shelves: [[Shelf; 2]; BANDS - 1],
    /// Wurzel aus dem Verhaeltnis der Verstaerkungen an jeder Grenze.
    roots: [Ramp; BANDS - 1],
    /// Verstaerkung des tiefsten Bandes, sie gilt fuer das ganze Signal.
    base: Ramp,
    /// Samples seit dem letzten Schritt.
    count: u32,
    settle: u32,
    window: usize,
    window_left: u32,
    output: Ramp,
}

fn power_db(power: f32) -> f32 {
    10.0 * power.max(1e-14).log10()
}

impl NoiseFader {
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let steps = Steps::new(sr);
        let rate = steps.rate(sr);
        let bands = std::array::from_fn(|i| {
            let hz = center(i);
            let (kind, q) = match i {
                0 => (FilterKind::LowPass, FRAC_1_SQRT_2),
                i if i == BANDS - 1 => (FilterKind::HighPass, FRAC_1_SQRT_2),
                _ => (FilterKind::BandPass, DETECTOR_Q),
            };
            let detector = || Biquad::new(sr, kind, hz, q, 0.0);
            Band {
                detectors: [detector(), detector()],
                fast_coef: coef(FAST_SECS.max(FAST_PERIODS / hz), rate),
                sum: 0.0,
                fast: 0.0,
                slow: 0.0,
                minima: [f32::MAX; WINDOWS],
                reduction: 0.0,
            }
        });
        Self {
            sr,
            steps,
            knobs: Knobs::new(&PARAMS, rate),
            bands,
            shelves: std::array::from_fn(|i| {
                [Shelf::new(sr, (center(i) * center(i + 1)).sqrt()); 2]
            }),
            roots: [steps.ramp(1.0); BANDS - 1],
            base: steps.ramp(1.0),
            count: 0,
            settle: ramp_len(SETTLE_SECS, rate),
            window: 0,
            window_left: ramp_len(WINDOW_SECS, rate),
            output: steps.ramp(1.0),
        }
    }

    fn restart(&mut self, sr: f32) {
        let mut next = Self::new(sr);
        next.knobs.restart(&self.knobs);
        *self = next;
    }

    /// Ob dieser Schritt lernen darf: nicht in digitaler Stille und nicht kurz danach.
    fn learning(&mut self) -> bool {
        let power: f32 = self.bands.iter().map(|b| b.sum).sum();
        if power <= SILENCE_POWER * self.count.max(1) as f32 {
            self.settle = ramp_len(SETTLE_SECS, self.steps.rate(self.sr));
            return false;
        }
        self.settle = self.settle.saturating_sub(1);
        self.settle == 0
    }

    fn step(&mut self) {
        let (_, jump) = self.knobs.advance();
        let rate = self.steps.rate(self.sr);
        let learn = self.learning();
        if learn {
            self.window_left = self.window_left.saturating_sub(1);
            if self.window_left == 0 {
                self.window_left = ramp_len(WINDOW_SECS, rate);
                self.window = (self.window + 1) % WINDOWS;
                for band in &mut self.bands {
                    if let Some(m) = band.minima.get_mut(self.window) {
                        *m = f32::MAX;
                    }
                }
            }
        }
        let amount = self.knobs.get(AMOUNT);
        let depth = MAX_DEPTH_DB * amount;
        let margin = MARGIN_DB.0 + (MARGIN_DB.1 - MARGIN_DB.0) * amount;
        let max_floor = ALWAYS_OPEN_DB - OPEN_SPAN_DB - margin;
        let slow_coef = coef(FLOOR_SECS, rate);
        let (close, open) = (coef(CLOSE_SECS, rate), coef(OPEN_SECS, rate));
        let count = std::mem::take(&mut self.count).max(1) as f32;
        for band in &mut self.bands {
            let power = std::mem::take(&mut band.sum) / count;
            band.fast = flush_denormal(band.fast + band.fast_coef * (power - band.fast));
            band.slow = flush_denormal(band.slow + slow_coef * (power - band.slow));
            if learn && let Some(m) = band.minima.get_mut(self.window) {
                *m = m.min(band.slow);
            }
            let quietest = band.minima.iter().fold(f32::MAX, |a, b| a.min(*b));
            // Noch nichts gelernt: offen lassen.
            let target = if quietest == f32::MAX {
                0.0
            } else {
                let floor = (power_db(quietest) + BIAS_DB).min(max_floor);
                let above = power_db(band.fast) - floor;
                -depth * (1.0 - smoothstep((above - margin) / OPEN_SPAN_DB))
            };
            follow(&mut band.reduction, target, close, open);
        }
        let [first, ..] = &self.bands;
        aim(&mut self.base, db_gain(first.reduction), jump);
        for (root, pair) in self.roots.iter_mut().zip(self.bands.windows(2)) {
            if let [below, above] = pair {
                aim(
                    root,
                    db_gain(0.5 * (above.reduction - below.reduction)),
                    jump,
                );
            }
        }
        aim(&mut self.output, db_gain(self.knobs.get(OUTPUT)), jump);
    }
}

/// Mitte des Bandes `index` in Hz.
fn center(index: usize) -> f32 {
    FREQS.get(index).copied().unwrap_or(1_000.0)
}

impl Effect for NoiseFader {
    fn reset(&mut self) {
        self.restart(self.sr);
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if let Some(sr) = valid_rate(sr) {
            self.restart(sr);
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            if self.steps.tick() {
                self.step();
            }
            let input = [sanitize(*l), sanitize(*r)];
            for band in &mut self.bands {
                for (detector, x) in band.detectors.iter_mut().zip(input) {
                    let key = detector.process_sample(x).clamp(-1e5, 1e5);
                    // Mittel beider Kanaele, sie werden gemeinsam gesenkt.
                    band.sum += 0.5 * key * key;
                }
            }
            let base = self.base.tick();
            let mut out = input.map(|x| x * base);
            for (pair, root) in self.shelves.iter_mut().zip(&mut self.roots) {
                let root = root.tick();
                for (shelf, y) in pair.iter_mut().zip(&mut out) {
                    *y = shelf.run(*y, root);
                }
            }
            self.count = self.count.saturating_add(1);
            let output = self.output.tick();
            (*l, *r) = (sanitize(out[0] * output), sanitize(out[1] * output));
        }
    }
}

impl RackEffect for NoiseFader {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
    }

    fn reduction_db(&self) -> Option<f32> {
        let deepest = self.bands.iter().fold(0.0f32, |m, b| m.min(b.reduction));
        Some(-deepest)
    }
}

#[cfg(test)]
mod tests {
    use super::super::util::probe::{
        assert_no_clicks, assert_no_clicks_on, assert_no_latency, gain_at, run, scaled, secs,
        tail_gain, tone,
    };
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, to_db};

    fn fader(amount: f32) -> NoiseFader {
        let mut n = NoiseFader::new(SR);
        n.set_param(AMOUNT, amount);
        n
    }

    fn hiss(db: f32, seconds: f32) -> Vec<f32> {
        scaled(&noise(secs(seconds), 9), db)
    }

    fn add(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().zip(b).map(|(a, b)| a + b).collect()
    }

    /// Klang einer Stimme: Obertoene auf 150 Hz bis etwa 3 kHz.
    fn voice(db: f32, len: usize) -> Vec<f32> {
        (1..=20).fold(vec![0.0; len], |sum, k| {
            let part = tone(150.0 * k as f32, db - 3.0 * (k as f32).log2(), len);
            add(&sum, &part)
        })
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(NoiseFader::new(sr)));
    }

    #[test]
    fn knobs_do_not_click_and_nothing_is_delayed() {
        assert_no_clicks(|| NoiseFader::new(SR));
        // Ein leiser Ton, der so lange steht, gilt als Rauschen und wird gesenkt.
        assert_no_clicks_on(&tone(330.0, -48.0, secs(4.0)), || NoiseFader::new(SR));
        assert_no_latency(&mut NoiseFader::new(SR));
    }

    #[test]
    fn zero_amount_returns_the_input_bit_for_bit() {
        let input = noise(secs(0.3), 5);
        assert_eq!(run(&mut fader(0.0), &input), input);
    }

    #[test]
    fn all_bands_cut_alike_give_a_flat_response() {
        for f in [40.0, 150.0, 700.0, 3_000.0, 9_000.0, 16_000.0] {
            // Alles liegt unter dem gelernten Rauschen, die Tiefe ist ueberall 12 dB.
            let mut fx = fader(0.5);
            for band in &mut fx.bands {
                band.minima = [1.0; WINDOWS];
            }
            let input = tone(f, -70.0, secs(0.6));
            let db = tail_gain(&input, &run(&mut fx, &input));
            assert!((db + 12.0).abs() < 0.1, "{f}: {db}");
        }
    }

    #[test]
    fn steady_noise_falls_with_the_amount() {
        let input = hiss(-45.0, 1.0);
        let fall = |amount| tail_gain(&input, &run(&mut fader(amount), &input));
        let (little, some, much) = (fall(0.15), fall(0.4), fall(0.8));
        assert!(little < -3.0, "{little}");
        assert!(some < -9.0 && some < little, "{some}");
        assert!(much < -18.0 && much < some, "{much}");
    }

    #[test]
    fn the_voice_survives_and_noise_falls_between_the_words() {
        let mut fx = fader(0.5);
        let n = secs(0.6);
        run(&mut fx, &hiss(-50.0, 0.6));
        let word = add(&voice(-20.0, n), &hiss(-50.0, 0.6));
        let kept = tail_gain(&word, &run(&mut fx, &word));
        assert!(kept.abs() < 0.5, "{kept}");
        let pause = hiss(-50.0, 0.6);
        let fallen = tail_gain(&pause, &run(&mut fx, &pause));
        assert!(fallen < -10.0, "{fallen}");
    }

    #[test]
    fn noise_above_a_low_voice_is_reduced_while_it_sounds() {
        let mut fx = fader(0.5);
        run(&mut fx, &hiss(-50.0, 0.6));
        let low = tone(200.0, -16.0, secs(0.8));
        let input = add(&low, &hiss(-50.0, 0.8));
        let out = run(&mut fx, &input);
        assert!(gain_at(&input, &out, 200.0).abs() < 0.3);
        // Der Rest ohne den Ton ist das Rauschen.
        let from = secs(0.4);
        let high = |x: &[f32]| {
            let mut hp = [0, 1].map(|_| Biquad::new(SR, FilterKind::HighPass, 3_000.0, 0.7, 0.0));
            let mut x = x.to_vec();
            hp.iter_mut().for_each(|f| f.process(&mut x));
            rms(&x[from..])
        };
        let db = to_db(high(&out) / high(&input));
        assert!(db < -9.0, "{db}");
    }

    #[test]
    fn the_first_word_after_a_pause_is_not_cut() {
        let mut fx = fader(0.5);
        run(&mut fx, &hiss(-50.0, 0.6));
        let word = voice(-20.0, secs(0.02));
        let out = run(&mut fx, &word);
        let db = to_db(rms(&out) / rms(&word));
        assert!(db.abs() < 2.0, "{db}");
    }

    #[test]
    fn a_long_loud_tone_is_never_learned_as_noise() {
        let input = tone(500.0, -20.0, secs(4.0));
        let db = tail_gain(&input, &run(&mut fader(0.8), &input));
        assert!(db.abs() < 0.3, "{db}");
    }

    #[test]
    fn digital_silence_does_not_spoil_the_learned_noise() {
        let mut fx = fader(0.5);
        run(&mut fx, &vec![0.0; secs(1.0)]);
        let input = hiss(-50.0, 0.8);
        let db = tail_gain(&input, &run(&mut fx, &input));
        assert!(db < -10.0, "{db}");
    }
}
