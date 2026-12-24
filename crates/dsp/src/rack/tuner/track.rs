//! Bausteine fuer Tonhoehen Effekte: Leitung, gebrochenes Lesen, Abwaertstaster und die
//! Erkennung der Grundperiode.
//!
//! Die Erkennung ist YIN auf einem auf etwa 12 kHz herabgesetzten Signal. Die Differenzfunktion
//! waechst mit jedem Sample fuer alle Perioden ein Stueck, dadurch gibt es keinen Block, der
//! die ganze Arbeit traegt. Alle 2 ms wird aus Teilsummen ausgewertet, ohne Subtraktion, also
//! ohne Drift.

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
/// Ab dieser Guete gilt ein Laut als stimmhaft, und bis hier bleibt er es.
const VOICED_ON: f32 = 0.15;
const VOICED_KEEP: f32 = 0.3;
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

/// Tabelle eines gefensterten Sinc fuer gebrochenes Lesen.
pub struct Sinc(Vec<[f32; TAPS]>);

impl Sinc {
    pub fn new() -> Self {
        let half = TAPS as f64 / 2.0;
        let table = (0..=PHASES)
            .map(|p| {
                let frac = p as f64 / PHASES as f64;
                std::array::from_fn(|i| {
                    let x = i as f64 - (half - 1.0) - frac;
                    let sinc = if x.abs() < 1e-9 {
                        1.0
                    } else {
                        (PI * x).sin() / (PI * x)
                    };
                    // Blackman Fenster.
                    let w = 0.42 + 0.5 * (PI * x / half).cos() + 0.08 * (TAU * x / half).cos();
                    (sinc * w.max(0.0)) as f32
                })
            })
            .collect();
        Self(table)
    }

    /// Gewichte fuer den Anteil `frac` von 0 bis 1.
    pub fn kernel(&self, frac: f32) -> [f32; TAPS] {
        let at = frac.clamp(0.0, 1.0) * PHASES as f32;
        let i = (at as usize).min(PHASES - 1);
        let t = at - i as f32;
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
    energy: [f32; BLOCKS],
    block: usize,
    fill: usize,
    blocks: usize,
    diff: [f32; LAGS + 1],
    norm: [f32; LAGS + 1],
    rate: f32,
    lags: (usize, usize),
    period: Option<f32>,
    /// Lage der Energie gegen die Phase des Grundtons, langsam geglaettet.
    lead: (f64, f64),
}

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
            energy: [0.0; BLOCKS],
            block: 0,
            fill: 0,
            blocks: BLOCKS,
            diff: [0.0; LAGS + 1],
            norm: [1.0; LAGS + 1],
            rate: TRACK_HZ,
            lags: (1, LAGS),
            period: None,
            lead: (1.0, 0.0),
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

    /// Bereich der Tonhoehe in Hz. Ein hoeherer Beginn rechnet mit kuerzerem Fenster.
    pub fn set_range(&mut self, low: f32, high: f32) {
        let longest = (self.rate / low.max(MIN_HZ)).ceil() as usize + 2;
        let longest = longest.clamp(8, LAGS - 1);
        self.lags = (((self.rate / high) as usize).clamp(2, longest - 4), longest);
        self.blocks = longest.div_ceil(BLOCK).clamp(3, BLOCKS);
    }

    pub fn reset(&mut self) {
        self.dec.reset();
        self.line.clear();
        self.count = 0;
        self.sums = [[0.0; LAGS]; BLOCKS];
        self.energy = [0.0; BLOCKS];
        (self.block, self.fill) = (0, 0);
        self.period = None;
        self.lead = (1.0, 0.0);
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
        self.energy[self.block] += x * x;
        self.count += 1;
        self.fill += 1;
        if self.fill < BLOCK {
            return false;
        }
        self.fill = 0;
        self.evaluate();
        self.block = (self.block + 1) % BLOCKS;
        self.sums[self.block] = [0.0; LAGS];
        self.energy[self.block] = 0.0;
        true
    }

    fn evaluate(&mut self) {
        let used = |back: usize| (self.block + BLOCKS - back) % BLOCKS;
        let energy: f32 = (0..self.blocks).map(|b| self.energy[used(b)]).sum();
        let was = self.period.take();
        if energy < SILENCE * (self.blocks * BLOCK) as f32 {
            return;
        }
        self.diff = [0.0; LAGS + 1];
        for back in 0..self.blocks {
            let sums = &self.sums[used(back)];
            for (d, s) in self.diff[1..].iter_mut().zip(sums.iter().rev()) {
                *d += s;
            }
        }
        // Normieren mit dem Mittel aller kuerzeren Perioden (YIN).
        let mut total = 0.0;
        for lag in 1..=LAGS {
            total += self.diff[lag];
            self.norm[lag] = if total > 0.0 {
                self.diff[lag] * lag as f32 / total
            } else {
                1.0
            };
        }
        let (low, high) = self.lags;
        let is_dip =
            |l: usize| self.norm[l] <= self.norm[l - 1] && self.norm[l] <= self.norm[l + 1];
        let first = (low..=high).find(|&l| self.norm[l] < VOICED_ON && is_dip(l));
        let lag = first.or_else(|| {
            // Ein laufender Ton darf kurz unsauber sein, aber nicht springen.
            let near = was? as usize;
            let range = (near * 4 / 5).max(low)..=(near * 5 / 4 + 1).min(high);
            range
                .filter(|&l| self.norm[l] < VOICED_KEEP && is_dip(l))
                .min_by(|&a, &b| self.norm[a].total_cmp(&self.norm[b]))
        });
        self.period = lag.map(|lag| self.refine(lag));
        if was.is_none() {
            self.lead = (1.0, 0.0);
        }
    }

    /// Genaue Periode: ein Vielfaches davon misst denselben Fehler mehrfach und ist feiner.
    fn refine(&self, lag: usize) -> f32 {
        let at = |l: usize| l as f32 + vertex(self.diff[l - 1], self.diff[l], self.diff[l + 1]);
        let mut period = at(lag);
        for times in [2.0, 4.0, 8.0] {
            let centre = (period * times).round() as usize;
            if centre + 3 > self.lags.1.min(LAGS / 2) {
                break;
            }
            let best = (centre - 2..=centre + 2)
                .min_by(|&a, &b| self.diff[a].total_cmp(&self.diff[b]))
                .unwrap_or(centre);
            if self.norm[best] > VOICED_ON || best.abs_diff(centre) == 2 {
                break;
            }
            period = at(best) / times;
        }
        period
    }

    /// Naechste Stelle zu `time` (Eingangszeit), an der die Energie einer Periode sitzt.
    ///
    /// Die Phase des Grundtons gibt den Takt, dadurch wandert nichts. Ihr Abstand zur Energie
    /// wird langsam nachgefuehrt.
    pub fn mark_near(&mut self, time: f64) -> f64 {
        let Some(period) = self.period.map(f64::from) else {
            return time;
        };
        let half = period.ceil() as u64;
        let newest = self.count.saturating_sub(half + 1);
        let wanted = self.dec.index_of(time).max(0.0) as u64;
        let centre = wanted.min(newest);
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
            return time;
        }
        let strength = tone.0.hypot(tone.1);
        let phase = if strength > 0.05 * (energy * period).sqrt() {
            // power * konjugiert(tone), gewichtet mit der Deutlichkeit der Huellkurve.
            let scale = 0.1 / (strength * energy);
            let re = (power.0 * tone.0 + power.1 * tone.1) * scale;
            let im = (power.1 * tone.0 - power.0 * tone.1) * scale;
            // Der kleine feste Anteil haelt den Abstand bei einem reinen Sinus auf 0.
            self.lead.0 = self.lead.0 * 0.95 + re + 0.005;
            self.lead.1 = self.lead.1 * 0.95 + im;
            tone.1.atan2(tone.0) + self.lead.1.atan2(self.lead.0)
        } else {
            power.1.atan2(power.0)
        };
        let mark = self.dec.time_of(centre as f64 - phase / TAU * period);
        let step = period * self.dec.factor() as f64;
        mark + ((time - mark) / step).round() * step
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
