//! Equalizer ohne Phasendrehung in Mitten und Höhen.
//!
//! Verfahren: Aus den Reglern folgt der gewuenschte Betrag je Frequenz (Kennlinien analoger
//! Filter, die auch kurz vor der halben Abtastrate nicht gestaucht sind). Daraus entsteht eine
//! Impulsantwort mit gemischter Phase, gefaltet wird in Partitionen (Modul `conv` des Raumhalls).
//!
//! Latenz: 176 Samples oder 3,7 ms bei 48 kHz (4,0 ms bei 44,1 kHz). Ein Filter ohne jede
//! Phasendrehung muesste vor dem Anschlag so lange klingen wie danach, in den Tiefen also 40 ms
//! und mehr. So lange wartet dieser EQ nicht. Er teilt den Logarithmus der Sollkurve (das
//! Cepstrum): Was kurz klingt, wird symmetrisch und dreht keine Phase. Was laenger klingt, wandert
//! ganz hinter den Anschlag und dreht die Phase wie ein gewoehnlicher EQ. Der Betrag bleibt dabei
//! genau. Abweichung von der reinen Verzoegerung: ab 600 Hz unter 5 Grad, ab 1,5 kHz unter 3 Grad,
//! ausser an sehr schmalen Glocken und in der Naehe eines Hochpasses ueber 200 Hz. In den Tiefen
//! dreht der EQ die Phase, ein Hochpass bei 60 Hz bei 100 Hz um rund 60 Grad.
//!
//! Dafuer stimmen die Tiefen genauer als bei gleicher Rechenlaenge ohne Phasendrehung, denn die
//! Antwort darf nach dem Anschlag 80 ms klingen: +12 dB bei 100 Hz ergeben mit Q 3 rund 11,4 dB,
//! mit Q 5 noch 9,8 dB. Breite Glocken und Kuhschwaenze stimmen auf 0,2 dB. Der Hochpass laeuft als
//! gewoehnliches Filter davor und ist bis in den Sperrbereich genau.
//!
//! Ein bewegter Regler berechnet das Filter neu, verteilt auf kleine Schritte, und blendet in rund
//! 20 ms ueber. Direkt nach dem Start folgen die Schritte schneller, das Filter ist dann fertig,
//! bevor das erste Signal die Latenz durchlaufen hat. Ein `reset` ohne neue Werte behaelt es.
//!
//! Bei steilen Einstellungen klingt hoechstens 3 ms lang etwas vor dem Anschlag.

use super::room::conv::Convolver;
use super::{Param, RackEffect, Unit};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, ramp_len};
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::{FRAC_1_SQRT_2, PI};
use std::sync::Arc;

const GAIN_DB: (f32, f32) = (-15.0, 15.0);
/// Enden, an denen Hochpass und Tiefpass aus sind.
const LOW_CUT_OFF: f32 = 20.0;
const HIGH_CUT_OFF: f32 = 20_000.0;

const fn gain(name: &'static str) -> Param {
    Param::linear(name, GAIN_DB, 0.0, Unit::Db)
}

const fn quality(name: &'static str) -> Param {
    Param::log(name, (0.3, 8.0), 0.8, Unit::None)
}

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 15] = [
    Param::log("Hochpass", (LOW_CUT_OFF, 1_000.0), LOW_CUT_OFF, Unit::Hz),
    Param::log("Tiefpass", (1_000.0, HIGH_CUT_OFF), HIGH_CUT_OFF, Unit::Hz),
    gain("Tiefen"),
    Param::log("Tiefen Freq", (30.0, 500.0), 100.0, Unit::Hz),
    gain("Mitten 1"),
    Param::log("Mitten 1 Fq", (40.0, 1_000.0), 250.0, Unit::Hz),
    quality("Mitten 1 Q"),
    gain("Mitten 2"),
    Param::log("Mitten 2 Fq", (200.0, 5_000.0), 1_000.0, Unit::Hz),
    quality("Mitten 2 Q"),
    gain("Mitten 3"),
    Param::log("Mitten 3 Fq", (1_000.0, 16_000.0), 4_000.0, Unit::Hz),
    quality("Mitten 3 Q"),
    gain("Höhen"),
    Param::log("Höhen Freq", (1_500.0, 18_000.0), 8_000.0, Unit::Hz),
];

const INPUT_LIMIT: f32 = 1_000.0;
/// Laengste Verzoegerung in Sekunden, danach richtet sich die kleinste Partition.
const LATENCY_SECS: f32 = 0.004;
/// Partitionen der beiden Stufen, die zweite hat achtfache Groesse.
const LARGE: usize = 8;
const PARTS: [usize; 2] = [15, 14];
/// Laenge der FFT fuer den Entwurf in kleinsten Partitionen.
const DESIGN: usize = 128;
/// Mitte der Antwort in halben Partitionen.
const CENTRE_HALVES: usize = 9;

/// Groesste Zweierpotenz, mit der Mitte und ein Block in `LATENCY_SECS` passen.
fn block_len(sr: f32) -> usize {
    let most = (LATENCY_SECS * sr) as usize * 2 / (CENTRE_HALVES + 2);
    (most / 2 + 1).next_power_of_two().max(4)
}

/// Bis zu diesem Anteil der Mitte zaehlt das Cepstrum als kurz.
const SHORT: f32 = 0.6;
/// Kleinster Betrag im Entwurf. Der Logarithmus von 0 waere unendlich.
const GAIN_FLOOR: f32 = 1e-6;
/// Rechenschritte: Sollkurve, Cepstrum, Falten, Spektrum, Exponent, Antwort, Partitionen.
const SPLIT: usize = 8;
const CEPSTRUM: usize = SPLIT;
const FOLD: usize = CEPSTRUM + 1;
const EXPONENT: usize = FOLD + 1;
const ANSWER: usize = EXPONENT + SPLIT;
const SMALL: usize = ANSWER + 1;
const BIG: usize = SMALL + 2;
const STEPS: usize = BIG + PARTS[1];
/// Kleinste Partitionen je Rechenschritt.
const SMALL_PER_STEP: usize = PARTS[0].div_ceil(2);
/// Nach dem Start gibt es einen Rechenschritt je Sechzehntel einer Partition, sonst je Partition.
const HURRY: usize = 16;
/// Partitionen, ueber die ein Wechsel blendet.
const FADE_STEPS: usize = 32;
const CUT_GLIDE_SECS: f32 = 0.02;

/// Leistung eines Filters als Bruch in `x`, dem Quadrat der Frequenz.
#[derive(Clone, Copy)]
struct Band {
    top: [f32; 3],
    bottom: [f32; 3],
}

impl Band {
    /// Aus zwei Polynomen zweiter Ordnung `a s^2 + b s + c` bei der Grenzfrequenz `hz`.
    fn new(top: [f32; 3], bottom: [f32; 3], hz: f32, scale: f32) -> Self {
        let x = 1.0 / (hz * hz);
        let power = |[a, b, c]: [f32; 3]| [a * a * x * x, (b * b - 2.0 * a * c) * x, c * c];
        Self {
            top: power(top).map(|v| v * scale),
            bottom: power(bottom),
        }
    }

    fn peak(db: f32, hz: f32, q: f32) -> Self {
        let a = 10.0f32.powf(db / 40.0);
        Self::new([1.0, a / q, 1.0], [1.0, 1.0 / (a * q), 1.0], hz, 1.0)
    }

    fn low_shelf(db: f32, hz: f32) -> Self {
        let a = 10.0f32.powf(db / 40.0);
        let b = a.sqrt() / FRAC_1_SQRT_2;
        Self::new([1.0, b, a], [a, b, 1.0], hz, a * a)
    }

    fn high_shelf(db: f32, hz: f32) -> Self {
        let a = 10.0f32.powf(db / 40.0);
        let b = a.sqrt() / FRAC_1_SQRT_2;
        Self::new([a, b, 1.0], [1.0, b, a], hz, a * a)
    }

    fn power(&self, x: f32) -> f32 {
        let at = |[a, b, c]: [f32; 3]| (a * x + b) * x + c;
        // Rundung darf den Zaehler einer tiefen Kerbe nicht unter 0 druecken.
        at(self.top).max(0.0) / at(self.bottom).max(1e-20)
    }
}

/// Sollkurve aller Regler.
#[derive(Clone, Copy)]
struct Curve {
    bands: [Band; 5],
    /// Quadrat des Kehrwerts der Grenzfrequenz, 0 ist aus.
    high_cut: f32,
}

impl Curve {
    fn new(values: &[f32; PARAMS.len()]) -> Self {
        let [_, high_cut, bands @ ..] = *values;
        let [
            low,
            low_hz,
            g1,
            f1,
            q1,
            g2,
            f2,
            q2,
            g3,
            f3,
            q3,
            high,
            high_hz,
        ] = bands;
        Self {
            bands: [
                Band::low_shelf(low, low_hz),
                Band::peak(g1, f1, q1),
                Band::peak(g2, f2, q2),
                Band::peak(g3, f3, q3),
                Band::high_shelf(high, high_hz),
            ],
            high_cut: if high_cut < HIGH_CUT_OFF {
                1.0 / (high_cut * high_cut)
            } else {
                0.0
            },
        }
    }

    /// Betrag bei `hz` ohne den Hochpass. Der Tiefpass faellt mit 24 dB je Oktave.
    fn gain(&self, hz: f32) -> f32 {
        let x = hz * hz;
        let mut power: f32 = self.bands.iter().map(|b| b.power(x)).product();
        if self.high_cut > 0.0 {
            power /= 1.0 + (x * self.high_cut).powi(4);
        }
        power.sqrt()
    }
}

/// Guete der beiden Stufen des Hochpasses, zusammen 24 dB je Oktave nach Butterworth.
const CUT_Q: [f32; 2] = [0.541_196_1, 1.306_563];

/// Hochpass vor der Faltung. Eine Antwort endlicher Laenge sperrt sehr tiefe Toene schlecht. Hier
/// kostet das keine Latenz, die Phase in den Mitten richtet [`LinearEq::fold`] wieder gerade.
struct LowCut {
    /// Vorgewarnte Grenzfrequenz und Anteil des Hochpasses, 0 ist aus.
    g: Ramp,
    on: Ramp,
    state: [[[f32; 2]; 2]; 2],
}

impl LowCut {
    fn new(sr: f32) -> Self {
        let len = ramp_len(CUT_GLIDE_SECS, sr);
        Self {
            g: Ramp::new(0.0, len),
            on: Ramp::new(0.0, len),
            state: Default::default(),
        }
    }

    fn warp(hz: f32, sr: f32) -> f32 {
        (PI * (hz / sr).min(0.45)).tan()
    }

    fn aim(&mut self, hz: f32, sr: f32, jump: bool) {
        let on = hz > LOW_CUT_OFF;
        if on {
            self.g.set_target(Self::warp(hz, sr));
            // Aus dem Aus gibt es nichts, wovon die Frequenz kommen koennte.
            if self.on.get() == 0.0 {
                self.g.snap();
            }
        }
        self.on.set_target(f32::from(on));
        if jump {
            self.g.snap();
            self.on.snap();
        }
    }

    fn tick(&mut self, x: [f32; 2]) -> [f32; 2] {
        let (g, on) = (self.g.tick(), self.on.tick());
        if on == 0.0 {
            self.state = Default::default();
            return x;
        }
        let mut y = x;
        for (stage, q) in self.state.iter_mut().zip(CUT_Q) {
            let k = 1.0 / q;
            let a = 1.0 / (1.0 + g * (g + k));
            for ([low, band], y) in stage.iter_mut().zip(&mut y) {
                let rest = *y - *low;
                let v1 = a * (*band + g * rest);
                let v2 = *low + g * v1;
                *band = flush_denormal(2.0 * v1 - *band);
                *low = flush_denormal(2.0 * v2 - *low);
                *y -= k * v1 + v2;
            }
        }
        [0, 1].map(|i| x[i] + (y[i] - x[i]) * on)
    }

    /// Cepstrum des Hochpasses bei `hz` fuer `n` ab 1, halbiert wie bei reinem Betrag.
    fn cepstrum(hz: f32, sr: f32) -> impl Iterator<Item = f32> {
        let g = Self::warp(hz, sr);
        let poles = CUT_Q.map(|q| {
            let s = Complex32::new(-0.5 / q, (1.0 - 0.25 / (q * q)).sqrt()) * g;
            (1.0 + s) / (1.0 - s)
        });
        let mut power = [Complex32::new(1.0, 0.0); 2];
        (1..).map(move |n| {
            let mut sum = -4.0;
            for (power, pole) in power.iter_mut().zip(poles) {
                *power *= pole;
                sum += 2.0 * power.re;
            }
            0.5 * sum / n as f32
        })
    }
}

/// Equalizer ohne Phasendrehung in Mitten und Höhen.
pub struct LinearEq {
    values: [f32; PARAMS.len()],
    sr: f32,
    block: usize,
    cut: LowCut,
    conv: Convolver,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    spec: Vec<Complex32>,
    answer: Vec<f32>,
    scratch: Vec<Complex32>,
    /// Werte, aus denen das letzte Filter entstand oder gerade entsteht.
    built: Option<[f32; PARAMS.len()]>,
    curve: Curve,
    slot: usize,
    /// Naechster Rechenschritt, bei [`STEPS`] ist nichts zu tun.
    step: usize,
    /// Das erste Filter entsteht gerade, in schnellen Schritten.
    first: bool,
    count: usize,
}

impl LinearEq {
    /// Baut den Effekt, hier wird allokiert (nicht im Audio Thread).
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(8_000.0, 768_000.0)
        } else {
            48_000.0
        };
        let block = block_len(sr);
        let len = DESIGN * block;
        let mut planner = RealFftPlanner::new();
        let forward = planner.plan_fft_forward(len);
        let inverse = planner.plan_fft_inverse(len);
        let values = PARAMS.map(|p| p.default);
        Self {
            values,
            sr,
            block,
            cut: LowCut::new(sr),
            conv: Convolver::new(block, &[(1, PARTS[0]), (LARGE, PARTS[1])], 0.5)
                .with_fade(FADE_STEPS),
            spec: prefaulted_line(len / 2 + 1),
            answer: prefaulted_line(len),
            scratch: prefaulted_line(inverse.get_scratch_len().max(forward.get_scratch_len())),
            forward,
            inverse,
            built: None,
            curve: Curve::new(&values),
            slot: 0,
            step: STEPS,
            first: true,
            count: 0,
        }
    }

    fn centre(&self) -> usize {
        CENTRE_HALVES * self.block / 2
    }

    /// Ein Stueck des Logarithmus der Sollkurve.
    fn write_curve(&mut self, part: usize) {
        let bins = self.spec.len();
        let hz = self.sr / self.answer.len() as f32;
        let (from, to) = (bins * part / SPLIT, bins * (part + 1) / SPLIT);
        let scale = 1.0 / self.answer.len() as f32;
        for (i, s) in self.spec[from..to].iter_mut().enumerate() {
            let gain = self.curve.gain((from + i) as f32 * hz).max(GAIN_FLOOR);
            *s = Complex32::new(gain.ln() * scale, 0.0);
        }
    }

    fn bring_to_time(&mut self) {
        let done =
            self.inverse
                .process_with_scratch(&mut self.spec, &mut self.answer, &mut self.scratch);
        if done.is_err() {
            self.answer.fill(0.0);
        }
    }

    /// Teilt das Cepstrum: Der kurze Teil bleibt auf beiden Seiten der 0, der Rest wandert auf die
    /// Seite nach dem Anschlag. Die Summe beider Seiten und damit der Betrag bleibt gleich. Der
    /// Hochpass klingt schon ganz nach dem Anschlag. Von seinem kurzen Teil wandert deshalb die
    /// Haelfte auf die andere Seite, das dreht nur die Phase.
    fn fold(&mut self) {
        let short = SHORT * self.centre() as f32;
        let half = self.answer.len() / 2;
        let (after, before) = self.answer.split_at_mut(half);
        let pairs = after.iter_mut().skip(1).zip(before.iter_mut().rev());
        for (i, (a, b)) in pairs.enumerate() {
            let at = (i + 1) as f32 / short;
            let keep = if at < 1.0 { (0.5 * PI * at).cos() } else { 0.0 };
            (*a, *b) = (*a * (2.0 - keep), *b * keep);
        }
        if let Some([hz, ..]) = self.built
            && hz > LOW_CUT_OFF
        {
            let cut = LowCut::cepstrum(hz, self.sr);
            let pairs = after.iter_mut().skip(1).zip(before.iter_mut().rev());
            for (i, ((a, b), c)) in pairs.zip(cut).take(short as usize).enumerate() {
                let c = c * (0.5 * PI * (i + 1) as f32 / short).cos();
                (*a, *b) = (*a - c, *b + c);
            }
        }
        let done =
            self.forward
                .process_with_scratch(&mut self.answer, &mut self.spec, &mut self.scratch);
        if done.is_err() {
            self.spec.fill(Complex32::default());
        }
    }

    /// Ein Stueck des Spektrums aus seinem Logarithmus.
    fn write_exponent(&mut self, part: usize) {
        let bins = self.spec.len();
        let (from, to) = (bins * part / SPLIT, bins * (part + 1) / SPLIT);
        let scale = 1.0 / self.answer.len() as f32;
        for s in &mut self.spec[from..to] {
            *s = Complex32::from_polar(s.re.exp() * scale, s.im);
        }
    }

    /// Antwort mit weichem Rand, der Anschlag liegt bei [`Self::centre`].
    fn write_answer(&mut self) {
        let last = self.spec.len() - 1;
        (self.spec[0].im, self.spec[last].im) = (0.0, 0.0);
        self.bring_to_time();
        let centre = self.centre();
        self.answer.rotate_right(centre);
        let used = (PARTS[0] + LARGE * PARTS[1]) * self.block;
        let (rise, fall) = (centre / 4, used / 4);
        for (i, x) in self.answer.iter_mut().take(rise).enumerate() {
            *x *= edge(i, rise);
        }
        let tail = self.answer.get_mut(used - fall..used).unwrap_or(&mut []);
        for (i, x) in tail.iter_mut().rev().enumerate() {
            *x *= edge(i, fall);
        }
    }

    /// Laedt `count` Partitionen einer Stufe ab `first`.
    fn load(&mut self, level: usize, first: usize, count: usize) {
        let (size, skip) = match level {
            0 => (self.block, 0),
            _ => (LARGE * self.block, PARTS[0] * self.block),
        };
        let parts = self.answer[skip..].chunks_exact(size).enumerate();
        for (part, x) in parts.skip(first).take(count) {
            for side in 0..2 {
                self.conv.load((self.slot, level, part), side, x, 0);
            }
        }
    }

    /// Beginnt ein neues Filter, wenn sich Werte geaendert haben und das vorige klingt.
    fn begin(&mut self) {
        if self.step == STEPS && self.conv.is_idle() && self.built != Some(self.values) {
            self.first = self.built.is_none();
            self.slot = if self.first {
                self.conv.front()
            } else {
                self.conv.begin_next()
            };
            self.built = Some(self.values);
            self.curve = Curve::new(&self.values);
            self.step = 0;
            if self.first {
                self.cut.aim(self.values[0], self.sr, true);
            }
        }
    }

    /// Ein Stueck des neuen Filters.
    fn work(&mut self) {
        match self.step {
            STEPS => return,
            CEPSTRUM => self.bring_to_time(),
            FOLD => self.fold(),
            ANSWER => self.write_answer(),
            step if step < CEPSTRUM => self.write_curve(step),
            step if step < ANSWER => self.write_exponent(step - EXPONENT),
            step if step < BIG => self.load(0, (step - SMALL) * SMALL_PER_STEP, SMALL_PER_STEP),
            step => self.load(1, step - BIG, 1),
        }
        self.step += 1;
        if self.step == STEPS {
            if !self.first
                && let Some([hz, ..]) = self.built
            {
                self.cut.aim(hz, self.sr, false);
            }
            self.first = false;
            (0..2).for_each(|level| self.conv.finish(level));
        }
    }
}

/// Rand des Fensters, 0 bei 0 und 1 bei `len`.
fn edge(i: usize, len: usize) -> f32 {
    (i as f32 / len as f32 * 0.5 * PI).sin().powi(2)
}

impl Effect for LinearEq {
    fn reset(&mut self) {
        if self.step == STEPS && self.conv.is_idle() && self.built == Some(self.values) {
            self.conv.silence();
        } else {
            self.conv.reset();
            self.built = None;
            self.step = STEPS;
        }
        self.count = 0;
        self.cut.state = Default::default();
        self.cut.g.snap();
        self.cut.on.snap();
    }

    /// Baut den Effekt neu und allokiert, also nicht im Audio Thread aufrufen.
    fn set_sample_rate(&mut self, sr: f32) {
        if sr.is_finite() && sr >= 8_000.0 {
            let values = self.values;
            *self = Self::new(sr);
            self.values = values;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let input = [*l, *r].map(|x| sanitize(x).clamp(-INPUT_LIMIT, INPUT_LIMIT));
            if self.count == 0 {
                self.begin();
            }
            if self.count == 0 {
                self.work();
            } else if self.first && self.count.is_multiple_of((self.block / HURRY).max(1)) {
                for _ in 0..(HURRY / self.block).max(1) {
                    self.work();
                }
            }
            let (out, full) = self.conv.tick(self.cut.tick(input));
            self.count += 1;
            if full {
                self.count = 0;
                self.conv.step();
            }
            [*l, *r] = out.map(sanitize);
        }
    }
}

impl RackEffect for LinearEq {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if let (Some(p), Some(slot)) = (PARAMS.get(index), self.values.get_mut(index)) {
            *slot = p.accept(value).unwrap_or(*slot);
        }
    }

    /// Mitte der Antwort und ein Block der Faltung.
    fn latency_samples(&self) -> usize {
        self.centre() + self.block
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, rms, sine, to_db};

    fn build(sr: f32, changes: &[(usize, f32)]) -> LinearEq {
        let mut fx = LinearEq::new(sr);
        changes.iter().for_each(|&(i, v)| fx.set_param(i, v));
        fx
    }

    /// Antwort auf einen Impuls. Er kommt spaet genug, dass das Filter fertig ist.
    fn answer(sr: f32, changes: &[(usize, f32)]) -> Vec<f32> {
        let mut fx = build(sr, changes);
        let latency = fx.latency_samples();
        let len = latency + (0.1 * sr) as usize;
        let (mut l, mut r) = (vec![0.0; len], vec![0.0; len]);
        l[latency] = 1.0;
        fx.process(&mut l, &mut r);
        assert!(r.iter().all(|v| *v == 0.0));
        l.split_off(latency)
    }

    /// Real- und Imaginaerteil bei `hz`, bezogen auf die Zeit `centre`.
    fn response(x: &[f32], sr: f32, hz: f32, centre: usize) -> (f64, f64) {
        let w = std::f64::consts::TAU * f64::from(hz) / f64::from(sr);
        x.iter().enumerate().fold((0.0, 0.0), |(re, im), (i, v)| {
            let (sin, cos) = (w * (i as f64 - centre as f64)).sin_cos();
            (re + f64::from(*v) * cos, im - f64::from(*v) * sin)
        })
    }

    /// Alle Baender in Betrieb.
    const BUSY: [(usize, f32); 13] = [
        (0, 60.0),
        (1, 14_000.0),
        (2, 6.0),
        (3, 120.0),
        (4, -9.0),
        (5, 300.0),
        (6, 2.0),
        (7, 5.0),
        (9, 1.5),
        (10, -12.0),
        (12, 4.0),
        (13, 8.0),
        (14, 9_000.0),
    ];

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(LinearEq::new(sr)));
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        checks::turn_every_knob(|| Box::new(LinearEq::new(SR)));
    }

    #[test]
    fn neutral_is_the_input_after_the_latency() {
        let input = [noise(12_000, 1), noise(12_000, 2)];
        let [mut l, mut r] = input.clone();
        let mut fx = LinearEq::new(SR);
        fx.process(&mut l, &mut r);
        let latency = fx.latency_samples();
        for (out, x) in [l, r].iter().zip(&input) {
            assert!(out[..latency].iter().all(|v| v.abs() < 1e-5));
            for (a, b) in out[latency..].iter().zip(x) {
                assert!((a - b).abs() < 1e-5, "{a} {b}");
            }
        }
    }

    #[test]
    fn the_latency_is_between_3_and_4_ms_at_every_rate() {
        for sr in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0] {
            let fx = LinearEq::new(sr);
            let ms = fx.latency_samples() as f32 * 1_000.0 / sr;
            assert!((3.0..=4.0).contains(&ms), "{sr}: {ms}");
        }
    }

    #[test]
    fn mids_and_highs_keep_their_phase() {
        for sr in [44_100.0, 48_000.0, 192_000.0] {
            let x = answer(sr, &BUSY);
            let centre = build(sr, &[]).latency_samples();
            let phase = |hz: f32| {
                let (re, im) = response(&x, sr, hz, centre);
                im.atan2(re).to_degrees().abs()
            };
            for i in 0..60 {
                let hz = 600.0 * 1.06f32.powi(i);
                // Um die schmale Kerbe bei 4 kHz etwas mehr.
                let limit = match hz {
                    3_000.0..5_000.0 => 8.0,
                    ..1_500.0 => 5.0,
                    _ => 3.0,
                };
                assert!(phase(hz) < limit, "{sr} {hz}: {}", phase(hz));
            }
            // Darunter dreht der EQ die Phase, das steht so in der Beschreibung.
            assert!(phase(100.0) > 20.0, "{sr}");
        }
    }

    #[test]
    fn little_sounds_before_the_attack() {
        // Anteil des Klangs mehr als 1 ms vor dem Anschlag.
        for changes in [
            &BUSY[..],
            &[(0, 200.0)],
            &[(2, 12.0)],
            &[(4, 12.0), (6, 8.0)],
        ] {
            let x = answer(SR, changes);
            let centre = build(SR, &[]).latency_samples();
            let share = to_db(rms(&x[..centre - 48]) / rms(&x[..centre + 48]));
            assert!(share < -28.0, "{changes:?}: {share}");
        }
    }

    /// Hochpass nach Butterworth mit 24 dB je Oktave.
    fn cut_db(hz: f32, cut: f32) -> f32 {
        -10.0 * (1.0 + (cut / hz).powi(8)).log10()
    }

    #[test]
    fn the_level_follows_the_wanted_curve() {
        let mut values = PARAMS.map(|p| p.default);
        BUSY.iter().for_each(|&(i, v)| values[i] = v);
        let curve = Curve::new(&values);
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let x = answer(sr, &BUSY);
            for i in 0..60 {
                let hz = 45.0 * 1.106f32.powi(i);
                let (re, im) = response(&x, sr, hz, 0);
                let is = to_db(re.hypot(im) as f32);
                let goal = to_db(curve.gain(hz)) + cut_db(hz, 60.0);
                assert!((is - goal).abs() < 0.3, "{sr} {hz}: {is} statt {goal}");
            }
        }
    }

    #[test]
    fn the_wanted_curve_is_what_the_knobs_say() {
        let at = |changes: &[(usize, f32)], hz: f32| {
            let mut values = PARAMS.map(|p| p.default);
            changes.iter().for_each(|&(i, v)| values[i] = v);
            to_db(Curve::new(&values).gain(hz))
        };
        for (changes, hz, goal) in [
            (vec![(1, 5_000.0)], 5_000.0, -3.01),
            (vec![(1, 5_000.0)], 10_000.0, -24.1),
            (vec![(2, 9.0)], 5.0, 9.0),
            (vec![(2, 9.0)], 100.0, 4.5),
            (vec![(2, 9.0)], 3_000.0, 0.0),
            (vec![(7, -12.0)], 1_000.0, -12.0),
            (vec![(7, -12.0), (9, 8.0)], 2_000.0, -0.1),
            (vec![(13, -9.0)], 20.0, 0.0),
            (vec![(13, -9.0)], 8_000.0, -4.5),
            (vec![(13, -9.0)], 90_000.0, -9.0),
        ] {
            let is = at(&changes, hz);
            assert!((is - goal).abs() < 0.12, "{changes:?} {hz}: {is}");
        }
    }

    #[test]
    fn lows_are_as_sharp_as_the_docs_say() {
        let level = |changes: &[(usize, f32)], hz: f32| {
            let (re, im) = response(&answer(SR, changes), SR, hz, 0);
            to_db(re.hypot(im) as f32)
        };
        // Hochpass bei 40 Hz: eine Oktave tiefer fehlen 24 dB.
        assert!((level(&[(0, 40.0)], 40.0) + 3.0).abs() < 0.5);
        assert!(level(&[(0, 40.0)], 20.0) < -20.0);
        assert!((level(&[(2, 12.0), (3, 50.0)], 50.0) - 6.0).abs() < 0.3);
        for (hz, q, loss) in [
            (60.0, 1.5, 0.3),
            (100.0, 3.0, 0.8),
            (100.0, 5.0, 2.5),
            (400.0, 8.0, 0.2),
        ] {
            let is = 12.0 - level(&[(4, 12.0), (5, hz), (6, q)], hz);
            assert!((-0.1..loss).contains(&is), "{hz} Hz, Q {q}: {is}");
        }
        // Der Hochpass stimmt bis tief in den Sperrbereich.
        for (cut, hz) in [
            (30.0, 20.0),
            (200.0, 200.0),
            (200.0, 60.0),
            (1_000.0, 250.0),
        ] {
            let is = level(&[(0, cut)], hz);
            assert!((is - cut_db(hz, cut)).abs() < 0.3, "{cut} {hz}: {is}");
        }
    }

    #[test]
    fn a_change_ends_exactly_on_the_new_filter() {
        let input = noise(24_000, 3);
        let (mut l, mut r) = (input.clone(), input.clone());
        let mut fx = build(SR, &[(2, -6.0)]);
        fx.process(&mut l[..9_001], &mut r[..9_001]);
        BUSY.iter().for_each(|&(i, v)| fx.set_param(i, v));
        fx.process(&mut l[9_001..], &mut r[9_001..]);
        let (mut a, mut b) = (input.clone(), input);
        build(SR, &BUSY).process(&mut a, &mut b);
        // Rechnung und Blende dauern je rund 24 ms, die zweite Stufe wartet dazu auf ihr Raster.
        // Danach muss noch der alte Klang aus der Antwort laufen.
        for i in 9_001 + (STEPS + FADE_STEPS + 4 * LARGE) * 32 + 4_096..24_000 {
            assert!((l[i] - a[i]).abs() < 1e-5, "{i}");
        }
    }

    #[test]
    fn half_way_through_a_change_the_level_is_in_between() {
        // Beide Filter haben dieselbe Phase, es entsteht also keine Kerbe.
        let (mut l, mut r) = (sine(1_000.0, 14_400), sine(1_000.0, 14_400));
        let mut fx = build(SR, &[(7, 12.0)]);
        fx.process(&mut l[..7_200], &mut r[..7_200]);
        fx.set_param(7, -12.0);
        fx.process(&mut l[7_200..], &mut r[7_200..]);
        let peaks: Vec<f32> = l[7_200..12_000]
            .chunks(48)
            .map(|c| c.iter().fold(0.0f32, |m, v| m.max(v.abs())))
            .collect();
        assert!(peaks.windows(2).all(|p| p[1] < p[0] + 1e-3), "{peaks:?}");
        assert!((to_db(peaks[0]) - 12.0).abs() < 0.1);
        assert!((to_db(*peaks.last().unwrap()) + 12.0).abs() < 0.1);
    }

    #[test]
    fn reset_and_block_sizes_leave_no_trace() {
        let input = [noise(16_000, 7), noise(16_000, 8)];
        let [mut l, mut r] = input.clone();
        build(SR, &BUSY).process(&mut l, &mut r);

        let mut fx = build(SR, &[(13, 12.0)]);
        let [mut a, mut b] = input.clone();
        fx.process(&mut a[..5_000], &mut b[..5_000]);
        BUSY.iter().for_each(|&(i, v)| fx.set_param(i, v));
        // Mitten in der Blende.
        fx.process(&mut a[5_000..6_700], &mut b[5_000..6_700]);
        fx.reset();
        let [mut a, mut b] = input;
        let mut at = 0;
        for len in [0, 1, 7, 2_048, 64].into_iter().cycle() {
            let end = (at + len).min(a.len());
            fx.process(&mut a[at..end], &mut b[at..end]);
            at = end;
            if at == a.len() {
                break;
            }
        }
        assert!(a == l && b == r);
    }

    #[test]
    fn a_knob_in_constant_motion_stays_smooth() {
        let (mut l, mut r) = (sine(200.0, 28_800), sine(200.0, 28_800));
        let mut fx = build(SR, &[(4, 12.0), (6, 4.0)]);
        for (i, (l, r)) in l.chunks_mut(240).zip(r.chunks_mut(240)).enumerate() {
            fx.set_param(5, 60.0 * 1.02f32.powi(i as i32));
            fx.process(l, r);
        }
        // Mit 12 dB macht der Ton Schritte von hoechstens 0,105.
        assert!(max_step(&l) < 0.11, "{}", max_step(&l));
        assert!(rms(&l[4_800..]) > 0.7);
    }

    /// Eine frische Instanz klingt ab dem ersten Sample wie eine, deren Filter laengst steht.
    #[test]
    fn the_first_filter_is_ready_before_the_first_sound() {
        let input: Vec<f32> = sine(220.0, 9_600).iter().map(|v| v * 0.25).collect();
        let play = |fx: &mut LinearEq| {
            let (mut l, mut r) = (input.clone(), input.clone());
            fx.process(&mut l, &mut r);
            l
        };
        for gain in [-15.0, 15.0] {
            let mut settled = build(SR, &[(2, gain)]);
            settled.process(&mut [0.0; 9_600], &mut [0.0; 9_600]);
            settled.reset();
            let (a, b) = (play(&mut build(SR, &[(2, gain)])), play(&mut settled));
            let off = a.iter().zip(&b).enumerate();
            let (at, off) = off
                .map(|(i, (a, b))| (i, (a - b).abs()))
                .max_by(|a, b| a.1.total_cmp(&b.1))
                .unwrap();
            assert!(off < 5e-4, "{gain} dB: {off} bei {at}");
        }
    }
}
