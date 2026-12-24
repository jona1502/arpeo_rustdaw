//! Tonhoehe und Formanten getrennt verschieben.
//!
//! Zwei Verfahren im Zeitbereich, zwischen denen in 20 ms uebergeblendet wird:
//!
//! * Eine sicher erkannte einzelne Stimme entsteht aus Koernern von zwei Perioden, die im neuen
//!   Abstand wieder aneinandergesetzt werden (PSOLA). Das Korn wird mit dem Tempo des Reglers
//!   "Formant" gelesen, die Huellkurve des Spektrums bleibt also stehen oder wandert nur mit ihm.
//!   Ein Korn beginnt zu klingen, bevor sein Ende angekommen ist, das haelt die Latenz klein.
//! * Alles andere (Akkorde, Sinus, Schlagzeug, Rauschen) liest ein Lesekopf mit dem neuen Tempo aus
//!   einer Leitung. Kommt er dem Rand zu nahe, springt er. Gesprungen wird dorthin, wo das Signal
//!   dem alten am aehnlichsten ist, bei Toenen also um ganze Perioden, bei Akkorden um eine Zeit,
//!   nach der alle Toene fast wieder gleich stehen. Die Klangfarbe wandert dabei mit, "Formant"
//!   wirkt dort nicht.
//!
//! Als Stimme gilt nur ein Grundton, zu dem jeder der ersten sechs Teiltoene da ist.
//!
//! Latenz: 3,5 ms, so weit liegt das unverschobene Signal zurueck. Das verschobene Signal kann nicht
//! fest an einer Stelle liegen, denn es laeuft schneller oder langsamer als das Original. Bei einer
//! Stimme pendelt es um eine halbe Periode um seinen Platz, unter 130 Hz im Mittel eine halbe
//! Periode hinter dem Eingang. Bei Akkorden liegt der Lesekopf zwischen 1 und rund 40 ms zurueck.
//! Ein deutlicher Anschlag holt ihn sofort auf die gemeldete Latenz zurueck und klingt die ersten
//! 10 ms unverschoben, damit er nicht doppelt kommt.
//!
//! Grenze: Bei dichten Akkorden passt kein Sprung fuer alle Toene genau. Drei Toene einer Orgel
//! bleiben sauber, ein obertonreicher Vierklang (Saegezahn) klingt rauer als mit einem Verfahren,
//! das 80 ms warten darf. Einzelne Akkordtoene liegen bis 7 Cent neben der gleichstufigen Stimmung,
//! denn die Spruenge ziehen sie zur reinen Stimmung.
//!
//! Stehen Halbtoene, Cent und Formant auf 0, kommt das verzoegerte Original bitgenau heraus. Beim
//! Erreichen dieser Stellung wandert der Lesekopf zuerst auf das Original zu, hoechstens 17 Cent
//! daneben und unter einer halben Sekunde lang, dann wird ueberblendet.
//!
//! Beide Kanaele lesen an denselben Stellen, das Stereobild bleibt. Alle Puffer entstehen im
//! Konstruktor, `process` allokiert, sperrt und paniert nicht.

use super::tuner::track::{Decimator, Line, Tracker, vertex};
use super::{Param, RackEffect, Unit};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use crate::smooth::{Smoothed, coef};
use std::f64::consts::{PI, TAU};

/// Regler des Effekts.
pub const PARAMS: [Param; 4] = [
    Param::linear("Halbtöne", (-12.0, 12.0), 0.0, Unit::None),
    Param::linear("Cent", (-100.0, 100.0), 0.0, Unit::None),
    Param::linear("Formant", (-12.0, 12.0), 0.0, Unit::None),
    Param::percent("Mix", 1.0),
];

const MIN_SR: f32 = 8_000.0;
const MAX_SR: f32 = 768_000.0;
/// Groesster Betrag eines Eingangswerts.
const MAX_INPUT: f32 = 1.0e4;
/// Gemeldete Latenz in Sekunden.
const LATENCY_SECS: f64 = 0.003_5;
/// Laengster Sprung des Lesekopfs und Fenster, in dem die Aehnlichkeit gemessen wird.
const JUMP_SECS: f64 = 0.032;
const MATCH_SECS: f64 = 0.024;
/// Ueberblendung bei einem Sprung und bei einem Anschlag.
const SPLICE_SECS: f64 = 0.010;
const SNAP_SECS: f64 = 0.001;
/// So lange klingt ein Anschlag unverschoben.
const HOLD_SECS: f64 = 0.010;
/// Blende zwischen den Verfahren und zum Original.
const FADE_SECS: f32 = 0.02;
/// Groesste Abweichung des Tempos, mit der der Lesekopf auf das Original zuwandert.
const DRIFT: f64 = 0.01;
/// Anstieg der Leistung, ab dem ein Anschlag gilt.
const ONSET: f32 = 6.0;
/// So viele Teiltoene ab dem Grundton muessen da sein, damit ein Klang als Stimme gilt.
const DENSE: usize = 6;
/// Ab diesem Anteil am staerkeren Nachbarn (-40 dB) gilt ein Teilton als vorhanden.
const GAP: f64 = 1.0e-4;
/// Gleichzeitig klingende Koerner, eine Oktave hoch mit tiefsten Formanten braucht neun.
const GRAINS: usize = 12;
/// Platz fuer das herabgesetzte Signal (rund 12 kHz) von Suche und Erkennung.
const SLOW_LEN: usize = 4_096;

/// Gebrochenes Lesen mit gefenstertem Sinc. Schnelleres Lesen braucht eine tiefere Grenze, sonst
/// spiegeln sich die Hoehen.
struct Reader {
    /// Je Tempo `STEPS` eine Tabelle aus `PHASES + 1` Filtern.
    tables: Vec<[f32; Reader::TAPS]>,
}

impl Reader {
    const TAPS: usize = 32;
    const PHASES: usize = 128;
    const STEPS: usize = 14;
    /// Bis zu diesem Tempo in Halbtoenen reichen die Tabellen.
    const TOP: f32 = 13.0;

    fn new() -> Self {
        let half = Self::TAPS as f64 / 2.0;
        let mut tables = Vec::with_capacity(Self::STEPS * (Self::PHASES + 1));
        for step in 0..Self::STEPS {
            let cut = (-(step as f64) / 12.0).exp2();
            for p in 0..=Self::PHASES {
                let frac = p as f64 / Self::PHASES as f64;
                let mut taps: [f64; Self::TAPS] = std::array::from_fn(|i| {
                    let x = i as f64 - (half - 1.0) - frac;
                    let sinc = if x.abs() < 1e-9 {
                        cut
                    } else {
                        (PI * cut * x).sin() / (PI * x)
                    };
                    let w = 0.42 + 0.5 * (PI * x / half).cos() + 0.08 * (TAU * x / half).cos();
                    sinc * w.max(0.0)
                });
                let sum: f64 = taps.iter().sum();
                taps.iter_mut().for_each(|t| *t /= sum);
                tables.push(taps.map(|t| t as f32));
            }
        }
        Self { tables }
    }

    /// Gewichte fuer die Stelle `frac` von 0 bis 1 nach einem Sample beim Tempo `rate`.
    fn kernel(&self, frac: f32, rate: f32) -> [f32; Self::TAPS] {
        let step = (12.0 * rate.max(1.0).log2()).clamp(0.0, Self::TOP);
        let at = frac.clamp(0.0, 1.0) * Self::PHASES as f32;
        let i = (at as usize).min(Self::PHASES - 1);
        let t = at - i as f32;
        let row = |s: usize| {
            let first = s.min(Self::STEPS - 1) * (Self::PHASES + 1) + i;
            (&self.tables[first], &self.tables[first + 1])
        };
        let (a, b) = row(step as usize);
        let low: [f32; Self::TAPS] = std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t);
        let u = step.fract();
        if u == 0.0 {
            return low;
        }
        let (a, b) = row(step as usize + 1);
        std::array::from_fn(|k| low[k] + (a[k] + (b[k] - a[k]) * t - low[k]) * u)
    }
}

fn read(line: &Line, whole: u64, kernel: &[f32; Reader::TAPS]) -> f32 {
    let first = whole.wrapping_sub(Reader::TAPS as u64 / 2 - 1);
    let window = line.window(first, Reader::TAPS).as_chunks::<8>().0;
    let mut acc = [0.0f32; 8];
    for (x, k) in window.iter().zip(kernel.as_chunks::<8>().0) {
        for ((a, x), k) in acc.iter_mut().zip(x).zip(k) {
            *a += x * k;
        }
    }
    acc.iter().sum()
}

/// Stelle im Eingang als ganze Zahl und Anteil. Vor dem Anfang liegt Stille.
fn split(at: f64) -> (u64, f32) {
    let whole = at.floor();
    (whole as i64 as u64, (at - whole) as f32)
}

/// Ein Korn: zwei Perioden um die Marke `from`, die bei `to` am Ausgang klingt.
#[derive(Clone, Copy, Default)]
struct Grain {
    from: f64,
    to: f64,
    /// Lesetempo und Periode des Eingangs, beim Start festgehalten.
    rate: f64,
    period: f64,
    gain: f32,
    on: bool,
}

/// Ein Lesekopf, `at` ist die Stelle im Eingang.
#[derive(Clone, Copy, Default)]
struct Head {
    at: f64,
}

/// Laufende Ueberblendung vom alten zum neuen Kopf.
#[derive(Clone, Copy)]
struct Splice {
    old: Head,
    done: f64,
    len: f64,
    /// Aehnlichkeit beider Stellen von 0 bis 1, haelt den Pegel in der Mitte.
    alike: f32,
}

/// Tonhoehe und Formanten getrennt verschieben.
pub struct PitchShifter {
    sr: f32,
    values: [f32; PARAMS.len()],
    mix: Smoothed,
    mix_coef: f32,
    pitch: Smoothed,
    formant: Smoothed,
    /// Tempo der Tonhoehe und der Formanten, alle `control` Samples neu.
    ratio: f64,
    colour: f64,
    control: u64,
    glide: f32,
    primed: bool,
    now: u64,
    latency: usize,
    input: [Line; 2],
    reader: Reader,
    tracker: Tracker,
    /// Herabgesetztes Signal fuer Suche und Erkennung.
    dec: Decimator,
    slow: Line,
    slow_count: u64,
    /// Unaehnlichkeit je Sprungweite der letzten Suche.
    scores: Vec<f32>,
    head: Head,
    splice: Option<Splice>,
    /// Naechste Suche beim Lesen mit kleinerem Tempo: Lage der Schwelle.
    patience: usize,
    /// Stelle des letzten Anschlags und Samples, die er noch unverschoben klingt.
    onset: f64,
    hold: u64,
    /// Leistung im laufenden Stueck und in den Stuecken davor.
    burst: f32,
    burst_fill: u64,
    burst_len: u64,
    bursts: [f32; 24],
    grains: [Grain; GRAINS],
    /// Naechste Marke am Ausgang.
    next_mark: f64,
    period: Option<f64>,
    held: f64,
    checks: u32,
    /// Pruefungen in Folge, die fuer und gegen eine Stimme sprechen.
    votes: (u32, u32),
    voiced: bool,
    /// Anteil der Koerner, 0 ist nur der Lesekopf.
    trust: f32,
    /// Anteil des gerechneten Signals, 0 ist das verzoegerte Original.
    active: f32,
    fade: f32,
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
        let room = (0.080 * f64::from(MAX_SR)) as usize;
        let mut fx = Self {
            sr,
            values: PARAMS.map(|p| p.default),
            mix: Smoothed::new(1.0),
            mix_coef: 1.0,
            pitch: Smoothed::new(0.0),
            formant: Smoothed::new(0.0),
            ratio: 1.0,
            colour: 1.0,
            control: 32,
            glide: 1.0,
            primed: false,
            now: 0,
            latency: 0,
            input: [Line::new(room), Line::new(room)],
            reader: Reader::new(),
            tracker: Tracker::new(sr, MAX_SR),
            dec: Decimator::new(sr, MAX_SR),
            slow: Line::new(SLOW_LEN),
            slow_count: 0,
            scores: prefaulted_line(SLOW_LEN / 4),
            head: Head::default(),
            splice: None,
            patience: 0,
            onset: f64::MIN,
            hold: 0,
            burst: 0.0,
            burst_fill: 0,
            burst_len: 1,
            bursts: [0.0; 24],
            grains: [Grain::default(); GRAINS],
            next_mark: 0.0,
            period: None,
            held: 1.0,
            checks: 0,
            votes: (0, 0),
            voiced: false,
            trust: 0.0,
            active: 0.0,
            fade: 1.0,
        };
        fx.set_sample_rate(sr);
        fx
    }

    /// Alle Regler der Tonhoehe und der Formanten stehen auf 0.
    fn is_neutral(&self) -> bool {
        self.values[0] * 100.0 + self.values[1] == 0.0 && self.values[2] == 0.0
    }

    /// Samples zu einer Dauer.
    fn samples(&self, secs: f64) -> f64 {
        secs * f64::from(self.sr)
    }

    /// So nah am neuesten Sample darf gelesen werden.
    fn margin(&self) -> f64 {
        Reader::TAPS as f64 / 2.0 + 1.0
    }

    /// Dauer der Ueberblendung bei einem Sprung.
    fn splice_len(&self, ratio: f64) -> f64 {
        // Eine Oktave hoeher verbraucht die Blende ihre ganze Laenge an Vorrat.
        self.samples(SPLICE_SECS) / (1.0 + 0.5 * (ratio - 1.0).abs())
    }

    // --- Lesekopf ---

    /// Sucht den Sprung von `low` bis `high` Samples, nach dem das Signal dem an `at` am meisten
    /// gleicht. Vorwaerts springt der Kopf zum Neueren. Liefert Weite und Unaehnlichkeit.
    fn best_jump(&mut self, at: f64, low: f64, high: f64, forward: bool) -> (f64, f32) {
        let factor = self.dec.factor() as f64;
        let newest = self.slow_count.saturating_sub(1) as f64;
        let here = self.dec.index_of(at);
        let reach = high / factor;
        // Verglichen wird, was beide Stellen schon kennen.
        let end = if forward {
            (here + (newest - here - reach).max(0.0)).min(newest)
        } else {
            newest.min(here + 0.5 * MATCH_SECS * f64::from(self.sr) / factor)
        };
        let len = ((MATCH_SECS * f64::from(self.sr) / factor) as usize).clamp(16, SLOW_LEN / 4);
        let end = end.floor().max(0.0) as u64 + 1;
        let first = end.wrapping_sub(len as u64);
        let (from, to) = (
            (low / factor).ceil() as usize,
            (reach.floor() as usize).max(1),
        );
        let to = to.min(self.scores.len()).max(from + 1);
        let place = |jump: usize| {
            if forward {
                first.wrapping_add(jump as u64)
            } else {
                first.wrapping_sub(jump as u64)
            }
        };
        let own = self.slow.window(first, len);
        let energy: f32 = own.iter().map(|v| v * v).sum::<f32>() + 1e-12;
        let mut best = (from, f32::MAX);
        let mut best_cost = f32::MAX;
        for jump in from..to {
            let score = difference(own, self.slow.window(place(jump), len), energy);
            self.scores[jump] = score;
            // Kurze Spruenge halten den Kopf nahe am Eingang.
            let cost = score + 0.06 * (jump as f64 * factor / self.samples(JUMP_SECS)) as f32;
            if cost < best_cost {
                (best, best_cost) = ((jump, score), cost);
            }
        }
        let (jump, score) = best;
        let part = if jump > from && jump + 1 < to {
            vertex(
                self.scores[jump - 1],
                self.scores[jump],
                self.scores[jump + 1],
            )
        } else {
            0.0
        };
        let rough = (jump as f64 + f64::from(part)) * factor;
        (self.refine_jump(at, rough, forward).clamp(low, high), score)
    }

    /// Genaue Weite mit der vollen Abtastrate.
    fn refine_jump(&self, at: f64, rough: f64, forward: bool) -> f64 {
        const WIDTH: usize = 3;
        let len = self.samples(0.5 * MATCH_SECS) as usize;
        let base = rough.round();
        let newest = self.now as f64;
        let ahead = if forward {
            base + WIDTH as f64 + 1.0
        } else {
            0.0
        };
        let end = (newest - ahead).min(at + 0.5 * len as f64);
        let first = split(end - len as f64).0;
        let line = &self.input[0];
        let own = line.window(first, len);
        let energy: f32 = own.iter().map(|v| v * v).sum::<f32>() + 1e-12;
        let scores: [f32; 2 * WIDTH + 1] = std::array::from_fn(|i| {
            let jump = base as i64 + i as i64 - WIDTH as i64;
            let place = first.wrapping_add_signed(if forward { jump } else { -jump });
            difference(own, line.window(place, len), energy)
        });
        let best = (1..2 * WIDTH)
            .min_by(|&a, &b| scores[a].total_cmp(&scores[b]))
            .unwrap_or(WIDTH);
        base + best as f64 - WIDTH as f64
            + f64::from(vertex(scores[best - 1], scores[best], scores[best + 1]))
    }

    fn jump_to(&mut self, at: f64, len: f64, alike: f32) {
        self.splice = Some(Splice {
            old: self.head,
            done: 0.0,
            len: len.max(1.0),
            alike,
        });
        self.head.at = at;
    }

    /// Prueft, ob der Kopf springen muss.
    fn steer(&mut self, ratio: f64) {
        if self.splice.is_some() {
            return;
        }
        let now = self.now as f64;
        let lag = now - self.head.at;
        let len = self.splice_len(ratio);
        let margin = self.margin();
        let longest = self.samples(JUMP_SECS);
        if ratio > 1.0 {
            if lag > margin + (ratio - 1.0) * len + 1.0 {
                return;
            }
            // Waehrend der Blende verbraucht auch der neue Kopf Vorrat.
            let low = (ratio - 1.0) * len + self.samples(0.001);
            // Nicht vor den letzten Anschlag, sonst klingt er zweimal.
            let since = self.head.at - self.onset;
            let high = if since > low {
                since.min(longest)
            } else {
                longest
            };
            let (jump, score) = self.best_jump(self.head.at, low, high.max(low + 8.0), false);
            self.jump_to(self.head.at - jump, len, 1.0 - score);
        } else if ratio < 1.0 {
            let base = self.latency as f64;
            let level = [0.006, 0.012, 0.020, JUMP_SECS][self.patience.min(3)];
            if lag < base + self.samples(level) {
                return;
            }
            let low = (1.0 - ratio) * len + self.samples(0.001);
            let high = lag - base.min(lag - low - 8.0);
            let (jump, score) = self.best_jump(self.head.at, low, high, true);
            if score > [0.01, 0.03, 0.08, 9.0][self.patience.min(3)] {
                self.patience += 1;
                return;
            }
            self.patience = 0;
            self.jump_to(self.head.at + jump, len, 1.0 - score);
        }
    }

    /// Naechster Wert des Lesekopfs.
    fn head_tick(&mut self, ratio: f64) -> [f32; 2] {
        let rate = ratio as f32;
        let get = |fx: &Self, at: f64| {
            let (whole, frac) = split(at);
            let kernel = fx.reader.kernel(frac, rate);
            [0, 1].map(|side| read(&fx.input[side], whole, &kernel))
        };
        let new = get(self, self.head.at);
        self.head.at += ratio;
        let Some(mut splice) = self.splice else {
            return new;
        };
        let old = get(self, splice.old.at.min(self.now as f64 - self.margin()));
        splice.old.at += ratio;
        splice.done += 1.0;
        let t = (splice.done / splice.len).min(1.0) as f32;
        let b = t * t * (3.0 - 2.0 * t);
        let a = 1.0 - b;
        let level = (a * a + b * b + 2.0 * a * b * splice.alike.clamp(0.0, 1.0)).sqrt();
        self.splice = (t < 1.0).then_some(splice);
        [0, 1].map(|i| (old[i] * a + new[i] * b) / level)
    }

    /// Misst die Leistung in kurzen Stuecken und holt den Kopf bei einem Anschlag zurueck.
    fn listen(&mut self, x: [f32; 2]) {
        self.burst += x[0] * x[0] + x[1] * x[1];
        self.burst_fill += 1;
        if self.burst_fill < self.burst_len {
            return;
        }
        let power = std::mem::take(&mut self.burst) / self.burst_len as f32;
        self.burst_fill = 0;
        let before = self.bursts.iter().fold(0.0f32, |a, &b| a.max(b));
        self.bursts.rotate_left(1);
        self.bursts[23] = power;
        let since = self.now as f64 - self.onset;
        if power > ONSET * before + 1e-7 && since > self.samples(0.03) {
            let start = (self.now + 1 - self.burst_len) as f64;
            self.onset = start;
            self.hold = self.samples(HOLD_SECS) as u64;
            self.patience = 0;
            let at = self.now as f64 - self.latency as f64;
            if (self.head.at - at).abs() > 1.0 {
                self.jump_to(at, self.samples(SNAP_SECS), 0.0);
            }
        }
    }

    // --- Koerner ---

    /// Kleinster Abstand zwischen einer Marke am Eingang und am Ausgang, bei dem das Korn nie
    /// ueber das neueste Sample hinaus liest.
    fn grain_lag(&self, period: f64) -> f64 {
        let edge = if self.colour > 1.0 {
            period * (1.0 - 1.0 / self.colour)
        } else {
            period * (1.0 / self.colour - 1.0)
        };
        edge + self.margin()
    }

    /// Startet alle Koerner, deren Anfang erreicht ist.
    fn launch(&mut self) {
        let period = self.held;
        let half = period / self.colour;
        while self.next_mark - half <= self.now as f64 {
            let least = self.grain_lag(period);
            let lag = (self.latency as f64).max(least + 0.5 * period);
            let mut from = self.tracker.mark_near(self.next_mark - lag);
            while from > self.next_mark - least {
                from -= period;
            }
            if let Some(slot) = self.grains.iter_mut().find(|g| !g.on) {
                *slot = Grain {
                    from,
                    to: self.next_mark,
                    rate: self.colour,
                    period,
                    // Dichtere Pulse derselben Huellkurve haben mehr Leistung. Nach oben liegen sie
                    // aber uebereinander, dort reicht der halbe Ausgleich.
                    gain: (self.colour.sqrt()
                        / self.ratio.powf(if self.ratio > 1.0 { 0.25 } else { 0.5 }))
                        as f32,
                    on: true,
                };
            }
            self.next_mark += (period / self.ratio).max(8.0);
        }
    }

    fn grains_tick(&mut self) -> [f32; 2] {
        let now = self.now as f64;
        let mut sum = [0.0; 2];
        for grain in self.grains.iter_mut().filter(|g| g.on) {
            let away = (now - grain.to) * grain.rate;
            if away >= grain.period {
                grain.on = false;
                continue;
            }
            if away <= -grain.period {
                continue;
            }
            let t = (away / grain.period) as f32;
            let w = grain.gain * (0.5 + 0.5 * (std::f32::consts::PI * t).cos());
            let (whole, frac) = split(grain.from + away);
            let kernel = self.reader.kernel(frac, grain.rate as f32);
            for (sum, line) in sum.iter_mut().zip(&self.input) {
                *sum += w * read(line, whole, &kernel);
            }
        }
        sum
    }

    /// Ob zum Grundton jeder der ersten Teiltoene da ist.
    ///
    /// Eine Stimme hat jeden. Akkorde liegen oft auch auf dem Raster eines tiefen gemeinsamen
    /// Grundtons, lassen dort aber Plaetze frei, und ein Sinus hat nur einen.
    fn sounds_like_voice(&self, period: f64) -> bool {
        let period = period / self.dec.factor() as f64;
        // Drei Perioden mit Hann Fenster: jeder Teilton faellt in die Nullstellen der anderen.
        let len = (3.0 * period).round() as usize;
        if !(6..=SLOW_LEN / 2).contains(&len) {
            return false;
        }
        let x = self
            .slow
            .window(self.slow_count.wrapping_sub(len as u64), len);
        let turn = |k: f64| (TAU * k).sin_cos();
        let (step, mut now) = (turn(1.0 / len as f64), (0.0, 1.0));
        // Eins mehr, damit auch der letzte einen Nachbarn hat.
        let mut sums = [(0.0f64, 0.0f64); DENSE + 2];
        let (base, mut phase) = (turn(1.0 / period), (0.0f64, 1.0f64));
        for x in x {
            let v = f64::from(*x) * (0.5 - 0.5 * now.1);
            now = (
                now.0 * step.1 + now.1 * step.0,
                now.1 * step.1 - now.0 * step.0,
            );
            let mut p = (0.0f64, 1.0f64);
            for s in &mut sums {
                s.0 += v * p.1;
                s.1 += v * p.0;
                p = (p.0 * phase.1 + p.1 * phase.0, p.1 * phase.1 - p.0 * phase.0);
            }
            phase = (
                phase.0 * base.1 + phase.1 * base.0,
                phase.1 * base.1 - phase.0 * base.0,
            );
        }
        let power = sums.map(|(re, im)| re * re + im * im);
        // Darueber sperrt das Filter vor dem Herabsetzen.
        let top = ((0.35 * period) as usize).min(DENSE + 1);
        top >= 4
            && (1..=DENSE.min(top)).all(|k| {
                let next = if k < top { power[k + 1] } else { 0.0 };
                power[k] > GAP * power[k - 1].max(next)
            })
    }

    /// Entscheidet alle paar ms, ob eine Stimme klingt.
    fn judge(&mut self) {
        self.period = self.tracker.period().map(f64::from);
        if let Some(period) = self.period {
            self.held = period;
        }
        self.checks += 1;
        if !self.checks.is_multiple_of(2) {
            return;
        }
        let yes = self.period.is_some_and(|p| self.sounds_like_voice(p));
        self.votes = if yes {
            (self.votes.0 + 1, 0)
        } else {
            (0, self.votes.1 + 1)
        };
        let voiced = if self.voiced {
            self.votes.1 < 3
        } else {
            self.votes.0 >= 3
        };
        self.switch(voiced && !self.is_neutral());
    }

    /// Wechselt das Verfahren so, dass die Pulse beider beim Ueberblenden aufeinander liegen.
    fn switch(&mut self, voiced: bool) {
        if voiced == self.voiced {
            return;
        }
        self.voiced = voiced;
        let now = self.now as f64;
        if voiced && self.trust == 0.0 {
            // Der Kopf erreicht seine naechste Marke nach dieser Zeit, dort beginnt das erste Korn.
            let mark = self.tracker.mark_near(self.head.at);
            let after = (mark - self.head.at).rem_euclid(self.held) / self.ratio;
            self.next_mark = now + after;
            while self.next_mark < now + self.held / self.colour {
                self.next_mark += (self.held / self.ratio).max(8.0);
            }
            self.grains = [Grain::default(); GRAINS];
        } else if !voiced && self.trust == 1.0 {
            // Der Kopf liest zur Zeit der letzten Marke am Ausgang eine Marke des Eingangs.
            let step = (self.held / self.ratio).max(8.0);
            let away = (self.next_mark - now) - step * ((self.next_mark - now) / step).floor();
            let wanted = now - self.latency as f64;
            let mark = self.tracker.mark_near(wanted + away * self.ratio);
            let mut at = mark - away * self.ratio;
            let least = self.margin() + (self.ratio - 1.0).max(0.0) * self.splice_len(self.ratio);
            while at > now - least {
                at -= self.held;
            }
            self.head.at = at;
            self.splice = None;
            self.patience = 0;
        }
    }

    // --- Ablauf ---

    /// Regler, alle `control` Samples.
    fn advance_knobs(&mut self) {
        let (pitch, formant) = (self.pitch.next(self.glide), self.formant.next(self.glide));
        if self.is_neutral() && pitch.abs().max(formant.abs()) < 1e-3 {
            self.pitch.snap();
            self.formant.snap();
        }
        self.ratio = (f64::from(self.pitch.get()) / 12.0).exp2();
        self.colour = (f64::from(self.formant.get()) / 12.0).exp2();
        if self.is_neutral() {
            self.switch(false);
        }
    }

    /// Tempo des Kopfs. Ohne Verschiebung wandert er auf das Original zu.
    fn tempo(&mut self) -> f64 {
        if self.hold > 0 {
            self.hold -= 1;
            if self.ratio > 1.0 {
                return 1.0;
            }
        }
        if self.ratio != 1.0 {
            return self.ratio;
        }
        let off = self.now as f64 - self.latency as f64 - self.head.at;
        if off.abs() < 1e-6 {
            self.head.at += off;
            return 1.0;
        }
        1.0 + (off / self.samples(0.01)).clamp(-DRIFT, DRIFT)
    }

    /// Der Kopf liegt auf dem Original, nichts anderes klingt.
    fn is_home(&self) -> bool {
        self.ratio == 1.0
            && self.colour == 1.0
            && self.trust == 0.0
            && self.splice.is_none()
            && (self.now as f64 - self.latency as f64 - self.head.at).abs() < 0.05
    }

    fn wet(&mut self) -> [f32; 2] {
        let goal = if self.voiced { self.fade } else { -self.fade };
        self.trust = (self.trust + goal).clamp(0.0, 1.0);
        let t = self.trust * self.trust * (3.0 - 2.0 * self.trust);
        let mut out = [0.0; 2];
        if t < 1.0 {
            let tempo = self.tempo();
            self.steer(tempo);
            let y = self.head_tick(tempo);
            out = y.map(|v| v * (1.0 - t));
        }
        if t > 0.0 {
            if self.voiced || self.trust > 0.0 {
                self.launch();
            }
            let y = self.grains_tick();
            out = [0, 1].map(|i| out[i] + y[i] * t);
        }
        out
    }
}

/// Summe der quadrierten Unterschiede, bezogen auf die Energie beider Stuecke: 0 ist gleich, 1 ist
/// fremd.
fn difference(a: &[f32], b: &[f32], energy: f32) -> f32 {
    let mut diff = [0.0f32; 8];
    let mut other = [0.0f32; 8];
    for (a, b) in a.as_chunks::<8>().0.iter().zip(b.as_chunks::<8>().0) {
        for i in 0..8 {
            let d = a[i] - b[i];
            diff[i] += d * d;
            other[i] += b[i] * b[i];
        }
    }
    diff.iter().sum::<f32>() / (energy + other.iter().sum::<f32>())
}

impl Effect for PitchShifter {
    fn reset(&mut self) {
        self.now = 0;
        self.tracker.reset();
        self.dec.reset();
        self.slow.clear();
        self.slow_count = 0;
        for line in &mut self.input {
            line.clear();
        }
        self.head.at = -(self.latency as f64);
        self.splice = None;
        (self.patience, self.hold, self.onset) = (0, 0, f64::MIN);
        (self.burst, self.burst_fill, self.bursts) = (0.0, 0, [0.0; 24]);
        self.grains = [Grain::default(); GRAINS];
        self.next_mark = 0.0;
        (self.period, self.held) = (None, 1.0);
        (self.checks, self.votes) = (0, (0, 0));
        (self.voiced, self.trust, self.active) = (false, 0.0, 0.0);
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
        self.latency = self.samples(LATENCY_SECS) as usize;
        self.mix_coef = coef(0.01, self.sr);
        self.control = ((self.sr / 1_500.0) as u64).max(1);
        self.glide = coef(0.05, self.sr / self.control as f32);
        self.burst_len = (self.samples(0.001_25) as u64).max(1);
        self.fade = 1.0 / (FADE_SECS * self.sr);
        self.tracker.set_sample_rate(self.sr);
        self.dec.set_sample_rate(self.sr);
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        if !self.primed {
            self.active = if self.is_neutral() { 0.0 } else { 1.0 };
            self.primed = true;
        }
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let x = [*l, *r].map(|v| sanitize(v).clamp(-MAX_INPUT, MAX_INPUT));
            for (line, v) in self.input.iter_mut().zip(x) {
                line.put(self.now, v);
            }
            if self.now.is_multiple_of(self.control) {
                self.advance_knobs();
            }
            let mono = 0.55 * x[0] + 0.45 * x[1];
            if let Some(v) = self.dec.push(mono) {
                self.slow.put(self.slow_count, v);
                self.slow_count += 1;
            }
            if self.tracker.push(mono) {
                self.judge();
            }
            self.listen(x);
            let mix = self.mix.next(self.mix_coef);
            if !self.is_neutral() {
                self.active = (self.active + self.fade).min(1.0);
            } else if self.is_home() {
                self.active = (self.active - self.fade).max(0.0);
            }
            let copy = self.now.wrapping_sub(self.latency as u64);
            let dry = [0, 1].map(|side| self.input[side].get(copy));
            let out = if self.active > 0.0 {
                let mix = mix * self.active * self.active * (3.0 - 2.0 * self.active);
                let wet = self.wet();
                [0, 1].map(|i| dry[i] + (wet[i] - dry[i]) * mix)
            } else {
                self.head.at = copy as i64 as f64 + 1.0;
                dry
            };
            [*l, *r] = out.map(sanitize);
            self.now += 1;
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
        self.latency
    }

    fn silent_gap_ms(&self) -> f32 {
        // Weiter zurueck liest kein Kopf und kein Korn.
        60.0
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
            let x: Vec<f32> = noise(24_000, 9).iter().map(|v| v * 0.3).collect();
            let (mut l, mut r) = (x.clone(), x.clone());
            fx.process(&mut l, &mut r);
            let d = fx.latency_samples();
            let error: Vec<f32> = l[d..].iter().zip(&x).map(|(a, b)| a - b).collect();
            let error = rms(&error) / rms(&x);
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
            println!("Major ab {lowest}: {each:.1?} dB");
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
            // Ein Ton darf um einige Cent daneben liegen (eigener Test), gemessen wird sein Pegel.
            let near = |f: f64| {
                (-20..=20)
                    .map(|c| f * (f64::from(c) / 2_400.0).exp2())
                    .map(|f| level_at(&l[19_200..], SR, f))
                    .fold(0.0, f64::max)
            };
            let each: Vec<f64> = notes
                .iter()
                .map(|&n| {
                    let after = near(note_hz(n + f64::from(shift)));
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
        check_levels("Major C4", &[60.0, 64.0, 67.0, 72.0], 4, &SHIFTS);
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
            // In Ruhe rechnet der Effekt nicht und erkennt auch nichts.
            fx.set_param(0, 2.0);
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
        check_levels("Major C3", &[48.0, 52.0, 55.0], 4, &SHIFTS);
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
