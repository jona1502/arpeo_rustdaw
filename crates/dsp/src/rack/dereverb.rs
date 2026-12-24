//! Raumhall in einer Aufnahme senken.
//!
//! Verfahren: STFT mit rund 21 ms Fenster, 75 % Ueberlappung und Wurzel Hann Fenstern. Hall klingt
//! gleichmaessig aus, sein spaeter Teil laesst sich deshalb aus der Vergangenheit schaetzen: Je Bin
//! laeuft die um 32 ms verzoegerte Leistung des Direktschalls durch eine Glaettung, die so schnell
//! abfaellt, wie es die Hallzeit vorgibt. Das ist die Form des Halls, noch nicht seine Staerke.
//!
//! Die Staerke lernt der Effekt in gut 20 Baendern selbst: Endet ein Ton, bleibt vom Pegel nur der
//! Hall. Eine Spur je Band klingt ab da frei mit der Hallzeit aus, und das Verhaeltnis der Leistung
//! zu dieser Spur kurz nach dem Ende sagt, wie viel Hall da ist. Es gilt der kleinste Wert der
//! letzten Sekunden. In einer trockenen Aufnahme geht er gegen 0 und der Effekt laesst das Signal
//! in Ruhe. Bis der erste Ton ausgeklungen ist, geschieht nichts.
//!
//! Die Gewichtung je Bin haengt vom Anteil des Halls ab: Unter einem Ton wird kaum gesenkt, reine
//! Fahnen bis zur Untergrenze. Sie ist ueber die Frequenz geglaettet und fuer beide Kanaele gleich,
//! das Stereobild bleibt also stehen. Staerke stellt Menge und Untergrenze (bis -24 dB), 0 laesst
//! das Signal bis auf Rundung unveraendert. Einsaetze oeffnet ein Band kurz, wenn seine Leistung
//! ploetzlich steigt.
//!
//! Grenzen: Der Gewinn liegt vor allem in den Pausen. Gemessen mit kuenstlichem Hall (0,8 s, 6 dB
//! unter der Stimme) fallen die Fahnen bei voller Staerke um rund 11 dB, ueber alles gerechnet
//! steigt das Verhaeltnis von Direktschall zu Hall um rund 3 dB und die Stimme verliert 1 bis 2 dB.
//! Eine zu lange Hallzeit schadet wenig, eine viel zu kurze laesst die Fahnen fast stehen und
//! faerbt trotzdem. Fruehe Reflexionen bis etwa 30 ms bleiben. Dauertoene ohne Pausen geben nichts
//! zu lernen.
//!
//! Die Fensterlaenge waechst mit der Abtastrate (1024 bis 72 kHz, 2048 bis 144 kHz, dann 4096),
//! sie ist die Latenz. Alle Speicher entstehen beim Bau, ein Wechsel der Abtastrate baut neu.

use super::amp::clean_input;
use super::util::{Knobs, db_gain, smoothstep, valid_rate};
use super::{Param, RackEffect, Unit};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::{flush_denormal, sanitize};
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f32::consts::PI;
use std::sync::Arc;

const AMOUNT: usize = 0;
const DECAY: usize = 1;
const ONSETS: usize = 2;
const OUTPUT: usize = 3;

/// Regler von [`Dereverb`], die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 4] = [
    Param::percent("Stärke", 0.6),
    // Zeit, in der der Hall um 60 dB faellt.
    Param::log("Hallzeit", (150.0, 4_000.0), 800.0, Unit::Ms),
    Param::percent("Einsätze", 0.5),
    Param::linear("Ausgang", (-12.0, 12.0), 0.0, Unit::Db),
];

/// Rahmen je Fenster.
const OVERLAP: usize = 4;
/// Abstand zwischen Direktschall und dem Beginn des spaeten Halls in Rahmen (je etwa 5 ms).
const LATE_FRAMES: usize = 6;
/// Breite der Baender: so viele Bins mindestens und dieser Anteil der Frequenz.
const MIN_BINS: usize = 6;
const BAND_RATIO: f32 = 0.18;
/// Zeit der Glaettung der Leistung in Sekunden.
const POWER_SECS: f32 = 0.012;
/// Das kleinste Verhaeltnis gilt fuer so viele Teilfenster dieser Laenge.
const WINDOWS: usize = 6;
const WINDOW_SECS: f32 = 0.6;
/// Ueber diesem Anteil der Hallform klingt der Ton noch, darunter klingt der Raum aus.
const SOUNDING: f32 = 0.7;
/// Rahmen nach dem Ende des Tons, in denen gelernt wird. Spaeter waere eine falsch eingestellte
/// Hallzeit stark im Ergebnis.
const LEARN: std::ops::Range<u32> = 5..25;
/// So viele Rahmen braucht ein Teilfenster, bis es zaehlt.
const MIN_FRAMES: u32 = 8;
/// Das Minimum liegt unter dem Mittel, dieser Faktor gleicht es aus.
const BIAS: f32 = 1.2;
/// Mehr als dieser Anteil Hall an der ganzen Leistung wird nicht angenommen.
const MAX_PART: f32 = 0.67;
/// Zeit, in der die gelernte Staerke folgt.
const SHARE_SECS: f32 = 0.05;
/// Steilheit der Subtraktion und Untergrenze bei voller Staerke.
const STEEP: f32 = 10.0;
const MAX_CUT_DB: f32 = 24.0;
/// Anstieg eines Bandes in dB, ab dem ein Einsatz zaehlt, und Weg bis voll.
const ONSET_DB: (f32, f32) = (4.0, 8.0);
/// Zeit, in der ein Einsatz nachwirkt.
const ONSET_SECS: f32 = 0.030;
/// Leistung je Bin, unter der nichts gelernt wird (rund -100 dB).
const SILENCE: f32 = 1e-10;

/// Ein Band aus mehreren Bins.
struct Band {
    from: usize,
    to: usize,
    /// Leistung des vorigen Rahmens.
    last: f32,
    /// Geglaettete Leistung der letzten Rahmen.
    levels: [f32; LATE_FRAMES],
    /// Hallform des ganzen Bandes aus der rohen Leistung, nur zum Lernen.
    trace: f32,
    /// Rahmen, seit denen sie frei ausklingt.
    falling: u32,
    /// Summen von Leistung und Hallform beim Ausklingen, je Teilfenster, und Zahl der Rahmen.
    parts: [(f32, f32, u32); WINDOWS],
    /// Anteil des Halls, mit dem gerechnet wird.
    share: f32,
    onset: f32,
}

/// Teilt die Bins in Baender, die mit der Frequenz breiter werden.
fn bands(bins: usize) -> Vec<Band> {
    let mut list = Vec::new();
    let mut from = 0;
    while from < bins {
        let width = ((from as f32 * BAND_RATIO) as usize).max(MIN_BINS);
        let mut to = (from + width).min(bins);
        if bins - to < width / 2 {
            to = bins;
        }
        list.push(Band {
            from,
            to,
            last: 0.0,
            levels: [0.0; LATE_FRAMES],
            trace: 0.0,
            falling: 0,
            parts: [(0.0, 0.0, 0); WINDOWS],
            share: 0.0,
            onset: 0.0,
        });
        from = to;
    }
    list
}

/// Ein und Ausgang eines Kanals.
struct Channel {
    input: Vec<f32>,
    output: Vec<f32>,
    spectrum: Vec<Complex32>,
}

/// Senkt spaeten Hall, siehe Moduldoku.
pub struct Dereverb {
    sr: f32,
    size: usize,
    hop: usize,
    knobs: Knobs<4>,
    forward: Arc<dyn RealToComplex<f32>>,
    inverse: Arc<dyn ComplexToReal<f32>>,
    scratch: Vec<Complex32>,
    window: Vec<f32>,
    frame: Vec<f32>,
    channels: [Channel; 2],
    pos: usize,
    until_frame: usize,
    /// Rahmen seit dem Start, bis das erste Fenster voll ist.
    warmup: usize,
    /// Geglaettete Leistung, Hallform und Gewichtung je Bin.
    power: Vec<f32>,
    shape: Vec<f32>,
    raw: Vec<f32>,
    gain: Vec<f32>,
    /// Leistung des Direktschalls der letzten Rahmen, Rahmen fuer Rahmen.
    past: Vec<f32>,
    past_at: usize,
    bands: Vec<Band>,
    /// Aktuelles Teilfenster und verbleibende Rahmen mit neuen Werten.
    part: usize,
    part_left: usize,
    output: f32,
    output_step: f32,
}

impl Dereverb {
    /// Baut den Effekt, hier wird allokiert.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = valid_rate(sample_rate).unwrap_or(48_000.0);
        let size = match sr {
            sr if sr < 36_000.0 => 512,
            sr if sr < 72_000.0 => 1_024,
            sr if sr < 144_000.0 => 2_048,
            _ => 4_096,
        };
        let hop = size / OVERLAP;
        let bins = size / 2 + 1;
        let mut planner = RealFftPlanner::<f32>::new();
        let forward = planner.plan_fft_forward(size);
        let inverse = planner.plan_fft_inverse(size);
        let scratch = forward.get_scratch_len().max(inverse.get_scratch_len());
        let channel = || Channel {
            input: prefaulted_line(size),
            output: prefaulted_line(size),
            spectrum: vec![Complex32::default(); bins],
        };
        let rate = sr / hop as f32;
        let mut fx = Self {
            sr,
            size,
            hop,
            knobs: Knobs::new(&PARAMS, rate),
            forward,
            inverse,
            scratch: vec![Complex32::default(); scratch],
            // Die Wurzel aus dem Hann Fenster ist eine halbe Sinusschwingung.
            window: (0..size)
                .map(|i| (PI * i as f32 / size as f32).sin())
                .collect(),
            frame: prefaulted_line(size),
            channels: [channel(), channel()],
            pos: 0,
            until_frame: hop,
            warmup: OVERLAP,
            power: prefaulted_line(bins),
            shape: prefaulted_line(bins),
            raw: vec![1.0; bins],
            gain: vec![1.0; bins],
            past: prefaulted_line(bins * LATE_FRAMES),
            past_at: 0,
            bands: bands(bins),
            part: 0,
            part_left: 1,
            output: 1.0,
            output_step: 0.0,
        };
        fx.clear();
        fx
    }

    /// Loescht den Zustand ohne die Regler.
    fn clear(&mut self) {
        for ch in &mut self.channels {
            ch.input.fill(0.0);
            ch.output.fill(0.0);
        }
        for v in [&mut self.power, &mut self.shape, &mut self.past] {
            v.fill(0.0);
        }
        self.gain.fill(1.0);
        for b in &mut self.bands {
            (b.last, b.trace, b.share, b.onset) = (0.0, 0.0, 0.0, 0.0);
            b.falling = 0;
            b.levels = [0.0; LATE_FRAMES];
            b.parts = [(0.0, 0.0, 0); WINDOWS];
        }
        (self.pos, self.past_at, self.part) = (0, 0, 0);
        self.until_frame = self.hop;
        self.warmup = OVERLAP;
        self.part_left = self.part_len();
    }

    /// Rahmen je Sekunde.
    fn rate(&self) -> f32 {
        self.sr / self.hop as f32
    }

    fn part_len(&self) -> usize {
        (WINDOW_SECS * self.rate()).max(1.0) as usize
    }

    /// Faktor je Rahmen fuer einen Abfall auf 1/e in `secs`.
    fn keep(&self, secs: f32) -> f32 {
        (-1.0 / (secs * self.rate())).exp()
    }

    /// Schaetzt den Hall und fuellt `gain`.
    fn weigh(&mut self) {
        let bins = self.power.len();
        // In der Hallzeit faellt die Leistung auf ein Millionstel.
        let fall = self.keep(self.knobs.get(DECAY) * 0.001 / 1e6f32.ln());
        let smooth = self.keep(POWER_SECS);
        let onset_keep = self.keep(ONSET_SECS);
        let share_k = 1.0 - self.keep(SHARE_SECS);
        let amount = self.knobs.get(AMOUNT);
        let floor = db_gain(-MAX_CUT_DB * amount);
        let guard = self.knobs.get(ONSETS);
        // Der Normfaktor macht aus der Leistung eines Bins etwa die des Signals.
        let silence = SILENCE * (self.size * self.size) as f32 * 0.25;

        let ready = self.warmup == 0;
        self.warmup = self.warmup.saturating_sub(1);
        self.part_left = self.part_left.saturating_sub(1);
        let next_part = self.part_left == 0;
        if next_part {
            self.part = (self.part + 1) % WINDOWS;
            self.part_left = self.part_len();
        }

        let slot = self.past_at;
        let start = slot * bins;
        self.past_at = (self.past_at + 1) % LATE_FRAMES;
        let Some(past) = self.past.get_mut(start..start + bins) else {
            return;
        };
        let [left, right] = &self.channels;
        for band in &mut self.bands {
            let span = band.from..band.to;
            let (Some(power), Some(shape), Some(past), Some(raw), Some(left), Some(right)) = (
                self.power.get_mut(span.clone()),
                self.shape.get_mut(span.clone()),
                past.get_mut(span.clone()),
                self.raw.get_mut(span.clone()),
                left.spectrum.get(span.clone()),
                right.spectrum.get(span.clone()),
            ) else {
                continue;
            };
            let (mut now, mut level) = (0.0, 0.0);
            for (((p, s), old), (l, r)) in power
                .iter_mut()
                .zip(shape.iter_mut())
                .zip(past.iter())
                .zip(left.iter().zip(right))
            {
                let fresh = 0.5 * (l.norm_sqr() + r.norm_sqr());
                *p = flush_denormal(fresh + smooth * (*p - fresh));
                *s = flush_denormal(old + fall * (*s - old));
                now += fresh;
                level += *p;
            }
            let count = (band.to - band.from) as f32;

            // Einsatz: das Band steigt gegen den vorigen Rahmen stark an.
            let rise = 10.0 * ((now + 1e-9) / (band.last + 1e-9)).log10();
            let onset = smoothstep((rise - ONSET_DB.0) / ONSET_DB.1);
            band.onset = flush_denormal(onset.max(band.onset * onset_keep));
            band.last = now;

            // Staerke des Halls lernen. Die Spur steigt mit dem Klang und faellt danach frei.
            let old = band
                .levels
                .get_mut(slot)
                .map_or(0.0, |l| std::mem::replace(l, level));
            if old > SOUNDING * band.trace {
                band.trace = old + fall * (band.trace - old);
                band.falling = 0;
            } else {
                band.trace = flush_denormal(band.trace * fall);
                band.falling = band.falling.saturating_add(1);
            }
            if let Some(part) = band.parts.get_mut(self.part) {
                if next_part {
                    *part = (0.0, 0.0, 0);
                }
                // Der naechste Ton ist frueher hier als in der verzoegerten Spur.
                let quiet = level < SOUNDING * band.trace;
                if ready && quiet && LEARN.contains(&band.falling) && band.trace > silence * count {
                    *part = (part.0 + level, part.1 + band.trace, part.2 + 1);
                }
            }
            let least = band
                .parts
                .iter()
                .filter(|part| part.2 >= MIN_FRAMES)
                .fold(f32::MAX, |m, (level, trace, _)| m.min(level / trace));
            // Nichts Neues zu hoeren: der letzte Stand gilt weiter.
            if least < f32::MAX {
                // Die Spur enthaelt Direktschall und Hall, gesucht ist das Verhaeltnis der beiden.
                let part = (least * BIAS).min(MAX_PART);
                let share = part / (1.0 - part);
                band.share = flush_denormal(band.share + share_k * (share - band.share));
            }

            let open = guard * band.onset;
            for (((p, s), old), g) in power.iter().zip(shape.iter()).zip(past).zip(raw) {
                let late = band.share * s;
                let clean = (p - late).max(0.0);
                // Ersetzt den aeltesten Rahmen, gelesen wird er erst nach einer Runde.
                *old = clean;
                let cut = if *p > 1e-20 {
                    // Dritte Potenz: Hall unter einem Ton verdeckt der Ton, er bleibt fast ganz.
                    // Wo fast nur Hall ist, wird mehr als er abgezogen.
                    let part = (late / p).min(1.0);
                    (1.0 - amount * STEEP * part * part * part)
                        .max(0.0)
                        .sqrt()
                        .max(floor)
                } else {
                    1.0
                };
                *g = cut + open * (1.0 - cut);
            }
        }

        // Ueber drei Bins geglaettet, das nimmt einzelnen Bins das Zwitschern.
        let mut before = self.raw.first().copied().unwrap_or(1.0);
        for (i, g) in self.gain.iter_mut().enumerate() {
            let here = self.raw.get(i).copied().unwrap_or(1.0);
            let after = self.raw.get(i + 1).copied().unwrap_or(here);
            let target = 0.25 * (before + after) + 0.5 * here;
            // Auf in einem Rahmen, zu etwas traeger.
            *g = if target > *g {
                target
            } else {
                0.5 * (*g + target)
            };
            before = here;
        }
    }

    /// Ein Rahmen: Analyse, Gewichtung, Synthese.
    fn advance(&mut self) {
        let (_, jump) = self.knobs.advance();
        let target = db_gain(self.knobs.get(OUTPUT));
        if jump {
            self.output = target;
        }
        self.output_step = (target - self.output) / self.hop as f32;

        let split = self.pos.min(self.size);
        for ch in &mut self.channels {
            let (new, old) = ch.input.split_at(split);
            let ordered = old.iter().chain(new);
            for ((f, x), w) in self.frame.iter_mut().zip(ordered).zip(&self.window) {
                *f = x * w;
            }
            let done = self.forward.process_with_scratch(
                &mut self.frame,
                &mut ch.spectrum,
                &mut self.scratch,
            );
            if done.is_err() {
                ch.spectrum.fill(Complex32::default());
            }
        }
        self.weigh();
        // Fenster im Quadrat ergibt ueberlagert die halbe Zahl der Rahmen je Fenster.
        let scale = 2.0 / (OVERLAP * self.size) as f32;
        for ch in &mut self.channels {
            for (x, g) in ch.spectrum.iter_mut().zip(&self.gain) {
                *x *= *g;
            }
            // Gleichanteil und halbe Abtastrate sind reell, sonst lehnt die Ruecktransformation ab.
            if let Some(x) = ch.spectrum.first_mut() {
                x.im = 0.0;
            }
            if let Some(x) = ch.spectrum.last_mut() {
                x.im = 0.0;
            }
            let done = self.inverse.process_with_scratch(
                &mut ch.spectrum,
                &mut self.frame,
                &mut self.scratch,
            );
            if done.is_err() {
                continue;
            }
            let (new, old) = ch.output.split_at_mut(split);
            let ordered = old.iter_mut().chain(new);
            for ((y, f), w) in ordered.zip(&self.frame).zip(&self.window) {
                *y += f * w * scale;
            }
        }
    }
}

impl Effect for Dereverb {
    fn reset(&mut self) {
        self.clear();
        let mut knobs = Knobs::new(&PARAMS, self.rate());
        knobs.restart(&self.knobs);
        self.knobs = knobs;
        (self.output, self.output_step) = (1.0, 0.0);
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if let Some(sr) = valid_rate(sr) {
            let mut next = Self::new(sr);
            next.knobs.restart(&self.knobs);
            *self = next;
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right) {
            self.output += self.output_step;
            for (io, ch) in [l, r].into_iter().zip(&mut self.channels) {
                let (Some(input), Some(output)) =
                    (ch.input.get_mut(self.pos), ch.output.get_mut(self.pos))
                else {
                    continue;
                };
                *input = clean_input(*io);
                *io = sanitize(std::mem::take(output) * self.output);
            }
            self.pos = if self.pos + 1 < self.size {
                self.pos + 1
            } else {
                0
            };
            self.until_frame = self.until_frame.saturating_sub(1);
            if self.until_frame == 0 {
                self.until_frame = self.hop;
                self.advance();
            }
        }
    }
}

impl RackEffect for Dereverb {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        self.knobs.set(index, value);
    }

    fn latency_samples(&self) -> usize {
        self.size
    }

    fn silent_gap_ms(&self) -> f32 {
        // Latenz und ein ganzes Fenster danach.
        2_000.0 * self.size as f32 / self.sr
    }
}

#[cfg(test)]
mod tests {
    use super::super::tuner::probe;
    use super::super::util::probe::scaled;
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, to_db};

    fn dereverb(sr: f32, settings: &[(usize, f32)]) -> Dereverb {
        let mut fx = Dereverb::new(sr);
        for (i, v) in settings {
            fx.set_param(*i, *v);
        }
        fx
    }

    /// Dauer einer Silbe samt Pause und der Silbe allein in Sekunden.
    const SYLLABLE: (f32, f32) = (0.5, 0.22);

    /// Trockene Silben einer Stimme mit Pausen.
    fn speech(sr: f32, count: usize) -> Vec<f32> {
        let mut out = Vec::new();
        for i in 0..count {
            let base = 130.0 + 25.0 * (i % 3) as f64;
            let mut x = probe::voice(sr, SYLLABLE.0, |t| base + 30.0 * t);
            for (n, v) in x.iter_mut().enumerate() {
                let t = n as f32 / sr;
                *v *= smoothstep(t / 0.008) * smoothstep((SYLLABLE.1 - t) / 0.02);
            }
            out.extend(x);
        }
        out
    }

    /// Kuenstlicher spaeter Hall: abklingendes Rauschen als Impulsantwort, gefaltet ueber die FFT.
    /// Er beginnt 30 ms nach dem Direktschall und hat im Dauerton den Pegel `db` gegen ihn.
    fn reverb(x: &[f32], sr: f32, rt60: f32, db: f32) -> Vec<f32> {
        let tail = (rt60 * sr) as usize;
        let gap = (0.030 * sr) as usize;
        let mut response = vec![0.0; gap];
        response.extend(
            noise(tail, 77)
                .iter()
                .enumerate()
                .map(|(i, v)| v * 10.0f32.powf(-3.0 * i as f32 / tail as f32)),
        );
        let energy: f32 = response.iter().map(|v| v * v).sum();
        let level = db_gain(db) / energy.sqrt();
        let n = (x.len() + response.len()).next_power_of_two();
        let mut planner = RealFftPlanner::<f32>::new();
        let (forward, inverse) = (planner.plan_fft_forward(n), planner.plan_fft_inverse(n));
        let spectrum = |v: &[f32]| {
            let mut v = v.to_vec();
            v.resize(n, 0.0);
            let mut out = forward.make_output_vec();
            forward.process(&mut v, &mut out).unwrap();
            out
        };
        let mut product = spectrum(x);
        for (a, b) in product.iter_mut().zip(spectrum(&response)) {
            *a *= b * (level / n as f32);
        }
        product[0].im = 0.0;
        product[n / 2].im = 0.0;
        let mut out = inverse.make_output_vec();
        inverse.process(&mut product, &mut out).unwrap();
        out.truncate(x.len());
        out
    }

    fn add(a: &[f32], b: &[f32]) -> Vec<f32> {
        a.iter().zip(b).map(|(a, b)| a + b).collect()
    }

    /// Ausgang ohne die Latenz.
    fn aligned(fx: &mut Dereverb, x: &[f32]) -> Vec<f32> {
        let d = fx.latency_samples();
        let mut padded = x.to_vec();
        padded.extend(vec![0.0; d]);
        probe::run(fx, &padded).0.split_off(d)
    }

    /// Pegel in den Pausen ab der dritten Silbe als Effektivwert.
    fn gaps(x: &[f32], sr: f32) -> f32 {
        let chunks = x.chunks_exact((SYLLABLE.0 * sr) as usize).skip(2);
        let picked: Vec<f32> = chunks
            .flat_map(|c| &c[(0.28 * sr) as usize..(0.48 * sr) as usize])
            .copied()
            .collect();
        rms(&picked)
    }

    /// Faktor des trockenen Signals in `x` und Verhaeltnis zum ganzen Rest, beides in dB.
    fn direct_part(x: &[f32], dry: &[f32]) -> (f32, f32) {
        let product = |a: &[f32], b: &[f32]| a.iter().zip(b).map(|(a, b)| a * b).sum::<f32>();
        let factor = product(x, dry) / product(dry, dry);
        let rest: Vec<f32> = x.iter().zip(dry).map(|(x, d)| x - factor * d).collect();
        (to_db(factor), to_db(factor * rms(dry) / rms(&rest)))
    }

    /// Aenderungen durch den Effekt in dB.
    #[derive(Debug)]
    struct Change {
        /// Fahnen in den Pausen.
        gaps: f32,
        /// Direktschall und Hall, jeder fuer sich mit der Gewichtung der Mischung gerechnet.
        direct: f32,
        late: f32,
        /// Verhaeltnis des trockenen Signals zu allem anderen, Verzerrungen eingeschlossen.
        total: f32,
    }

    impl Change {
        /// Gewinn beim Verhaeltnis von Direktschall zu Hall.
        fn gain(&self) -> f32 {
            self.direct - self.late
        }
    }

    /// Trockene Stimme und ihr Hall.
    struct Scene {
        sr: f32,
        dry: Vec<f32>,
        late: Vec<f32>,
    }

    fn scene(sr: f32, rt60: f32, db: f32) -> Scene {
        let dry = speech(sr, 6);
        let late = reverb(&dry, sr, rt60, db);
        Scene { sr, dry, late }
    }

    fn change(scene: &Scene, settings: &[(usize, f32)]) -> Change {
        let Scene { sr, dry, late } = scene;
        let sr = *sr;
        let wet = add(dry, late);
        let from = dry.len() / 4;
        // Beide Kanaele teilen die Gewichtung. Rechts laeuft sehr leise ein Teil allein mit und
        // zeigt, was mit ihm geschieht.
        let part = |part: &[f32]| {
            let mut fx = dereverb(sr, settings);
            let d = fx.latency_samples();
            let (mut l, mut r) = (wet.clone(), scaled(part, -50.0));
            fx.process(&mut l, &mut r);
            let end = wet.len() - d;
            (
                l.split_off(d),
                to_db(rms(&r[from + d..]) / rms(&part[from..end])) + 50.0,
            )
        };
        let (out, direct) = part(dry);
        let (_, late) = part(late);
        let end = out.len();
        let change = Change {
            gaps: to_db(gaps(&out, sr) / gaps(&wet[..end], sr)),
            direct,
            late,
            total: direct_part(&out[from..], &dry[from..end]).1
                - direct_part(&wet[from..end], &dry[from..end]).1,
        };
        println!(
            "{sr} {settings:?}: Gewinn {:.1} {change:.1?}",
            change.gain()
        );
        change
    }

    #[test]
    fn passes_the_rack_checks() {
        checks::check(|sr| Box::new(Dereverb::new(sr)));
    }

    #[test]
    fn no_knob_clicks() {
        checks::turn_every_knob(|| Box::new(Dereverb::new(SR)));
    }

    #[test]
    fn reset_equals_a_new_instance() {
        probe::check_reset(|| dereverb(SR, &[(AMOUNT, 1.0)]));
    }

    #[test]
    fn zero_amount_is_the_input_after_the_latency_in_any_block() {
        for (sr, latency) in [
            (44_100.0, 1_024),
            (48_000.0, 1_024),
            (96_000.0, 2_048),
            (192_000.0, 4_096),
        ] {
            let mut fx = dereverb(sr, &[(AMOUNT, 0.0)]);
            assert_eq!(fx.latency_samples(), latency);
            let x = noise(4 * latency + 2_056, 3);
            let (mut l, mut r) = (x.clone(), scaled(&x, -6.0));
            let mut at = 0;
            for len in [0, 1, 7, 2_048, 4 * latency] {
                fx.process(&mut l[at..at + len], &mut r[at..at + len]);
                at += len;
            }
            let error: Vec<f32> = l[latency..].iter().zip(&x).map(|(a, b)| a - b).collect();
            let db = to_db(rms(&error) / rms(&x));
            assert!(db < -100.0, "{sr}: {db}");
        }
    }

    #[test]
    fn reverb_falls_against_the_direct_sound() {
        for (sr, rt60, db) in [
            (SR, 0.8, -6.0),
            (SR, 0.5, -10.0),
            (SR, 1.5, -3.0),
            (44_100.0, 0.8, -6.0),
            (96_000.0, 0.8, -6.0),
        ] {
            let c = change(&scene(sr, rt60, db), &[(AMOUNT, 1.0), (DECAY, rt60 * 1e3)]);
            assert!(c.gain() > 1.5 && c.gaps < -6.0, "{sr} {rt60} {db}: {c:?}");
            assert!(c.direct > -2.8 && c.total > 0.3, "{sr} {rt60} {db}: {c:?}");
        }
    }

    #[test]
    fn the_default_helps_and_the_amount_scales() {
        let room = scene(SR, 0.8, -6.0);
        let steps = [0.0, 0.3, 0.6, 1.0].map(|a| change(&room, &[(AMOUNT, a)]));
        assert!(steps[0].gaps.abs() < 0.1 && steps[0].gain().abs() < 0.1);
        assert!(steps.windows(2).all(|w| w[1].gain() > w[0].gain() + 0.3));
        assert!(steps[2].gain() > 2.0 && steps[2].gaps < -7.0, "{steps:?}");
        assert!(steps[2].direct > -1.5, "{steps:?}");
    }

    #[test]
    fn a_wrong_decay_time_stays_safe() {
        let room = scene(SR, 0.8, -6.0);
        for decay in [300.0, 2_500.0] {
            let c = change(&room, &[(AMOUNT, 1.0), (DECAY, decay)]);
            assert!(c.gain() > 0.5 && c.direct > -2.0, "{decay}: {c:?}");
        }
    }

    #[test]
    fn a_dry_recording_stays_almost_untouched() {
        let dry = speech(SR, 6);
        for (amount, limit) in [(0.6, -25.0), (1.0, -20.0)] {
            let out = aligned(&mut dereverb(SR, &[(AMOUNT, amount)]), &dry);
            let from = dry.len() / 4;
            let error: Vec<f32> = out.iter().zip(&dry).map(|(a, b)| a - b).collect();
            let db = to_db(rms(&error[from..]) / rms(&dry[from..]));
            println!("{amount}: Abweichung {db:.1} dB");
            assert!(db < limit, "{amount}: {db}");
        }
    }

    #[test]
    fn a_held_tone_is_not_taken_for_reverb() {
        let x = probe::voice(SR, 3.0, |_| 220.0);
        let out = aligned(&mut dereverb(SR, &[(AMOUNT, 1.0)]), &x);
        let from = x.len() / 2;
        let db = to_db(rms(&out[from..]) / rms(&x[from..]));
        assert!(db.abs() < 0.2, "{db}");
    }

    #[test]
    fn protecting_onsets_keeps_more_of_the_attack() {
        let dry = speech(SR, 6);
        let wet = add(&dry, &reverb(&dry, SR, 1.5, 0.0));
        let len = (SYLLABLE.0 * SR) as usize;
        let start = |x: &[f32]| -> Vec<f32> {
            let chunks = x.chunks_exact(len).skip(2);
            chunks.flat_map(|c| &c[..1_440]).copied().collect()
        };
        let kept = |guard| {
            let settings = [(AMOUNT, 1.0), (DECAY, 1_500.0), (ONSETS, guard)];
            let out = aligned(&mut dereverb(SR, &settings), &wet);
            direct_part(&start(&out), &start(&dry)).0
        };
        let (off, on) = (kept(0.0), kept(1.0));
        println!("ohne {off:.2} dB, mit {on:.2} dB");
        assert!(on > off + 0.3 && on > -1.5, "{off} {on}");
    }

    #[test]
    fn the_stereo_image_stays() {
        let dry = speech(SR, 5);
        let wet = add(&dry, &reverb(&dry, SR, 0.8, -6.0));
        let (mut l, mut r) = (wet.clone(), scaled(&wet, -6.0));
        dereverb(SR, &[(AMOUNT, 1.0)]).process(&mut l, &mut r);
        for (a, b) in l.iter().zip(&r) {
            assert!((a * db_gain(-6.0) - b).abs() < 1e-5);
        }
    }

    #[test]
    #[ignore = "Messung, siehe probe::block_load"]
    fn block_load() {
        probe::block_load(|sr| Box::new(Dereverb::new(sr)));
    }
}
