//! Bausteine fuer Tonhoehen Effekte: Leitung, gebrochenes Lesen, Abwaertstaster und die
//! Erkennung der Grundperiode.
//!
//! Die Erkennung vergleicht auf einem auf etwa 12 kHz herabgesetzten Signal jede Periode mit der
//! vorigen: Energie des Unterschieds durch Energie beider Fenster, 0 ist genau periodisch. Kurze
//! Perioden rechnen mit kurzem Fenster, dadurch steht ein hoher Ton schneller. Die Summen wachsen
//! mit jedem Sample fuer alle Perioden ein Stueck, es gibt also keinen Block, der die ganze Arbeit
//! traegt.
//!
//! Alle 2 ms gibt es mehrere Kandidaten. Eine laufende Pfadsuche (Viterbi) waehlt die Folge mit
//! den kleinsten Kosten: ein Sprung um eine Oktave oder ein Aussetzer muss sich ueber mehrere
//! Auswertungen lohnen, ein einzelner Ausreisser setzt sich nicht durch.

use crate::effect::prefaulted_line;
use std::f64::consts::{PI, TAU};

/// Stuetzstellen beim gebrochenen Lesen.
pub const TAPS: usize = 16;
const PHASES: usize = 256;
/// Ziel Abtastrate der Erkennung in Hz.
const TRACK_HZ: f32 = 12_000.0;
/// Tiefste erkannte Tonhoehe in Hz.
pub const MIN_HZ: f32 = 62.0;
/// Platz fuer Perioden, reicht fuer 62 Hz bei 18 kHz.
const LAGS: usize = 304;
/// Herabgesetzte Samples je Auswertung (2 ms).
const BLOCK: usize = 24;
/// Teilsummen, zusammen 16 ms.
const BLOCKS: usize = 8;
/// Mindestens so viele Teilsummen, auch bei kurzen Perioden.
const SHORTEST: usize = 4;
/// Kandidaten je Auswertung und die groesste Stoerung, bei der einer zaehlt.
const PATHS: usize = 8;
const WORST: f32 = 0.6;
/// Kosten eines Lauts ohne Tonhoehe: laut und, ab [`FAINT`] dB unter der Stimme, leise. Leises ist
/// eher Uebersprechen oder Raum.
const UNVOICED: (f32, f32) = (0.27, 0.06);
const FAINT: (f32, f32) = (-14.0, -32.0);
/// Der Vergleichspegel der Stimme sinkt so schnell in dB je Sekunde.
const FORGET: f32 = 3.0;
/// Zuschlag je Oktave tiefer, denn jedes Vielfache der Periode passt ebenso gut.
const DEEPER: f32 = 0.04;
/// So viele Oktaven unter der hoechsten Tonhoehe zaehlt nur die Stoerung.
const MIDDLE: f32 = 1.3;
/// Kosten, um einen Ton zu beginnen und zu beenden.
const TOGGLE: (f32, f32) = (0.8, 0.35);
/// Unter dieser Stoerung wird ein Einsatz billiger, ganz ohne Stoerung kostet er nichts. Das gilt
/// nur bis so viele dB unter dem Pegel der Stimme, sonst begaenne jeder leise Rest einen Ton.
const CLEAR: (f32, f32) = (0.15, 4.0);
/// Zuschlag je Oktave, um die ein Kandidat mehr als `REACH` Oktaven unter oder ueber der
/// gewohnten Lage der Stimme liegt. Die Lage bildet sich ueber `HABIT` Auswertungen. Nach oben
/// ist mehr als eine Oktave frei, sonst hielte sich eine zu tief begonnene Lage selbst.
const STRANGE: f32 = 0.3;
const REACH: (f32, f32) = (0.7, 1.4);
const HABIT: f32 = 1_000.0;
/// Kosten eines Sprungs nach oben und unten, fuer einen jungen und einen gehaltenen Ton.
const JUMP_UP: (f32, f32) = (0.3, 0.8);
const JUMP_DOWN: (f32, f32) = (0.3, 3.0);
/// So viele Auswertungen, bis ein Ton als gehalten gilt.
const HELD: f32 = 50.0;
/// Knarren halbiert scheinbar die Tonhoehe. Ein gehaltener Ton darf dann so viel mehr Stoerung
/// haben als seine doppelte Periode, fuer so viele Auswertungen.
const CREAK: (f32, f32) = (0.0, 200.0);
/// Groesster stetiger Schritt je Auswertung in Oktaven.
const SLIDE: f32 = 0.06;
/// Vielfache der Periode verfeinern die Messung, solange sie so gut passen.
const FINE: f32 = 0.15;
/// Groesste Aenderung des Abstands zwischen Grundton und Energie je Marke (1 Cent). Bis zu
/// diesem Winkel sitzt ein Stueck gut genug, dann aendert sich nichts.
const LEAD_STEP: f64 = 0.003;
const LEAD_FREE: f64 = 0.4;
/// So viele Auswertungen bestimmen, wohin die Periode laeuft, und so viel davon gilt.
const RECENT: usize = 8;
const TREND: f32 = 0.5;
/// So schnell lernt die Erkennung ungleicher Perioden je Marke.
const UNEVEN: f64 = 0.15;

/// Platz fuer Summen der Leistung.
const POWERS: usize = 1_024;
/// Leistung bei -60 dBFS, darunter gilt alles als Stille.
const SILENCE: f32 = 1.0e-6;
/// Groesster Eingangswert der Erkennung, haelt Quadrate endlich.
const MAX_INPUT: f32 = 100.0;

/// Ringpuffer, der jeden Wert zweimal haelt. So ist jedes Fenster am Stueck lesbar.
pub struct Line {
    buf: Vec<f32>,
    mask: usize,
}

impl Line {
    /// Platz fuer mindestens `len` Werte.
    pub fn new(len: usize) -> Self {
        let size = len.next_power_of_two();
        Self {
            buf: prefaulted_line(2 * size),
            mask: size - 1,
        }
    }

    pub fn len(&self) -> usize {
        self.mask + 1
    }

    pub fn clear(&mut self) {
        self.buf.fill(0.0);
    }

    pub fn put(&mut self, at: u64, value: f32) {
        let i = at as usize & self.mask;
        self.buf[i] = value;
        self.buf[i + self.mask + 1] = value;
    }

    pub fn get(&self, at: u64) -> f32 {
        self.buf[at as usize & self.mask]
    }

    /// `len` Werte ab `first`, hoechstens die Laenge der Leitung.
    pub fn window(&self, first: u64, len: usize) -> &[f32] {
        let start = first as usize & self.mask;
        &self.buf[start..start + len.min(self.len())]
    }

    /// Wert an der gebrochenen Stelle `whole` plus Anteil, der in `kernel` steckt.
    pub fn read(&self, whole: u64, kernel: &[f32; TAPS]) -> f32 {
        let first = whole.wrapping_sub(TAPS as u64 / 2 - 1);
        self.window(first, TAPS)
            .iter()
            .zip(kernel)
            .map(|(x, k)| x * k)
            .sum()
    }
}

/// Stufen je Oktave fuer schnelleres Lesen.
const SPEEDS: usize = 6;

/// Tabellen eines gefensterten Sinc fuer gebrochenes Lesen. Jede weitere ist fuer eine hoehere
/// Lesegeschwindigkeit und laesst nur durch, was danach noch unter die halbe Abtastrate passt.
pub struct Sinc(Vec<[f32; TAPS]>);

impl Sinc {
    pub fn new() -> Self {
        let half = TAPS as f64 / 2.0;
        let table = (0..(SPEEDS + 1) * (PHASES + 1))
            .map(|p| {
                let speed = (-((p / (PHASES + 1)) as f64) / SPEEDS as f64).exp2();
                let frac = (p % (PHASES + 1)) as f64 / PHASES as f64;
                let row: [f64; TAPS] = std::array::from_fn(|i| {
                    let x = i as f64 - (half - 1.0) - frac;
                    let sinc = if x.abs() < 1e-9 {
                        speed
                    } else {
                        (PI * speed * x).sin() / (PI * x)
                    };
                    // Blackman Fenster.
                    let w = 0.42 + 0.5 * (PI * x / half).cos() + 0.08 * (TAU * x / half).cos();
                    sinc * w.max(0.0)
                });
                // Ohne Schwankung der Lautstaerke von Stelle zu Stelle.
                let sum: f64 = row.iter().sum();
                row.map(|k| (k / sum) as f32)
            })
            .collect();
        Self(table)
    }

    /// Tabelle fuer eine Lesegeschwindigkeit bis 2, bis 1 ist es immer die erste.
    pub fn table(speed: f64) -> usize {
        let step = (speed.max(1.0).log2() * SPEEDS as f64 - 0.01).ceil();
        (step.max(0.0) as usize).min(SPEEDS)
    }

    /// Gewichte fuer den Anteil `frac` von 0 bis 1.
    pub fn kernel(&self, frac: f32) -> [f32; TAPS] {
        self.kernel_from(0, frac)
    }

    /// Dasselbe aus der Tabelle `table`.
    pub fn kernel_from(&self, table: usize, frac: f32) -> [f32; TAPS] {
        let at = frac.clamp(0.0, 1.0) * PHASES as f32;
        let i = (at as usize).min(PHASES - 1);
        let t = at - i as f32;
        let i = i + table.min(SPEEDS) * (PHASES + 1);
        let (a, b) = (&self.0[i], &self.0[i + 1]);
        std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
    }
}

/// Setzt das Signal auf etwa 12 kHz herab (linearphasiges Filter).
pub struct Decimator {
    factor: usize,
    fir: Vec<f32>,
    taps: usize,
    line: Line,
    seen: u64,
}

impl Decimator {
    pub fn new(sr: f32, max_sr: f32) -> Self {
        let max = 8 * Self::factor_for(max_sr) + 1;
        let mut d = Self {
            factor: 1,
            fir: prefaulted_line(max),
            taps: 1,
            line: Line::new(max),
            seen: 0,
        };
        d.set_sample_rate(sr);
        d
    }

    fn factor_for(sr: f32) -> usize {
        ((sr / TRACK_HZ).round() as usize).max(1)
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        self.factor = Self::factor_for(sr);
        self.taps = (8 * self.factor + 1).min(self.fir.len());
        let mid = (self.taps - 1) as f64 / 2.0;
        let cutoff = 0.4 / self.factor as f64;
        let mut sum = 0.0;
        for (i, c) in self.fir.iter_mut().take(self.taps).enumerate() {
            let x = i as f64 - mid;
            let sinc = if x == 0.0 {
                2.0 * cutoff
            } else {
                (TAU * cutoff * x).sin() / (PI * x)
            };
            *c = (sinc * (0.5 + 0.5 * (PI * x / (mid + 1.0)).cos())) as f32;
            sum += *c;
        }
        for c in self.fir.iter_mut().take(self.taps) {
            *c /= sum;
        }
        self.reset();
    }

    pub fn reset(&mut self) {
        self.line.clear();
        self.seen = 0;
    }

    pub fn factor(&self) -> usize {
        self.factor
    }

    /// Ein Eingangswert, jeder `factor`-te ergibt einen herabgesetzten.
    pub fn push(&mut self, x: f32) -> Option<f32> {
        self.line.put(self.seen, x);
        self.seen += 1;
        if !self.seen.is_multiple_of(self.factor as u64) {
            return None;
        }
        let first = self.seen.wrapping_sub(self.taps as u64);
        let window = self.line.window(first, self.taps);
        Some(window.iter().zip(&self.fir).map(|(x, c)| x * c).sum())
    }

    /// Eingangszeit des herabgesetzten Werts `index`, beide ab 0 gezaehlt.
    pub fn time_of(&self, index: f64) -> f64 {
        (index + 1.0) * self.factor as f64 - 1.0 - (self.taps - 1) as f64 / 2.0
    }

    /// Umkehrung von [`Decimator::time_of`].
    pub fn index_of(&self, time: f64) -> f64 {
        (time + 1.0 + (self.taps - 1) as f64 / 2.0) / self.factor as f64 - 1.0
    }
}

/// Verfolgt die Grundperiode einer einstimmigen Quelle.
pub struct Tracker {
    dec: Decimator,
    line: Line,
    count: u64,
    /// Teilsummen der Differenzfunktion, Index 0 ist die laengste Periode.
    sums: [[f32; LAGS]; BLOCKS],
    block: usize,
    fill: usize,
    /// Laufende Summe der Leistung nach jedem Sample.
    power: [f64; POWERS],
    /// Stoerung je Periode von 0 (periodisch) bis 2.
    noise: [f32; LAGS + 1],
    paths: [Path; PATHS],
    /// Kosten des Pfads, der gerade keinen Ton hat.
    silent: f32,
    /// Mitte der Stimmlage als Logarithmus der Periode und die Zahl der Auswertungen dahinter.
    habit: (f32, f32),
    /// Lautester Pegel der letzten Zeit in dB.
    loud: f32,
    rate: f32,
    lags: (usize, usize),
    period: Option<f32>,
    /// Letzte Perioden als Logarithmus und wie viele davon zum laufenden Ton gehoeren.
    recent: [f32; RECENT],
    known: usize,
    /// Wie sehr sich Abweichungen umkehren, ihre Groesse und die letzte, in Perioden.
    uneven: (f64, f64, f64),
    /// Lage der Energie gegen die Phase des Grundtons, langsam geglaettet.
    lead: (f64, f64),
    /// Benutzter Abstand als Winkel, folgt `lead` nur langsam. `None` am Beginn eines Tons.
    held: Option<f64>,
}

/// Ein Kandidat mit den Kosten des besten Wegs dorthin.
#[derive(Clone, Copy)]
struct Path {
    lag: f32,
    cost: f32,
    /// Auswertungen, seit der Weg ohne Sprung laeuft.
    age: f32,
    /// Auswertungen, fuer die ihm Knarren nachgesehen wurde.
    creak: f32,
}

const NO_PATH: Path = Path {
    lag: 1.0,
    cost: f32::MAX,
    age: 0.0,
    creak: 0.0,
};

/// Addiert `x` mal den konjugierten Zeiger.
fn project(sum: &mut (f64, f64), x: f64, (sin, cos): (f64, f64)) {
    sum.0 += x * cos;
    sum.1 -= x * sin;
}

/// Scheitel einer Parabel durch drei Werte, von -0.5 bis 0.5.
pub fn vertex(a: f32, b: f32, c: f32) -> f32 {
    let curve = a - 2.0 * b + c;
    if curve > 0.0 {
        (0.5 * (a - c) / curve).clamp(-0.5, 0.5)
    } else {
        0.0
    }
}

impl Tracker {
    pub fn new(sr: f32, max_sr: f32) -> Self {
        let mut t = Self {
            dec: Decimator::new(sr, max_sr),
            line: Line::new(2 * LAGS),
            count: 0,
            sums: [[0.0; LAGS]; BLOCKS],
            block: 0,
            fill: 0,
            power: [0.0; POWERS],
            noise: [1.0; LAGS + 1],
            paths: [NO_PATH; PATHS],
            silent: 0.0,
            habit: (0.0, 0.0),
            loud: -60.0,
            rate: TRACK_HZ,
            lags: (1, LAGS),
            period: None,
            recent: [0.0; RECENT],
            known: 0,
            uneven: (0.0, 0.0, 0.0),
            lead: (0.0, 0.0),
            held: None,
        };
        t.set_sample_rate(sr);
        t
    }

    pub fn set_sample_rate(&mut self, sr: f32) {
        self.dec.set_sample_rate(sr);
        self.rate = sr / self.dec.factor() as f32;
        self.set_range(MIN_HZ, 1_000.0);
        self.reset();
    }

    /// Bereich der Tonhoehe in Hz.
    pub fn set_range(&mut self, low: f32, high: f32) {
        let longest = (self.rate / low.max(MIN_HZ)).ceil() as usize + 2;
        let longest = longest.clamp(8, LAGS - 1);
        self.lags = (((self.rate / high) as usize).clamp(2, longest - 4), longest);
    }

    pub fn reset(&mut self) {
        self.dec.reset();
        self.line.clear();
        self.count = 0;
        self.sums = [[0.0; LAGS]; BLOCKS];
        self.power = [0.0; POWERS];
        self.noise = [1.0; LAGS + 1];
        self.paths = [NO_PATH; PATHS];
        (self.silent, self.loud) = (0.0, -60.0);
        self.habit = (0.0, 0.0);
        (self.block, self.fill) = (0, 0);
        (self.period, self.known) = (None, 0);
        self.uneven = (0.0, 0.0, 0.0);
        (self.lead, self.held) = ((0.0, 0.0), None);
    }

    /// Dauer zwischen zwei Auswertungen in Sekunden.
    pub fn hop_secs(&self) -> f32 {
        BLOCK as f32 / self.rate
    }

    /// Periode in Samples des Eingangs, `None` bei stimmlosen Lauten und Stille.
    pub fn period(&self) -> Option<f32> {
        self.period.map(|p| p * self.dec.factor() as f32)
    }

    /// Ein Eingangswert. `true`, wenn eine neue Auswertung vorliegt.
    pub fn push(&mut self, x: f32) -> bool {
        let Some(x) = self.dec.push(x.clamp(-MAX_INPUT, MAX_INPUT)) else {
            return false;
        };
        self.line.put(self.count, x);
        let past = self.line.window(self.count.wrapping_sub(LAGS as u64), LAGS);
        for (sum, y) in self.sums[self.block].iter_mut().zip(past) {
            *sum += (x - y) * (x - y);
        }
        let before = self.power[(self.count as usize + POWERS - 1) % POWERS];
        self.power[self.count as usize % POWERS] = before + f64::from(x * x);
        self.count += 1;
        self.fill += 1;
        if self.fill < BLOCK {
            return false;
        }
        self.fill = 0;
        self.evaluate();
        self.block = (self.block + 1) % BLOCKS;
        self.sums[self.block] = [0.0; LAGS];
        true
    }

    /// Leistung der `len` Werte, die `back` Werte vor dem neuesten enden.
    fn energy(&self, back: usize, len: usize) -> f32 {
        let at = |back: usize| self.power[(self.count as usize + 2 * POWERS - 1 - back) % POWERS];
        (at(back) - at(back + len)).max(0.0) as f32
    }

    /// Blocks im Fenster einer Periode, mindestens so lang wie sie selbst.
    fn blocks(lag: usize) -> usize {
        lag.div_ceil(BLOCK).clamp(SHORTEST, BLOCKS)
    }

    fn evaluate(&mut self) {
        self.compare();
        let (low, high) = self.lags;
        let mean = self.energy(0, 4 * BLOCK) / (4 * BLOCK) as f32;
        let level = 10.0 * mean.max(1.0e-12).log10();
        self.loud = level.max(self.loud - FORGET * self.hop_secs()).max(-60.0);
        let faint = ((level - self.loud - FAINT.0) / (FAINT.1 - FAINT.0)).clamp(0.0, 1.0);
        let unvoiced = UNVOICED.0 + (UNVOICED.1 - UNVOICED.0) * faint;
        let mut found = [NO_PATH; PATHS];
        let lowest = (low as f32).log2();
        if mean >= SILENCE {
            for lag in low..=high {
                let (a, b, c) = (self.noise[lag - 1], self.noise[lag], self.noise[lag + 1]);
                if b >= WORST || b > a || b > c {
                    continue;
                }
                let away = vertex(a, b, c);
                // Hoehe des Scheitels, bei kurzen Perioden liegt er oft zwischen zwei Werten.
                let deep = (b - 0.25 * (a - c) * away).max(0.0);
                let height = (lag as f32).log2();
                let off = height - self.habit.0;
                let strange = (off - REACH.0).max(-off - REACH.1).max(0.0);
                let known = (4.0 * self.habit.1 / HABIT).min(1.0);
                let cost = deep + DEEPER * (height - lowest - MIDDLE) + STRANGE * known * strange;
                // Der schlechteste Platz macht einem besseren Kandidaten Platz.
                if let Some(slot) = found.iter_mut().max_by(|a, b| a.cost.total_cmp(&b.cost))
                    && cost < slot.cost
                {
                    *slot = Path {
                        lag: lag as f32 + away,
                        cost,
                        ..NO_PATH
                    };
                }
            }
        }
        let deep = (found.iter())
            .min_by(|a, b| a.cost.total_cmp(&b.cost))
            .filter(|p| p.cost < f32::MAX)
            .map_or(0.0, |p| DEEPER * (p.lag.log2() - lowest - MIDDLE).max(0.0));
        self.carry_on(&mut found);
        let best_tone = self.paths.iter().map(|p| p.cost).fold(f32::MAX, f32::min);
        for path in found.iter_mut().filter(|p| p.cost < f32::MAX) {
            let double = ((2.0 * path.lag).round() as usize).min(LAGS - 1);
            let calm = self.noise[double - 1..=double + 1].iter().copied();
            let spared = (path.cost - calm.fold(f32::MAX, f32::min) - CREAK.0).max(0.0);
            // Ein Einsatz, der sofort sauber passt, braucht weniger Beleg.
            let near = path.lag.round() as usize;
            let rough = (self.noise[near - 1..=near + 1].iter().copied()).fold(f32::MAX, f32::min);
            let loud = level > self.loud - CLEAR.1;
            let clear = if loud {
                1.0 - (rough / CLEAR.0).min(1.0)
            } else {
                0.0
            };
            let begin = TOGGLE.0 * (1.0 - clear);
            let (mut from, mut age, mut creak) = (self.silent + begin, 0.0, 0.0);
            for old in self.paths.iter().filter(|p| p.cost < f32::MAX) {
                let step = (old.lag / path.lag).log2();
                let held = (old.age / HELD).min(1.0);
                let smooth = step.abs() < SLIDE;
                let cost = if smooth {
                    0.5 * step.abs()
                } else {
                    let (young, long) = if step > 0.0 { JUMP_UP } else { JUMP_DOWN };
                    young + (long - young) * held
                };
                // Knarren: jeder zweite Impuls ist schwach, der gehaltene Ton bleibt trotzdem.
                let spare = smooth && old.age > HELD && old.creak < CREAK.1 && spared > 0.0;
                let total = old.cost + cost - if spare { spared } else { 0.0 };
                if total < from {
                    from = total;
                    age = if smooth { old.age + 1.0 } else { 0.0 };
                    creak = match (smooth, spare) {
                        (true, true) => old.creak + 1.0,
                        (true, false) => (old.creak - 1.0).max(0.0),
                        _ => 0.0,
                    };
                }
            }
            path.cost += from;
            (path.age, path.creak) = (age, creak);
        }
        // Der Zuschlag fuer tiefe Toene soll nur zwischen Kandidaten entscheiden.
        let silent = self.silent.min(best_tone + TOGGLE.1) + unvoiced + deep;
        // Kosten bleiben klein, nur ihr Abstand zaehlt.
        let least = found.iter().map(|p| p.cost).fold(silent, f32::min);
        self.silent = silent - least;
        for path in found.iter_mut().filter(|p| p.cost < f32::MAX) {
            path.cost -= least;
        }
        self.paths = found;
        let was = self.period.take();
        if self.silent > 0.0 {
            let best = found.iter().find(|p| p.cost <= 0.0);
            if let Some(path) = best.filter(|p| p.age > 0.5 * HELD) {
                self.habit.1 = (self.habit.1 + 1.0).min(HABIT);
                self.habit.0 += (path.lag.log2() - self.habit.0) / self.habit.1;
            }
            let best = best.map(|p| p.lag);
            self.period = best.map(|lag| self.refine((lag.round() as usize).clamp(low, high)));
        }
        self.remember();
        if was.is_none() {
            self.uneven = (0.0, 0.0, 0.0);
            (self.lead, self.held) = ((0.0, 0.0), None);
        }
    }

    /// Merkt sich die Periode fuer den Blick voraus. Nach einem Sprung beginnt das neu.
    fn remember(&mut self) {
        let Some(period) = self.period else {
            self.known = 0;
            return;
        };
        let height = period.log2();
        if self.known > 0 && (height - self.recent[RECENT - 1]).abs() > SLIDE {
            self.known = 0;
        }
        self.recent.rotate_left(1);
        self.recent[RECENT - 1] = height;
        self.known = (self.known + 1).min(RECENT);
    }

    /// Aenderung der Periode in Oktaven je herabgesetztem Sample, eine Gerade durch die letzten
    /// Werte.
    fn slope(&self) -> f64 {
        if self.known < RECENT {
            return 0.0;
        }
        let mid = (RECENT - 1) as f32 / 2.0;
        let (mut sum, mut norm) = (0.0, 0.0);
        for (i, h) in self.recent.iter().enumerate() {
            let x = i as f32 - mid;
            sum += x * h;
            norm += x * x;
        }
        f64::from(TREND * sum / (norm * BLOCK as f32))
    }

    /// Ein gehaltener Ton bleibt Kandidat, auch wenn seine Senke kurz verschwindet.
    fn carry_on(&self, found: &mut [Path; PATHS]) {
        let Some(old) = self.paths.iter().find(|p| p.cost <= 0.0 && p.age > HELD) else {
            return;
        };
        if self.silent <= 0.0
            || (found.iter()).any(|p| p.cost < f32::MAX && (p.lag / old.lag).log2().abs() < SLIDE)
        {
            return;
        }
        let near = (old.lag as usize).clamp(2, LAGS - 2);
        let best = (near - 1..=near + 2).min_by(|&a, &b| self.noise[a].total_cmp(&self.noise[b]));
        // Liegt die Stelle am Hang einer echten Senke nebenan, geht der Ton stetig dorthin. Sonst
        // bliebe er fast ohne Kosten daneben stehen.
        let slope = |p: &&Path| {
            let to = (p.lag.round() as usize).min(LAGS);
            let path = &self.noise[near.min(to)..=near.max(to)];
            p.cost < f32::MAX
                && (p.lag / old.lag).log2().abs() < 2.0 * SLIDE
                && path.windows(2).all(|w| (w[0] < w[1]) == (to < near))
        };
        let beside = found.iter().find(slope).map(|p| p.lag);
        if let (Some(slot), Some(lag)) = (
            found.iter_mut().max_by(|a, b| a.cost.total_cmp(&b.cost)),
            best,
        ) {
            let to = beside.unwrap_or(old.lag);
            let most = (0.9 * SLIDE).exp2();
            *slot = Path {
                lag: to.clamp(old.lag / most, old.lag * most),
                cost: self.noise[lag].min(WORST),
                ..NO_PATH
            };
        }
    }

    /// Fuellt `noise` aus den Teilsummen.
    fn compare(&mut self) {
        self.noise = [0.0; LAGS + 1];
        for back in 0..BLOCKS {
            let sums = &self.sums[(self.block + BLOCKS - back) % BLOCKS];
            // Kuerzere Perioden brauchen die aelteren Blocks nicht.
            let first = if back < SHORTEST { 1 } else { back * BLOCK + 1 };
            for (n, s) in self.noise[first..]
                .iter_mut()
                .zip(sums[..=LAGS - first].iter().rev())
            {
                *n += s;
            }
        }
        for lag in 1..=LAGS {
            let len = Self::blocks(lag) * BLOCK;
            let both = self.energy(0, len) + self.energy(lag, len);
            self.noise[lag] = if both > 0.0 {
                self.noise[lag] / both
            } else {
                1.0
            };
        }
    }

    /// Genaue Periode: ein Vielfaches davon misst denselben Fehler mehrfach und ist feiner.
    fn refine(&self, lag: usize) -> f32 {
        let at = |l: usize| l as f32 + vertex(self.noise[l - 1], self.noise[l], self.noise[l + 1]);
        let mut period = at(lag);
        for times in [2.0] {
            let centre = (period * times).round() as usize;
            if centre + 3 > self.lags.1.min(LAGS / 2) {
                break;
            }
            let best = (centre - 2..=centre + 2)
                .min_by(|&a, &b| self.noise[a].total_cmp(&self.noise[b]))
                .unwrap_or(centre);
            if self.noise[best] > FINE || best.abs_diff(centre) == 2 {
                break;
            }
            period = at(best) / times;
        }
        period
    }

    /// Naechste Stelle zu `time` (Eingangszeit), an der die Energie einer Periode sitzt.
    ///
    /// Die Phase des Grundtons gibt den Takt, dadurch wandert nichts. Ihr Abstand zur Energie
    /// wird langsam nachgefuehrt. Viele Stimmen haben jede zweite Periode etwas anders. Deshalb
    /// zaehlt immer die Mitte aus zwei Perioden, sonst springen die Marken hin und her und der
    /// Ausgang klingt eine Oktave tiefer mit.
    pub fn mark_near(&mut self, time: f64) -> f64 {
        let Some(period) = self.period.map(f64::from) else {
            return time;
        };
        let half = period.ceil() as u64;
        let newest = self.count.saturating_sub(half + 1);
        let wanted = self.dec.index_of(time);
        // Mit genug Zukunft liegen beide Stellen um das Ziel, sonst ist die spaetere die neueste.
        let late = ((wanted + 0.5 * period).max(0.0) as u64).min(newest);
        let early = late.saturating_sub(period.round() as u64);
        let (Some(late_mark), Some(early_mark)) = (
            self.mark_at(late, period, true),
            self.mark_at(early, period, false),
        ) else {
            return time;
        };
        // Beide auf dieselbe Marke bringen.
        let gap = late_mark - early_mark;
        let gap = gap - (gap / period).round() * period;
        let share = self.share(gap / period, wanted + 0.5 * period > newest as f64);
        let centre = late as f64 - share * (late - early) as f64;
        let mark = self.dec.time_of(late_mark - share * gap);
        // Voraus gilt die Periode, die in der Mitte des Wegs zu erwarten ist. Gemessen ist sie in
        // der Mitte ihres Fensters.
        let ahead = wanted - centre;
        let seen = 0.5 * (period + (Self::blocks(half as usize) * BLOCK) as f64);
        let away = 0.5 * ahead - (self.count as f64 - 1.0 - centre) + seen;
        let drift = if ahead > period {
            self.slope() * away
        } else {
            0.0
        };
        let step = period * drift.clamp(-0.05, 0.05).exp2() * self.dec.factor() as f64;
        mark + ((time - mark) / step).round() * step
    }

    /// Gewicht der frueheren Marke. Ohne Zukunft kostet sie Genauigkeit, wenn die Stimme sich
    /// bewegt, und zaehlt nur, solange sich die Abweichungen von Marke zu Marke umkehren.
    fn share(&mut self, gap: f64, pressed: bool) -> f64 {
        let (turned, size, last) = &mut self.uneven;
        *turned += (-gap * *last - *turned) * UNEVEN;
        *size += (gap * gap - *size) * UNEVEN;
        *last = gap;
        if !pressed {
            return 0.5;
        }
        let part = *turned / size.max(1.0e-12);
        0.5 * ((part - 0.2) / 0.4).clamp(0.0, 1.0)
    }

    /// Marke bei `centre` aus einem Fenster von zwei Perioden, in herabgesetzten Samples. `learn`
    /// fuehrt den Abstand zur Energie nach.
    fn mark_at(&mut self, centre: u64, period: f64, learn: bool) -> Option<f64> {
        let half = period.ceil() as u64;
        let len = 2 * half as usize + 1;
        let window = self.line.window(centre.wrapping_sub(half), len);
        let (mut tone, mut power, mut energy) = ((0.0, 0.0), (0.0, 0.0), 0.0);
        // Zeiger statt Sinus je Wert.
        let (step_sin, step_cos) = (TAU / period).sin_cos();
        let (mut sin, mut cos) = (-(half as f64) * TAU / period).sin_cos();
        for (i, &x) in window.iter().enumerate() {
            let away = (i as f64 - half as f64).abs() / period;
            if away < 1.0 {
                let w = hann(away);
                let x = f64::from(x);
                project(&mut tone, w * x, (sin, cos));
                project(&mut power, w * x * x, (sin, cos));
                energy += w * x * x;
            }
            (sin, cos) = (
                sin * step_cos + cos * step_sin,
                cos * step_cos - sin * step_sin,
            );
        }
        if energy <= 0.0 {
            return None;
        }
        let strength = tone.0.hypot(tone.1);
        let phase = if strength > 0.05 * (energy * period).sqrt() {
            let held = if learn {
                self.follow_lead(tone, power, strength * energy)
            } else {
                self.held.unwrap_or(0.0)
            };
            tone.1.atan2(tone.0) + held
        } else {
            power.1.atan2(power.0)
        };
        Some(centre as f64 - phase / TAU * period)
    }

    /// Abstand zwischen Grundton und Energie als Winkel.
    fn follow_lead(&mut self, tone: (f64, f64), power: (f64, f64), size: f64) -> f64 {
        // power * konjugiert(tone), gewichtet mit der Deutlichkeit der Huellkurve.
        let scale = 0.1 / size;
        let re = (power.0 * tone.0 + power.1 * tone.1) * scale;
        let im = (power.1 * tone.0 - power.0 * tone.1) * scale;
        // Der kleine feste Anteil haelt den Abstand bei einem reinen Sinus auf 0.
        self.lead.0 = self.lead.0 * 0.95 + re + 0.005;
        self.lead.1 = self.lead.1 * 0.95 + im;
        let goal = self.lead.1.atan2(self.lead.0);
        // Jede Bewegung hier verstimmt den Ausgang, deshalb nur am Einsatz frei.
        let held = self.held.map_or(goal, |held| {
            let away = goal - held;
            let away = away - (away / TAU).round() * TAU;
            let step = LEAD_STEP * ((away.abs() - LEAD_FREE) / LEAD_FREE).clamp(0.0, 1.0);
            held + step.copysign(away)
        });
        self.held = Some(held);
        held
    }
}

/// Hann Flanke: 1 bei 0, 0 bei 1.
pub fn hann(away: f64) -> f64 {
    0.5 + 0.5 * (PI * away.clamp(0.0, 1.0)).cos()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, noise};

    fn track(x: &[f32], sr: f32) -> Option<f32> {
        let mut t = Tracker::new(sr, sr);
        for &v in x {
            t.push(v);
        }
        t.period().map(|p| sr / p)
    }

    fn rich(freq: f32, sr: f32) -> Vec<f32> {
        (0..sr as usize / 4)
            .map(|i| {
                let p = TAU * f64::from(freq) * i as f64 / f64::from(sr);
                (1..8)
                    .map(|k| 0.3 * (p * f64::from(k)).cos() / f64::from(k))
                    .sum::<f64>() as f32
            })
            .collect()
    }

    #[test]
    fn finds_the_pitch_within_a_few_cents_at_every_rate() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for freq in [70.0, 110.0, 196.3, 261.6, 440.0, 880.0] {
                let got = track(&rich(freq, sr), sr).expect("stimmhaft");
                let cents = 1_200.0 * (got / freq).log2();
                assert!(cents.abs() < 4.0, "{sr} {freq}: {cents} Cent");
            }
        }
    }

    /// Der gehaltene alte Ton darf nicht neben dem neuen stehen bleiben.
    #[test]
    fn a_step_after_a_held_tone_arrives_at_the_new_pitch() {
        let mut wrong = Vec::new();
        for from in 45..75 {
            for step in [-2.0, -1.5, -1.2, -1.0, 1.0, 1.2, 1.5, 2.0] {
                for slide in [0.0, 0.01, 0.02, 0.03] {
                    let (mut t, mut turn) = (Tracker::new(SR, SR), 0.0);
                    for i in 0..19_200 {
                        let secs = f64::from(i) / f64::from(SR) - 0.2;
                        let part = if secs < 0.0 {
                            0.0
                        } else {
                            (secs / (slide + 1e-9)).min(1.0)
                        };
                        let semis = f64::from(from) + 0.3 + step * part;
                        turn += TAU * 440.0 * ((semis - 69.0) / 12.0).exp2() / f64::from(SR);
                        let tone = |k: i32| 0.3 * (turn * f64::from(k)).cos() / f64::from(k);
                        t.push((1..8).map(tone).sum::<f64>() as f32);
                    }
                    let period = t.period().expect("stimmhaft");
                    let semis = 69.0 + 12.0 * (SR / period / 440.0).log2();
                    let cents = 100.0 * (semis - from as f32 - 0.3 - step as f32);
                    if cents.abs() > 10.0 {
                        wrong.push((from, step, slide, cents.round()));
                    }
                }
            }
        }
        assert!(wrong.is_empty(), "{} von 960: {wrong:?}", wrong.len());
    }

    #[test]
    fn noise_and_silence_have_no_pitch() {
        assert_eq!(track(&vec![0.0; 9_600], SR), None);
        for seed in 1..20 {
            let hiss: Vec<f32> = noise(9_600, seed).iter().map(|v| v * 0.3).collect();
            assert_eq!(track(&hiss, SR), None, "{seed}");
        }
    }

    #[test]
    fn marks_sit_one_period_apart_on_the_pulse() {
        let mut t = Tracker::new(SR, SR);
        let x = rich(150.0, SR);
        for &v in &x {
            t.push(v);
        }
        // Der Puls (Kosinus Summe) sitzt bei jedem Vielfachen von 320 Samples.
        for back in [900.0, 1_300.0, 1_600.0] {
            let mark = t.mark_near(x.len() as f64 - back);
            let off = (mark / 320.0 - (mark / 320.0).round()) * 320.0;
            assert!(off.abs() < 8.0, "{back}: {off} Samples daneben");
        }
    }

    /// Jede zweite Periode ist etwas anders, wie bei vielen echten Stimmen.
    #[test]
    fn uneven_periods_do_not_shake_the_marks() {
        let hz = 307.0;
        let turn = TAU * hz / f64::from(SR);
        let x: Vec<f32> = (0..14_400)
            .map(|i| {
                let p = turn * i as f64;
                let tone = 0.14 * p.cos() + 0.28 * (2.0 * p).cos() + 0.2 * (3.0 * p).cos();
                (tone + 0.035 * (1.5 * p).sin()) as f32
            })
            .collect();
        let period = f64::from(SR) / hz;
        // Einmal mit Zukunft, einmal am Jetzt.
        for back in [900.0, 0.0] {
            let mut t = Tracker::new(SR, SR);
            let (mut next, mut marks) = (7_200.0, Vec::new());
            for (i, &v) in x.iter().enumerate() {
                t.push(v);
                if i as f64 >= next {
                    marks.push(t.mark_near(next - back));
                    next += period;
                }
            }
            let gaps: Vec<f64> = marks.windows(2).map(|m| m[1] - m[0] - period).collect();
            let shake = gaps[10..].iter().fold(0.0, |m, g| f64::max(m, g.abs()));
            println!("Marken schwanken um {shake:.2} Samples");
            assert!(shake < 1.0, "{shake}");
        }
    }

    #[test]
    fn fractional_reads_hit_a_sine() {
        let sinc = Sinc::new();
        let mut line = Line::new(256);
        let tone = |t: f64| (t * 0.7).sin() as f32;
        for i in 0..256 {
            line.put(i, tone(i as f64));
        }
        for frac in [0.0, 0.123, 0.5, 0.999] {
            let got = line.read(100, &sinc.kernel(frac));
            assert!((got - tone(100.0 + f64::from(frac))).abs() < 2e-3, "{frac}");
        }
    }
}
