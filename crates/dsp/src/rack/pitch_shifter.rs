//! Tonhoehe und Formanten getrennt verschieben.
//!
//! Verfahren: STFT (64 ms Sinus Fenster, 75 % Ueberlappung), jede Spitze des Spektrums wandert
//! mit ihrer Umgebung an die neue Stelle (Laroche und Dolson 1999). Das kommt ohne Annahme ueber die Quelle
//! aus und geht deshalb auch mit Akkorden, wo periodensynchrone Verfahren (PSOLA) versagen, und
//! die Zeitachse bleibt stehen, Einsaetze verrutschen also nicht. Zwei Zusaetze machen es fuer
//! Stimmen brauchbar:
//!
//! * Bei einer sicher erkannten Stimme drehen alle Teiltoene als ganze Vielfache einer
//!   gemeinsamen Phase. Die Pulse der Stimme bleiben Pulse, der typische hallige Klang entfaellt.
//! * Die Huellkurve des Spektrums wird dann aus den Spitzen der Teiltoene gelesen und bleibt
//!   stehen oder wandert nur mit dem Regler "Formant". Der Gesamtpegel wird dabei gehalten.
//!
//! Als Stimme gilt nur ein Grundton, zu dem jeder der ersten sechs Teiltoene da ist. Akkorde,
//! Intervalle, Sinus und obertonarme Klaenge, Rauschen und Zischlaute werden ohne
//! Formantkorrektur verschoben: ihre Klangfarbe wandert mit, "Formant" wirkt dort nicht, dafuer
//! behaelt jeder Ton seinen Pegel. Zwischen beiden Faellen wird in etwa 50 ms ueberblendet.
//!
//! Grenze: Toene, die weniger als etwa 30 Hz auseinander liegen, verschmelzen zu einer Spitze.
//! Dreiklaenge sind ab H2 (123 Hz) sauber, tiefer verlieren einzelne Toene Pegel und schweben.
//!
//! Stehen Halbtoene, Cent und Formant auf 0, kommt das verzoegerte Original bitgenau heraus. Beim
//! Verlassen und Erreichen dieser Stellung wird 20 ms ueberblendet, beide Signale liegen dann
//! aufeinander.
//!
//! Springt die Energie an, starten die Phasen neu, damit Anschlaege scharf bleiben. Beide Kanaele
//! drehen gleich, das Stereobild bleibt.
//!
//! Ein Rahmen wird in sieben Schritten ueber seinen Sprung verteilt gerechnet. Die Latenz ist
//! deshalb Fenster plus sieben Achtel Sprung. Alle Puffer und Plaene entstehen im Konstruktor,
//! `process` allokiert, sperrt und paniert nicht.

use super::tuner::track::{Line, Tracker, vertex};
use super::{Param, RackEffect, Unit};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, coef};
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::{PI, TAU};
use std::sync::Arc;

/// Regler des Effekts.
pub const PARAMS: [Param; 4] = [
    Param::linear("Halbtöne", (-12.0, 12.0), 0.0, Unit::None),
    Param::linear("Cent", (-100.0, 100.0), 0.0, Unit::None),
    Param::linear("Formant", (-12.0, 12.0), 0.0, Unit::None),
    Param::percent("Mix", 1.0),
];

const MIN_SR: f32 = 8_000.0;
const MAX_SR: f32 = 768_000.0;
/// FFT Groessen fuer 6 bis 192 kHz, jede doppelt so gross wie die vorige.
const MIN_FFT: usize = 384;
const MAX_FFT: usize = 12_288;
/// Ring der Ausgabe, fasst ein Fenster und die Wartezeit.
const OUTPUT: usize = (2 * MAX_FFT).next_power_of_two();
const MAX_BINS: usize = MAX_FFT / 2 + 1;
/// Schritte je Sprung, gerechnet wird in den ersten sieben.
const STAGES: usize = 8;
/// Schritte bis zur Ausgabe, so viel kommt zur Fensterlaenge als Latenz dazu.
const WAIT: usize = 7;
/// Darunter duerfen Spitzen zwei Bins auseinander liegen, sonst drei. Tiefe Akkorde brauchen das,
/// weiter oben zerfiele ein Klick in zu viele Stuecke.
const CLOSE_HZ: f32 = 700.0;
/// So viele Teiltoene ab dem Grundton muessen da sein, damit ein Klang als Stimme gilt.
const DENSE: usize = 6;
/// Ab diesem Anteil am staerkeren Nachbarn (-40 dB) gilt ein Teilton als vorhanden.
const GAP: f32 = 1.0e-4;
/// Groesste Anhebung oder Absenkung durch die Huellkurve (24 dB als ln der Leistung).
const MAX_SHAPE: f32 = 5.5;
/// Anstieg der Leistung zwischen zwei Rahmen, ab dem die Phasen neu starten.
const ONSET: f32 = 6.0;
/// Blende zwischen Original und gerechnetem Signal.
const FADE_SECS: f32 = 0.02;
/// Unverschobene Rahmen, bis das gerechnete Signal wieder auf dem Original liegt: ein Fenster samt
/// Wartezeit und dazu die Zeit, in der die Phasen auf 0 zurueckgehen.
const SETTLED: u32 = 24;
/// Groesster Betrag eines Eingangswerts.
const MAX_INPUT: f32 = 1.0e4;

struct Plan {
    size: usize,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
}

/// Eine Spitze mit ihrer Umgebung `from..to`.
#[derive(Clone, Copy, Default)]
struct Peak {
    bin: usize,
    from: usize,
    to: usize,
    /// Genaue Lage in Bins.
    at: f32,
}

/// Tonhoehe und Formanten getrennt verschieben.
pub struct PitchShifter {
    sr: f32,
    values: [f32; PARAMS.len()],
    mix: Smoothed,
    mix_coef: f32,
    pitch: Smoothed,
    formant: Smoothed,
    primed: bool,
    plans: Vec<Plan>,
    plan: usize,
    size: usize,
    hop: usize,
    now: u64,
    tracker: Tracker,
    input: [Line; 2],
    output: [Vec<f32>; 2],
    window: Vec<f32>,
    frame: Vec<f32>,
    scratch: Vec<Complex32>,
    spec: [Vec<Complex32>; 2],
    last: [Vec<Complex32>; 2],
    shifted: [Vec<Complex32>; 2],
    power: Vec<f32>,
    peaks: Vec<Peak>,
    peak_count: usize,
    /// Drehung je Bin des letzten Rahmens.
    turn: Vec<f32>,
    /// Gemeinsame Phase der Teiltoene.
    pulse: f32,
    /// Huellkurve als ln der Leistung an Stuetzstellen im Abstand `knot`.
    shape: Vec<f32>,
    shape_len: usize,
    knot: f32,
    last_total: f32,
    /// Grundton in Bins, gemessen zu Beginn des Rahmens, nur bei dichter Obertonreihe.
    tone: Option<f32>,
    /// Letzter Grundton, haelt die Huellkurve beim Ausblenden der Formanttreue.
    held: f32,
    /// Anteil des gerechneten Signals, 0 ist das verzoegerte Original.
    active: f32,
    /// Rahmen ohne Verschiebung in Folge.
    still: u32,
    /// Sicherheit von 0 bis 1, dass eine einzelne Stimme klingt.
    trust: f32,
}

fn wrap(phase: f32) -> f32 {
    phase - TAU * (phase / TAU).round()
}

impl PitchShifter {
    /// Baut den Effekt, hier wird allokiert (nicht im Audio Thread).
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(MIN_SR, MAX_SR)
        } else {
            48_000.0
        };
        let mut planner = RealFftPlanner::<f32>::new();
        let plans: Vec<Plan> = std::iter::successors(Some(MIN_FFT), |n| Some(n * 2))
            .take_while(|&n| n <= MAX_FFT)
            .map(|size| Plan {
                size,
                forward: planner.plan_fft_forward(size),
                inverse: planner.plan_fft_inverse(size),
            })
            .collect();
        let scratch = plans
            .iter()
            .map(|p| p.forward.get_scratch_len().max(p.inverse.get_scratch_len()))
            .max()
            .unwrap_or(0);
        let spectrum = || prefaulted_line::<Complex32>(MAX_BINS);
        let mut fx = Self {
            sr,
            values: PARAMS.map(|p| p.default),
            mix: Smoothed::new(1.0),
            mix_coef: 1.0,
            pitch: Smoothed::new(0.0),
            formant: Smoothed::new(0.0),
            primed: false,
            plans,
            plan: 0,
            size: MIN_FFT,
            hop: MIN_FFT / 4,
            now: 0,
            tracker: Tracker::new(sr, MAX_SR),
            input: [Line::new(2 * MAX_FFT), Line::new(2 * MAX_FFT)],
            output: [prefaulted_line(OUTPUT), prefaulted_line(OUTPUT)],
            window: prefaulted_line(MAX_FFT),
            frame: prefaulted_line(MAX_FFT),
            scratch: prefaulted_line(scratch),
            spec: [spectrum(), spectrum()],
            last: [spectrum(), spectrum()],
            shifted: [spectrum(), spectrum()],
            power: prefaulted_line(MAX_BINS),
            peaks: prefaulted_line(MAX_BINS),
            peak_count: 0,
            turn: prefaulted_line(MAX_BINS),
            pulse: 0.0,
            shape: prefaulted_line(MAX_BINS),
            shape_len: 0,
            knot: 1.0,
            last_total: 0.0,
            tone: None,
            held: 1.0,
            active: 0.0,
            still: 0,
            trust: 0.0,
        };
        fx.set_sample_rate(sr);
        fx
    }

    /// Alle Regler der Tonhoehe und der Formanten stehen auf 0.
    fn is_neutral(&self) -> bool {
        self.values[0] * 100.0 + self.values[1] == 0.0 && self.values[2] == 0.0
    }

    fn bins(&self) -> usize {
        self.size / 2 + 1
    }

    fn step(&mut self, stage: usize) {
        match stage {
            0 | 1 => {
                if stage == 0 {
                    let to_bins = self.size as f32;
                    self.tone = self.tracker.period().map(|p| to_bins / p);
                }
                self.analyse(stage);
            }
            2 => self.find_peaks(),
            3 => self.measure_shape(),
            4 => self.shift(),
            5 | 6 => self.synthesise(stage - 5),
            _ => {}
        }
    }

    /// Spektrum eines Kanals. Der Rahmen endet am Beginn des laufenden Sprungs.
    fn analyse(&mut self, side: usize) {
        let end = self.now - self.now % self.hop as u64;
        let x = self.input[side].window(end.wrapping_sub(self.size as u64), self.size);
        for ((f, x), w) in self.frame.iter_mut().zip(x).zip(&self.window) {
            *f = x * w;
        }
        let bins = self.bins();
        let (spec, last) = (&mut self.spec[side], &mut self.last[side]);
        std::mem::swap(spec, last);
        let plan = &self.plans[self.plan];
        let done = plan.forward.process_with_scratch(
            &mut self.frame[..self.size],
            &mut spec[..bins],
            &mut self.scratch,
        );
        if done.is_err() {
            spec.fill(Complex32::default());
        }
    }

    fn find_peaks(&mut self) {
        let bins = self.bins();
        let mut total = 0.0;
        for (b, p) in self.power.iter_mut().enumerate().take(bins) {
            *p = self.spec[0][b].norm_sqr() + self.spec[1][b].norm_sqr();
            total += *p;
        }
        if total > ONSET * self.last_total {
            self.turn[..bins].fill(0.0);
            self.pulse = 0.0;
        }
        self.last_total = total;
        let p = &self.power[..bins];
        let floor = total * 1e-11;
        let close = (CLOSE_HZ * self.size as f32 / self.sr) as usize;
        self.peak_count = 0;
        let mut from = 0;
        for b in 0..bins - 2 {
            let v = p[b];
            let below = |n: usize| b.checked_sub(n).map_or(-1.0, |i| p[i]);
            let top = v > below(1) && v >= p[b + 1] && (b < close || v > below(2) && v >= p[b + 2]);
            if !top || v <= floor {
                continue;
            }
            let side = usize::from(self.spec[1][b].norm_sqr() > self.spec[0][b].norm_sqr());
            let moved = (self.spec[side][b] * self.last[side][b].conj()).arg();
            // Je Sprung laeuft Bin b um b Viertel Umdrehungen weiter.
            let off = wrap(moved - 0.5 * PI * (b % 4) as f32) * 4.0 / TAU;
            let off = if off.abs() < 0.8 {
                off
            } else {
                let depth = |i: usize| -(p[i] + 1e-30).ln();
                // Unter Bin 0 geht das Spektrum gespiegelt weiter.
                vertex(depth(b.abs_diff(1)), depth(b), depth(b + 1))
            };
            let at = b as f32 + off;
            if let Some(before) = self.peaks[..self.peak_count].last_mut() {
                // Grenze zur vorigen Spitze: der tiefste Punkt dazwischen, bei Nachbarn die Mitte.
                from = if b - before.bin <= 3 {
                    let middle = 0.5 * (before.at + at);
                    (middle.ceil() as usize).clamp(before.bin + 1, b)
                } else {
                    (before.bin + 1..=b)
                        .min_by(|&i, &j| p[i].total_cmp(&p[j]))
                        .unwrap_or(b)
                };
                before.to = from;
            }
            self.peaks[self.peak_count] = Peak {
                bin: b,
                from,
                to: bins,
                at,
            };
            self.peak_count += 1;
        }
        if self.peak_count == 0 && total > 0.0 {
            // Ein einzelner Klick hat ein flaches Spektrum ohne Spitze. Er bleibt, wie er ist.
            self.peaks[0] = Peak {
                to: bins,
                ..Peak::default()
            };
            self.peak_count = 1;
        }
        self.refine_tone();
    }

    /// Grundton aus der Lage der ersten Teiltoene, nach Staerke gewichtet.
    ///
    /// Eine Stimme hat jeden der ersten Teiltoene. Akkorde liegen oft auch auf dem Raster eines
    /// tiefen gemeinsamen Grundtons, lassen dort aber Plaetze frei, und ein Sinus hat nur einen.
    /// Beide gelten nicht als Stimme.
    fn refine_tone(&mut self) {
        let found = self.tone.take().and_then(|tone| {
            let (mut sum, mut weight) = (0.0, 0.0);
            let (mut on, mut all) = (0.0, 0.0);
            let mut series = [0.0f32; DENSE + 2];
            for peak in &self.peaks[..self.peak_count] {
                let k = (peak.at / tone).round();
                if k > 10.0 {
                    break;
                }
                let power = self.power[peak.bin];
                all += power;
                if k >= 1.0 && (peak.at / tone - k).abs() < 0.15 {
                    on += power;
                    let w = power.sqrt() * k;
                    sum += w * peak.at;
                    weight += w * k;
                    if let Some(slot) = series.get_mut(k as usize) {
                        *slot = slot.max(power);
                    }
                }
            }
            let dense = (1..=DENSE).all(|k| series[k] > GAP * series[k - 1].max(series[k + 1]));
            (weight > 0.0 && on > 0.9 * all && dense).then(|| sum / weight)
        });
        self.tone = found;
        self.held = found.unwrap_or(self.held);
        let (goal, secs) = if found.is_some() {
            (1.0, 0.03)
        } else {
            (0.0, 0.05)
        };
        self.trust += (goal - self.trust) * coef(secs, self.sr / self.hop as f32);
    }

    /// Huellkurve: der groesste Wert je Abschnitt, ein Teilton breit.
    fn measure_shape(&mut self) {
        let bins = self.bins();
        self.knot = self.held.max(2.0);
        let floor = self.last_total * 1e-10 + 1e-30;
        self.shape_len = ((bins as f32 / self.knot) as usize).clamp(2, MAX_BINS);
        for k in 0..self.shape_len {
            let middle = k as f32 * self.knot;
            let from = (middle - 0.5 * self.knot).max(0.0) as usize;
            let to = (middle + 0.5 * self.knot).ceil() as usize;
            let part = self.power.get(from.min(bins)..to.min(bins)).unwrap_or(&[]);
            self.shape[k] = part.iter().fold(floor, |a, &b| a.max(b)).ln();
        }
        // Unter dem Grundton ist nichts, die Huellkurve laeuft dort flach weiter.
        self.shape[0] = self.shape[0].max(self.shape[1]);
    }

    fn shape_at(&self, bin: f32) -> f32 {
        let at = (bin / self.knot).clamp(0.0, (self.shape_len - 1) as f32);
        let i = (at as usize).min(self.shape_len - 2);
        self.shape[i] + (self.shape[i + 1] - self.shape[i]) * (at - i as f32)
    }

    /// Verstaerkung einer Spitze, damit die Huellkurve stehen bleibt. Ohne Stimme 1.
    fn shape_gain(&self, from: f32, to: f32) -> f32 {
        let shape = self.shape_at(to) - self.shape_at(from);
        (0.5 * self.trust * shape.clamp(-MAX_SHAPE, MAX_SHAPE)).exp()
    }

    /// Ausgleich, damit die Huellkurve den Klang formt, aber nicht lauter oder leiser macht.
    fn level_match(&self, ratio: f32, formant: f32) -> f32 {
        let (mut before, mut after) = (0.0, 0.0);
        for peak in &self.peaks[..self.peak_count] {
            let target = peak.at * ratio;
            if target < self.bins() as f32 {
                let power = self.power[peak.bin];
                before += power;
                after += power * self.shape_gain(peak.at, target / formant).powi(2);
            }
        }
        if after > 0.0 {
            (before / after).sqrt().clamp(0.25, 4.0)
        } else {
            1.0
        }
    }

    /// Setzt jede Spitze samt Umgebung an ihre neue Stelle.
    fn shift(&mut self) {
        let bins = self.bins();
        let k = coef(0.05, self.sr / self.hop as f32);
        let (pitch, formant) = (self.pitch.next(k), self.formant.next(k));
        if self.is_neutral() && pitch.abs().max(formant.abs()) < 1e-3 {
            self.pitch.snap();
            self.formant.snap();
            self.still = self.still.saturating_add(1);
        } else {
            self.still = 0;
        }
        let ratio = (self.pitch.get() / 12.0).exp2();
        let formant = (self.formant.get() / 12.0).exp2();
        let plain = (ratio - 1.0).abs() < 1e-6;
        for side in &mut self.shifted {
            side[..bins].fill(Complex32::default());
        }
        // Ohne Verschiebung gehen die Phasen immer auf 0 zurueck.
        let pull = 0.5 * if plain { 1.0 } else { self.trust };
        // Drehung je Sprung und Bin.
        let per_bin = TAU / 4.0;
        self.pulse = match self.tone {
            Some(tone) if !plain => wrap(self.pulse + (ratio - 1.0) * tone * per_bin),
            _ => 0.0,
        };
        let level = self.level_match(ratio, formant);
        for i in 0..self.peak_count {
            let peak = self.peaks[i];
            let delta = peak.at * (ratio - 1.0);
            let free = wrap(self.turn[peak.bin] + delta * per_bin);
            let goal = match self.tone {
                _ if plain => Some(0.0),
                Some(tone) => Some(self.pulse * (peak.at / tone).round().max(1.0)),
                None => None,
            };
            let turn = goal.map_or(free, |g| wrap(free + pull * wrap(g - free)));
            self.turn[peak.from..peak.to].fill(turn);
            let moved = delta.round() as isize;
            let target = peak.at * ratio;
            let gain = level * self.shape_gain(peak.at, target / formant);
            // Der Bezug der Phase ist die Fenstermitte, ein ungerader Versatz dreht das Vorzeichen.
            let sign = if moved % 2 == 0 { gain } else { -gain };
            let turned = Complex32::from_polar(sign.abs(), turn) * sign.signum();
            let first = peak.from.max(moved.min(0).unsigned_abs());
            let end = peak.to.min(bins.saturating_add_signed(-moved.max(0)));
            for (out, spec) in self.shifted.iter_mut().zip(&self.spec) {
                if first < end {
                    let to = first.saturating_add_signed(moved);
                    let source = &spec[first..end];
                    for (y, x) in out[to..].iter_mut().zip(source) {
                        *y += x * turned;
                    }
                }
            }
        }
    }

    fn synthesise(&mut self, side: usize) {
        let bins = self.bins();
        let spec = &mut self.shifted[side][..bins];
        spec[0].im = 0.0;
        spec[bins - 1].im = 0.0;
        let done = self.plans[self.plan].inverse.process_with_scratch(
            spec,
            &mut self.frame[..self.size],
            &mut self.scratch,
        );
        if done.is_err() {
            return;
        }
        // Sinus mal Sinus ergibt bei 75 % Ueberlappung 2.
        let scale = 1.0 / (2.0 * self.size as f32);
        let end = self.now - self.now % self.hop as u64;
        let first = end + (self.latency_samples() - self.size) as u64;
        let mask = self.output[side].len() - 1;
        for (i, (f, w)) in self.frame[..self.size].iter().zip(&self.window).enumerate() {
            self.output[side][(first as usize + i) & mask] += f * w * scale;
        }
    }
}

impl Effect for PitchShifter {
    fn reset(&mut self) {
        self.now = 0;
        self.tracker.reset();
        for line in &mut self.input {
            line.clear();
        }
        for out in &mut self.output {
            out.fill(0.0);
        }
        for spec in self
            .spec
            .iter_mut()
            .chain(&mut self.last)
            .chain(&mut self.shifted)
        {
            spec.fill(Complex32::default());
        }
        self.power.fill(0.0);
        self.turn.fill(0.0);
        (self.pulse, self.last_total, self.peak_count) = (0.0, 0.0, 0);
        (self.tone, self.trust) = (None, 0.0);
        (self.active, self.still) = (0.0, 0);
        self.mix.snap();
        self.pitch.snap();
        self.formant.snap();
        self.primed = false;
    }

    /// Aendert auch [`RackEffect::latency_samples`], loescht den Zustand und allokiert nicht.
    fn set_sample_rate(&mut self, sr: f32) {
        if !sr.is_finite() {
            return;
        }
        self.sr = sr.clamp(MIN_SR, MAX_SR);
        self.mix_coef = coef(0.01, self.sr);
        let octaves = (self.sr / 48_000.0).log2().round() as i32;
        let steps = (octaves + 3).max(0) as usize;
        self.plan = steps.min(self.plans.len() - 1);
        self.size = self.plans[self.plan].size;
        self.hop = self.size / 4;
        for (i, w) in self.window.iter_mut().take(self.size).enumerate() {
            // Schmaler im Spektrum als Hann, das trennt enge Toene bei gleicher Latenz.
            *w = (PI * i as f32 / self.size as f32).sin();
        }
        self.tracker.set_sample_rate(self.sr);
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.primed {
            self.active = if self.is_neutral() { 0.0 } else { 1.0 };
            self.primed = true;
        }
        let fade = 1.0 / (FADE_SECS * self.sr);
        let part = (self.hop / STAGES) as u64;
        let latency = self.latency_samples() as u64;
        let mask = self.output[0].len() - 1;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = [*l, *r].map(|v| sanitize(v).clamp(-MAX_INPUT, MAX_INPUT));
            for (line, v) in self.input.iter_mut().zip(x) {
                line.put(self.now, v);
            }
            self.tracker.push(0.55 * x[0] + 0.45 * x[1]);
            let mix = self.mix.next(self.mix_coef);
            // Erst wenn alle Rahmen im Ausgang unverschoben sind, liegt das Original deckungsgleich.
            if !self.is_neutral() {
                self.active = (self.active + fade).min(1.0);
            } else if self.still > SETTLED {
                self.active = (self.active - fade).max(0.0);
            }
            let mix = mix * self.active * self.active * (3.0 - 2.0 * self.active);
            let copy = self.now.wrapping_sub(latency);
            for ((v, out), line) in [l, r].into_iter().zip(&mut self.output).zip(&self.input) {
                let slot = &mut out[self.now as usize & mask];
                let dry = line.get(copy);
                *v = sanitize(dry + (*slot - dry) * mix);
                *slot = 0.0;
            }
            self.now += 1;
            if self.now.is_multiple_of(part) {
                self.step((self.now / part) as usize % STAGES);
            }
        }
    }
}

impl RackEffect for PitchShifter {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        let Some(value) = PARAMS.get(index).and_then(|p| p.accept(value)) else {
            return;
        };
        self.values[index] = value;
        let jump = !self.primed;
        match index {
            0 | 1 => {
                let semis = self.values[0] + self.values[1] / 100.0;
                self.pitch.set(semis, -13.0, 13.0, jump);
            }
            2 => self.formant.set(value, -12.0, 12.0, jump),
            _ => self.mix.set(value, 0.0, 1.0, jump),
        }
    }

    fn latency_samples(&self) -> usize {
        self.size + self.hop / STAGES * WAIT
    }

    fn silent_gap_ms(&self) -> f32 {
        // Latenz und ein ganzes Fenster danach.
        1_000.0 * (self.latency_samples() + self.size) as f32 / self.sr
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::rack::tuner::probe::{self, *};
    use crate::testutil::{SR, noise};
    use std::f64::consts::TAU;

    #[test]
    fn passes_the_shared_checks() {
        checks::check(|sr| Box::new(PitchShifter::new(sr)));
    }

    #[test]
    fn without_a_shift_the_signal_comes_back_after_the_latency() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fx = PitchShifter::new(sr);
            let x: Vec<f32> = noise(12_000 + 5 * fx.size, 9)
                .iter()
                .map(|v| v * 0.3)
                .collect();
            let (mut l, mut r) = (x.clone(), x.clone());
            fx.process(&mut l, &mut r);
            let d = fx.latency_samples();
            let error: Vec<f32> = l[d..].iter().zip(&x).map(|(a, b)| a - b).collect();
            let error = rms(&error[fx.size..]) / rms(&x);
            assert!(error < 0.01, "{sr}: {error}");
        }
    }

    fn check_shift(sr: f32, note: f64, shifts: [f32; 2]) {
        let x = voice(sr, 0.8, |_| note_hz(note));
        for shift in shifts {
            let mut fx = PitchShifter::new(sr);
            fx.set_param(0, shift);
            fx.set_param(1, 30.0);
            let (l, _) = run(&mut fx, &x);
            let tail = &l[l.len() / 2..];
            let target = note_hz(note + f64::from(shift) + 0.3);
            let off = cents_off(tail, sr, target);
            let gain = db(rms(tail) / rms(&x));
            let dirt = off_grid_db(tail, sr, target);
            println!("{sr} {note} {shift:+}: {off:.2} Cent, {gain:.1} dB, Reste {dirt:.1} dB");
            // Weniger Teiltoene unter derselben Huellkurve sind leiser, mehr lauter.
            assert!(off.abs() < 1.0 && gain.abs() < 7.0 && dirt < -30.0);
        }
    }

    #[test]
    fn shifter_hits_the_pitch_of_a_low_voice() {
        check_shift(SR, 45.0, [-5.0, 12.0]);
    }

    #[test]
    fn shifter_hits_the_pitch_of_a_middle_voice() {
        check_shift(SR, 57.0, [-12.0, 7.0]);
    }

    #[test]
    fn shifter_hits_the_pitch_of_a_high_voice() {
        check_shift(SR, 69.0, [-1.0, 3.0]);
    }

    #[test]
    fn shifter_hits_the_pitch_at_another_rate() {
        check_shift(44_100.0, 57.0, [-4.0, 5.0]);
    }

    #[test]
    fn shifter_formants_move_only_with_their_own_knob() {
        let f0 = note_hz(45.0);
        let x = voice(SR, 1.2, |_| f0);
        let before = first_formant(&x[28_800..], SR, f0, (350.0, 1_000.0));
        for (semis, formant) in [(7.0, 0.0), (-5.0, 0.0), (0.0, 4.0), (0.0, -4.0), (5.0, 4.0)] {
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, semis);
            fx.set_param(2, formant);
            let (l, _) = run(&mut fx, &x);
            let f = f0 * (f64::from(semis) / 12.0).exp2();
            let want = (f64::from(formant) / 12.0).exp2();
            let range = (350.0 * want, 1_000.0 * want);
            let after = first_formant(&l[28_800..], SR, f, range);
            let moved = after / before;
            println!("Halbtoene {semis:+} Formant {formant:+}: {moved:.3}, Soll {want:.3}");
            assert!((moved / want - 1.0).abs() < 0.08, "{semis} {formant}");
        }
    }

    /// Grenze des Verfahrens, nur zur Ansicht: tiefe enge Toene liegen in derselben Spitze.
    #[test]
    #[ignore = "Messung, siehe Moduldoku"]
    fn shifter_with_low_intervals() {
        for lowest in [40.0, 43.0, 45.0, 47.0] {
            let notes = [lowest, lowest + 4.0, lowest + 7.0];
            let x = chord(&notes, 4);
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, 4.0);
            let (l, _) = run(&mut fx, &x);
            let level = |x: &[f32], n| level_at(&x[19_200..], SR, note_hz(n));
            let each = notes.map(|n| db(level(&l, n + 4.0) / level(&x, n)));
            println!("Dur ab {lowest}: {each:.1?} dB");
        }
        for (low, gap) in [
            (40.0, 7.0),
            (45.0, 4.0),
            (52.0, 3.0),
            (52.0, 4.0),
            (57.0, 3.0),
        ] {
            let x: Vec<f32> = (0..57_600)
                .map(|i| {
                    let t = TAU * i as f64 / f64::from(SR);
                    (0.2 * ((t * note_hz(low)).sin() + (t * note_hz(low + gap)).sin())) as f32
                })
                .collect();
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, 4.0);
            let (l, _) = run(&mut fx, &x);
            let off = [low, low + gap].map(|n| cents_off(&l[24_000..], SR, note_hz(n + 4.0)));
            println!("{low} und {gap} Halbtoene darueber: {off:.1?} Cent");
        }
    }

    #[test]
    fn shifter_moves_every_note_of_a_chord() {
        let notes = [60.0, 64.0, 67.0, 72.0];
        let mut x = vec![0.0f32; 57_600];
        for n in notes {
            for (i, v) in x.iter_mut().enumerate() {
                for k in 1..5 {
                    let f = note_hz(n) * f64::from(k);
                    *v += (0.1 / f64::from(k) * (TAU * f * i as f64 / f64::from(SR)).sin()) as f32;
                }
            }
        }
        for shift in [-5.0, 4.0] {
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, shift);
            let (l, _) = run(&mut fx, &x);
            for n in notes {
                let off = cents_off(&l[24_000..], SR, note_hz(n + f64::from(shift)));
                println!("Akkord {n} {shift:+}: {off:.2} Cent");
                assert!(off.abs() < 6.0, "{n} {shift}: {off}");
            }
        }
    }

    /// Ein Anschlag wandert um hoechstens 10 ms, die Stimme bleibt also im Takt.
    /// Vibrato und Schleifer: die Zwischenraeume der Teiltoene bleiben leer, nichts klingt hallig.
    #[test]
    fn shifter_stays_clean_while_the_voice_moves() {
        let sung = |t: f64| note_hz(57.0 + 0.4 * (TAU * 5.5 * t).sin());
        let x = voice(SR, 1.0, sung);
        for shift in [-4.0, 4.0] {
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, shift);
            let (l, _) = run(&mut fx, &x);
            let ideal = voice(SR, 1.0, |t| sung(t) * (f64::from(shift) / 12.0).exp2());
            // Der Scheitelfaktor zeigt, ob aus den Pulsen der Stimme ein Brei wird.
            let crest = |x: &[f32]| {
                let peak = x.iter().fold(0.0f32, |a, v| a.max(v.abs()));
                db(f64::from(peak) / rms(x))
            };
            let (got, want) = (crest(&l[24_000..]), crest(&ideal[24_000..]));
            println!("Vibrato {shift:+}: Scheitel {got:.1} dB, Soll {want:.1} dB");
            assert!((got - want).abs() < 2.5);
        }
    }

    /// Klang aus `partials` Obertoenen (1 / k) je Note.
    fn chord(notes: &[f64], partials: i32) -> Vec<f32> {
        (0..43_200)
            .map(|i| {
                let t = TAU * f64::from(i) / f64::from(SR);
                let tone = |n: &f64| -> f64 {
                    let part = |k| (t * note_hz(*n) * f64::from(k)).sin() / f64::from(k);
                    (1..=partials).map(part).sum()
                };
                (0.1 * notes.iter().map(tone).sum::<f64>()) as f32
            })
            .collect()
    }

    /// Prueft Gesamtpegel und Pegel jeder Note gegen den Eingang.
    fn check_levels(name: &str, notes: &[f64], partials: i32, knobs: &[(f32, f32)]) {
        let x = chord(notes, partials);
        let (mut worst, mut total) = (0.0f64, 0.0f64);
        for &(shift, formant) in knobs {
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, shift);
            fx.set_param(2, formant);
            let (l, _) = run(&mut fx, &x);
            let gain = db(rms(&l[19_200..]) / rms(&x[19_200..]));
            let each: Vec<f64> = notes
                .iter()
                .map(|&n| {
                    let after = level_at(&l[19_200..], SR, note_hz(n + f64::from(shift)));
                    db(after / level_at(&x[19_200..], SR, note_hz(n)))
                })
                .collect();
            println!(
                "{name} {shift:+} Formant {formant:+}: gesamt {gain:.1} dB, je Note {each:.1?}"
            );
            total = total.max(gain.abs());
            worst = each.iter().fold(worst, |a, v| a.max(v.abs()));
        }
        assert!(
            total < 3.0 && worst < 6.0,
            "{name}: {total:.1} dB, Note {worst:.1} dB"
        );
    }

    const SHIFTS: [(f32, f32); 4] = [(-12.0, 0.0), (-5.0, 0.0), (4.0, 0.0), (12.0, 0.0)];

    #[test]
    fn a_major_chord_keeps_the_level_of_every_note() {
        check_levels("Dur C4", &[60.0, 64.0, 67.0, 72.0], 4, &SHIFTS);
    }

    #[test]
    fn neutral_knobs_return_the_delayed_original() {
        let mut click = vec![0.0; 24_000];
        click[9_001] = 0.9;
        let low: Vec<f32> = (0..24_000)
            .map(|i| (0.3 * (TAU * 20.0 * f64::from(i) / f64::from(SR)).sin()) as f32)
            .collect();
        for x in [click, low, vec![0.3; 24_000]] {
            let mut fx = PitchShifter::new(SR);
            let d = fx.latency_samples();
            assert_eq!(run(&mut fx, &x).0[d..], x[..x.len() - d]);
        }
    }

    /// Verschieben, zurueck auf neutral und wieder verschieben: kein Loch, kein Knack, und in der
    /// Ruhe wieder das Original.
    #[test]
    fn leaving_and_reaching_neutral_is_smooth() {
        let x: Vec<f32> = (0..96_000)
            .map(|i| (0.3 * (TAU * 330.0 * f64::from(i) / f64::from(SR)).sin()) as f32)
            .collect();
        for index in [0, 1, 2] {
            let mut fx = PitchShifter::new(SR);
            let d = fx.latency_samples();
            let (mut l, mut r) = (x.clone(), x.clone());
            for (n, (l, r)) in l.chunks_mut(64).zip(r.chunks_mut(64)).enumerate() {
                match n {
                    300 => fx.set_param(index, 3.0),
                    600 => fx.set_param(index, 0.0),
                    _ => {}
                }
                fx.process(l, r);
            }
            assert_eq!(l[86_400..], x[86_400 - d..96_000 - d], "{index}");
            let quiet = l[9_600..].chunks(480).map(rms).fold(f64::MAX, f64::min);
            assert!(db(quiet / rms(&x)) > -3.0, "{index}: Loch {quiet}");
            let bend = l[9_600..]
                .windows(3)
                .map(|w| (w[2] - 2.0 * w[1] + w[0]).abs())
                .fold(0.0, f32::max);
            assert!(bend < 0.002, "{index}: {bend}");
        }
    }

    /// Auch ein Klick ohne jede Spitze im Spektrum darf beim Verschieben nicht verschwinden.
    #[test]
    fn a_click_survives_a_shift_wherever_it_falls() {
        for at in (9_000..9_768).step_by(64).chain([9_216 - 1_536]) {
            let mut x = vec![0.0; 18_000];
            x[at] = 0.9;
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, 2.0);
            let (l, _) = run(&mut fx, &x);
            let left = db(rms(&l) / rms(&x));
            assert!(left > -4.0, "{at}: {left}");
        }
    }

    #[test]
    fn after_reset_it_sounds_like_a_fresh_one() {
        check_reset(|| {
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, 5.0);
            fx.set_param(2, -2.0);
            fx
        });
    }

    #[test]
    fn a_sine_stays_clean() {
        for (f, shift) in [(100.0, 1.0), (440.0, 7.3), (1_003.0, -7.0)] {
            let x: Vec<f32> = (0..38_400)
                .map(|i| (0.3 * (TAU * f * f64::from(i) / f64::from(SR)).sin()) as f32)
                .collect();
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, shift);
            let (l, _) = run(&mut fx, &x);
            let target = f * (f64::from(shift) / 12.0).exp2();
            let level = |f| level_at(&l[19_200..], SR, f);
            let rest = (3..100)
                .flat_map(|k| [target + 5.0 * f64::from(k), target - 5.0 * f64::from(k)])
                .filter(|&f| f > 0.0)
                .map(level)
                .fold(0.0, f64::max);
            let rest = db(rest / level(target));
            println!("Sinus {f} Hz {shift:+}: Nebenlinien {rest:.1} dB");
            assert!(rest < -45.0, "{rest}");
        }
    }

    #[test]
    fn only_a_single_voice_gets_the_formant_treatment() {
        let trust = |x: &[f32]| {
            let mut fx = PitchShifter::new(SR);
            run(&mut fx, x);
            fx.trust
        };
        for note in [40.0, 45.0, 57.0, 69.0, 76.0] {
            let mut x = voice(SR, 0.6, |_| note_hz(note));
            let loud = rms(&x) as f32;
            for (v, n) in x.iter_mut().zip(noise(28_800, 3)) {
                *v += n * loud * 0.087;
            }
            let got = trust(&x);
            println!("Hauchige Stimme {note}: {got:.2}");
            assert!(got > 0.9, "{note}: {got}");
        }
        for notes in [
            &[60.0, 64.0, 67.0, 72.0][..],
            &[52.0, 59.0],
            &[57.0, 62.0],
            &[69.0],
        ] {
            let got = trust(&chord(notes, 4));
            assert!(got < 0.01, "{notes:?}: {got}");
        }
    }

    #[test]
    fn a_low_major_chord_keeps_the_level_of_every_note() {
        check_levels("Dur C3", &[48.0, 52.0, 55.0], 4, &SHIFTS);
    }

    #[test]
    fn intervals_keep_the_level_of_every_note() {
        check_levels("Quinte E3", &[52.0, 59.0], 4, &SHIFTS);
        check_levels("Quarte A3", &[57.0, 62.0], 4, &SHIFTS);
    }

    #[test]
    fn a_sine_keeps_its_level_for_every_knob() {
        let knobs = [
            (-12.0, 0.0),
            (2.0, 0.0),
            (5.0, 0.0),
            (12.0, 0.0),
            (0.0, -3.0),
        ];
        check_levels("Sinus A4", &[69.0], 1, &knobs);
    }

    #[test]
    fn a_tone_with_two_partials_keeps_its_level() {
        check_levels("Zwei Teiltoene", &[57.0], 2, &SHIFTS);
    }

    #[test]
    fn shifter_keeps_the_timing_of_a_voice() {
        let tone = voice(SR, 0.3, |_| 180.0);
        let mut x = vec![0.0; 12_000];
        x.extend(&tone);
        x.extend([0.0; 12_000]);
        for shift in [-7.0, 7.0] {
            let mut fx = PitchShifter::new(SR);
            fx.set_param(0, shift);
            let (l, _) = run(&mut fx, &x);
            let start = l.iter().position(|v| v.abs() > 0.05).unwrap_or(0);
            let late = start as f64 - (12_000 + fx.latency_samples()) as f64;
            println!("Einsatz {shift:+}: {:.1} ms", late / 48.0);
            assert!(late.abs() < 480.0, "{late}");
        }
    }

    #[test]
    fn shifter_leaves_a_click_in_place() {
        let mut fx = PitchShifter::new(SR);
        fx.set_param(0, 5.0);
        let mut x = vec![0.0; 24_000];
        x[9_000] = 0.9;
        let (l, _) = run(&mut fx, &x);
        let at = 9_000 + fx.latency_samples();
        let near = rms(&l[at - 96..at + 96]).powi(2) * 192.0;
        let all = rms(&l).powi(2) * l.len() as f64;
        println!("Klick: {:.0} % der Energie in 4 ms", 100.0 * near / all);
        assert!(near / all > 0.4);
    }

    #[test]
    fn factory_settings_keep_the_level() {
        let gain = factory_gain_db(Box::new(PitchShifter::new(SR)));
        assert!(gain.abs() < 3.0, "{gain}");
    }

    #[test]
    fn without_mix_the_input_comes_back_bit_exact_after_the_latency() {
        let mut fx = PitchShifter::new(SR);
        fx.set_param(3, 0.0);
        let x = noise(12_000, 3);
        let d = fx.latency_samples();
        assert_eq!(run(&mut fx, &x).0[d..], x[..x.len() - d]);
    }

    #[test]
    fn moving_a_knob_does_not_click() {
        check_knobs(|| Box::new(PitchShifter::new(SR)));
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| {
            let mut fx = PitchShifter::new(sr);
            fx.set_param(0, 7.0);
            Box::new(fx)
        });
    }
}
