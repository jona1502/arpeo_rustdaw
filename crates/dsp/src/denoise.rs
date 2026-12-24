//! Rauschunterdrueckung mit einem Regler: spektrale Gewichtung im Frequenzbereich, die das
//! Rauschen selbst lernt.
//!
//! Verfahren: Das Stereosignal laeuft durch eine STFT (FFT 1024, Sprung 64) mit zwei verschieden
//! langen Fenstern. Die Analyse sieht rund 21 ms Vergangenheit und trennt damit die Obertoene einer
//! Stimme, die Ausgabe nutzt nur die letzten 128 Samples jedes Rahmens. Das Signal wartet deshalb
//! nicht auf das lange Fenster. Ab 64 kHz sind alle Laengen doppelt, ab 128 kHz vierfach. Aus beiden
//! Kanaelen entsteht ein gemeinsames Leistungsspektrum (Mittel der Kanalleistungen). Je Bin
//! verfolgt eine Minimum Statistik den Rauschboden: die geglaettete Leistung wird in acht
//! Teilfenstern zu je 250 ms auf ihr Minimum geprueft, der Boden ist das Minimum aus allen
//! Teilfenstern (zwei Sekunden), mit einem Ausgleich fuer die Unterschaetzung des Mittelwerts
//! durch das Minimum. Es gibt keinen Lernknopf: das Rauschen wird in jeder Pause (und in jedem
//! Tal zwischen den Obertoenen) gelernt und folgt Aenderungen innerhalb von zwei Sekunden.
//!
//! Die Gewichtung je Bin ist ein Wiener Filter mit entscheidungsgelenktem a priori
//! Signal Rausch Verhaeltnis (Ephraim und Malah): `G = xi / (xi + beta)`. Das Verhaeltnis `xi`
//! mischt den Wert des Vorrahmens mit dem aktuellen, das glaettet die Gewichtung und vermeidet
//! das "musikalische" Zwitschern einzelner Bins. Springt die Leistung klar ueber das Rauschen,
//! gilt sie sofort und ungeglaettet, sonst fehlte jeder Silbe der Anfang. Zusaetzlich glaettet ein Dreipunkt Filter ueber
//! die Frequenz und ein Filter mit schnellem Oeffnen und langsamem Schliessen ueber die Zeit.
//!
//! Der Regler "Staerke" (0 bis 1) steuert zwei Dinge: die groesste Absenkung (0 bis -30 dB)
//! und die Uebersubtraktion `beta` (1 bis 3). Bei 0 ist die Gewichtung exakt 1, das Signal
//! kommt nur um die Latenz verzoegert heraus. "Hoehen schonen" nimmt die Staerke oberhalb von
//! 3 kHz (voll ab 8 kHz) zurueck, damit Luft und Zischlaute erhalten bleiben.
//!
//! Stereo: eine Gewichtung fuer beide Kanaele, das Stereobild wandert nicht.
//!
//! Latenz: `Denoise::latency_samples` (128 Samples, 2,7 ms bei 48 kHz), die Engine gleicht sie aus (ADR 0055).
//! Ein stationaerer Ton (Orgel, Brummen) gilt nach zwei Sekunden als Rauschen: der Effekt ist
//! fuer Sprache und Gesang gedacht.
//!
//! Alle Puffer entstehen im Konstruktor, `process` allokiert, sperrt und paniert nicht.

use crate::effect::Effect;
use crate::sanitize::{flush_denormal, sanitize};
use realfft::num_complex::Complex32;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::sync::Arc;

/// FFT Groesse, also Laenge der Analyse, bis 64 kHz. Darueber doppelt oder vierfach.
const FFT_SIZE: usize = 1024;
/// So viele Spruenge passen in eine FFT. Die Ausgabe eines Rahmens reicht ueber zwei davon.
const HOPS: usize = 16;
/// Teilfenster der Minimum Statistik, zusammen 2 s.
const SUBS: usize = 8;
/// Laenge eines Teilfensters in Sekunden.
const SUB_SECS: f32 = 0.25;
/// Ausgleich der Unterschaetzung der mittleren Rauschleistung durch das Minimum.
const NOISE_BIAS: f32 = 2.5;
/// Glaettung der Leistung vor der Minimumsuche (Faktor je Rahmen).
const POWER_SMOOTH: f32 = 0.946;
/// Gewicht des Vorrahmens im entscheidungsgelenkten Verhaeltnis.
const DD_ALPHA: f32 = 0.96;
/// Ab diesem Vielfachen der geglaetteten zaehlt die augenblickliche Leistung.
const JUMP: f32 = 3.0;
/// Ab diesem Verhaeltnis zum Rauschen ist es sicher Signal, dann zaehlt der Vorrahmen kaum noch.
const SURE: f32 = 10.0;
const SURE_ALPHA: f32 = 0.3;
/// Ueber dieser Gewichtung oeffnet ein Bin sofort. Die Ueberlappung der Rahmen macht es weich.
const WIDE_OPEN: f32 = 0.9;
/// Groesste Absenkung bei Staerke 1 in dB.
const MAX_ATTEN_DB: f32 = 30.0;
/// Uebersubtraktion bei Staerke 1 (bei 0 ist sie 1).
const MAX_OVERSUB: f32 = 3.0;
/// Zeitglaettung der Gewichtung: Oeffnen und Schliessen (Faktor je Rahmen).
const GAIN_OPEN: f32 = 0.26;
const GAIN_CLOSE: f32 = 0.102;
/// Nachlauf der Staerke je Rahmen (Glaettung gegen Zippern).
const STRENGTH_SMOOTH: f32 = 0.085;
/// Kleinste Rauschleistung, schuetzt vor Division durch 0.
const NOISE_FLOOR: f32 = 1e-9;
/// Groesster Betrag eines Eingangswertes, schuetzt vor Ueberlauf der Leistung.
const MAX_INPUT: f32 = 1.0e4;
/// Anfangswert der Teilfenster Minima.
const BIG: f32 = 1.0e30;
/// Hoehen: Beginn und volle Wirkung von "Hoehen schonen" in Hz.
const HF_START_HZ: f32 = 3000.0;
const HF_FULL_HZ: f32 = 8000.0;
const MIN_SR: f32 = 8_000.0;
const MAX_SR: f32 = 768_000.0;

/// Spektrale Rauschunterdrueckung mit einem Regler.
pub struct Denoise {
    sr: f32,
    strength: f32,
    strength_smoothed: f32,
    protect: f32,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    /// FFT Groesse, Sprung und Zahl der Bins, fest nach dem Bau.
    size: usize,
    hop: usize,
    bins: usize,
    /// Fenster der Analyse und, nur ueber die letzten zwei Spruenge, der Ausgabe.
    window: Vec<f32>,
    fade: Vec<f32>,
    in_l: Vec<f32>,
    in_r: Vec<f32>,
    acc_l: Vec<f32>,
    acc_r: Vec<f32>,
    pos: usize,
    count: usize,
    frame_l: Vec<f32>,
    frame_r: Vec<f32>,
    spec_l: Vec<Complex32>,
    spec_r: Vec<Complex32>,
    scratch_fwd: Vec<Complex32>,
    scratch_inv: Vec<Complex32>,
    power: Vec<f32>,
    smoothed: Vec<f32>,
    cur_min: Vec<f32>,
    subs: Vec<f32>,
    sub_idx: usize,
    sub_count: usize,
    sub_len: usize,
    prev_gain: Vec<f32>,
    prev_gamma: Vec<f32>,
    raw_gain: Vec<f32>,
    gain: Vec<f32>,
    hf_weight: Vec<f32>,
    primed: bool,
    /// Rahmen seit dem Start, die ersten decken den Ring nur teilweise (Nullen) ab.
    frames: usize,
    reduction_db: f32,
}

/// Unsymmetrisches Fensterpaar: Die Analyse steigt lang an und faellt erst im letzten Sprung,
/// die Ausgabe nutzt nur die letzten zwei Spruenge. Das Produkt ist dort ein Hann Fenster, die
/// Rahmen ergaenzen sich also genau zu 1.
fn windows(size: usize, hop: usize) -> (Vec<f32>, Vec<f32>) {
    let rise = (size - hop) as f64;
    let quarter = std::f64::consts::FRAC_PI_2;
    let analysis: Vec<f64> = (0..size)
        .map(|i| {
            let i = i as f64;
            if i < rise {
                (quarter * i / rise).sin()
            } else {
                (quarter * (i - rise) / hop as f64).cos()
            }
        })
        .collect();
    let fade = analysis[size - 2 * hop..]
        .iter()
        .enumerate()
        .map(|(i, w)| ((quarter * i as f64 / hop as f64).sin().powi(2) / w) as f32)
        .collect();
    (analysis.into_iter().map(|w| w as f32).collect(), fade)
}

impl Denoise {
    /// Baut die Unterdrueckung, hier wird allokiert (nicht im Audio Thread).
    pub fn new(sample_rate: f32) -> Self {
        let sr = if sample_rate.is_finite() {
            sample_rate.clamp(MIN_SR, MAX_SR)
        } else {
            48_000.0
        };
        // Bei kleinen Raten kuerzer, damit ein Hop nie laenger als 4 ms dauert.
        let size = match sr {
            ..16_000.0 => FFT_SIZE / 4,
            ..32_000.0 => FFT_SIZE / 2,
            _ => {
                FFT_SIZE
                    * ((sr / 48_000.0).round() as usize)
                        .clamp(1, 4)
                        .next_power_of_two()
            }
        };
        let (hop, bins) = (size / HOPS, size / 2 + 1);
        let (window, fade) = windows(size, hop);
        let mut planner = RealFftPlanner::<f32>::new();
        let fwd = planner.plan_fft_forward(size);
        let inv = planner.plan_fft_inverse(size);
        let zeros = |n: usize| vec![0.0f32; n];
        let mut d = Self {
            sr,
            strength: 0.5,
            strength_smoothed: 0.5,
            protect: 0.0,
            scratch_fwd: vec![Complex32::new(0.0, 0.0); fwd.get_scratch_len()],
            scratch_inv: vec![Complex32::new(0.0, 0.0); inv.get_scratch_len()],
            fwd,
            inv,
            size,
            hop,
            bins,
            window,
            fade,
            in_l: zeros(size),
            in_r: zeros(size),
            acc_l: zeros(size),
            acc_r: zeros(size),
            pos: 0,
            count: 0,
            frame_l: zeros(size),
            frame_r: zeros(size),
            spec_l: vec![Complex32::new(0.0, 0.0); bins],
            spec_r: vec![Complex32::new(0.0, 0.0); bins],
            power: zeros(bins),
            smoothed: zeros(bins),
            cur_min: vec![BIG; bins],
            subs: vec![BIG; SUBS * bins],
            sub_idx: 0,
            sub_count: 0,
            sub_len: 1,
            prev_gain: vec![1.0; bins],
            prev_gamma: vec![1.0; bins],
            raw_gain: zeros(bins),
            gain: vec![1.0; bins],
            hf_weight: zeros(bins),
            primed: false,
            frames: 0,
            reduction_db: 0.0,
        };
        d.update_for_rate();
        d
    }

    /// Staerke von 0 bis 1 (Absenkung bis -30 dB und Uebersubtraktion). Nicht endliche Werte
    /// werden ignoriert, andere auf den Bereich begrenzt.
    pub fn set_strength(&mut self, v: f32) {
        if v.is_finite() {
            self.strength = v.clamp(0.0, 1.0);
        }
    }

    /// Eingestellte Staerke.
    pub fn strength(&self) -> f32 {
        self.strength
    }

    /// Hoehen schonen von 0 bis 1: nimmt die Staerke oberhalb von 3 kHz zurueck.
    pub fn set_protect_highs(&mut self, v: f32) {
        if v.is_finite() {
            self.protect = v.clamp(0.0, 1.0);
        }
    }

    /// Verzoegerung zwischen Eingang und Ausgang in Samples.
    pub fn latency_samples(&self) -> usize {
        2 * self.hop
    }

    /// Mittlere Absenkung des letzten Rahmens in dB (0 oder positiv), fuer eine Anzeige.
    pub fn gain_reduction_db(&self) -> f32 {
        self.reduction_db
    }

    fn update_for_rate(&mut self) {
        self.sub_len = ((SUB_SECS * self.sr / self.hop as f32) as usize).max(1);
        for (k, w) in self.hf_weight.iter_mut().enumerate() {
            let f = k as f32 * self.sr / self.size as f32;
            let t = ((f - HF_START_HZ) / (HF_FULL_HZ - HF_START_HZ)).clamp(0.0, 1.0);
            *w = t * t * (3.0 - 2.0 * t);
        }
    }

    /// Kapazitaeten aller Puffer, damit ein Test zeigt, dass nichts waechst.
    #[cfg(test)]
    fn capacities(&self) -> Vec<usize> {
        vec![
            self.in_l.capacity(),
            self.acc_l.capacity(),
            self.frame_l.capacity(),
            self.spec_l.capacity(),
            self.scratch_fwd.capacity(),
            self.scratch_inv.capacity(),
            self.smoothed.capacity(),
            self.subs.capacity(),
            self.gain.capacity(),
        ]
    }

    /// Verarbeitet einen Rahmen: Rauschboden, Gewichtung, Rueckwandlung und Ueberlagerung.
    fn frame(&mut self) {
        let (size, bins) = (self.size, self.bins);
        // Rahmen aus den Ringen, aeltester Wert zuerst.
        for i in 0..size {
            let j = (self.pos + i) & (size - 1);
            self.frame_l[i] = self.in_l[j] * self.window[i];
            self.frame_r[i] = self.in_r[j] * self.window[i];
        }
        let ok_l = self
            .fwd
            .process_with_scratch(&mut self.frame_l, &mut self.spec_l, &mut self.scratch_fwd)
            .is_ok();
        let ok_r = self
            .fwd
            .process_with_scratch(&mut self.frame_r, &mut self.spec_r, &mut self.scratch_fwd)
            .is_ok();
        if !(ok_l && ok_r) {
            return;
        }

        // Staerke nachfuehren, beim ersten Rahmen ohne Nachlauf.
        if !self.primed || (self.strength - self.strength_smoothed).abs() < 1e-4 {
            self.strength_smoothed = self.strength;
        } else {
            self.strength_smoothed += (self.strength - self.strength_smoothed) * STRENGTH_SMOOTH;
        }
        let strength = self.strength_smoothed;

        // Rauschboden je Bin.
        // Die ersten Rahmen sehen noch Nullen im Ring und zaehlen nicht fuer den Boden.
        let warm = self.frames >= HOPS;
        self.frames = self.frames.saturating_add(1);
        let roll = warm && self.sub_count >= self.sub_len;
        for k in 0..bins {
            let (l, r) = (self.spec_l[k], self.spec_r[k]);
            let p = 0.5 * (l.norm_sqr() + r.norm_sqr());
            let p = if p.is_finite() { p } else { 0.0 };
            self.power[k] = p;
            self.smoothed[k] = if self.primed {
                POWER_SMOOTH * self.smoothed[k] + (1.0 - POWER_SMOOTH) * p
            } else {
                p
            };
            if warm && self.smoothed[k] < self.cur_min[k] {
                self.cur_min[k] = self.smoothed[k];
            }
        }
        if roll {
            let base = self.sub_idx * bins;
            self.subs[base..base + bins].copy_from_slice(&self.cur_min);
            self.sub_idx = (self.sub_idx + 1) % SUBS;
            self.sub_count = 0;
            self.cur_min.copy_from_slice(&self.smoothed);
        }
        if warm {
            self.sub_count += 1;
        }

        // Gewichtung je Bin.
        let mut sum_gain = 0.0;
        for k in 0..bins {
            let mut floor = self.cur_min[k];
            for s in 0..SUBS {
                floor = floor.min(self.subs[s * bins + k]);
            }
            let noise = (floor * NOISE_BIAS).max(NOISE_FLOOR);
            let power = self.power[k];
            let gamma = if power > JUMP * self.smoothed[k] {
                power / noise
            } else {
                self.smoothed[k] / noise
            };
            let alpha = if gamma > SURE { SURE_ALPHA } else { DD_ALPHA };
            let s = strength * (1.0 - self.protect * self.hf_weight[k]);
            let xi = alpha * self.prev_gain[k] * self.prev_gain[k] * self.prev_gamma[k]
                + (1.0 - alpha) * (gamma - 1.0).max(0.0);
            let beta = 1.0 + (MAX_OVERSUB - 1.0) * s;
            let wiener = xi / (xi + beta);
            let min_gain = (-s * MAX_ATTEN_DB * std::f32::consts::LN_10 / 20.0).exp();
            let g = wiener.max(min_gain).min(1.0);
            self.raw_gain[k] = g;
            self.prev_gain[k] = g;
            self.prev_gamma[k] = gamma.min(1.0e6);
        }
        // Glaetten ueber die Frequenz, dann ueber die Zeit.
        for k in 0..bins {
            let a = self.raw_gain[k.saturating_sub(1)];
            let b = self.raw_gain[k];
            let c = self.raw_gain[(k + 1).min(bins - 1)];
            let target = 0.25 * a + 0.5 * b + 0.25 * c;
            let g = if self.primed {
                let coef = if b > WIDE_OPEN {
                    1.0
                } else if target > self.gain[k] {
                    GAIN_OPEN
                } else {
                    GAIN_CLOSE
                };
                self.gain[k] + (target - self.gain[k]) * coef
            } else {
                target
            };
            self.gain[k] = g;
            sum_gain += g;
        }
        self.primed = true;
        let mean = (sum_gain / bins as f32).clamp(1e-6, 1.0);
        self.reduction_db = -20.0 * mean.log10();

        for k in 0..bins {
            let g = self.gain[k];
            self.spec_l[k] *= g;
            self.spec_r[k] *= g;
        }
        self.spec_l[0].im = 0.0;
        self.spec_r[0].im = 0.0;
        self.spec_l[bins - 1].im = 0.0;
        self.spec_r[bins - 1].im = 0.0;

        let ok_l = self
            .inv
            .process_with_scratch(&mut self.spec_l, &mut self.frame_l, &mut self.scratch_inv)
            .is_ok();
        let ok_r = self
            .inv
            .process_with_scratch(&mut self.spec_r, &mut self.frame_r, &mut self.scratch_inv)
            .is_ok();
        if !(ok_l && ok_r) {
            return;
        }
        // Fenster und Normierung der FFT (1/N).
        let scale = 1.0 / size as f32;
        let tail = size - self.fade.len();
        for (i, w) in self.fade.iter().enumerate() {
            let j = (self.pos + i) & (size - 1);
            self.acc_l[j] += self.frame_l[tail + i] * w * scale;
            self.acc_r[j] += self.frame_r[tail + i] * w * scale;
        }
    }
}

impl Effect for Denoise {
    fn reset(&mut self) {
        for v in [
            &mut self.in_l,
            &mut self.in_r,
            &mut self.acc_l,
            &mut self.acc_r,
            &mut self.frame_l,
            &mut self.frame_r,
            &mut self.power,
            &mut self.smoothed,
            &mut self.raw_gain,
        ] {
            v.fill(0.0);
        }
        self.spec_l.fill(Complex32::new(0.0, 0.0));
        self.spec_r.fill(Complex32::new(0.0, 0.0));
        self.cur_min.fill(BIG);
        self.subs.fill(BIG);
        self.prev_gain.fill(1.0);
        self.prev_gamma.fill(1.0);
        self.gain.fill(1.0);
        self.pos = 0;
        self.count = 0;
        self.sub_idx = 0;
        self.sub_count = 0;
        self.primed = false;
        self.frames = 0;
        self.reduction_db = 0.0;
    }

    fn set_sample_rate(&mut self, sr: f32) {
        if !(sr.is_finite() && (MIN_SR..=MAX_SR).contains(&sr)) {
            return;
        }
        self.sr = sr;
        self.update_for_rate();
        self.reset();
    }

    fn process(&mut self, left: &mut [f32], right: &mut [f32]) {
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            let xl = sanitize(*l).clamp(-MAX_INPUT, MAX_INPUT);
            let xr = sanitize(*r).clamp(-MAX_INPUT, MAX_INPUT);
            let p = self.pos;
            self.in_l[p] = xl;
            self.in_r[p] = xr;
            *l = flush_denormal(sanitize(self.acc_l[p]));
            *r = flush_denormal(sanitize(self.acc_r[p]));
            self.acc_l[p] = 0.0;
            self.acc_r[p] = 0.0;
            self.pos = (p + 1) & (self.size - 1);
            self.count += 1;
            if self.count == self.hop {
                self.count = 0;
                self.frame();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::{SR, noise, rms, to_db};

    fn run(d: &mut Denoise, l: &[f32], r: &[f32]) -> (Vec<f32>, Vec<f32>) {
        let (mut a, mut b) = (l.to_vec(), r.to_vec());
        // Bloecke ungerader Groesse, damit Rahmen und Blockgrenzen nicht zusammenfallen.
        let mut i = 0;
        while i < a.len() {
            let n = 173.min(a.len() - i);
            d.process(&mut a[i..i + n], &mut b[i..i + n]);
            i += n;
        }
        (a, b)
    }

    fn scaled(x: &[f32], g: f32) -> Vec<f32> {
        x.iter().map(|v| v * g).collect()
    }

    /// Sprachaehnliches Signal: Obertonreihe auf 140 Hz, Silben von 350 ms mit Pausen.
    fn voice(len: usize) -> Vec<f32> {
        (0..len)
            .map(|i| {
                let t = i as f64 / SR as f64;
                let phase = t % 0.55;
                let env = if phase < 0.35 {
                    (std::f64::consts::PI * phase / 0.35).sin().powf(0.5)
                } else {
                    0.0
                };
                let f0 = 140.0 + 12.0 * (std::f64::consts::TAU * 1.3 * t).sin();
                let mut s = 0.0;
                for h in 1..=20 {
                    s += (std::f64::consts::TAU * f0 * h as f64 * t).sin() / h as f64;
                }
                (0.25 * env * s) as f32
            })
            .collect()
    }

    fn snr_db(clean: &[f32], test: &[f32]) -> f32 {
        let err: Vec<f32> = clean.iter().zip(test).map(|(c, t)| t - c).collect();
        to_db(rms(clean) / rms(&err))
    }

    #[test]
    fn latency_stays_below_three_milliseconds() {
        for (sr, samples) in [
            (44_100.0, 128),
            (48_000.0, 128),
            (88_200.0, 256),
            (96_000.0, 256),
            (192_000.0, 512),
        ] {
            assert_eq!(Denoise::new(sr).latency_samples(), samples, "{sr}");
            assert!(samples as f32 / sr < 0.003);
        }
    }

    #[test]
    fn syllables_keep_their_start() {
        // Die ersten 25 ms jeder Silbe. Mit 1024 Samples Vorlauf fehlten dort 1,1 dB.
        let n = 48_000 * 6;
        let clean = voice(n);
        let noisy: Vec<f32> = clean
            .iter()
            .zip(&noise(n, 5))
            .map(|(c, z)| c + 0.03 * z)
            .collect();
        let mut d = Denoise::new(SR);
        d.set_strength(0.8);
        let (y, _) = run(&mut d, &noisy, &noisy);
        let lat = d.latency_samples();
        let part = |x: &[f32], shift: usize| -> Vec<f32> {
            (6..10)
                .flat_map(|s| {
                    let at = s * 26_400 + 240 + shift;
                    x[at..at + 1_200].to_vec()
                })
                .collect()
        };
        let db = to_db(rms(&part(&y, lat)) / rms(&part(&clean, 0)));
        eprintln!("Einsatz {db:.1} dB");
        assert!(db > -1.1, "{db}");
    }

    #[test]
    fn zero_strength_passes_the_input_delayed_by_the_latency() {
        let mut d = Denoise::new(SR);
        d.set_strength(0.0);
        let n = 12_000;
        let x = noise(n, 3);
        let (y, _) = run(&mut d, &x, &x);
        let lat = d.latency_samples();
        assert!(y[..lat].iter().all(|v| v.abs() < 1e-6));
        for i in lat..n {
            assert!((y[i] - x[i - lat]).abs() < 1e-3, "i={i}");
        }
    }

    #[test]
    fn noise_only_is_attenuated_by_about_the_maximum() {
        let mut d = Denoise::new(SR);
        d.set_strength(1.0);
        let x = scaled(&noise(48_000 * 4, 11), 0.05);
        let (y, _) = run(&mut d, &x, &x);
        let t = x.len() / 2;
        let db = to_db(rms(&y[t..]) / rms(&x[t..]));
        eprintln!(
            "noise only, strength 1: {db:.1} dB, reduction display {:.1} dB",
            d.gain_reduction_db()
        );
        assert!((-34.0..=-20.0).contains(&db), "{db}");
    }

    #[test]
    fn half_strength_attenuates_less_than_full() {
        let x = scaled(&noise(48_000 * 4, 11), 0.05);
        let at = |s: f32| {
            let mut d = Denoise::new(SR);
            d.set_strength(s);
            let (y, _) = run(&mut d, &x, &x);
            let t = x.len() / 2;
            to_db(rms(&y[t..]) / rms(&x[t..]))
        };
        let (low, half, full) = (at(0.25), at(0.5), at(1.0));
        eprintln!("strength 0.25/0.5/1: {low:.1} {half:.1} {full:.1}");
        assert!(low > half && half > full, "{low} {half} {full}");
        assert!((-20.0..=-10.0).contains(&half), "{half}");
    }

    #[test]
    fn voice_in_noise_improves_the_signal_to_noise_ratio() {
        let n = 48_000 * 6;
        let clean = voice(n);
        let nz = scaled(&noise(n, 5), 0.08);
        let noisy: Vec<f32> = clean.iter().zip(&nz).map(|(c, z)| c + z).collect();
        let mut d = Denoise::new(SR);
        d.set_strength(0.8);
        let (y, _) = run(&mut d, &noisy, &noisy);
        let lat = d.latency_samples();
        let from = n / 2;
        let before = snr_db(&clean[from..n - lat], &noisy[from..n - lat]);
        let after = snr_db(&clean[from..n - lat], &y[from + lat..]);
        eprintln!(
            "SNR before {before:.1} dB, after {after:.1} dB, gain {:.1}",
            after - before
        );
        assert!(after - before > 5.0, "{before} -> {after}");
    }

    #[test]
    fn loud_voice_passes_nearly_untouched_in_its_peak() {
        let n = 48_000 * 6;
        let clean = voice(n);
        let nz = scaled(&noise(n, 5), 0.01);
        let noisy: Vec<f32> = clean.iter().zip(&nz).map(|(c, z)| c + z).collect();
        let mut d = Denoise::new(SR);
        d.set_strength(0.8);
        let (y, _) = run(&mut d, &noisy, &noisy);
        let lat = d.latency_samples();
        let from = n / 2;
        let a = rms(&clean[from..n - lat]);
        let b = rms(&y[from + lat..]);
        let db = to_db(b / a);
        assert!(db > -1.5, "{db}");
    }

    #[test]
    fn silence_stays_silent() {
        let mut d = Denoise::new(SR);
        d.set_strength(1.0);
        let z = vec![0.0f32; 20_000];
        let (l, r) = run(&mut d, &z, &z);
        assert!(l.iter().chain(&r).all(|&v| v == 0.0));
    }

    #[test]
    fn extreme_input_stays_finite() {
        let mut d = Denoise::new(SR);
        d.set_strength(1.0);
        let mut x = scaled(&noise(30_000, 9), 1.0e3);
        x[100] = f32::NAN;
        x[2000] = f32::INFINITY;
        x[3000] = f32::MIN_POSITIVE / 8.0;
        let (l, r) = run(&mut d, &x, &x);
        assert!(l.iter().chain(&r).all(|v| v.is_finite()));
        // Nach dem Ausreisser muss der Effekt wieder sauber arbeiten.
        let ok = scaled(&noise(60_000, 4), 0.05);
        let (l2, _) = run(&mut d, &ok, &ok);
        assert!(l2.iter().all(|v| v.is_finite()));
    }

    #[test]
    fn output_is_deterministic_and_reset_restores_the_start() {
        let x = scaled(&noise(20_000, 21), 0.1);
        let mut a = Denoise::new(SR);
        a.set_strength(0.7);
        let (ya, _) = run(&mut a, &x, &x);
        let mut b = Denoise::new(SR);
        b.set_strength(0.7);
        let (yb, _) = run(&mut b, &x, &x);
        assert_eq!(ya, yb);
        a.reset();
        let (yc, _) = run(&mut a, &x, &x);
        assert_eq!(ya, yc);
    }

    #[test]
    fn stereo_image_is_kept_because_one_mask_serves_both_channels() {
        let n = 48_000 * 3;
        let base = voice(n);
        let nl = scaled(&noise(n, 1), 0.03);
        let nr = scaled(&noise(n, 2), 0.03);
        let l: Vec<f32> = base.iter().zip(&nl).map(|(c, z)| c + z).collect();
        let r: Vec<f32> = base.iter().zip(&nr).map(|(c, z)| 0.5 * c + z).collect();
        let mut d = Denoise::new(SR);
        d.set_strength(0.8);
        let (yl, yr) = run(&mut d, &l, &r);
        let lat = d.latency_samples();
        // Im lauten Abschnitt bleibt das Pegelverhaeltnis der Kanaele erhalten.
        let (a, b) = (n / 2, n - lat);
        let before = to_db(rms(&base[a..b]) / (0.5 * rms(&base[a..b])));
        let after = to_db(rms(&yl[a + lat..]) / rms(&yr[a + lat..]));
        assert!((after - before).abs() < 2.5, "{before} {after}");
    }

    #[test]
    fn strength_change_does_not_zipper() {
        let n = 48_000 * 2;
        let x = scaled(&noise(n, 6), 0.2);
        let mut d = Denoise::new(SR);
        d.set_strength(0.0);
        let mut y = x.clone();
        let mut y2 = x.clone();
        d.process(&mut y[..n / 2], &mut y2[..n / 2]);
        d.set_strength(1.0);
        d.process(&mut y[n / 2..], &mut y2[n / 2..]);
        // Kein Sprung im Pegel: gleitender Effektivwert in 5 ms Fenstern aendert sich
        // um hoechstens 6 dB je Fenster.
        let w = 240;
        let mut prev = rms(&y[n / 2 - 4 * w..n / 2 - 3 * w]);
        for k in (n / 2 - 3 * w..n - w).step_by(w) {
            let cur = rms(&y[k..k + w]);
            assert!((to_db(cur / prev)).abs() < 6.0, "k={k}");
            prev = cur;
        }
    }

    #[test]
    fn protecting_highs_keeps_more_of_a_high_tone() {
        let n = 48_000 * 4;
        let hi: Vec<f32> = (0..n)
            .map(|i| {
                let on = (i / 12_000) % 2 == 0;
                if on {
                    0.2 * (std::f32::consts::TAU * 9_000.0 * i as f32 / SR).sin()
                } else {
                    0.0
                }
            })
            .collect();
        let nz = scaled(&noise(n, 8), 0.01);
        let x: Vec<f32> = hi.iter().zip(&nz).map(|(a, b)| a + b).collect();
        let level = |p: f32| {
            let mut d = Denoise::new(SR);
            d.set_strength(1.0);
            d.set_protect_highs(p);
            let (y, _) = run(&mut d, &x, &x);
            rms(&y[n / 2..])
        };
        assert!(level(1.0) > level(0.0));
    }

    #[test]
    fn invalid_parameters_are_ignored() {
        let mut d = Denoise::new(SR);
        d.set_strength(0.4);
        d.set_strength(f32::NAN);
        d.set_strength(f32::INFINITY);
        assert_eq!(d.strength(), 0.4);
        d.set_strength(7.0);
        assert_eq!(d.strength(), 1.0);
        d.set_sample_rate(f32::NAN);
        d.set_sample_rate(100.0);
    }

    #[test]
    fn process_does_not_allocate_after_construction() {
        // Pufferlaengen aendern sich nicht: Kapazitaeten vor und nach der Verarbeitung gleich.
        let mut d = Denoise::new(SR);
        d.set_strength(0.9);
        let caps = d.capacities();
        let x = scaled(&noise(40_000, 7), 0.1);
        run(&mut d, &x, &x);
        d.set_sample_rate(44_100.0);
        run(&mut d, &x, &x);
        assert_eq!(caps, d.capacities());
    }

    #[test]
    fn works_at_other_sample_rates() {
        for sr in [22_050.0, 44_100.0, 96_000.0] {
            let mut d = Denoise::new(sr);
            d.set_strength(1.0);
            let x = scaled(&noise(sr as usize * 3, 11), 0.05);
            let (y, _) = run(&mut d, &x, &x);
            let t = x.len() / 2;
            let db = to_db(rms(&y[t..]) / rms(&x[t..]));
            assert!(db < -14.0, "{sr}: {db}");
        }
    }
}
