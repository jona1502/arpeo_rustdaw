//! Knackser entfernen.
//!
//! Erkennung: Die zweite Differenz des Signals hebt ploetzliche Spruenge hervor. Ein Verdacht
//! entsteht, wo sie weit ueber ihrem Mittel davor und danach liegt und nach hoechstens der
//! eingestellten Laenge wieder ruhig ist.
//!
//! Ersatz: Aus dem Signal vor und hinter der Stelle entsteht ein lineares Vorhersagemodell nach
//! Burg. Es schreibt das Signal von links nach rechts und von rechts nach links ueber die Luecke
//! fort, beide Fortsetzungen werden weich ueberblendet.
//!
//! Gegenprobe: Bei einem Knackser passen beide Fortsetzungen zueinander, nur der Inhalt der
//! Luecke nicht. Beim Anschlag einer Trommel oder der Flanke eines Saegezahns widersprechen sie
//! sich, dann bleibt alles, wie es war. Kurze Impulse in gleichem Abstand gelten als Ton.
//!
//! Grenzen: Knackser in dichtem Rauschen (Becken) bleiben stehen, sie fallen dort kaum auf.
//! Einzelne sehr kurze Impulse, die zur Musik gehoeren (Klick eines Metronoms), sehen genau wie ein
//! Knackser aus und verschwinden. Bei einem Ton aus schmalen Impulsen trifft das die ersten zwei.
//!
//! Latenz: 3,9 ms, unabhaengig von den Reglern. Darin liegen die Luecke und das Signal dahinter, je
//! laenger die eine, desto kuerzer das andere. Ersetzt werden deshalb hoechstens 2,8 ms, der Regler
//! "Laenge" wirkt darueber nicht weiter. Bei einem gewoehnlichen Knackser bleiben 2 bis 3 ms Signal
//! dahinter, das Modell lernt vor allem aus den 12 ms davor. Ab etwa 2 ms Laenge bleibt in dichten
//! Klaengen mancher stehen.
//!
//! Die Reparatur einer Stelle rechnet auf einmal, sonst laeuft nur die Erkennung.

use super::{Param, RackEffect, Unit};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::{flush_denormal, sanitize};
use crate::smooth::{Ramp, coef, ramp_len};
use std::f64::consts::PI;

const MAX_LENGTH_MS: f32 = 5.0;
/// Verzoegerung und laengste Stelle, die darin Platz hat, in ms.
const LATENCY_MS: f32 = 3.9;
const MAX_GAP_MS: f32 = 2.8;

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 3] = [
    Param::percent("Empfindl.", 0.5),
    Param::log("Länge", (0.1, MAX_LENGTH_MS), 1.0, Unit::Ms),
    Param::percent("Mix", 1.0),
];

const GLIDE_SECS: f32 = 0.02;
const INPUT_LIMIT: f32 = 1_000.0;
/// Ordnung des Vorhersagemodells.
const ORDER: usize = 32;
/// Signal vor der Luecke, aus dem das Modell entsteht, in ms. Dahinter zaehlt, was schon da ist.
const LEFT_MS: f32 = 12.0;
/// Das Modell rechnet mit hoechstens so vielen Samples je Sekunde, siehe [`stride`].
const MODEL_RATE: f32 = 50_000.0;
/// Sinkt der Rest der Vorhersage unter diesen Anteil, ist das Signal erklaert. Weitere Stufen
/// wuerden nur Rundungsfehler verstaerken.
const EXPLAINED: f64 = 1e-12;
/// So weit darf der Anfang vor der ersten auffaelligen Stelle liegen, in ms.
const ATTACK_MS: f32 = 0.2;
/// So lange muss es nach dem Ende ruhig sein, in ms.
const CALM_MS: f32 = 0.15;
/// Verhaeltnis zum Mittel, ab dem ein Verdacht entsteht, bei Empfindlichkeit 0 und 1.
const RATIO: (f32, f32) = (60.0, 5.0);
/// Kleinere zweite Differenzen gelten nie als Knackser.
const FLOOR: f32 = 1e-3;
/// So viel mehr Energie als der Widerspruch der Fortsetzungen muss die Abweichung haben.
const AGREEMENT: f64 = 6.0;
/// Impulse mit gleichem Abstand unter dieser Zeit in ms gelten als Ton.
const TONE_MS: f32 = 40.0;

fn count(ms: f32, sr: f32) -> usize {
    ((ms * 0.001 * sr).round() as usize).max(1)
}

/// Abstand der Samples, aus denen das Modell vorhersagt. Bei hohen Abtastraten liegen die Toene
/// sonst so dicht am unteren Rand, dass die Ordnung nicht reicht. Mit Abstand sieht das Modell
/// dieselbe Zeit wie bei 48 kHz und kostet gleich viel.
fn stride(sr: f32) -> usize {
    ((sr / MODEL_RATE).ceil() as usize).max(1)
}

/// Laenge von `ms` in ganzen Schritten des Modells, mindestens vier Ordnungen.
fn context(ms: f32, sr: f32) -> usize {
    let step = stride(sr);
    (count(ms, sr) / step).max(ORDER * 4) * step
}

/// Ring mit Zweierpotenz, gelesen und geschrieben ueber die laufende Nummer eines Samples.
struct Ring {
    buf: Vec<f32>,
    mask: usize,
}

impl Ring {
    fn new(len: usize) -> Self {
        let len = len.next_power_of_two();
        Self {
            buf: prefaulted_line(len),
            mask: len - 1,
        }
    }

    fn get(&self, at: usize) -> f32 {
        self.buf.get(at & self.mask).copied().unwrap_or(0.0)
    }

    fn set(&mut self, at: usize, x: f32) {
        if let Some(slot) = self.buf.get_mut(at & self.mask) {
            *slot = x;
        }
    }

    /// Betrag der zweiten Differenz um `at`.
    fn detail(&self, at: usize) -> f32 {
        let (a, b) = (self.get(at.wrapping_sub(1)), self.get(at.wrapping_add(1)));
        (a - 2.0 * self.get(at) + b).abs()
    }
}

/// Zustand eines Kanals.
struct Channel {
    raw: Ring,
    fixed: Ring,
    /// Mittel der zweiten Differenz vor der Pruefstelle.
    level: f32,
    /// Hoehe der letzten abgelehnten Stelle, klingt ab.
    rejected: f32,
    /// So viele Samples gehoeren noch zur letzten Reparatur.
    skip: usize,
    /// Nummer und Hoehe der letzten beiden Verdachtsstellen.
    recent: [(usize, f32); 2],
}

impl Channel {
    fn clear(&mut self) {
        self.raw.buf.fill(0.0);
        self.fixed.buf.fill(0.0);
        self.level = 0.0;
        self.rejected = 0.0;
        self.skip = 0;
        self.recent = [(0, 0.0); 2];
    }
}

/// Gewicht mit der Form einer Parabel. Ohne das schaetzt das Verfahren von Burg die Tonhoehe aus
/// wenigen Schwingungen leicht falsch, und lange Fortsetzungen laufen auseinander.
fn taper(weights: &mut [f64]) {
    let half = (weights.len() as f64 + 1.0) / 2.0;
    for (i, w) in weights.iter_mut().enumerate() {
        *w = 1.0 - ((i as f64 + 1.0 - half) / half).powi(2);
    }
}

/// Arbeitsspeicher der Reparatur, einmal fuer beide Kanaele.
struct Work {
    /// Abstand der Samples im Modell.
    step: usize,
    /// Signal links und rechts der Luecke, dazu die Fehler der Vorhersage.
    left: Vec<f64>,
    right: Vec<f64>,
    /// So viel vom rechten Speicher gilt gerade, ein Vielfaches von `step`.
    known: usize,
    errors: [Vec<f64>; 4],
    /// Gewicht der Fehler je Seite, siehe [`taper`].
    weights: [Vec<f64>; 2],
    /// Signal bis zur Luecke und die Fortsetzung dahinter, je Richtung.
    from_left: Vec<f64>,
    from_right: Vec<f64>,
}

impl Work {
    fn new(left: usize, right: usize, gap: usize, step: usize) -> Self {
        Self {
            step,
            left: prefaulted_line(left),
            right: prefaulted_line(right),
            known: 0,
            errors: [left, left, right, right].map(|n| prefaulted_line(n / step)),
            weights: [left, right].map(|n| prefaulted_line(n / step)),
            from_left: prefaulted_line(ORDER * step + gap),
            from_right: prefaulted_line(ORDER * step + gap),
        }
    }

    /// Vorhersage Koeffizienten nach Burg aus beiden Seiten gemeinsam: der naechste Wert ist die
    /// Summe aus Koeffizient mal vorigem Wert, der juengste zuerst.
    fn model(&mut self) -> [f64; ORDER] {
        let right = self.right.get(..self.known).unwrap_or(&[]);
        let behind = right.len() / self.step;
        let [f1, b1, f2, b2] = &mut self.errors;
        let f2 = f2.get_mut(..behind).unwrap_or(&mut []);
        let b2 = b2.get_mut(..behind).unwrap_or(&mut []);
        let [before, after] = &mut self.weights;
        let after = after.get_mut(..behind).unwrap_or(&mut []);
        taper(before);
        taper(after);
        let weights = [&*before, &*after];
        for (copy, from) in [
            (&mut f1[..], &self.left[..]),
            (&mut b1[..], &self.left[..]),
            (&mut f2[..], right),
            (&mut b2[..], right),
        ] {
            for (v, x) in copy.iter_mut().zip(from.iter().step_by(self.step)) {
                *v = *x;
            }
        }
        let mut a = [0.0; ORDER];
        let mut first = None;
        for m in 0..ORDER {
            // Vorwaertsfehler ab m + 1 gegen Rueckwaertsfehler, der ein Sample frueher endet.
            let mut pairs = [(&mut f1[..], &mut b1[..]), (&mut f2[..], &mut b2[..])];
            let (mut top, mut energy) = (0.0, 1e-18);
            for ((f, b), weight) in pairs.iter().zip(weights) {
                let f = f.get(m + 1..).unwrap_or(&[]);
                // Das Gewicht wandert mit der Mitte des uebrigen Stuecks.
                let weight = weight.get(m.div_ceil(2)..).unwrap_or(&[]);
                for ((x, y), w) in f.iter().zip(b.iter()).zip(weight) {
                    top += w * x * y;
                    energy += w * (x * x + y * y);
                }
            }
            if energy < *first.get_or_insert(energy) * EXPLAINED {
                break;
            }
            let k = (2.0 * top / energy).clamp(-1.0, 1.0);
            for (f, b) in &mut pairs {
                let f = f.get_mut(m + 1..).unwrap_or(&mut []);
                for (x, y) in f.iter_mut().zip(b.iter_mut()) {
                    (*x, *y) = (*x - k * *y, *y - k * *x);
                }
            }
            let before = a;
            for (i, v) in a.iter_mut().take(m).enumerate() {
                *v -= k * before.get(m - 1 - i).copied().unwrap_or(0.0);
            }
            if let Some(v) = a.get_mut(m) {
                *v = k;
            }
        }
        a
    }

    /// Schreibt `line` nach den bekannten Werten um `gap` Werte fort, `step` ist der Abstand.
    fn extend(line: &mut [f64], a: &[f64; ORDER], gap: usize, step: usize, limit: f64) {
        let known = ORDER * step;
        for i in known..(known + gap).min(line.len()) {
            let (past, next) = line.split_at_mut(i);
            let sum: f64 = past
                .iter()
                .rev()
                .skip(step - 1)
                .step_by(step)
                .zip(a)
                .map(|(x, a)| x * a)
                .sum();
            if let Some(v) = next.first_mut() {
                *v = sum.clamp(-limit, limit);
            }
        }
    }

    /// Rechnet den Ersatz fuer `start..start + gap`, dahinter sind `behind` Samples bekannt. Falsch,
    /// wenn die Gegenprobe scheitert.
    fn repair(&mut self, ring: &mut Ring, start: usize, gap: usize, behind: usize) -> bool {
        self.known = behind.min(self.right.len()) / self.step * self.step;
        if self.known < ORDER * self.step {
            return false;
        }
        let end = start.wrapping_add(gap);
        let first = start.wrapping_sub(self.left.len());
        let mut limit = 0.0f64;
        for (i, v) in self.left.iter_mut().enumerate() {
            *v = f64::from(ring.get(first.wrapping_add(i)));
            limit = limit.max(v.abs());
        }
        for (i, v) in self.right.iter_mut().take(self.known).enumerate() {
            *v = f64::from(ring.get(end.wrapping_add(i)));
            limit = limit.max(v.abs());
        }
        let a = self.model();
        let known = ORDER * self.step;
        let tail = self.left.iter().rev().take(known).rev();
        self.from_left
            .iter_mut()
            .zip(tail)
            .for_each(|(v, x)| *v = *x);
        // Rueckwaerts gelesen, dieselben Koeffizienten gelten in beide Richtungen.
        let head = self.right.iter().take(known).rev();
        self.from_right
            .iter_mut()
            .zip(head)
            .for_each(|(v, x)| *v = *x);
        Self::extend(&mut self.from_left, &a, gap, self.step, limit);
        Self::extend(&mut self.from_right, &a, gap, self.step, limit);

        let ahead = self.from_left.get(known..known + gap).unwrap_or(&[]);
        let back = self.from_right.get(known..known + gap).unwrap_or(&[]);
        let blend = |(i, (x, y)): (usize, (&f64, &f64))| {
            let w = 0.5 + 0.5 * (PI * (i as f64 + 1.0) / (gap as f64 + 1.0)).cos();
            (x * w + y * (1.0 - w), x - y)
        };
        let fill = || ahead.iter().zip(back.iter().rev()).enumerate().map(blend);
        let (mut change, mut conflict) = (0.0, 0.0);
        for (i, (new, apart)) in fill().enumerate() {
            change += (f64::from(ring.get(start.wrapping_add(i))) - new).powi(2);
            conflict += apart * apart;
        }
        if change <= AGREEMENT * conflict {
            return false;
        }
        for (i, (new, _)) in fill().enumerate() {
            ring.set(start.wrapping_add(i), sanitize(new as f32));
        }
        true
    }
}

/// Feste Laengen in Samples, die nur von der Abtastrate abhaengen.
#[derive(Clone, Copy)]
struct Sizes {
    attack: usize,
    calm: usize,
    longest: usize,
    tone: usize,
    /// Abstand der Pruefstelle vom neuesten Sample.
    ahead: usize,
}

/// Rand, um den eine Luecke auf jeder Seite waechst.
const MARGIN: usize = 1;

impl Sizes {
    fn new(sr: f32) -> Self {
        let attack = count(ATTACK_MS, sr);
        // Abgerundet, damit die Grenze von 4 ms bei jeder Abtastrate haelt.
        let ahead = (LATENCY_MS * 0.001 * sr) as usize - attack - MARGIN - 1;
        let calm = count(CALM_MS, sr).max(6);
        // Dahinter muss mindestens eine Ordnung des Modells Platz haben.
        let room = ahead.saturating_sub((ORDER * stride(sr)).max(calm + 2) + MARGIN + 1);
        Self {
            attack,
            calm,
            longest: count(MAX_GAP_MS, sr).min(room).max(1),
            tone: count(TONE_MS, sr),
            ahead,
        }
    }

    fn latency(&self) -> usize {
        self.ahead + self.attack + MARGIN + 1
    }
}

/// Entfernt Knackser.
pub struct Declick {
    values: [f32; PARAMS.len()],
    sample_rate: f32,
    primed: bool,
    sizes: Sizes,
    /// Verhaeltnis zum Mittel, ab dem ein Verdacht entsteht.
    ratio: f32,
    longest: usize,
    level_k: f32,
    forget: f32,
    now: usize,
    /// Samples nach dem Start, bis links der Pruefstelle genug Verlauf fuer das Modell liegt. So
    /// lange repariert er nichts, sonst haelt er einen einsetzenden Ton fuer einen Knackser.
    filling: usize,
    channels: [Channel; 2],
    work: Work,
    mix: Ramp,
}

impl Declick {
    /// Baut den Effekt und legt alle Puffer fuer `sample_rate` an.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(8_000.0, 768_000.0)
        } else {
            48_000.0
        };
        let sizes = Sizes::new(sr);
        let (left, right) = (context(LEFT_MS, sr), sizes.ahead);
        let len = sizes.latency() + left + 8;
        let gap = sizes.longest + sizes.attack + 2 * MARGIN + 2;
        let mut fx = Self {
            values: PARAMS.map(|p| p.default),
            sample_rate: sr,
            primed: false,
            sizes,
            ratio: 0.0,
            longest: 1,
            level_k: coef(0.004, sr),
            forget: 1.0 - coef(0.05, sr),
            now: 0,
            filling: left + sizes.ahead,
            channels: [0, 1].map(|_| Channel {
                raw: Ring::new(len),
                fixed: Ring::new(len),
                level: 0.0,
                rejected: 0.0,
                skip: 0,
                recent: [(0, 0.0); 2],
            }),
            work: Work::new(left, right, gap, stride(sr)),
            mix: Ramp::new(1.0, ramp_len(GLIDE_SECS, sr)),
        };
        fx.apply();
        fx
    }

    fn apply(&mut self) {
        let [sensitivity, length, mix] = self.values;
        self.ratio = RATIO.0 * (RATIO.1 / RATIO.0).powf(sensitivity);
        self.longest = count(length, self.sample_rate).min(self.sizes.longest);
        self.mix.set_target(mix);
        if !self.primed {
            self.mix.snap();
        }
    }

    /// Prueft die Stelle `at` eines Kanals und repariert sie, wenn sie ein Knackser ist.
    fn inspect(ch: &mut Channel, work: &mut Work, sizes: &Sizes, at: usize, limits: Limits) {
        ch.rejected = flush_denormal(ch.rejected * limits.forget);
        if ch.skip > 0 {
            ch.skip -= 1;
            return;
        }
        let here = ch.fixed.detail(at);
        if limits.ready && here > FLOOR + limits.ratio * ch.level && here > 2.0 * ch.rejected {
            match Self::try_repair(ch, work, sizes, at, limits) {
                Verdict::Skip(rest) => {
                    ch.skip = rest;
                    return;
                }
                Verdict::Keep => ch.rejected = here,
            }
        }
        ch.level = flush_denormal(ch.level + (here - ch.level) * limits.level_k);
    }

    /// Beurteilt die Stelle `at` und ersetzt sie, wenn sie ein Knackser ist.
    fn try_repair(
        ch: &mut Channel,
        work: &mut Work,
        sizes: &Sizes,
        at: usize,
        limits: Limits,
    ) -> Verdict {
        let ring = &ch.fixed;
        let calm = 0.25 * (FLOOR + limits.ratio * ch.level);
        let before = (1..=sizes.attack)
            .take_while(|i| ring.detail(at.wrapping_sub(*i)) > calm)
            .count();
        // Ende suchen: die letzte unruhige Stelle, nach der es lange genug still ist.
        let (mut last, mut peak, mut i) = (0, ring.detail(at), 0);
        while i - last <= sizes.calm {
            i += 1;
            let v = ring.detail(at.wrapping_add(i));
            if v > calm {
                last = i;
                peak = peak.max(v);
            }
            if last + before > limits.longest {
                return Verdict::Keep;
            }
        }
        let after = at.wrapping_add(last + 2);
        let known = sizes.ahead.saturating_sub(last + 3).max(1);
        let mean = (0..known)
            .map(|i| ring.detail(after.wrapping_add(i)))
            .sum::<f32>()
            / known as f32;
        if peak < FLOOR + limits.ratio * mean {
            return Verdict::Keep;
        }

        // Gleich hohe Impulse in gleichem Abstand sind ein Ton.
        let [(first, high), (second, higher)] = ch.recent;
        ch.recent = [(second, higher), (at, peak)];
        let (old, new) = (second.wrapping_sub(first), at.wrapping_sub(second));
        let alike = |v: f32| v > 0.7 * peak && v < 1.4 * peak;
        if new < sizes.tone && old.abs_diff(new) <= 2 + new / 33 && alike(high) && alike(higher) {
            // Den Rest des Impulses uebergehen, damit der naechste Abstand wieder stimmt.
            return Verdict::Skip(last);
        }

        let start = at.wrapping_sub(before + MARGIN);
        let gap = before + last + 2 * MARGIN + 1;
        if work.repair(&mut ch.fixed, start, gap, sizes.ahead - last - MARGIN) {
            Verdict::Skip(last + MARGIN)
        } else {
            Verdict::Keep
        }
    }
}

/// Ergebnis einer Verdachtsstelle.
enum Verdict {
    /// Kein Knackser, aehnlich hohe Stellen direkt danach gelten auch nicht.
    Keep,
    /// Erledigt, ab der Stelle so viele Samples uebergehen.
    Skip(usize),
}

/// Einstellungen der Erkennung fuer einen Block.
#[derive(Clone, Copy)]
struct Limits {
    /// Ob schon genug Verlauf da ist.
    ready: bool,
    ratio: f32,
    longest: usize,
    level_k: f32,
    forget: f32,
}

impl Effect for Declick {
    fn reset(&mut self) {
        self.primed = false;
        self.mix.snap();
        self.now = 0;
        self.filling = context(LEFT_MS, self.sample_rate) + self.sizes.ahead;
        self.channels.iter_mut().for_each(Channel::clear);
    }

    /// Baut die Puffer neu, ausserhalb des Audio Threads aufrufen.
    fn set_sample_rate(&mut self, sr: f32) {
        if sr.is_finite() && sr >= 8_000.0 && sr != self.sample_rate {
            let values = self.values;
            *self = Self::new(sr);
            self.values = values;
            self.apply();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let mut limits = Limits {
            ready: false,
            ratio: self.ratio,
            longest: self.longest,
            level_k: self.level_k,
            forget: self.forget,
        };
        let latency = self.sizes.latency();
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let mix = self.mix.tick();
            limits.ready = self.filling == 0;
            self.filling = self.filling.saturating_sub(1);
            let at = self.now.wrapping_sub(self.sizes.ahead);
            let old = self.now.wrapping_sub(latency);
            for (ch, io) in self.channels.iter_mut().zip([l, r]) {
                let x = sanitize(*io).clamp(-INPUT_LIMIT, INPUT_LIMIT);
                ch.raw.set(self.now, x);
                ch.fixed.set(self.now, x);
                Self::inspect(ch, &mut self.work, &self.sizes, at, limits);
                let (dry, wet) = (ch.raw.get(old), ch.fixed.get(old));
                *io = sanitize(dry + (wet - dry) * mix);
            }
            self.now = self.now.wrapping_add(1);
        }
    }
}

impl RackEffect for Declick {
    fn params(&self) -> &'static [Param] {
        &PARAMS
    }

    fn set_param(&mut self, index: usize, value: f32) {
        if let (Some(p), Some(slot)) = (PARAMS.get(index), self.values.get_mut(index))
            && let Some(value) = p.accept(value)
        {
            *slot = value;
            self.apply();
        }
    }

    fn latency_samples(&self) -> usize {
        self.sizes.latency()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, noise, rms, sine, to_db};

    const LEN: usize = 48_000;

    fn build(values: [f32; PARAMS.len()]) -> Declick {
        let mut fx = Declick::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    const DEFAULT: [f32; PARAMS.len()] = [0.5, 1.0, 1.0];

    /// Ausgang ohne die Latenz, so lang wie `input` ohne sie.
    fn run(values: [f32; PARAMS.len()], input: &[f32]) -> Vec<f32> {
        let mut fx = build(values);
        let latency = fx.latency_samples();
        let mut l = input.to_vec();
        l.resize(input.len() + latency, 0.0);
        let mut r = l.clone();
        fx.process(&mut l, &mut r);
        l.split_off(latency)
    }

    fn add(parts: &[Vec<f32>]) -> Vec<f32> {
        (0..LEN).map(|i| parts.iter().map(|p| p[i]).sum()).collect()
    }

    fn scaled(x: Vec<f32>, gain: f32) -> Vec<f32> {
        x.into_iter().map(|v| v * gain).collect()
    }

    /// Akkord mit Obertoenen und etwas Rauschen.
    fn chord() -> Vec<f32> {
        let mut parts = vec![scaled(noise(LEN, 5), 0.002)];
        for (n, f) in [220.0, 277.2, 329.6].into_iter().enumerate() {
            for h in 1..8 {
                parts.push(scaled(sine(f * h as f32, LEN), 0.12 / (h * h + n) as f32));
            }
        }
        add(&parts)
    }

    /// Abklingendes `x`, alle `every` Samples neu angeschlagen.
    fn struck(x: &[f32], every: usize, offset: usize, ms: f32) -> Vec<f32> {
        (0..LEN)
            .map(|i| {
                let t = (i + every - offset) % every;
                if i < offset {
                    0.0
                } else {
                    x[t] * (-(t as f32) / (ms * 48.0)).exp()
                }
            })
            .collect()
    }

    /// Bassdrum mit Anschlag, Snare und Hi-Hat.
    fn drums() -> Vec<f32> {
        let kick: Vec<f32> = (0..LEN)
            .map(|i| {
                let t = i as f32 / SR;
                (std::f32::consts::TAU * (50.0 * t + 6.0 * (1.0 - (-t * 40.0).exp()))).sin()
            })
            .collect();
        add(&[
            scaled(struck(&kick, 24_000, 0, 120.0), 0.8),
            scaled(struck(&noise(LEN, 11), 24_000, 0, 2.0), 0.2),
            scaled(struck(&noise(LEN, 12), 24_000, 12_000, 60.0), 0.5),
            scaled(struck(&noise(LEN, 13), 6_000, 3_000, 15.0), 0.25),
        ])
    }

    fn saw(freq: f32) -> Vec<f32> {
        (0..LEN)
            .map(|i| 0.5 - (i as f32 * freq / SR).fract())
            .collect()
    }

    /// Fehler gegen `clean` in dB, bezogen auf `clean`.
    fn error_db(out: &[f32], clean: &[f32]) -> f32 {
        let diff: Vec<f32> = out.iter().zip(clean).map(|(a, b)| a - b).collect();
        to_db(rms(&diff) / rms(clean))
    }

    /// Zwanzig Knackser verschiedener Hoehe und bis zu 0,3 ms Laenge.
    fn with_clicks(clean: &[f32]) -> Vec<f32> {
        let mut x = clean.to_vec();
        let shape = noise(400, 21);
        for n in 0..20 {
            let at = 1_500 + n * 2_200 + (n * n * 37) % 500;
            for i in 0..1 + n % 14 {
                x[at + i] += 0.9 * shape[n * 14 + i] + 0.2;
            }
        }
        x
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Declick::new(sr)));
    }

    #[test]
    fn latency_is_fixed_and_the_dry_signal_is_aligned() {
        let input = noise(9_600, 1);
        for values in [[0.0, 0.1, 0.0], [1.0, 5.0, 0.0]] {
            let fx = build(values);
            assert_eq!(fx.latency_samples(), Declick::new(SR).latency_samples());
            assert!(run(values, &input) == input);
        }
        let ms = Declick::new(SR).latency_samples() as f32 / 48.0;
        assert!((3.0..=4.0).contains(&ms), "{ms}");
    }

    #[test]
    fn clicks_vanish_from_music() {
        let clean = chord();
        let dirty = with_clicks(&clean);
        let out = run(DEFAULT, &dirty);
        let (before, after) = (error_db(&dirty, &clean), error_db(&out, &clean));
        assert!(after < before - 35.0, "{before} {after}");
        // Kein einzelner Knackser bleibt stehen.
        let worst = out
            .iter()
            .zip(&clean)
            .fold(0.0f32, |m, (a, b)| m.max((a - b).abs()));
        assert!(worst < 0.03, "{worst}");
    }

    #[test]
    fn clean_music_and_drums_stay_as_they_are() {
        for (name, x) in [
            ("Akkord", chord()),
            ("Schlagzeug", drums()),
            ("Schlagzeug und Akkord", add(&[drums(), chord()])),
            ("Saegezahn 41 Hz", saw(41.0)),
            ("Saegezahn 220 Hz", saw(220.0)),
            (
                "Rechteck",
                sine(55.0, LEN).iter().map(|v| 0.4 * v.signum()).collect(),
            ),
            ("Zupfen", struck(&saw(330.0), 12_000, 100, 90.0)),
            ("Rauschen", noise(LEN, 30)),
        ] {
            let error = error_db(&run(DEFAULT, &x), &x);
            assert!(error < -100.0, "{name}: {error}");
        }
    }

    #[test]
    fn the_length_limits_what_is_replaced() {
        // Ein 2,5 ms langer Aussetzer mit Rauschen.
        let clean = chord();
        let mut dirty = clean.clone();
        for (v, n) in dirty[20_000..20_120].iter_mut().zip(noise(120, 8)) {
            *v += n;
        }
        assert!(run([0.5, 1.0, 1.0], &dirty) == dirty);
        let out = run([0.5, 5.0, 1.0], &dirty);
        let part = 19_900..20_250;
        let gain = error_db(&dirty[part.clone()], &clean[part.clone()])
            - error_db(&out[part.clone()], &clean[part]);
        assert!(gain > 15.0, "{gain}");
    }

    #[test]
    fn sensitivity_decides_about_small_clicks() {
        let clean = chord();
        let mut dirty = clean.clone();
        dirty[20_000] += 0.03;
        assert!(run([0.0, 1.0, 1.0], &dirty) == dirty);
        let out = run([1.0, 1.0, 1.0], &dirty);
        assert!((out[20_000] - clean[20_000]).abs() < 0.01);
    }

    #[test]
    fn a_tone_of_narrow_pulses_survives() {
        let x: Vec<f32> = (0..LEN)
            .map(|i| if i % 480 < 3 { 0.6 } else { 0.0 })
            .collect();
        let out = run(DEFAULT, &x);
        assert!(out[1_500..] == x[1_500..]);
    }

    #[test]
    fn long_clicks_vanish_at_every_sample_rate() {
        let shape = noise(20_000, 8);
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let tone = |f: f32, i: usize| (std::f32::consts::TAU * f * i as f32 / sr).sin();
            let clean: Vec<f32> = (0..(sr * 0.8) as usize)
                .map(|i| 0.2 * tone(220.0, i) + 0.1 * tone(1_330.0, i) + 0.03 * tone(5_000.0, i))
                .collect();
            for ms in [0.3, 1.0, 2.0] {
                let mut x = clean.clone();
                let length = (ms * 0.001 * sr) as usize;
                let at: Vec<usize> = (0..10)
                    .map(|n| (sr * (0.05 + 0.07 * n as f32)) as usize + n * n * 13)
                    .collect();
                for (n, at) in at.iter().enumerate() {
                    for i in 0..length {
                        x[at + i] += 0.6 * shape[n * 800 + i];
                    }
                }
                let mut fx = Declick::new(sr);
                fx.set_param(1, 5.0);
                let latency = fx.latency_samples();
                x.resize(clean.len() + latency, 0.0);
                let mut r = vec![0.0; x.len()];
                fx.process(&mut x, &mut r);
                let left = at
                    .iter()
                    .filter(|at| {
                        (0..length).any(|i| (x[latency + *at + i] - clean[*at + i]).abs() > 0.1)
                    })
                    .count();
                assert!(left <= 1, "{sr} Hz, {ms} ms: {left} von 10 bleiben");
            }
        }
    }

    #[test]
    fn the_memory_of_a_rejected_spot_never_becomes_denormal() {
        let mut fx = Declick::new(SR);
        fx.channels[0].rejected = 2e-30;
        let (mut l, mut r) = ([0.0; 4_800], [0.0; 4_800]);
        fx.process(&mut l, &mut r);
        assert_eq!(fx.channels[0].rejected, 0.0);
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        crate::rack::checks::turn_every_knob(|| Box::new(Declick::new(SR)));
    }
}
