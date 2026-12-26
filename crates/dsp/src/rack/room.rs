//! Raumhall durch Faltung mit berechneten Raeumen.
//!
//! Verfahren: Jeder Raum ist ein Quader mit einer Quelle und zwei Mikrofonen. Der Konstruktor
//! rechnet dazu die Liste der ersten rund 120 Reflexionen je Mikrofon (Spiegelquellen) und ihre
//! Laufzeiten. Danach geht der Raum in ein dichtes Rauschen ueber, dessen Staerke aus dem Volumen
//! folgt und das in jeder Frequenz mit eigener Zeit abklingt. Alles ist deterministisch, es gibt
//! keine Dateien.
//!
//! Die Raumantwort selbst (bis 5 s) entsteht aus diesen Listen erst beim Abspielen, in kleinen
//! Portionen und sechzehnmal schneller als noetig. Nach dem Start oder `reset` kann ein Echo nach
//! t Sekunden erst klingen, wenn das Signal t Sekunden alt ist, die Antwort ist also immer weit
//! genug fertig. So sind Groesse, Laenge und Daempfung stetig waehlbar, ein Bau kostet fast
//! nichts, und der Speicher haengt nicht an der Zahl der Raeume. Bei einer Aenderung waechst die
//! neue Antwort neben der alten heran und wird ueberblendet, die ersten Reflexionen zuerst.
//!
//! Faltung: Partitionen in drei Groessen (Modul `conv`), die langen Stuecke werden ueber viele
//! kurze Schritte verteilt gerechnet. Die kleinste Partition dauert unter 3 ms. So frueh trifft
//! nach dem Direktschall keine Reflexion ein, deshalb hat auch der Hall keine zusaetzliche
//! Verzoegerung und das Trockensignal laeuft unveraendert durch.
//!
//! Pegel: Die Antwort ist auf gleiche Energie gebracht, Raum, Groesse und Laenge aendern den
//! Pegel von Dauerklaengen im Mittel nicht. Mix wie bei der Hallplatte: Bis zur Haelfte bleibt
//! das Trockensignal voll, danach sinkt es.
//!
//! Grenzen: Oberhalb von 20 kHz ist der Hall leer. Nachhallzeiten enden bei 5 s.

use super::tuner::track::Line;
use super::util::smoothstep;
use super::{Param, RackEffect, Unit};
use crate::biquad::{Biquad, FilterKind};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use crate::smooth::{Ramp, ramp_len};
use conv::Convolver;
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner};
use std::f32::consts::{LN_10, PI, TAU};
use std::sync::Arc;

const MAX_PREDELAY_MS: f32 = 200.0;

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 8] = [
    Param::choice("Raum", &["Kammer", "Studio", "Saal", "Kirche"], 1),
    Param::linear("Größe", (0.5, 1.5), 1.0, Unit::Percent),
    Param::linear("Länge", (0.3, 1.5), 1.0, Unit::Percent),
    Param::linear("Vorverz.", (0.0, MAX_PREDELAY_MS), 0.0, Unit::Ms),
    Param::percent("Dämpfung", 0.4),
    Param::log("Hochpass", (20.0, 1_000.0), 80.0, Unit::Hz),
    Param::percent("Breite", 1.0),
    Param::percent("Mix", 0.25),
];

const GLIDE_SECS: f32 = 0.02;
const BUTTER2_Q: f32 = std::f32::consts::FRAC_1_SQRT_2;
const INPUT_LIMIT: f32 = 1_000.0;
/// Laengste Raumantwort in Sekunden.
const MAX_SECS: f32 = 5.0;
/// Laengste Dauer der kleinsten Partition und Abstand der fruehesten Reflexion zum Direktschall.
const BLOCK_SECS: f32 = 0.003;
const LEAD_SECS: f32 = 0.003_2;
/// Partitionen als Vielfache der kleinsten und die Anzahl der ersten beiden Stufen.
const SCALES: [usize; 3] = [1, 8, 64];
const PARTS: [usize; 2] = [15, 14];
/// Die Antwort entsteht in Spruengen aus so vielen kleinsten Partitionen.
const HOP: usize = 4;
/// Spruenge, die die ersten beiden Stufen fuellen, und Spruenge je Partition der dritten.
const SHORT_HOPS: usize = 32;
const LONG_HOPS: usize = 16;
/// Stuecke Arbeit an der Raumantwort je kleinster Partition. Ein Viertel davon hielte schon mit dem
/// Signal Schritt.
const ADVANCES: usize = 16;
/// Schall in Metern je Sekunde.
const SOUND: f32 = 343.0;
/// Zahl der Reflexionen, nach denen nur noch Rauschen klingt.
const IMAGES: f32 = 120.0;
/// Ab diesem Teil der fruehen Zeit setzt das Rauschen ein.
const NOISE_FROM: f32 = 0.15;
/// Oberhalb klingt der Hall aus und ist dann leer.
const BAND_HZ: (f32, f32) = (17_000.0, 20_500.0);
/// Darueber rechnet die Faltung nicht, das spart bei hohen Abtastraten Speicher und Zeit.
const TOP_HZ: f32 = 24_000.0;
/// Pegel des Halls gegen ein dauerndes Rauschen am Eingang.
const WET_LEVEL: f32 = 0.7;
/// Anteile der eigenen und der anderen Seite am Eingang jeder Faltung, zusammen Leistung 1.
const FEED: (f32, f32) = (0.85, 0.526_8);
/// Lage der Quelle und der Mikrofone als Anteil der Masse.
const SOURCE: [f32; 3] = [0.27, 0.44, 0.41];
const EARS: [[f32; 3]; 2] = [[0.66, 0.51, 0.46], [0.66, 0.61, 0.46]];

/// Schnelle Faltung in Partitionen mit verteilter Rechnung und Ueberblendung der Filter.
pub(super) mod conv {
    use super::super::tuner::track::Line;
    use crate::effect::prefaulted_line;
    use realfft::num_complex::Complex32;
    use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
    use std::sync::Arc;

    /// Schritte am Rand eines Stuecks: zwei FFT hin, vier zurueck. Dazwischen liegen die Produkte.
    const EDGE_STEPS: usize = 6;
    /// Rechenschritte, ueber die ein Filterwechsel mindestens blendet, wenn nichts anderes gilt.
    const FADE_STEPS: usize = 8;

    /// Groesste Zweierpotenz an Samples, die in `secs` passt, mindestens 16.
    pub fn block_len(sr: f32, secs: f32) -> usize {
        let len = (sr * secs) as usize;
        (len / 2 + 1).next_power_of_two().max(16)
    }

    /// So viele kurze FFT ersetzen eine lange.
    const WAYS: usize = 8;
    /// Stuecke, in denen die kurzen Spektren zum langen werden oder umgekehrt.
    const MIXES: usize = 4;
    /// Rechenstuecke je langer FFT.
    const PIECES: usize = WAYS + MIXES;
    /// So viele Bins nehmen die Drehfaktoren aus einer Zeile der Tafel.
    const ROW: usize = 32;
    /// Ab dieser Laenge rechnet eine Stufe ihre FFT in Stuecken, wenn sie genug Schritte hat.
    const LONG: usize = 32_768;

    /// Lange reelle FFT, zerlegt in kurze ueber jedes achte Sample. Jedes Stueck ist schnell fertig,
    /// so verteilt sich die Rechnung auf viele Bloecke. Rechnet nur die tiefen Bins, die gebraucht
    /// werden.
    struct Split {
        len: usize,
        forward: Arc<dyn RealToComplex<f32>>,
        inverse: Arc<dyn ComplexToReal<f32>>,
        /// Je kurzer FFT die Drehfaktoren jedes [`ROW`]ten Bins und die der Bins dazwischen, ihr
        /// Produkt ergibt jeden.
        coarse: Vec<[Complex32; WAYS]>,
        fine: [[Complex32; ROW]; WAYS],
        /// Spektren der kurzen FFT nacheinander.
        subs: Vec<Complex32>,
        time: Vec<f32>,
        scratch: Vec<Complex32>,
    }

    impl Split {
        fn new(planner: &mut RealFftPlanner<f32>, len: usize) -> Self {
            let short = len / WAYS;
            let forward = planner.plan_fft_forward(short);
            let inverse = planner.plan_fft_inverse(short);
            let scratch = forward.get_scratch_len().max(inverse.get_scratch_len());
            let turn = |i: usize| {
                let (sin, cos) = (-std::f64::consts::TAU * i as f64 / len as f64).sin_cos();
                Complex32::new(cos as f32, sin as f32)
            };
            Self {
                len,
                forward,
                inverse,
                coarse: (0..=len / 2 / ROW)
                    .map(|i| std::array::from_fn(|way| turn(way * i * ROW % len)))
                    .collect(),
                fine: std::array::from_fn(|way| std::array::from_fn(|i| turn(way * i))),
                subs: prefaulted_line(WAYS * (short / 2 + 1)),
                time: prefaulted_line(short),
                scratch: prefaulted_line(scratch),
            }
        }

        /// Stueck `piece` von [`PIECES`] des Spektrums `out` von `x`, dahinter gilt 0.
        fn analyse(&mut self, piece: usize, x: &[f32], gain: f32, out: &mut [Complex32]) {
            if piece < WAYS {
                self.time.fill(0.0);
                for (t, x) in self.time.iter_mut().zip(x.iter().skip(piece).step_by(WAYS)) {
                    *t = x * gain;
                }
                let bins = self.len / WAYS / 2 + 1;
                let sub = &mut self.subs[piece * bins..(piece + 1) * bins];
                let done =
                    self.forward
                        .process_with_scratch(&mut self.time, sub, &mut self.scratch);
                if done.is_err() {
                    sub.fill(Complex32::default());
                }
                return;
            }
            let (short, bins) = (self.len / WAYS, self.len / WAYS / 2 + 1);
            for row in share(out.len(), piece - WAYS) {
                let first = row * ROW;
                let end = (first + ROW).min(out.len());
                let mut sum = [Complex32::default(); ROW];
                for way in 0..WAYS {
                    let sub = &self.subs[way * bins..(way + 1) * bins];
                    let x: [Complex32; ROW] = std::array::from_fn(|i| {
                        let q = (first + i) % short;
                        if q < bins {
                            sub[q]
                        } else {
                            sub[short - q].conj()
                        }
                    });
                    let base = self.coarse[row][way];
                    for ((sum, x), turn) in sum.iter_mut().zip(x).zip(&self.fine[way]) {
                        *sum += x * (base * turn);
                    }
                }
                out[first..end].copy_from_slice(&sum[..end - first]);
            }
        }

        /// Stueck `piece` von [`PIECES`] des Wegs zurueck. `out` ist die zweite Haelfte der Zeit.
        fn synthesise(&mut self, piece: usize, spec: &[Complex32], out: &mut [f32]) {
            let (short, bins) = (self.len / WAYS, self.len / WAYS / 2 + 1);
            if piece < MIXES {
                if piece == 0 {
                    self.subs.fill(Complex32::default());
                }
                for row in share(spec.len(), piece) {
                    let first = row * ROW;
                    let end = (first + ROW).min(spec.len());
                    for way in 0..WAYS {
                        let base = self.coarse[row][way];
                        let mut y = [Complex32::default(); ROW];
                        let turns = spec[first..end].iter().zip(&self.fine[way]);
                        for (y, (x, turn)) in y.iter_mut().zip(turns) {
                            *y = x * (base * turn).conj();
                        }
                        let sub = &mut self.subs[way * bins..(way + 1) * bins];
                        for (k, y) in (first..end).zip(y) {
                            // Diese beiden Bins haben kein Spiegelbild.
                            let single = k == 0 || 2 * k == self.len;
                            let q = k % short;
                            if q < bins {
                                sub[q] += y;
                            }
                            let mirrored = (short - q) % short;
                            if mirrored < bins && !single {
                                sub[mirrored] += y.conj();
                            }
                        }
                    }
                }
                return;
            }
            let way = piece - MIXES;
            let sub = &mut self.subs[way * bins..(way + 1) * bins];
            sub[0].im = 0.0;
            sub[bins - 1].im = 0.0;
            let done = self
                .inverse
                .process_with_scratch(sub, &mut self.time, &mut self.scratch);
            if done.is_err() {
                self.time.fill(0.0);
            }
            let late = &self.time[short / 2..];
            for (o, t) in out.iter_mut().skip(way).step_by(WAYS).zip(late) {
                *o = *t;
            }
        }
    }

    /// Zeilen zu [`ROW`] Bins des Stuecks `piece` von [`MIXES`].
    fn share(bins: usize, piece: usize) -> std::ops::Range<usize> {
        let rows = bins.div_ceil(ROW);
        rows * piece / MIXES..rows * (piece + 1) / MIXES
    }

    /// Ein Teil der Antwort in gleich grossen Partitionen.
    struct Level {
        /// Groesse als Vielfaches des Blocks, zugleich die Zahl der Schritte je Partition.
        scale: usize,
        size: usize,
        parts: usize,
        bins: usize,
        forward: Arc<dyn RealToComplex<f32>>,
        inverse: Arc<dyn ComplexToReal<f32>>,
        /// Spektren der letzten Eingangsstuecke je Kanal, im Kreis.
        history: [Vec<Complex32>; 2],
        /// Spektren der Antwort je Satz und Kanal.
        filters: [[Vec<Complex32>; 2]; 2],
        loaded: [usize; 2],
        /// Der naechste Satz ist in dieser Stufe vollstaendig.
        ready: bool,
        /// Klingender Satz und Fortschritt der Blende zum anderen.
        slot: usize,
        fade: Option<usize>,
        /// Nummer des Eingangsstuecks, das gerade gerechnet wird.
        piece: usize,
        sums: [[Vec<Complex32>; 2]; 2],
        work: [[Vec<f32>; 2]; 2],
        play: [[Vec<f32>; 2]; 2],
        /// Anteil des neuen Satzes am Anfang und Ende des Stuecks.
        work_mix: [f32; 2],
        play_mix: [f32; 2],
        /// Nur in grossen Stufen: die FFT in Stuecken.
        split: Option<Split>,
    }

    /// Gemeinsamer Arbeitsspeicher der FFT.
    struct Bench {
        time: Vec<f32>,
        spec: Vec<Complex32>,
        scratch: Vec<Complex32>,
    }

    /// Faltet zwei Kanaele mit je einer Antwort.
    ///
    /// Das erste Sample der Antwort klingt eine Blocklaenge nach dem Eingang. Zwei Saetze von
    /// Filtern haben Platz: einer klingt, der andere kann nebenher gefuellt werden. Jede Stufe
    /// blendet fuer sich ueber, sobald ihr Teil des neuen Satzes fertig ist.
    pub struct Convolver {
        block: usize,
        levels: Vec<Level>,
        input: [Line; 2],
        out: [Vec<f32>; 2],
        bench: Bench,
        pos: usize,
        count: usize,
        front: usize,
        next: Option<usize>,
        fade_steps: usize,
        /// Fuer neue Partitionen grosser Stufen.
        loader: Option<Split>,
    }

    impl Level {
        fn new(
            planner: &mut RealFftPlanner<f32>,
            size: usize,
            scale: usize,
            parts: usize,
            top: f32,
            long: usize,
        ) -> Self {
            let parts = parts.max(1);
            let bins = ((top * 2.0 * size as f32).ceil() as usize + 1).min(size + 1);
            let spectra = || [0, 1].map(|_| prefaulted_line(parts * bins));
            let blocks = || [0, 1].map(|_| [0, 1].map(|_| prefaulted_line(size)));
            Self {
                scale,
                size,
                parts,
                bins,
                forward: planner.plan_fft_forward(2 * size),
                inverse: planner.plan_fft_inverse(2 * size),
                history: spectra(),
                filters: [spectra(), spectra()],
                loaded: [0; 2],
                ready: false,
                slot: 0,
                fade: None,
                piece: 0,
                sums: [0, 1].map(|_| [0, 1].map(|_| prefaulted_line(bins))),
                work: blocks(),
                play: blocks(),
                work_mix: [0.0; 2],
                play_mix: [0.0; 2],
                split: (2 * size >= long && 2 * scale > EDGE_STEPS * PIECES)
                    .then(|| Split::new(planner, 2 * size)),
            }
        }

        fn reset(&mut self) {
            self.loaded = [0; 2];
            self.ready = false;
            self.slot = 0;
            self.fade = None;
            self.piece = 0;
            for line in self.work.iter_mut().chain(&mut self.play).flatten() {
                line.fill(0.0);
            }
            self.work_mix = [0.0; 2];
            self.play_mix = [0.0; 2];
        }

        /// Beginnt ein neues Stueck.
        fn start(&mut self, piece: usize, next: Option<usize>, fade_steps: usize) {
            self.piece = piece;
            let len = (fade_steps / self.scale).max(1);
            if self.fade == Some(len) {
                self.slot = 1 - self.slot;
                self.fade = None;
            }
            if self.fade.is_none() && self.ready && next.is_some_and(|n| n != self.slot) {
                self.fade = Some(0);
            }
            self.work_mix = [0.0; 2];
            if let Some(done) = &mut self.fade {
                self.work_mix = [*done, *done + 1].map(|n| n as f32 / len as f32);
                *done += 1;
            }
            for sum in self.sums.iter_mut().flatten() {
                sum.fill(Complex32::default());
            }
        }

        /// Legt das fertige Stueck zum Abspielen bereit.
        fn publish(&mut self) {
            std::mem::swap(&mut self.work, &mut self.play);
            self.play_mix = self.work_mix;
        }

        /// Spektrum der letzten beiden Eingangsstuecke eines Kanals.
        fn analyse(&mut self, side: usize, input: &Line, bench: &mut Bench) {
            let end = ((self.piece + 1) * self.size) as u64;
            let len = 2 * self.size;
            bench.time[..len].copy_from_slice(input.window(end.wrapping_sub(len as u64), len));
            let done = self.forward.process_with_scratch(
                &mut bench.time[..len],
                &mut bench.spec[..=self.size],
                &mut bench.scratch,
            );
            let at = self.piece % self.parts * self.bins;
            let slot = &mut self.history[side][at..at + self.bins];
            if done.is_ok() {
                slot.copy_from_slice(&bench.spec[..self.bins]);
            } else {
                slot.fill(Complex32::default());
            }
        }

        /// Ein Teil `part` von `of` der Produkte aus Eingang und Antwort.
        fn multiply(&mut self, part: usize, of: usize) {
            let all = 4 * self.parts;
            for item in all * part / of..all * (part + 1) / of {
                let (k, side, layer) = (item / 4, item / 2 % 2, item % 2);
                let slot = self.slot ^ layer;
                let fading = self.work_mix[1] > 0.0;
                if k > self.piece || k >= self.loaded[slot] || (layer == 1 && !fading) {
                    continue;
                }
                let at = (self.piece - k) % self.parts * self.bins;
                let x = &self.history[side][at..at + self.bins];
                let h = &self.filters[slot][side][k * self.bins..(k + 1) * self.bins];
                for ((sum, x), h) in self.sums[layer][side].iter_mut().zip(x).zip(h) {
                    sum.re += x.re * h.re - x.im * h.im;
                    sum.im += x.re * h.im + x.im * h.re;
                }
            }
        }

        fn synthesise(&mut self, side: usize, layer: usize, bench: &mut Bench) {
            let work = &mut self.work[layer][side];
            if layer == 1 && self.work_mix[1] == 0.0 {
                return;
            }
            let spec = &mut bench.spec[..=self.size];
            spec[..self.bins].copy_from_slice(&self.sums[layer][side]);
            spec[self.bins..].fill(Complex32::default());
            spec[0].im = 0.0;
            spec[self.size].im = 0.0;
            let time = &mut bench.time[..2 * self.size];
            let done = self
                .inverse
                .process_with_scratch(spec, time, &mut bench.scratch);
            if done.is_ok() {
                work.copy_from_slice(&time[self.size..]);
            } else {
                work.fill(0.0);
            }
        }

        /// Schritt `step` von `2 * scale` einer Stufe mit FFT in Stuecken: Analyse beider Seiten,
        /// Produkte, dann beide Seiten beider Saetze zurueck.
        fn run_split(&mut self, step: usize, input: &[Line; 2]) {
            let products = 2 * self.scale - EDGE_STEPS * PIECES;
            let Some(split) = &mut self.split else {
                return;
            };
            if let Some(step) = step.checked_sub(2 * PIECES + products) {
                let (part, piece) = (step / PIECES, step % PIECES);
                let (side, layer) = (part % 2, part / 2);
                if layer == 0 || self.work_mix[1] > 0.0 {
                    split.synthesise(piece, &self.sums[layer][side], &mut self.work[layer][side]);
                }
            } else if let Some(step) = step.checked_sub(2 * PIECES) {
                self.multiply(step, products);
            } else {
                let (side, piece) = (step / PIECES, step % PIECES);
                let end = ((self.piece + 1) * self.size) as u64;
                let len = 2 * self.size;
                let at = self.piece % self.parts * self.bins;
                split.analyse(
                    piece,
                    input[side].window(end.wrapping_sub(len as u64), len),
                    1.0,
                    &mut self.history[side][at..at + self.bins],
                );
            }
        }

        /// Schritt `step` von `scale` des laufenden Stuecks.
        fn run(&mut self, step: usize, input: &[Line; 2], bench: &mut Bench) {
            if self.scale <= EDGE_STEPS {
                if step == 0 {
                    (0..2).for_each(|side| self.analyse(side, &input[side], bench));
                    self.multiply(0, 1);
                    (0..4).for_each(|i| self.synthesise(i % 2, i / 2, bench));
                }
            } else if step < 2 {
                self.analyse(step, &input[step], bench);
            } else if step < self.scale - 4 {
                self.multiply(step - 2, self.scale - EDGE_STEPS);
            } else {
                let i = step + 4 - self.scale;
                self.synthesise(i % 2, i / 2, bench);
            }
        }
    }

    impl Convolver {
        /// `levels` sind Groesse (als Vielfaches von `block`) und Anzahl der Partitionen je
        /// Stufe. Die erste hat Groesse 1, jede weitere mindestens 8 und beginnt in der Antwort
        /// zwei ihrer Partitionen nach dem Block. Oberhalb von `top` (Anteil der Abtastrate) wird
        /// nicht gerechnet.
        pub fn new(block: usize, levels: &[(usize, usize)], top: f32) -> Self {
            Self::with_long(block, levels, top, LONG)
        }

        /// Wie [`Self::new`], ab `long` Punkten rechnet eine FFT in Stuecken.
        pub fn with_long(block: usize, levels: &[(usize, usize)], top: f32, long: usize) -> Self {
            let mut planner = RealFftPlanner::new();
            let levels: Vec<Level> = levels
                .iter()
                .map(|&(scale, parts)| {
                    Level::new(&mut planner, block * scale, scale, parts, top, long)
                })
                .collect();
            let largest = levels.iter().map(|l| l.size).max().unwrap_or(block);
            let scratch = levels.iter().map(|l| {
                let forward = l.forward.get_scratch_len();
                forward.max(l.inverse.get_scratch_len())
            });
            let split = levels.iter().find(|l| l.split.is_some());
            Self {
                block,
                loader: split.map(|l| Split::new(&mut planner, 2 * l.size)),
                input: [0, 1].map(|_| Line::new(4 * largest)),
                out: [0, 1].map(|_| prefaulted_line(block)),
                bench: Bench {
                    time: prefaulted_line(2 * largest),
                    spec: prefaulted_line(largest + 1),
                    scratch: prefaulted_line(scratch.max().unwrap_or(0)),
                },
                levels,
                pos: 0,
                count: 0,
                front: 0,
                next: None,
                fade_steps: FADE_STEPS,
            }
        }

        /// Laesst einen Filterwechsel ueber `steps` Rechenschritte blenden.
        pub fn with_fade(mut self, steps: usize) -> Self {
            self.fade_steps = steps;
            self
        }

        /// Loescht den Klang, der klingende Satz bleibt geladen. Nur, wenn
        /// [`Convolver::is_idle`] gilt.
        pub fn silence(&mut self) {
            let (front, loaded) = (self.front, self.levels.iter().map(|l| l.loaded[self.front]));
            let mut kept = [0; 4];
            kept.iter_mut().zip(loaded).for_each(|(k, n)| *k = n);
            self.reset();
            self.front = front;
            for (level, n) in self.levels.iter_mut().zip(kept) {
                level.slot = front;
                level.loaded[front] = n;
            }
        }

        /// Loescht den Klang und beide Saetze. Danach wird in Satz 0 geladen.
        pub fn reset(&mut self) {
            self.input.iter_mut().for_each(Line::clear);
            self.out.iter_mut().for_each(|o| o.fill(0.0));
            self.levels.iter_mut().for_each(Level::reset);
            (self.pos, self.count, self.front, self.next) = (0, 0, 0, None);
        }

        /// Ein Sample hinein und eines heraus. Wahr, wenn ein Block voll ist, dann muss
        /// [`Convolver::step`] folgen.
        pub fn tick(&mut self, x: [f32; 2]) -> ([f32; 2], bool) {
            let at = (self.count * self.block + self.pos) as u64;
            let mut y = [0.0; 2];
            for ((line, out), (x, y)) in self
                .input
                .iter_mut()
                .zip(&self.out)
                .zip(x.into_iter().zip(&mut y))
            {
                line.put(at, x);
                *y = out[self.pos];
            }
            self.run_later();
            self.pos += 1;
            let full = self.pos == self.block;
            if full {
                self.pos = 0;
                self.count += 1;
            }
            (y, full)
        }

        /// Rechnet die Stufen, die erst mit dem naechsten Block fertig sein muessen. Jede kommt an
        /// einer anderen Stelle des Blocks dran, damit sich die Arbeit verteilt.
        fn run_later(&mut self) {
            let quarter = [1, 2, 3].map(|q| q * self.block / 4);
            let Some(at) = quarter.iter().position(|q| *q == self.pos) else {
                return;
            };
            for level in self.levels.iter_mut().filter(|l| l.scale > 1) {
                if self.count < level.scale {
                    continue;
                }
                let step = self.count % level.scale;
                if level.split.is_none() {
                    if at == 0 {
                        level.run(step, &self.input, &mut self.bench);
                    }
                } else if at > 0 {
                    level.run_split(2 * step + at - 1, &self.input);
                }
            }
        }

        /// Kein Wechsel im Gang, der zweite Satz ist frei.
        pub fn is_idle(&self) -> bool {
            self.next.is_none()
        }

        /// Laenge der groessten FFT, die auf einmal gerechnet wird.
        #[cfg(test)]
        pub fn longest_fft(&self) -> usize {
            let longest = |l: &Level| l.split.as_ref().map_or(2 * l.size, |s| s.time.len());
            self.levels.iter().map(longest).max().unwrap_or(0)
        }

        /// Der klingende Satz.
        pub fn front(&self) -> usize {
            self.front
        }

        /// Gibt den zweiten Satz zum Fuellen frei. Nur, wenn [`Convolver::is_idle`] gilt.
        pub fn begin_next(&mut self) -> usize {
            let slot = 1 - self.front;
            self.next = Some(slot);
            for level in &mut self.levels {
                level.loaded[slot] = 0;
                level.ready = false;
            }
            slot
        }

        /// Laedt eine Partition der Antwort, zuerst links, dann rechts, in der Reihenfolge der
        /// Zeit. Grosse brauchen mehrere Aufrufe mit `piece` ab 0. Wahr, wenn sie fertig ist.
        pub fn load(
            &mut self,
            (slot, level, part): (usize, usize, usize),
            side: usize,
            x: &[f32],
            piece: usize,
        ) -> bool {
            let Some(level) = self.levels.get_mut(level) else {
                return true;
            };
            if part >= level.parts || x.len() != level.size {
                return true;
            }
            let scale = 0.5 / level.size as f32;
            if let (Some(split), Some(_)) = (&mut self.loader, &level.split) {
                let at = part * level.bins..(part + 1) * level.bins;
                split.analyse(piece, x, scale, &mut level.filters[slot][side][at]);
                if piece + 1 < PIECES {
                    return false;
                }
                if side == 1 {
                    level.loaded[slot] = part + 1;
                }
                return true;
            }
            let bench = &mut self.bench;
            let time = &mut bench.time[..2 * level.size];
            for (t, x) in time.iter_mut().zip(x) {
                *t = x * scale;
            }
            time[level.size..].fill(0.0);
            let spec = &mut bench.spec[..=level.size];
            let done = level
                .forward
                .process_with_scratch(time, spec, &mut bench.scratch);
            let filter = &mut level.filters[slot][side][part * level.bins..(part + 1) * level.bins];
            if done.is_ok() {
                filter.copy_from_slice(&spec[..level.bins]);
            } else {
                filter.fill(Complex32::default());
            }
            if side == 1 {
                level.loaded[slot] = part + 1;
            }
            true
        }

        /// Der neue Satz ist in dieser Stufe fertig, sie darf ueberblenden.
        pub fn finish(&mut self, level: usize) {
            if let Some(level) = self.levels.get_mut(level) {
                level.ready = true;
            }
        }

        /// Rechnet nach jedem vollen Block einen Schritt.
        pub fn step(&mut self) {
            for level in &mut self.levels {
                let step = self.count % level.scale;
                let piece = self.count / level.scale;
                if step == 0 && level.scale > 1 {
                    level.publish();
                }
                if step == 0 && piece > 0 {
                    level.start(piece - 1, self.next, self.fade_steps);
                }
                if level.scale == 1 {
                    if piece > 0 {
                        level.run(step, &self.input, &mut self.bench);
                    }
                    level.publish();
                }
            }
            for (side, out) in self.out.iter_mut().enumerate() {
                out.fill(0.0);
                for level in &self.levels {
                    let at = self.count % level.scale * self.block;
                    let [old, new] = [0, 1].map(|i| &level.play[i][side][at..at + self.block]);
                    let [from, to] = level.play_mix;
                    if to == 0.0 {
                        out.iter_mut().zip(old).for_each(|(o, x)| *o += x);
                        continue;
                    }
                    let slope = (to - from) / level.size as f32;
                    for (i, (o, (old, new))) in out.iter_mut().zip(old.iter().zip(new)).enumerate()
                    {
                        let mix = from + slope * (at + i) as f32;
                        *o += old + (new - old) * mix;
                    }
                }
            }
            if let Some(slot) = self.next
                && self.levels.iter().all(|l| l.slot == slot)
            {
                self.front = slot;
                self.next = None;
            }
        }
    }
}

/// Masse, Nachhallzeit und Verhalten in den Tiefen eines Raums.
struct Shape {
    metres: [f32; 3],
    decay: f32,
    /// Um diesen Anteil klingen die Tiefen langsamer ab.
    bass: f32,
}

const SHAPES: [Shape; 4] = [
    Shape {
        metres: [4.1, 3.3, 2.6],
        decay: 0.35,
        bass: 0.0,
    },
    Shape {
        metres: [9.1, 6.7, 3.9],
        decay: 0.7,
        bass: 0.05,
    },
    Shape {
        metres: [31.0, 21.0, 13.0],
        decay: 2.0,
        bass: 0.15,
    },
    Shape {
        metres: [53.0, 23.0, 19.0],
        decay: 3.8,
        bass: 0.2,
    },
];

/// Eine Spiegelquelle.
struct Image {
    /// Weg in Metern.
    metres: f32,
    bounces: u32,
}

/// Fruehe Reflexionen eines Raums in Originalgroesse.
struct Model {
    images: [Vec<Image>; 2],
    /// Weg des Direktschalls in Metern.
    direct: f32,
    /// Weg, bis zu dem die Liste vollstaendig ist.
    reach: f32,
    volume: f32,
}

impl Model {
    fn new(shape: &Shape) -> Self {
        let size = shape.metres;
        let volume: f32 = size.iter().product();
        let reach = (IMAGES * volume * 0.75 / PI).cbrt();
        // Lagen der Spiegelquellen je Achse gegen das Mikrofon: Abstand zum Quadrat, Wandtreffer.
        let axis = |ear: [f32; 3], i: usize| -> Vec<(f32, u32)> {
            let far = (reach / (2.0 * size[i])).ceil() as i32 + 1;
            (-far..=far)
                .flat_map(|n| [(n, 0), (n, 1)])
                .map(|(n, flip)| {
                    let source = if flip == 0 { SOURCE[i] } else { -SOURCE[i] };
                    let gap = (2.0 * n as f32 + source - ear[i]) * size[i];
                    (gap * gap, n.unsigned_abs() + (n - flip).unsigned_abs())
                })
                .filter(|(gap, _)| *gap < reach * reach)
                .collect()
        };
        let mut direct = reach;
        let images = EARS.map(|ear| {
            let [xs, ys, zs] = [0, 1, 2].map(|i| axis(ear, i));
            let mut images = Vec::new();
            for (x, nx) in &xs {
                for (y, ny) in &ys {
                    for (z, nz) in &zs {
                        let metres = (x + y + z).sqrt();
                        let bounces = nx + ny + nz;
                        if bounces == 0 {
                            direct = metres.min(direct);
                        } else if metres < reach {
                            images.push(Image { metres, bounces });
                        }
                    }
                }
            }
            images
        });
        Self {
            images,
            direct,
            reach,
            volume,
        }
    }
}

/// Einstellung, aus der eine Raumantwort folgt.
#[derive(Clone, Copy, PartialEq)]
struct Spec {
    room: usize,
    size: f32,
    length: f32,
    damping: f32,
}

impl Spec {
    fn shape(&self) -> &'static Shape {
        SHAPES.get(self.room).unwrap_or(&SHAPES[0])
    }

    /// Nachhallzeit der Mitten ohne Daempfung.
    fn decay(&self) -> f32 {
        let shape = self.shape();
        let longest = MAX_SECS * (1.0 - shape.bass);
        // Naehert sich der Grenze weich, sonst haette "Länge" bei grossen Raeumen einen toten Teil.
        let wanted = shape.decay * self.size * self.length;
        wanted / (1.0 + (wanted / longest).powi(4)).powf(0.25)
    }

    /// Zeit in Sekunden, in der `hz` um 60 dB abklingt.
    fn decay_at(&self, hz: f32) -> f32 {
        let low = 1.0 - self.shape().bass / (1.0 + (hz / 250.0).powi(2));
        // Waende schlucken Hoehen, die Luft erst recht.
        let x = hz / 4_000.0;
        let walls = 1.0 + 2.5 * self.damping * x * x.sqrt();
        1.0 / (low * walls / self.decay() + 1.0e-8 * hz * hz)
    }
}

/// Schreibt Raumantworten Stueck fuer Stueck in den Falter.
struct Writer {
    sr: f32,
    block: usize,
    inverse: Arc<dyn ComplexToReal<f32>>,
    window: Vec<f32>,
    spec: Vec<Complex32>,
    frame: Vec<f32>,
    scratch: Vec<Complex32>,
    /// Halbes Fenster des letzten Rahmens je Kanal.
    tails: [Vec<f32>; 2],
    hop: Vec<f32>,
    /// Gesammelte Spruenge fuer eine lange Partition je Kanal.
    parts: [Vec<f32>; 2],
    /// Betrag des Rauschens je Bin und sein Verlust je Sprung.
    level: Vec<f32>,
    loss: Vec<f32>,
    seeds: [u32; 2],
    slot: usize,
    settings: Option<Spec>,
    /// Naechster Auftrag, zwei je Sprung, und das Ende.
    job: usize,
    jobs: usize,
    /// Fertige Partition, die noch in die Faltung muss.
    load: Option<Load>,
    max_hops: usize,
    /// Verstaerkung der Reflexionen und Zeit, ab der nur noch Rauschen klingt.
    gain: f32,
    mixed: f32,
}

/// Stufe, Partition und wie viele Stuecke davon schon geladen sind.
#[derive(Clone, Copy)]
struct Load {
    level: usize,
    part: usize,
    piece: usize,
}

fn long_parts(sr: f32, block: usize) -> usize {
    let rest = (MAX_SECS * sr) as usize;
    let short = SHORT_HOPS * HOP * block;
    rest.saturating_sub(short)
        .div_ceil(SCALES[2] * block)
        .max(1)
}

impl Writer {
    fn new(sr: f32, block: usize) -> Self {
        let hop = HOP * block;
        let inverse = RealFftPlanner::new().plan_fft_inverse(2 * hop);
        let bins = ((BAND_HZ.1 * 2.0 * hop as f32 / sr) as usize).min(hop - 1) + 1;
        Self {
            sr,
            block,
            window: (0..2 * hop)
                .map(|i| ((i as f32 + 0.5) * PI / (2 * hop) as f32).sin())
                .collect(),
            spec: prefaulted_line(hop + 1),
            frame: prefaulted_line(2 * hop),
            scratch: prefaulted_line(inverse.get_scratch_len()),
            inverse,
            tails: [0, 1].map(|_| prefaulted_line(hop)),
            hop: prefaulted_line(hop),
            parts: [0, 1].map(|_| prefaulted_line(LONG_HOPS * hop)),
            level: prefaulted_line(bins),
            loss: prefaulted_line(bins),
            seeds: [1, 2],
            slot: 0,
            settings: None,
            job: 0,
            jobs: 0,
            load: None,
            max_hops: SHORT_HOPS + LONG_HOPS * long_parts(sr, block),
            gain: 0.0,
            mixed: 1.0,
        }
    }

    fn is_busy(&self) -> bool {
        self.job < self.jobs || self.load.is_some()
    }

    fn start(&mut self, slot: usize, settings: Spec, model: &Model) {
        self.slot = slot;
        self.settings = Some(settings);
        self.seeds = [0x9E37_79B9, 0x7F4A_7C15];
        self.tails.iter_mut().for_each(|t| t.fill(0.0));
        // Spiegelquellen bringen je Sekunde im Mittel diese Energie, unabhaengig von der Zeit.
        let density = 4.0 * PI * SOUND / (model.volume * settings.size.powi(3));
        // Mittlere Nachhallzeit ueber die Oktaven von 100 Hz bis 10 kHz.
        let decay = (0..16)
            .map(|i| settings.decay_at(100.0 * 100.0f32.powf(i as f32 / 15.0)))
            .sum::<f32>()
            / 16.0;
        self.gain = WET_LEVEL / (density * decay / (6.0 * LN_10)).sqrt();
        self.mixed = (model.reach - model.direct) * settings.size / SOUND;
        let hop = (HOP * self.block) as f32;
        // Zufallszahlen von -1 bis 1 haben je Teil die Leistung 1/3, die FFT summiert `2 * hop`.
        let start = self.gain * (density / self.sr * 1.5 / (2.0 * hop)).sqrt();
        let hz = self.sr / (2.0 * hop);
        for (i, (level, loss)) in self.level.iter_mut().zip(&mut self.loss).enumerate() {
            let f = i as f32 * hz;
            let edge = ((BAND_HZ.1 - f) / (BAND_HZ.1 - BAND_HZ.0)).clamp(0.0, 1.0);
            *loss = (-3.0 * LN_10 * hop / self.sr / settings.decay_at(f)).exp();
            *level = if i == 0 { 0.0 } else { start * edge };
        }
        let longest = settings.decay_at(0.0).max(settings.decay_at(200.0));
        let hops = (longest * 1.1 * self.sr / hop).ceil() as usize;
        let long = hops.saturating_sub(SHORT_HOPS).div_ceil(LONG_HOPS);
        self.job = 0;
        self.jobs = 2 * (SHORT_HOPS + LONG_HOPS * long).min(self.max_hops);
    }

    /// Anteil des Rauschens an der Leistung zur Zeit `t`.
    fn noise_share(&self, t: f32) -> f32 {
        smoothstep((t / self.mixed - NOISE_FROM) / (1.0 - NOISE_FROM))
    }

    /// Ein Sprung der Antwort eines Kanals.
    fn write_hop(&mut self, hop: usize, side: usize, model: &Model, settings: Spec) {
        let len = HOP * self.block;
        if side == 0 {
            for (level, loss) in self.level.iter_mut().zip(&self.loss) {
                *level *= loss;
                if *level < 1e-20 {
                    *level = 0.0;
                }
            }
        }
        let mut x = self.seeds[side];
        for (s, level) in self.spec.iter_mut().zip(&self.level) {
            x ^= x << 13;
            x ^= x >> 17;
            x ^= x << 5;
            let scale = level / 32_768.0;
            *s = Complex32::new(
                f32::from(x as u16 as i16) * scale,
                f32::from((x >> 16) as u16 as i16) * scale,
            );
        }
        self.seeds[side] = x;
        self.spec[self.level.len()..].fill(Complex32::default());
        let last = 2 * (hop + 1) == self.jobs;
        let done =
            self.inverse
                .process_with_scratch(&mut self.spec, &mut self.frame, &mut self.scratch);
        // Der letzte Rahmen entfaellt, die Antwort endet so mit einem halben Fenster.
        if done.is_err() || last {
            self.frame.fill(0.0);
        }
        for (f, w) in self.frame.iter_mut().zip(&self.window) {
            *f *= w;
        }
        let (rise, fall) = self.frame.split_at(len);
        let tail = &mut self.tails[side];
        for ((out, tail), (rise, fall)) in self.hop.iter_mut().zip(tail).zip(rise.iter().zip(fall))
        {
            *out = *tail + rise;
            *tail = *fall;
        }

        let from = (hop * len) as f32;
        if from / self.sr >= self.mixed + LEAD_SECS {
            return;
        }
        for i in 0..len {
            let share = self.noise_share((from + i as f32) / self.sr - LEAD_SECS);
            self.hop[i] *= share.sqrt();
        }
        let decay = settings.decay();
        let blur = (4.0 + 20.0 * settings.damping) * 1e-6;
        for image in &model.images[side] {
            let secs = (image.metres - model.direct) * settings.size / SOUND;
            let at = (secs + LEAD_SECS) * self.sr - from;
            // Jeder Wandtreffer macht den Impuls breiter, also dunkler.
            let n = image.bounces as f32;
            let width = (6.4e-11 + n * blur * blur).sqrt() * self.sr;
            let width = width.max(0.45);
            let (first, end) = ((at - 4.0 * width).ceil(), (at + 4.0 * width).floor());
            if end < 0.0 || first >= len as f32 {
                continue;
            }
            let share = 1.0 - self.noise_share(secs);
            let sign = if image.bounces % 2 == 0 { 1.0 } else { -1.0 };
            // Wechselnde Vorzeichen: sonst addierten sich alle Reflexionen in den Tiefen.
            let gain = sign * self.gain * share.sqrt() / (image.metres * settings.size)
                * (-3.0 * LN_10 * secs / decay).exp()
                / (width * TAU.sqrt());
            let range = first.max(0.0) as usize..(end as usize + 1).min(len);
            for (i, out) in self.hop[range.clone()].iter_mut().enumerate() {
                let x = ((range.start + i) as f32 - at) / width;
                *out += gain * (-0.5 * x * x).exp();
            }
        }
    }

    /// Ein kleines Stueck Arbeit: der naechste Sprung eines Kanals oder ein Teil der Partition, die
    /// er vollendet hat.
    fn advance(&mut self, models: &[Model; 4], conv: &mut Convolver) {
        let (Some(settings), true) = (self.settings, self.is_busy()) else {
            return;
        };
        if let Some(load) = &mut self.load {
            // Die Partition gehoert zum vorigen Sprung.
            let (hop, side) = ((self.job - 1) / 2, (self.job - 1) % 2);
            let len = SCALES[load.level] * self.block;
            let to = (self.slot, load.level, load.part);
            let x = &self.parts[side][..len];
            let done = conv.load(to, side, x, load.piece);
            load.piece += 1;
            if done {
                self.load = None;
                self.finish_levels(hop, side, conv);
            }
            return;
        }
        let (hop, side) = (self.job / 2, self.job % 2);
        let model = models.get(settings.room).unwrap_or(&models[0]);
        self.write_hop(hop, side, model, settings);
        self.job += 1;
        let len = HOP * self.block;
        if hop < HOP {
            for (i, x) in self.hop.chunks_exact(self.block).enumerate() {
                // Der allererste Block ist leer, dort steht noch keine Reflexion.
                if let Some(part) = (hop * HOP + i).checked_sub(1) {
                    conv.load((self.slot, 0, part), side, x, 0);
                }
            }
        } else {
            let (level, first, count) = if hop < SHORT_HOPS {
                (1, HOP, SCALES[1] / HOP)
            } else {
                (2, SHORT_HOPS, LONG_HOPS)
            };
            let (part, at) = ((hop - first) / count, (hop - first) % count);
            self.parts[side][at * len..(at + 1) * len].copy_from_slice(&self.hop);
            if at + 1 == count {
                self.load = Some(Load {
                    level,
                    part,
                    piece: 0,
                });
                return;
            }
        }
        self.finish_levels(hop, side, conv);
    }

    /// Meldet die Stufen, die mit dem Sprung `hop` vollstaendig sind.
    fn finish_levels(&self, hop: usize, side: usize, conv: &mut Convolver) {
        if side == 0 {
            return;
        }
        if hop + 1 == HOP {
            conv.finish(0);
        }
        if hop + 1 == SHORT_HOPS {
            conv.finish(1);
        }
        if !self.is_busy() {
            conv.finish(2);
        }
    }
}

/// Raumhall.
pub struct Room {
    values: [f32; PARAMS.len()],
    sr: f32,
    /// Vor dem ersten Sample springen alle Regler.
    primed: bool,
    models: [Model; 4],
    conv: Convolver,
    writer: Writer,
    /// Stelle im Block und Samples je Stueck Arbeit an der Raumantwort.
    pos: usize,
    pace: usize,
    cut: [Biquad; 2],
    predelay: [Line; 2],
    now: u64,
    /// Alte und neue Vorverzoegerung in Samples, dazwischen wird ueberblendet.
    taps: [usize; 2],
    fade: Ramp,
    width: Ramp,
    dry: Ramp,
    wet: Ramp,
}

impl Room {
    /// Baut den Effekt: Reflexionslisten aller Raeume und Speicher fuer die laengste Antwort.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(8_000.0, 768_000.0)
        } else {
            48_000.0
        };
        let block = conv::block_len(sr, BLOCK_SECS);
        let levels = [
            (SCALES[0], PARTS[0]),
            (SCALES[1], PARTS[1]),
            (SCALES[2], long_parts(sr, block)),
        ];
        let values = PARAMS.map(|p| p.default);
        let ramp = Ramp::new(0.0, ramp_len(GLIDE_SECS, sr));
        let mut fx = Self {
            values,
            sr,
            primed: false,
            models: SHAPES.each_ref().map(Model::new),
            conv: Convolver::new(block, &levels, TOP_HZ / sr),
            writer: Writer::new(sr, block),
            pos: 0,
            pace: (block / ADVANCES).max(1),
            cut: [0, 1].map(|_| Biquad::new(sr, FilterKind::HighPass, values[5], BUTTER2_Q, 0.0)),
            predelay: [0, 1].map(|_| Line::new((MAX_PREDELAY_MS * 0.001 * sr) as usize + 2)),
            now: 0,
            taps: [0; 2],
            fade: ramp,
            width: ramp,
            dry: ramp,
            wet: ramp,
        };
        fx.apply();
        fx
    }

    fn wanted(&self) -> Spec {
        let [room, size, length, _, damping, ..] = self.values;
        Spec {
            room: room as usize,
            size,
            length,
            damping,
        }
    }

    fn wanted_tap(&self) -> usize {
        let samples = (self.values[3] * 0.001 * self.sr).round() as usize;
        samples.min(self.predelay[0].len().saturating_sub(1))
    }

    fn apply(&mut self) {
        let [_, _, _, _, _, cut, width, mix] = self.values;
        for f in &mut self.cut {
            f.set_params(cut, BUTTER2_Q, 0.0);
        }
        self.width.set_target(width);
        self.dry.set_target((2.0 - 2.0 * mix).min(1.0));
        self.wet.set_target((2.0 * mix).min(1.0));
        if !self.primed {
            self.snap();
        }
    }

    fn snap(&mut self) {
        self.taps = [self.wanted_tap(); 2];
        self.fade.set_target(1.0);
        let ramps = [
            &mut self.fade,
            &mut self.width,
            &mut self.dry,
            &mut self.wet,
        ];
        ramps.into_iter().for_each(Ramp::snap);
        self.cut.iter_mut().for_each(Biquad::snap);
    }

    /// Eingang mit Vorverzoegerung.
    fn delayed(&mut self, input: [f32; 2]) -> [f32; 2] {
        let wanted = self.wanted_tap();
        if self.fade.is_settled() && wanted != self.taps[1] {
            self.taps = [self.taps[1], wanted];
            self.fade.set_target(0.0);
            self.fade.snap();
            self.fade.set_target(1.0);
        }
        let fade = self.fade.tick();
        let [old, new] = self.taps;
        let mut out = [0.0; 2];
        for ((o, x), (cut, line)) in out
            .iter_mut()
            .zip(input)
            .zip(self.cut.iter_mut().zip(&mut self.predelay))
        {
            line.put(self.now, cut.process_sample(x));
            let [old, new] = [old, new].map(|t| line.get(self.now.wrapping_sub(t as u64)));
            *o = old + (new - old) * fade;
        }
        self.now = self.now.wrapping_add(1);
        out
    }

    /// Beginnt eine neue Raumantwort, wenn sich Werte geaendert haben und die vorige klingt.
    fn begin(&mut self) {
        let wanted = self.wanted();
        if !self.writer.is_busy() && self.conv.is_idle() && self.writer.settings != Some(wanted) {
            // Die erste Antwort nach dem Start klingt schon, waehrend sie waechst.
            let slot = match self.writer.settings {
                None => self.conv.front(),
                Some(_) => self.conv.begin_next(),
            };
            let model = self.models.get(wanted.room).unwrap_or(&self.models[0]);
            self.writer.start(slot, wanted, model);
        }
    }
}

impl Effect for Room {
    fn reset(&mut self) {
        self.primed = false;
        self.snap();
        self.cut.iter_mut().for_each(Biquad::reset);
        self.predelay.iter_mut().for_each(Line::clear);
        self.now = 0;
        self.conv.reset();
        self.writer.settings = None;
        self.writer.jobs = 0;
        self.writer.job = 0;
        self.writer.load = None;
        self.pos = 0;
    }

    /// Baut den Effekt neu und allokiert, also nicht im Audio Thread aufrufen.
    fn set_sample_rate(&mut self, sr: f32) {
        if sr.is_finite() && sr >= 8_000.0 {
            let values = self.values;
            *self = Self::new(sr);
            self.values = values;
            self.apply();
        }
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let input = [*l, *r].map(|x| sanitize(x).clamp(-INPUT_LIMIT, INPUT_LIMIT));
            let [a, b] = self.delayed(input);
            let feed = [a * FEED.0 + b * FEED.1, b * FEED.0 + a * FEED.1];
            if self.pos == 0 {
                self.begin();
            }
            if self.pos.is_multiple_of(self.pace) {
                self.writer.advance(&self.models, &mut self.conv);
            }
            self.pos += 1;
            let (hall, full) = self.conv.tick(feed);
            if full {
                self.pos = 0;
                self.conv.step();
            }
            let mid = 0.5 * (hall[0] + hall[1]);
            let side = 0.5 * (hall[0] - hall[1]) * self.width.tick();
            let (dry, wet) = (self.dry.tick(), self.wet.tick());
            *l = sanitize(input[0] * dry + (mid + side) * wet);
            *r = sanitize(input[1] * dry + (mid - side) * wet);
        }
    }
}

impl RackEffect for Room {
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

    /// Die laengste Vorverzoegerung, die noch klingt, dazu der Weg bis zur ersten Reflexion.
    fn silent_gap_ms(&self) -> f32 {
        let tap = self.taps[0].max(self.taps[1]).max(self.wanted_tap());
        tap as f32 * 1_000.0 / self.sr + 100.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, rms, sine, to_db};

    const ROOM: usize = 0;
    const SIZE: usize = 1;
    const LENGTH: usize = 2;
    const PREDELAY: usize = 3;
    const DAMPING: usize = 4;
    const CUT: usize = 5;
    const WIDTH: usize = 6;
    const MIX: usize = 7;

    /// Vorgaben, nur Hall und ohne Hochpass, dazu `changes`.
    fn wet_at(sr: f32, changes: &[(usize, f32)]) -> Room {
        let mut fx = Room::new(sr);
        for &(i, v) in [(MIX, 1.0), (CUT, 20.0)].iter().chain(changes) {
            fx.set_param(i, v);
        }
        fx
    }

    fn wet(changes: &[(usize, f32)]) -> Room {
        wet_at(SR, changes)
    }

    fn impulse(fx: &mut Room, len: usize) -> [Vec<f32>; 2] {
        let mut x = [vec![0.0; len], vec![0.0; len]];
        x.iter_mut().for_each(|x| x[0] = 1.0);
        let [l, r] = &mut x;
        fx.process(l, r);
        x
    }

    fn spec(room: usize, length: f32, damping: f32) -> Spec {
        Spec {
            room,
            size: 1.0,
            length,
            damping,
        }
    }

    /// Rauschen mit etwa gleicher Leistung je Oktave, wie Musik.
    fn pink(len: usize, seed: u32) -> Vec<f32> {
        let mut poles = [0.0; 3];
        let mut x = noise(len, seed);
        for x in &mut x {
            let steps = [(0.997_65, 0.099), (0.963, 0.296_5), (0.57, 1.052_7)];
            for (p, (keep, add)) in poles.iter_mut().zip(steps) {
                *p = *p * keep + *x * add;
            }
            *x = 0.1 * (poles.iter().sum::<f32>() + *x * 0.185);
        }
        x
    }

    /// Abklingzeit in Sekunden aus der Energie, die nach jedem Zeitpunkt noch kommt.
    fn decay_secs(x: &[f32], sr: f32) -> f32 {
        let mut left: Vec<f64> = x.iter().map(|v| f64::from(*v).powi(2)).collect();
        for i in (0..left.len() - 1).rev() {
            left[i] += left[i + 1];
        }
        let at = |db: f64| {
            let goal = left[0] * 10f64.powf(db / 10.0);
            left.iter().position(|v| *v <= goal).unwrap() as f32
        };
        2.0 * (at(-35.0) - at(-5.0)) / sr
    }

    fn band_decay(x: &[f32], sr: f32, hz: f32) -> f32 {
        // Steil, sonst klingen am Ende nur noch die Nachbarn mit laengerer Zeit.
        let mut x = x.to_vec();
        for _ in 0..3 {
            Biquad::new(sr, FilterKind::BandPass, hz, 3.0, 0.0).process(&mut x);
        }
        decay_secs(&x, sr)
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Room::new(sr)));
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        checks::turn_every_knob(|| Box::new(Room::new(SR)));
    }

    #[test]
    fn partitions_add_up_to_the_plain_convolution_and_swap_filters() {
        // Die groesste FFT am Stueck, dann in Stuecken.
        for long in [usize::MAX, 2_048] {
            adds_up(long, 0.5);
            adds_up(long, 0.25);
        }
    }

    /// Oberhalb von `top` rechnet die Faltung nicht, dort bekommt sie auch nichts.
    fn adds_up(long: usize, top: f32) {
        let noise = |len: usize, seed: u32| {
            let mut x = noise(len, seed);
            if top < 0.5 {
                for q in [0.52, 0.6, 0.9, 2.56] {
                    Biquad::new(SR, FilterKind::LowPass, 0.3 * top * SR, q, 0.0).process(&mut x);
                }
            }
            x
        };
        const BLOCK: usize = 16;
        let levels = [(1, 15), (8, 14), (64, 2)];
        let answers = [noise(4_080, 1), noise(4_080, 2)];
        let mut conv = Convolver::with_long(BLOCK, &levels, top, long);
        let fill = |conv: &mut Convolver, slot: usize, h: &[f32]| {
            let mut at = 0;
            for (level, (scale, parts)) in levels.into_iter().enumerate() {
                for part in 0..parts {
                    let next = at + scale * BLOCK;
                    for side in 0..2 {
                        let mut piece = 0;
                        let to = (slot, level, part);
                        while !conv.load(to, side, &h[at..next], piece) {
                            piece += 1;
                        }
                    }
                    at = next;
                }
                conv.finish(level);
            }
            assert_eq!(at, h.len());
        };
        fill(&mut conv, 0, &answers[0]);
        let input = [noise(18_000, 3), noise(18_000, 4)];
        let mut out = [vec![], vec![]];
        for i in 0..18_000 {
            if i == 6_003 {
                let slot = conv.begin_next();
                fill(&mut conv, slot, &answers[1]);
            }
            let (y, full) = conv.tick([input[0][i], input[1][i]]);
            out.iter_mut().zip(y).for_each(|(o, y)| o.push(y));
            if full {
                conv.step();
            }
        }
        assert!(conv.is_idle() && conv.front() == 1);
        let plain = |side: usize, h: &[f32], at: usize| -> f32 {
            let x = &input[side][..(at + 1).saturating_sub(BLOCK)];
            x.iter().rev().zip(h).map(|(x, h)| x * h).sum()
        };
        // Die Kanten der Partitionen reichen ueber `top`, gekuerzt fehlt davon etwas: im Hoerbereich
        // rund -65 dB, der Rest liegt oberhalb.
        let limit = if top < 0.5 {
            0.01 * out[0].iter().fold(0.0f32, |a, v| a.max(v.abs()))
        } else {
            2e-3
        };
        for (side, out) in out.iter().enumerate() {
            for (range, h) in [(0..6_000, &answers[0]), (12_000..18_000, &answers[1])] {
                for at in range.step_by(37) {
                    let (is, goal) = (out[at], plain(side, h, at));
                    assert!((is - goal).abs() < limit, "{side} {at}: {is} statt {goal}");
                }
            }
        }
    }

    /// Eine grosse FFT am Stueck braucht laenger, als ein Block von 64 Samples dauert.
    #[test]
    fn no_step_computes_a_long_fft() {
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let longest = Room::new(sr).conv.longest_fft();
            assert!(longest <= 16_384, "{sr}: {longest}");
        }
    }

    #[test]
    fn the_dry_signal_passes_at_once_and_unchanged() {
        let mut fx = Room::new(SR);
        fx.set_param(MIX, 0.0);
        let input = [noise(9_600, 1), noise(9_600, 2)];
        let [mut l, mut r] = input.clone();
        fx.process(&mut l, &mut r);
        assert_eq!([l, r], input);
        assert_eq!(fx.latency_samples(), 0);
    }

    #[test]
    fn every_room_decays_in_its_time() {
        for (room, length) in [(0, 1.0), (1, 1.0), (2, 0.4), (3, 0.3)] {
            let goal = spec(room, length, 0.4);
            let mut fx = wet(&[(ROOM, room as f32), (LENGTH, length)]);
            let [l, _] = impulse(&mut fx, (goal.decay() * 1.3 * SR) as usize);
            for hz in [500.0, 4_000.0] {
                let ratio = band_decay(&l, SR, hz) / goal.decay_at(hz);
                assert!((ratio - 1.0).abs() < 0.15, "{room} {hz} Hz: {ratio}");
            }
        }
    }

    #[test]
    fn damping_shortens_the_highs_only() {
        let decay = |damping: f32, hz: f32| {
            let [l, _] = impulse(&mut wet(&[(DAMPING, damping)]), 40_000);
            band_decay(&l, SR, hz)
        };
        assert!((decay(1.0, 300.0) / decay(0.0, 300.0) - 1.0).abs() < 0.12);
        assert!(decay(1.0, 5_000.0) < 0.4 * decay(0.0, 5_000.0));
    }

    #[test]
    fn reflections_come_where_the_box_puts_them() {
        for size in [0.5, 1.0, 1.5] {
            let model = Model::new(&SHAPES[2]);
            let [l, r] = impulse(
                &mut wet(&[(ROOM, 2.0), (SIZE, size), (DAMPING, 0.0)]),
                4_800,
            );
            for (x, images) in [l, r].iter().zip(&model.images) {
                let first = images.iter().map(|i| i.metres).fold(f32::MAX, f32::min);
                let at = ((first - model.direct) * size / SOUND + LEAD_SECS) * SR;
                let onset = x.iter().position(|v| v.abs() > 1e-3).unwrap() as f32;
                assert!((onset - at).abs() < 4.0, "{size}: {onset} statt {at}");
            }
        }
    }

    #[test]
    fn single_echoes_turn_into_a_dense_tail() {
        // Anteil der Werte ausserhalb der Standardabweichung, bei dichtem Rauschen 0,317.
        let [l, _] = impulse(&mut wet(&[(ROOM, 2.0), (DAMPING, 0.0)]), 24_000);
        let density = |from: usize| {
            let part = &l[from..from + 960];
            let sigma = rms(part);
            part.iter().filter(|v| v.abs() > sigma).count() as f32 / 960.0 / 0.317
        };
        assert!(density(400) < 0.5, "{}", density(400));
        for from in [7_200, 12_000, 20_000] {
            assert!(density(from) > 0.85, "ab {from}: {}", density(from));
        }
    }

    #[test]
    fn the_energy_falls_without_a_step_from_echoes_to_noise() {
        // Die Uebergabe und die Grenzen der Partitionen duerfen nicht als Stufe zu hoeren sein.
        let [l, r] = impulse(&mut wet(&[(ROOM, 2.0), (DAMPING, 0.0)]), 33_600);
        let mut bands = [l, r];
        for x in &mut bands {
            Biquad::new(SR, FilterKind::LowPass, 2_000.0, 0.7, 0.0).process(x);
        }
        let rate = -60.0 / spec(2, 1.0, 0.0).decay_at(1_000.0);
        let db: Vec<f32> = (0..14)
            .map(|i| {
                let part = 2_400 * i..2_400 * (i + 1);
                let power: f32 = bands.iter().map(|x| rms(&x[part.clone()]).powi(2)).sum();
                10.0 * power.log10() - rate * 0.05 * i as f32
            })
            .collect();
        let mean = db.iter().sum::<f32>() / 14.0;
        assert!(db.iter().all(|v| (v - mean).abs() < 3.0), "{db:?}");
    }

    #[test]
    fn the_level_does_not_depend_on_room_or_length() {
        for changes in [
            [(ROOM, 0.0), (LENGTH, 1.0)],
            [(ROOM, 1.0), (LENGTH, 0.4)],
            [(ROOM, 2.0), (LENGTH, 0.4)],
            [(ROOM, 3.0), (LENGTH, 0.3)],
        ] {
            let (mut l, mut r) = (pink(72_000, 3), pink(72_000, 4));
            let input = rms(&l[48_000..]);
            wet(&changes).process(&mut l, &mut r);
            let db = to_db(rms(&l[48_000..]) / input / WET_LEVEL);
            // Der Sollpegel gilt fuer gleiche Leistung je Oktave von 100 Hz bis 10 kHz.
            assert!((db + 1.7).abs() < 1.0, "{changes:?}: {db}");
        }
    }

    #[test]
    fn a_new_room_takes_over_completely() {
        let input = [noise(48_000, 5), noise(48_000, 6)];
        let run = |fx: &mut Room, from: usize, to: usize| {
            let [mut l, mut r] = input.each_ref().map(|x| x[from..to].to_vec());
            fx.process(&mut l, &mut r);
            l
        };
        let mut fx = wet(&[(ROOM, 1.0)]);
        run(&mut fx, 0, 14_000);
        for (i, v) in [(ROOM, 0.0), (SIZE, 1.3), (DAMPING, 0.1)] {
            fx.set_param(i, v);
        }
        run(&mut fx, 14_000, 40_000);
        let moved = run(&mut fx, 40_000, 48_000);
        let mut fresh = wet(&[(ROOM, 0.0), (SIZE, 1.3), (DAMPING, 0.1)]);
        run(&mut fresh, 0, 40_000);
        let goal = run(&mut fresh, 40_000, 48_000);
        let error: Vec<f32> = moved.iter().zip(&goal).map(|(a, b)| a - b).collect();
        assert!(to_db(rms(&error) / rms(&goal)) < -80.0);
    }

    #[test]
    fn reset_and_block_sizes_leave_no_trace() {
        let input = [noise(40_000, 7), noise(40_000, 8)];
        let changes = [(ROOM, 3.0), (PREDELAY, 30.0)];
        let [mut l, mut r] = input.clone();
        let mut fresh = wet(&changes);
        fresh.process(&mut l, &mut r);

        let mut fx = wet(&[(ROOM, 0.0)]);
        let [mut a, mut b] = input.clone();
        fx.process(&mut a[..20_000], &mut b[..20_000]);
        changes.iter().for_each(|&(i, v)| fx.set_param(i, v));
        // Mitten im Wechsel.
        fx.process(&mut a[20_000..23_000], &mut b[20_000..23_000]);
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

    /// Der Wechsel des Raums rechnet ueber viele Bloecke. Ein `reset` an beliebiger Stelle darf
    /// nichts davon uebrig lassen, auch nicht bei hohen Raten mit ihren gekuerzten Bins.
    #[test]
    fn a_reset_during_a_change_leaves_no_trace_at_high_rates() {
        let input = [noise(24_000, 7), noise(24_000, 8)];
        let changes = [(ROOM, 3.0), (SIZE, 1.3)];
        let play = |fx: &mut Room| {
            let [mut l, mut r] = input.clone();
            fx.process(&mut l, &mut r);
            (l, r)
        };
        for sr in [96_000.0, 192_000.0] {
            let want = play(&mut wet_at(sr, &changes));
            for stop in [65, 1_001, 4_003, 11_007] {
                let mut fx = wet_at(sr, &[(ROOM, 0.0)]);
                let [mut l, mut r] = input.clone();
                let (l, r) = (&mut l[..8_000 + stop], &mut r[..8_000 + stop]);
                fx.process(&mut l[..8_000], &mut r[..8_000]);
                changes.iter().for_each(|&(i, v)| fx.set_param(i, v));
                fx.process(&mut l[8_000..], &mut r[8_000..]);
                fx.reset();
                assert!(play(&mut fx) == want, "{sr} Hz, reset nach {stop}");
            }
        }
    }

    #[test]
    fn every_sample_rate_gives_the_same_room() {
        let mut first = None;
        for sr in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut fx = wet_at(sr, &[(ROOM, 0.0)]);
            let [l, _] = impulse(&mut fx, (0.4 * sr) as usize);
            assert!(l[..(0.003 * sr) as usize].iter().all(|v| v.abs() < 1e-3));
            let ratio = band_decay(&l, sr, 1_000.0) / spec(0, 1.0, 0.4).decay_at(1_000.0);
            assert!((ratio - 1.0).abs() < 0.15, "{sr}: {ratio}");
            // Der Pegel eines Impulses in einem festen Band sinkt mit der Dauer eines Samples.
            let mut low = l.clone();
            Biquad::new(sr, FilterKind::LowPass, 2_000.0, 0.7, 0.0).process(&mut low);
            let db = 10.0 * (low.iter().map(|v| v * v).sum::<f32>() * sr).log10();
            let change = db - *first.get_or_insert(db);
            assert!(change.abs() < 1.5, "{sr}: {change}");
        }
    }

    #[test]
    fn predelay_shifts_the_hall_and_counts_as_silent_gap() {
        let onset = |ms: f32| {
            let [l, _] = impulse(&mut wet(&[(PREDELAY, ms)]), 12_000);
            l.iter().position(|v| v.abs() > 1e-3).unwrap()
        };
        assert_eq!(onset(150.0), onset(0.0) + 7_200);
        assert!(wet(&[(PREDELAY, 150.0)]).silent_gap_ms() * 48.0 > onset(150.0) as f32);
    }

    #[test]
    fn width_goes_from_mono_to_independent_sides() {
        let [l, r] = impulse(&mut wet(&[]), 24_000);
        let product: f32 = l.iter().zip(&r).map(|(a, b)| a * b).sum();
        let similar = product / (rms(&l) * rms(&r) * 24_000.0);
        assert!(similar.abs() < 0.25, "{similar}");
        let (mut l, mut r) = (noise(9_600, 1), noise(9_600, 2));
        wet(&[(WIDTH, 0.0)]).process(&mut l, &mut r);
        assert_eq!(l, r);
    }

    #[test]
    fn the_high_pass_keeps_bass_out_of_the_hall() {
        let level = |cut: f32| {
            let (mut l, mut r) = (sine(60.0, 24_000), sine(60.0, 24_000));
            wet(&[(ROOM, 0.0), (CUT, cut)]).process(&mut l, &mut r);
            rms(&l[14_400..])
        };
        assert!(to_db(level(500.0) / level(20.0)) < -30.0);
    }

    #[test]
    fn defaults_keep_the_level() {
        let input = noise(48_000, 5);
        let (mut l, mut r) = (input.clone(), noise(48_000, 6));
        Room::new(SR).process(&mut l, &mut r);
        let change = to_db(rms(&l[24_000..]) / rms(&input[24_000..]));
        assert!((0.0..3.0).contains(&change), "{change}");
    }

    #[test]
    fn moving_the_room_all_the_time_stays_smooth() {
        let (mut l, mut r) = (sine(100.0, 48_000), sine(100.0, 48_000));
        let mut fx = wet(&[(ROOM, 1.0)]);
        for (i, (l, r)) in l.chunks_mut(480).zip(r.chunks_mut(480)).enumerate() {
            fx.set_param(SIZE, 0.5 + 0.01 * i as f32);
            fx.set_param(DAMPING, 1.0 - 0.01 * i as f32);
            fx.process(l, r);
        }
        // Ein Sinus von 100 Hz mit Spitze 1 macht Schritte von 0,013.
        assert!(
            max_step(&l) < 0.05 && rms(&l[4_800..]) > 0.1,
            "{}",
            max_step(&l)
        );
    }

    #[test]
    fn a_longer_room_is_always_longer() {
        for (room, shape) in SHAPES.iter().enumerate() {
            for size in [0.5, 1.0, 1.5] {
                let decay = |length| {
                    let spec = Spec {
                        room,
                        size,
                        length,
                        damping: 0.4,
                    };
                    spec.decay()
                };
                let longest = MAX_SECS * (1.0 - shape.bass);
                for step in 3..15 {
                    let (short, long) = (decay(step as f32 * 0.1), decay((step + 1) as f32 * 0.1));
                    assert!(
                        long > short * 1.001 && long < longest,
                        "{room} {size} {step}"
                    );
                }
            }
        }
    }
}
