//! Equalizer ohne Phasendrehung.
//!
//! Verfahren: Aus den Reglern folgt der gewuenschte Betrag je Frequenz (Kennlinien analoger
//! Filter, die auch kurz vor der halben Abtastrate nicht gestaucht sind). Seine Ruecktransformation
//! ist eine symmetrische Impulsantwort, sie verzoegert alle Frequenzen gleich lang und dreht keine
//! Phase. Gefaltet wird in Partitionen (Modul `conv` des Raumhalls).
//!
//! Latenz: Die Antwort ist rund 85 ms lang, ihre Mitte liegt nach 43 ms, dazu kommt ein Block der
//! Faltung: 2176 Samples oder 45 ms bei 48 kHz (49 ms bei 44,1 kHz). Die Laenge bestimmt, was in
//! den Tiefen moeglich ist: Was laenger als 43 ms nachklingt, passt nicht hinein. Hochpass und
//! Tiefen Kuhschwanz stimmen im Durchlass ab 40 Hz auf ein halbes dB, Glocken mit Q bis 1,5 ab
//! 60 Hz auf etwa 1 dB (bei Raten unter 44,1 kHz ist die Antwort kuerzer und ungenauer). Schmale
//! tiefe Glocken fallen flacher aus: +12 dB bei 100 Hz ergeben mit Q 3 noch 11 dB, mit Q 5 noch
//! 9 dB, ab 400 Hz stimmt auch Q 8. Ein Hochpass bei 25 Hz wird etwas sanfter. Mit der halben
//! Latenz laegen diese Grenzen eine Oktave hoeher, und gerade die Tiefen sind der Grund fuer
//! solch einen EQ. Das Doppelte stoerte beim Abspielen spuerbar.
//!
//! Ein bewegter Regler berechnet das Filter neu, verteilt auf neun Bloecke von unter 3 ms, und
//! blendet in rund 20 ms ueber. Alle Filter haben dieselbe Phase, deshalb entspricht jeder
//! Zwischenstand der Blende einem Filter dazwischen, ohne Kerben. Nach dem Start entsteht das
//! erste Filter ebenso. Fertig ist es, bevor das erste Signal die Latenz durchlaufen hat.
//!
//! Wie bei jedem linearphasigen Filter klingt bei steilen Einstellungen in den Tiefen etwas vor
//! dem Anschlag, hoechstens 43 ms.

use super::room::conv::{Convolver, block_len};
use super::{Param, RackEffect, Unit};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner};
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
/// Laengste Dauer einer Partition in Sekunden.
const BLOCK_SECS: f32 = 0.003;
/// Laenge der Antwort in Partitionen.
const PARTS: usize = 32;
/// Schritte fuer den Betrag und Partitionen je Schritt danach.
const CURVE_STEPS: usize = 4;
const PARTS_PER_STEP: usize = 8;
const STEPS: usize = CURVE_STEPS + 1 + PARTS / PARTS_PER_STEP;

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
    /// Kehrwert des Quadrats der Grenzfrequenz, 0 ist aus.
    low_cut: f32,
    /// Quadrat des Kehrwerts der Grenzfrequenz, 0 ist aus.
    high_cut: f32,
}

impl Curve {
    fn new(values: &[f32; PARAMS.len()]) -> Self {
        let [low_cut, high_cut, bands @ ..] = *values;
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
            low_cut: if low_cut > LOW_CUT_OFF {
                low_cut * low_cut
            } else {
                0.0
            },
            high_cut: if high_cut < HIGH_CUT_OFF {
                1.0 / (high_cut * high_cut)
            } else {
                0.0
            },
        }
    }

    /// Betrag bei `hz`. Hochpass und Tiefpass fallen mit 24 dB je Oktave.
    fn gain(&self, hz: f32) -> f32 {
        let x = hz * hz;
        let mut power: f32 = self.bands.iter().map(|b| b.power(x)).product();
        if self.low_cut > 0.0 {
            let r = (x / self.low_cut).powi(2);
            let r = r * r;
            power *= r / (1.0 + r);
        }
        if self.high_cut > 0.0 {
            power /= 1.0 + (x * self.high_cut).powi(4);
        }
        power.sqrt()
    }
}

/// Equalizer ohne Phasendrehung.
pub struct LinearEq {
    values: [f32; PARAMS.len()],
    sr: f32,
    block: usize,
    conv: Convolver,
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
        let block = block_len(sr, BLOCK_SECS);
        let len = PARTS * block;
        let inverse = RealFftPlanner::new().plan_fft_inverse(len);
        let values = PARAMS.map(|p| p.default);
        Self {
            values,
            sr,
            block,
            conv: Convolver::new(block, &[(1, PARTS)], 0.5),
            spec: prefaulted_line(len / 2 + 1),
            answer: prefaulted_line(len),
            scratch: prefaulted_line(inverse.get_scratch_len()),
            inverse,
            built: None,
            curve: Curve::new(&values),
            slot: 0,
            step: STEPS,
        }
    }

    /// Ein Stueck der Sollkurve als Spektrum.
    fn write_curve(&mut self, part: usize) {
        let bins = self.spec.len();
        let hz = self.sr / self.answer.len() as f32;
        let (from, to) = (bins * part / CURVE_STEPS, bins * (part + 1) / CURVE_STEPS);
        let scale = 1.0 / self.answer.len() as f32;
        for (i, s) in self.spec[from..to].iter_mut().enumerate() {
            let bin = from + i;
            // Eine halbe Laenge Verzoegerung dreht jedes zweite Bin um.
            let sign = if bin.is_multiple_of(2) { scale } else { -scale };
            *s = Complex32::new(self.curve.gain(bin as f32 * hz) * sign, 0.0);
        }
    }

    /// Antwort mit weichem Rand, die Mitte liegt bei der halben Laenge.
    fn write_answer(&mut self) {
        let done =
            self.inverse
                .process_with_scratch(&mut self.spec, &mut self.answer, &mut self.scratch);
        if done.is_err() {
            self.answer.fill(0.0);
        }
        let quarter = self.answer.len() / 4;
        let (rise, fall) = self.answer.split_at_mut(2 * quarter);
        // Das Sample 0 hat rechts keinen Partner und faellt weg.
        for (i, x) in rise.iter_mut().take(quarter).enumerate() {
            *x *= edge(i, quarter);
        }
        for (i, x) in fall.iter_mut().rev().take(quarter).enumerate() {
            *x *= edge(i + 1, quarter);
        }
    }

    /// Nach jedem Block ein Stueck des neuen Filters und ein Schritt der Faltung.
    fn advance(&mut self) {
        if self.step == STEPS && self.conv.is_idle() && self.built != Some(self.values) {
            self.slot = match self.built {
                None => self.conv.front(),
                Some(_) => self.conv.begin_next(),
            };
            self.built = Some(self.values);
            self.curve = Curve::new(&self.values);
            self.step = 0;
        }
        if self.step < STEPS {
            if let Some(first) = self.step.checked_sub(CURVE_STEPS + 1) {
                let first = first * PARTS_PER_STEP;
                let parts = self.answer.chunks_exact(self.block).enumerate();
                for (part, x) in parts.skip(first).take(PARTS_PER_STEP) {
                    for side in 0..2 {
                        self.conv.load(self.slot, 0, part, side, x);
                    }
                }
            } else if self.step == CURVE_STEPS {
                self.write_answer();
            } else {
                self.write_curve(self.step);
            }
            self.step += 1;
            if self.step == STEPS {
                self.conv.finish(0);
            }
        }
        self.conv.step();
    }
}

/// Rand des Fensters, 0 bei 0 und 1 bei `len`.
fn edge(i: usize, len: usize) -> f32 {
    (i as f32 / len as f32 * 0.5 * PI).sin().powi(2)
}

impl Effect for LinearEq {
    fn reset(&mut self) {
        self.conv.reset();
        self.built = None;
        self.step = STEPS;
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
            let (out, full) = self.conv.tick(input);
            if full {
                self.advance();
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

    /// Halbe Laenge der Antwort und ein Block der Faltung.
    fn latency_samples(&self) -> usize {
        (PARTS / 2 + 1) * self.block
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
        let (mut l, mut r) = (vec![0.0; 4 * latency], vec![0.0; 4 * latency]);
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
    fn the_latency_is_between_40_and_60_ms_at_every_rate() {
        for sr in [44_100.0, 48_000.0, 88_200.0, 96_000.0, 176_400.0, 192_000.0] {
            let fx = LinearEq::new(sr);
            let ms = fx.latency_samples() as f32 * 1_000.0 / sr;
            assert!((40.0..60.0).contains(&ms), "{sr}: {ms}");
        }
    }

    #[test]
    fn the_answer_is_symmetric_so_the_phase_is_linear() {
        for sr in [44_100.0, 48_000.0, 192_000.0] {
            let x = answer(sr, &BUSY);
            let centre = build(sr, &[]).latency_samples();
            for i in 1..centre {
                let (a, b) = (x[centre - i], x[centre + i]);
                assert!((a - b).abs() < 1e-6, "{sr} {i}: {a} {b}");
            }
            for hz in [100.0, 300.0, 1_000.0, 4_000.0, 12_000.0] {
                let (re, im) = response(&x, sr, hz, centre);
                assert!(im.atan2(re).abs() < 1e-3, "{sr} {hz}");
            }
        }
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
                let goal = to_db(curve.gain(hz));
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
            (vec![(0, 100.0)], 100.0, -3.01),
            (vec![(0, 100.0)], 50.0, -24.1),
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
            (60.0, 1.5, 0.0..0.5),
            (100.0, 3.0, 0.5..1.5),
            (100.0, 5.0, 2.0..3.5),
            (400.0, 8.0, 0.0..0.5),
        ] {
            let is = 12.0 - level(&[(4, 12.0), (5, hz), (6, q)], hz);
            assert!(loss.contains(&is), "{hz} Hz, Q {q}: {is}");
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
        // Neun Schritte Rechnung, acht Schritte Blende und bis zu zwei Bloecke Wartezeit.
        for i in 9_001 + 19 * 128..24_000 {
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
}
