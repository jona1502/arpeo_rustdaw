//! Lautheit mit fester Obergrenze.
//!
//! Die Schwelle bestimmt, wie weit das Signal angehoben wird: alles, was an ihr liegt, landet an
//! der Obergrenze, alles darueber wird abgesenkt.
//!
//! Verfahren: Der Eingang wird auf die Schwelle bezogen. Ein Interpolationsfilter schaetzt drei
//! Zwischenwerte je Sample (vierfache Rate) und findet so auch Spitzen, die erst der Wandler
//! zwischen den Samples erzeugt. Aus der groessten Spitze beider Kanaele folgt die noetige
//! Absenkung. Ein gleitendes Minimum ueber die Vorausschau, die Rueckstellung und ein gleitender
//! Mittelwert machen daraus einen weichen Verlauf, der fertig ist, bevor die Spitze den Ausgang
//! erreicht. Zuletzt begrenzt eine harte Klemme jedes Sample auf die Obergrenze, sie trifft nur
//! Rundungsfehler.
//!
//! Das Minimum reicht 9 ms weiter zurueck als der Mittelwert. Zwischen den Halbwellen eines
//! Basstons bleibt die Absenkung so stehen und verzerrt ihn nicht. Dafuer brauchte es sonst eine
//! lange Vorausschau, hier genuegen 0,5 ms und 16 Samples fuer das Interpolationsfilter.
//!
//! Automatik: Neben der schnellen Rueckstellung laeuft ein traeger Mittelwert der noetigen
//! Absenkung mit. Nach einer einzelnen Spitze kehrt der Pegel schnell zurueck, bei dauernder
//! Absenkung nur bis zu diesem Mittelwert, das Pumpen bleibt klein.
//!
//! Genauigkeit: Samples ueberschreiten die Obergrenze nie. Zwischen den Werten der vierfachen
//! Rate schaetzt eine Parabel den Scheitel, dazu kommt eine Reserve von 0,1 dB. Mit 16 facher
//! Rate gemessen bleibt Material bis 19 kHz unter der Obergrenze, nur weisses Rauschen bis zur
//! halben Abtastrate liegt knapp 0,2 dB darueber (Test: Toleranz 0,25 dB, 96 Stuetzstellen).
//!
//! Dither: Dreieckfoermiges Rauschen vor dem Runden auf 16 oder 24 Bit. Bei Stille schweigt es
//! nach 100 ms, damit die Spur einschlafen kann.

use super::oversample::design;
use super::{Param, RackEffect, Unit};
use crate::effect::{Effect, prefaulted_line};
use crate::sanitize::sanitize;
use crate::smooth::{Ramp, coef, ramp_len};
use std::collections::VecDeque;

/// Regler, die Reihenfolge ist Teil der Projektdatei.
pub const PARAMS: [Param; 5] = [
    Param::linear("Schwelle", (-24.0, 0.0), -3.0, Unit::Db),
    Param::linear("Obergrenze", (-12.0, 0.0), -1.0, Unit::Db),
    Param::log("Release", (1.0, 1_000.0), 80.0, Unit::Ms),
    Param::toggle("Automatik", true),
    Param::choice("Dither", &["Aus", "16 Bit", "24 Bit"], 0),
];

const GLIDE_SECS: f32 = 0.02;
const LOOKAHEAD_SECS: f32 = 0.000_5;
/// So lange bleibt eine Absenkung mindestens stehen, fast eine halbe Periode von 50 Hz.
const HOLD_SECS: f32 = 0.009;
/// Laenge des Interpolationsfilters je Zwischenwert und wie viele Samples davon hinter dem
/// Zwischenwert liegen. Das ist seine Verzoegerung.
const TAPS: usize = 64;
const AHEAD: usize = 16;
/// Bis zu diesem Anteil der Abtastrate schaetzt das Filter genau.
const PASS: f64 = 0.48;
/// Zwischenwerte je Sample.
const PHASES: usize = 3;
/// Ziel der Absenkung, 0,1 dB unter der Obergrenze.
const TARGET: f32 = 0.988_553;
/// So viel traeger als die Rueckstellung ist der Mittelwert der Automatik, hoechstens 3 s.
const SLOW_RATIO: f32 = 8.0;
const INPUT_LIMIT: f32 = 1_000.0;
const SEED: u32 = 0x9E37_79B9;

/// Koeffizienten der Zwischenwerte bei 1/4, 2/4 und 3/4, das spaeteste Sample zuletzt.
fn interpolators() -> [[f32; TAPS]; PHASES] {
    std::array::from_fn(|p| {
        let between = (p + 1) as f64 / (PHASES + 1) as f64;
        let taps = design::<TAPS>(AHEAD as f64 - between, PASS, 0.5);
        std::array::from_fn(|i| taps[TAPS - 1 - i] as f32)
    })
}

/// Spitzenmesser eines Kanals. Der Verlauf steht doppelt, damit jedes Fenster am Stueck liegt.
struct TruePeak {
    history: [f32; TAPS * 2],
    pos: usize,
    /// Letzter Zwischenwert vor dem aktuellen Sample.
    before: f32,
}

/// Scheitel der Parabel durch drei Werte, wenn der mittlere der groesste ist, sonst sein Betrag.
fn vertex(a: f32, b: f32, c: f32) -> f32 {
    let top = b.abs();
    let (a, c) = (a * b.signum(), c * b.signum());
    let bend = 2.0 * top - a - c;
    if top >= a && top >= c && bend > 1e-9 {
        top + (a - c) * (a - c) / (8.0 * bend)
    } else {
        top
    }
}

impl TruePeak {
    fn new() -> Self {
        Self {
            history: [0.0; TAPS * 2],
            pos: 0,
            before: 0.0,
        }
    }

    /// Groesster Betrag vom Sample vor [`AHEAD`] Schritten bis zum naechsten, beide eingeschlossen.
    fn push(&mut self, x: f32, table: &[[f32; TAPS]; PHASES]) -> f32 {
        for i in [self.pos, self.pos + TAPS] {
            if let Some(slot) = self.history.get_mut(i) {
                *slot = x;
            }
        }
        self.pos = (self.pos + 1) % TAPS;
        let window = self.history.get(self.pos..).unwrap_or(&[]);
        let mut between = [0.0; PHASES];
        for (v, row) in between.iter_mut().zip(table) {
            // Vier Teilsummen, das rechnet der Compiler parallel.
            let mut sums = [0.0f32; 4];
            for (a, b) in window.as_chunks::<4>().0.iter().zip(row.as_chunks::<4>().0) {
                for ((s, x), y) in sums.iter_mut().zip(a).zip(b) {
                    *s += x * y;
                }
            }
            *v = sums.iter().sum();
        }
        let sample = |i: usize| window.get(i).copied().unwrap_or(0.0);
        let [first, second, third] = between;
        let line = [
            self.before,
            sample(TAPS - 1 - AHEAD),
            first,
            second,
            third,
            sample(TAPS - AHEAD),
        ];
        self.before = third;
        line.array_windows()
            .map(|[a, b, c]| vertex(*a, *b, *c))
            .fold(sample(TAPS - AHEAD).abs(), f32::max)
    }
}

/// Maximizer.
pub struct Maximizer {
    values: [f32; PARAMS.len()],
    sample_rate: f32,
    max_sample_rate: f32,
    primed: bool,
    table: [[f32; TAPS]; PHASES],
    peaks: [TruePeak; 2],
    /// Kehrwert der Schwelle und Obergrenze, linear.
    drive: Ramp,
    ceiling: Ramp,
    /// Laenge des Mittelwerts in Samples.
    window: usize,
    /// So weit reicht das Minimum zurueck.
    reach: usize,
    lines: [Vec<f32>; 2],
    write: usize,
    /// Kandidaten des gleitenden Minimums: Wert und Position.
    minima: VecDeque<(f32, u64)>,
    counter: u64,
    held: f32,
    slow: f32,
    average: Vec<f32>,
    average_pos: usize,
    average_sum: f64,
    release: f32,
    slow_release: f32,
    rng: u32,
    /// Samples in Folge mit Stille am Ausgang.
    quiet: u32,
}

impl Maximizer {
    /// Baut den Effekt und legt alle Puffer fuer `sample_rate` an.
    #[must_use]
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(8_000.0, 768_000.0)
        } else {
            48_000.0
        };
        let window = Self::window_len(sr);
        let mut fx = Self {
            values: PARAMS.map(|p| p.default),
            sample_rate: sr,
            max_sample_rate: sr,
            primed: false,
            table: interpolators(),
            peaks: [0, 1].map(|_| TruePeak::new()),
            drive: Ramp::new(1.0, 1),
            ceiling: Ramp::new(1.0, 1),
            window,
            reach: 0,
            lines: [0, 1].map(|_| prefaulted_line(window + AHEAD + 1)),
            write: 0,
            minima: VecDeque::with_capacity(Self::reach_len(window, sr) + 2),
            counter: 0,
            held: 1.0,
            slow: 1.0,
            average: vec![1.0; window],
            average_pos: 0,
            average_sum: window as f64,
            release: 1.0,
            slow_release: 1.0,
            rng: SEED,
            quiet: 0,
        };
        fx.set_sample_rate(sr);
        fx
    }

    fn window_len(sr: f32) -> usize {
        ((LOOKAHEAD_SECS * sr).round() as usize).max(1)
    }

    /// Zwei Samples laenger als Mittelwert und Halten, damit die Nachbarn der Spitze gedeckt sind.
    fn reach_len(window: usize, sr: f32) -> usize {
        window + (HOLD_SECS * sr).ceil() as usize + 2
    }

    fn apply(&mut self) {
        let [threshold, ceiling, release, ..] = self.values;
        self.drive.set_target(10.0f32.powf(-threshold / 20.0));
        self.ceiling.set_target(10.0f32.powf(ceiling / 20.0));
        let release = release * 0.001;
        self.release = coef(release, self.sample_rate);
        self.slow_release = coef((release * SLOW_RATIO).min(3.0), self.sample_rate);
        if !self.primed {
            self.drive.snap();
            self.ceiling.snap();
        }
    }

    /// Verstaerkung fuer das Sample, das gerade am Ausgang ankommt.
    fn next_gain(&mut self, peak: f32) -> f32 {
        let need = if peak > TARGET { TARGET / peak } else { 1.0 };
        while self.minima.back().is_some_and(|(v, _)| *v >= need) {
            self.minima.pop_back();
        }
        // Es bleiben hoechstens `reach` Eintraege, der Platz dafuer steht seit dem Bau.
        while let Some((_, at)) = self.minima.front()
            && at + self.reach as u64 <= self.counter
        {
            self.minima.pop_front();
        }
        self.minima.push_back((need, self.counter));
        self.counter = self.counter.wrapping_add(1);
        let min = self.minima.front().map_or(1.0, |(v, _)| *v);

        self.slow += (min - self.slow) * self.slow_release;
        let goal = if self.values[3] > 0.5 {
            self.slow.max(self.held)
        } else {
            1.0
        };
        self.held = min.min(self.held + (goal - self.held) * self.release);

        if let Some(slot) = self.average.get_mut(self.average_pos) {
            self.average_sum += f64::from(self.held) - f64::from(*slot);
            *slot = self.held;
        }
        self.average_pos += 1;
        if self.average_pos >= self.window {
            self.average_pos = 0;
        }
        ((self.average_sum / self.window as f64) as f32).clamp(0.0, 1.0)
    }

    /// Gleichverteilter Zufallswert von 0 bis 1 (xorshift).
    fn random(&mut self) -> f64 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 17;
        x ^= x << 5;
        self.rng = x;
        f64::from(x) / f64::from(u32::MAX)
    }

    /// Rundet auf `steps` Stufen je Einheit, mit Dither und nie ueber `ceiling`.
    fn round(&mut self, x: f32, steps: f64, ceiling: f32) -> f32 {
        let noise = self.random() - self.random();
        let top = (f64::from(ceiling) * steps).floor();
        ((f64::from(x) * steps + noise).round().clamp(-top, top) / steps) as f32
    }
}

impl Effect for Maximizer {
    fn reset(&mut self) {
        self.primed = false;
        self.drive.snap();
        self.ceiling.snap();
        self.peaks = [0, 1].map(|_| TruePeak::new());
        self.lines.iter_mut().for_each(|l| l.fill(0.0));
        self.write = 0;
        self.minima.clear();
        self.counter = 0;
        (self.held, self.slow) = (1.0, 1.0);
        self.average.fill(1.0);
        self.average_pos = 0;
        self.average_sum = self.window as f64;
        self.rng = SEED;
        self.quiet = 0;
    }

    /// Hoechstens die Rate vom Bau, denn dafuer reichen die Puffer.
    fn set_sample_rate(&mut self, sr: f32) {
        if !(sr.is_finite() && sr >= 8_000.0) {
            return;
        }
        self.sample_rate = sr.min(self.max_sample_rate);
        self.window = Self::window_len(self.sample_rate).min(self.average.len());
        self.reach = Self::reach_len(self.window, self.sample_rate);
        let len = ramp_len(GLIDE_SECS, self.sample_rate);
        self.drive = Ramp::new(1.0, len);
        self.ceiling = Ramp::new(1.0, len);
        self.primed = false;
        self.apply();
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.primed = true;
        let steps = match self.values[4] as u32 {
            1 => Some(32_768.0),
            2 => Some(8_388_608.0),
            _ => None,
        };
        let hold = (self.sample_rate * 0.1) as u32;
        let len = self.latency_samples() + 1;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let drive = self.drive.tick();
            let input = [*l, *r].map(|x| sanitize(x).clamp(-INPUT_LIMIT, INPUT_LIMIT) * drive);
            let mut peak = 0.0f32;
            for (p, x) in self.peaks.iter_mut().zip(input) {
                peak = peak.max(p.push(x, &self.table));
            }
            let gain = self.next_gain(peak);
            for (line, x) in self.lines.iter_mut().zip(input) {
                if let Some(slot) = line.get_mut(self.write) {
                    *slot = x;
                }
            }
            // Das naechste Feld im Ring ist das aelteste.
            self.write += 1;
            if self.write >= len {
                self.write = 0;
            }
            let ceiling = self.ceiling.tick();
            let mut out = [0.0; 2];
            for (o, line) in out.iter_mut().zip(&self.lines) {
                let x = line.get(self.write).copied().unwrap_or(0.0);
                *o = sanitize((x * gain * ceiling).clamp(-ceiling, ceiling));
            }
            if let Some(steps) = steps {
                self.quiet = if out == [0.0; 2] {
                    self.quiet.saturating_add(1)
                } else {
                    0
                };
                if self.quiet < hold {
                    out = out.map(|x| self.round(x, steps, ceiling));
                }
            }
            [*l, *r] = out;
        }
    }
}

impl RackEffect for Maximizer {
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
        self.window + AHEAD
    }

    fn reduction_db(&self) -> Option<f32> {
        // Die Summe laeuft mit Rundungsfehlern, in Ruhe zaehlt sie als 1.
        let gain = (self.average_sum / self.window.max(1) as f64) as f32;
        Some(if gain > 0.999_99 {
            0.0
        } else {
            -20.0 * gain.max(1e-5).log10()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::biquad::{Biquad, FilterKind};
    use crate::rack::checks;
    use crate::testutil::{SR, max_step, noise, power_at, rms, run_with_change, sine, to_db};
    use std::f64::consts::PI;

    fn build(values: [f32; PARAMS.len()]) -> Maximizer {
        let mut fx = Maximizer::new(SR);
        for (i, v) in values.into_iter().enumerate() {
            fx.set_param(i, v);
        }
        fx
    }

    fn run(values: [f32; PARAMS.len()], input: &[f32]) -> Vec<f32> {
        let (mut l, mut r) = (input.to_vec(), input.to_vec());
        build(values).process(&mut l, &mut r);
        l
    }

    fn peak(x: &[f32]) -> f32 {
        x.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    /// Echte Spitze mit 16 facher Rate und einem laengeren Filter als im Effekt.
    fn true_peak(x: &[f32]) -> f32 {
        const LEN: usize = 96;
        let mut top = peak(x);
        for phase in 1..16 {
            let taps: Vec<f32> = (0..LEN)
                .map(|i| {
                    let t = i as f64 - 47.0 - f64::from(phase) / 16.0;
                    let w = (PI * t / 97.0).cos().powi(2);
                    ((PI * t).sin() / (PI * t) * w) as f32
                })
                .collect();
            for w in x.windows(LEN) {
                let v: f32 = w.iter().zip(&taps).map(|(a, b)| a * b).sum();
                top = top.max(v.abs());
            }
        }
        top
    }

    #[test]
    fn passes_the_common_checks() {
        checks::check(|sr| Box::new(Maximizer::new(sr)));
    }

    #[test]
    fn neutral_settings_only_delay_by_the_reported_latency() {
        let input: Vec<f32> = noise(9_600, 1).iter().map(|v| v * 0.4).collect();
        let latency = Maximizer::new(SR).latency_samples();
        assert_eq!(latency, 24 + 16);
        let out = run([0.0, 0.0, 80.0, 1.0, 0.0], &input);
        assert_eq!(out[latency..], input[..input.len() - latency]);
        assert!(out[..latency].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn a_lower_threshold_raises_quiet_material() {
        let input: Vec<f32> = sine(500.0, 9_600).iter().map(|v| v * 0.05).collect();
        let out = run([-12.0, -1.0, 80.0, 1.0, 0.0], &input);
        let gain = to_db(rms(&out[4_800..]) / rms(&input[4_800..]));
        assert!((gain - 11.0).abs() < 0.05, "{gain}");
    }

    #[test]
    fn no_sample_ever_exceeds_the_ceiling() {
        for (seed, dither) in [(1, 0.0), (2, 1.0), (3, 2.0)] {
            let mut input: Vec<f32> = noise(8_000, seed).iter().map(|v| v * 3.0).collect();
            input[2_000] = 1e30;
            input[5_000..5_400].fill(0.0);
            let out = run([-18.0, -2.0, 1.0, 0.0, dither], &input);
            let ceiling = 10.0f32.powf(-0.1);
            assert!(peak(&out) <= ceiling, "{} {ceiling}", peak(&out));
            assert!(peak(&out) > ceiling * 0.95);
        }
    }

    #[test]
    fn peaks_between_the_samples_stay_within_a_small_tolerance() {
        let square: Vec<f32> = sine(1_730.0, 3_000).iter().map(|v| v.signum()).collect();
        // 12 kHz mit 45 Grad: jedes Sample liegt 3 dB unter der echten Spitze.
        let between: Vec<f32> = (0..3_000)
            .map(|i| (std::f32::consts::PI * (0.5 * (i % 4) as f32 + 0.25)).sin())
            .collect();
        let mut limited = noise(3_000, 9);
        for q in [0.51, 0.6, 0.9, 2.56] {
            Biquad::new(SR, FilterKind::LowPass, 19_000.0, q, 0.0).process(&mut limited);
        }
        for (name, input, limit) in [
            ("Rauschen", noise(3_000, 9), 0.25),
            ("Rauschen bis 19 kHz", limited, 0.0),
            ("Rechteck", square, 0.05),
            ("12 kHz", between, 0.0),
            ("16 kHz", sine(16_300.0, 3_000), 0.0),
        ] {
            let out = run([-9.0, -1.0, 20.0, 1.0, 0.0], &input);
            let over = to_db(true_peak(&out)) + 1.0;
            assert!(over < limit, "{name}: {over} dB darueber");
        }
    }

    #[test]
    fn bass_stays_clean_under_strong_limiting() {
        // 6 dB ueber der Obergrenze. Mit 3 ms Vorausschau ohne Halten waren es -48 dB bei 50 Hz.
        for (freq, limit) in [(40.0, -45.0), (50.0, -70.0), (100.0, -90.0)] {
            let input: Vec<f32> = sine(freq, 48_000).iter().map(|v| v * 2.0).collect();
            let out = run([0.0, -0.3, 80.0, 1.0, 0.0], &input);
            let level = |n: u8| power_at(&out[24_000..], freq * f32::from(n));
            let rest: f32 = (2..20).map(level).sum();
            let db = 10.0 * (rest / level(1)).log10();
            println!("{freq}: {db:.1} dB");
            assert!(db < limit, "{freq}: {db}");
        }
    }

    #[test]
    fn automatic_release_recovers_fast_after_a_peak_and_slowly_after_a_loud_part() {
        // Leiser Ton, davor eine laute Stelle von `loud` Samples. Gemessen nach 50 bis 70 ms.
        let level = |loud: usize| {
            let x: Vec<f32> = sine(1_000.0, loud + 4_800)
                .iter()
                .enumerate()
                .map(|(i, v)| if i < loud { v * 2.0 } else { v * 0.1 })
                .collect();
            let out = run([0.0, 0.0, 20.0, 1.0, 0.0], &x);
            let from = loud + 40 + 2_400;
            to_db(rms(&out[from..from + 960]) / 0.070_71)
        };
        let (short, long) = (level(48), level(16_000));
        assert!(short > -0.6 && long < -2.0, "{short} {long}");
    }

    #[test]
    fn dither_rounds_to_the_grid_without_distortion_and_falls_silent() {
        // Ein Sinus unter einer Stufe von 16 Bit ueberlebt nur mit Dither.
        let input: Vec<f32> = sine(1_000.0, 14_400)
            .iter()
            .map(|v| v * 0.4 / 32_768.0)
            .collect();
        let out = run([0.0, 0.0, 80.0, 1.0, 1.0], &input);
        assert!(out.iter().all(|v| (v * 32_768.0).fract() == 0.0));
        let tone = to_db((4.0 * power_at(&out[2_400..12_000], 1_000.0)).sqrt() * 32_768.0 / 0.4);
        assert!(tone.abs() < 1.0, "{tone}");
        let still = run([0.0, 0.0, 80.0, 1.0, 1.0], &vec![0.0; 9_600]);
        assert!(still[4_900..].iter().all(|v| *v == 0.0));
    }

    #[test]
    fn defaults_raise_the_level_a_little() {
        let input: Vec<f32> = noise(9_600, 4).iter().map(|v| v * 0.3).collect();
        let out = run(PARAMS.map(|p| p.default), &input);
        let change = to_db(rms(&out) / rms(&input));
        assert!((0.5..3.0).contains(&change), "{change}");
    }

    #[test]
    fn changes_glide() {
        let input: Vec<f32> = sine(100.0, 9_600).iter().map(|v| v * 0.4).collect();
        let out = run_with_change(
            &mut build([0.0, 0.0, 80.0, 1.0, 0.0]),
            &input,
            4_920,
            |fx| {
                fx.set_param(0, -6.0);
                fx.set_param(1, -3.0);
            },
        );
        assert!(max_step(&out) < 0.02, "{}", max_step(&out));
    }

    #[test]
    fn every_knob_turns_both_ways_without_a_click() {
        crate::rack::checks::turn_every_knob(|| Box::new(Maximizer::new(SR)));
    }
}
