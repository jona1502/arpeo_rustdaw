//! Zeit Dehnung Version 2: Phasen Vocoder mit Identity Phase Locking
//! (Laroche und Dolson) und Erhalt der Einsaetze, offline.
//!
//! Einsaetze werden per Spektralfluss gefunden. Das Signal zwischen zwei
//! Einsaetzen dehnt der Phasen Vocoder, jedes Stueck beginnt mit
//! zurueckgesetzten Phasen. Um den Einsatz selbst wird das Original
//! unveraendert uebernommen und kurz ueberblendet, so bleibt der Schlag scharf.
//!
//! Nur fuer Hintergrund Threads gedacht. Die Funktion allokiert und darf nie
//! im Audio Thread laufen. Die Signatur entspricht `timestretch::stretch`.

use realfft::num_complex::Complex;
use realfft::{ComplexToReal, RealFftPlanner, RealToComplex};
use std::f64::consts::TAU;
use std::sync::Arc;

const MIN_RATIO: f32 = 0.25;
const MAX_RATIO: f32 = 4.0;
/// Fensterlaenge in Sekunden, wird auf die naechste Zweierpotenz gerundet.
const WINDOW_SECS: f32 = 0.043;
/// Ueberlappung am Ausgang, Schritt = Fensterlaenge / 4.
const OVERLAP: usize = 4;

/// Fenster der Einsatz Erkennung in Sekunden (Zweierpotenz Samples) und Schritt.
const ONSET_WINDOW_SECS: f32 = 0.0107;
const ONSET_HOP_DIV: usize = 4;
/// Ein Einsatz liegt vor, wenn der Spektralfluss so viel groesser ist wie
/// der Mittelwert der letzten Rahmen.
const ONSET_FACTOR: f32 = 3.0;
/// Untergrenze des Flusses (Betragssumme je Fensterlaenge), gegen Rauschen.
const ONSET_FLOOR: f32 = 0.02;
/// Anzahl vorheriger Rahmen fuer den Mittelwert des Flusses.
const FLUX_HISTORY: usize = 16;
/// Kleinster Abstand zweier Einsaetze in Millisekunden.
const ONSET_MIN_GAP_MS: f32 = 60.0;

/// Millisekunden vor und nach dem Einsatz, die aus dem Original kommen,
/// und Laenge der Ueberblendung an den Raendern.
const SPLICE_PRE_MS: f32 = 3.0;
const SPLICE_POST_MS: f32 = 12.0;
const SPLICE_FADE_MS: f32 = 1.5;

/// Dehnt interleaved Audio um `ratio` (Ausgabe Laenge = Eingabe Laenge * ratio).
/// `ratio` wird auf 0.25 bis 4.0 begrenzt, ungueltige Werte zaehlen als 1.0.
/// Jeder Kanal hat eigene Phasen, die Einsatz Erkennung nutzt die Mono Summe,
/// damit die Schnitte in allen Kanaelen an derselben Stelle liegen.
pub fn stretch(input: &[f32], channels: usize, sample_rate: f32, ratio: f32) -> Vec<f32> {
    let ch = channels.max(1);
    let frames = input.len() / ch;
    if frames == 0 {
        return Vec::new();
    }
    let ratio = if ratio.is_finite() {
        ratio.clamp(MIN_RATIO, MAX_RATIO)
    } else {
        1.0
    };
    let sr = if sample_rate.is_finite() && sample_rate > 0.0 {
        sample_rate
    } else {
        48_000.0
    };
    let ms = |m: f32| (sr * m / 1000.0) as isize;
    let (pre, post) = (ms(SPLICE_PRE_MS), ms(SPLICE_POST_MS));
    let fade = ms(SPLICE_FADE_MS).max(1);
    let out_frames = (frames as f64 * ratio as f64).round() as usize;
    let map = |t: isize| (t as f64 * ratio as f64).round() as isize;

    let mono: Vec<f32> = input[..frames * ch]
        .chunks_exact(ch)
        .map(|f| f.iter().sum::<f32>() / ch as f32)
        .collect();
    let onsets = detect_onsets(&mono, sr, ms(ONSET_MIN_GAP_MS).max(pre + post + 1));

    let mut out = vec![0.0f32; out_frames * ch];
    let mut pv = Vocoder::new(sr, ratio);

    // Stuecke zwischen den Einsaetzen, jeweils um die Ueberblendung erweitert.
    let mut from = 0isize;
    for i in 0..=onsets.len() {
        let to = match onsets.get(i) {
            Some(&p) => p - pre,
            None => frames as isize,
        };
        let (a, b) = (
            if from == 0 { 0 } else { from - fade },
            if i == onsets.len() { to } else { to + fade },
        );
        if b > a {
            pv.run(input, ch, frames, a, b, &mut out, map(a), out_frames);
        }
        if let Some(&p) = onsets.get(i) {
            from = p + post;
        }
    }

    // Original um jeden Einsatz, an der auf das Verhaeltnis umgerechneten Stelle.
    for &p in &onsets {
        let q = map(p);
        for d in -pre..post {
            let (src, dst) = (p + d, q + d);
            if src < 0 || src as usize >= frames || dst < 0 || dst as usize >= out_frames {
                continue;
            }
            let w = ((d + pre).min(post - d) as f32 / fade as f32).clamp(0.0, 1.0);
            for c in 0..ch {
                let o = &mut out[dst as usize * ch + c];
                *o += w * (input[src as usize * ch + c] - *o);
            }
        }
    }
    for v in &mut out {
        if !v.is_finite() {
            *v = 0.0;
        }
    }
    out
}

/// Einsatz Positionen (Sample Index) auf der Mono Summe, per Spektralfluss
/// grob gefunden und im Zeitbereich nachgeschaerft.
fn detect_onsets(mono: &[f32], sr: f32, min_gap: isize) -> Vec<isize> {
    let n = ((sr * ONSET_WINDOW_SECS) as usize)
        .next_power_of_two()
        .max(64);
    let hop = n / ONSET_HOP_DIV;
    let bins = n / 2 + 1;
    let mut planner = RealFftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(n);
    let mut scratch = fwd.make_scratch_vec();
    let hann = hann(n);
    let mut time = vec![0.0f32; n];
    let mut spec = vec![Complex::new(0.0f32, 0.0); bins];
    let mut prev_mag = vec![0.0f32; bins];
    let mut hist = [0.0f32; FLUX_HISTORY];
    let (mut count, mut prev_flux) = (0usize, 0.0f32);
    let mut found: Vec<isize> = Vec::new();

    let mut start = 0usize;
    while start < mono.len() {
        for (j, t) in time.iter_mut().enumerate() {
            *t = mono.get(start + j).copied().unwrap_or(0.0) * hann[j];
        }
        let _ = fwd.process_with_scratch(&mut time, &mut spec, &mut scratch);
        let mut flux = 0.0f32;
        for (b, s) in spec.iter().enumerate() {
            let m = s.norm();
            flux += (m - prev_mag[b]).max(0.0);
            prev_mag[b] = m;
        }
        flux /= n as f32;
        let seen = count.min(FLUX_HISTORY);
        let mean = if seen == 0 {
            0.0
        } else {
            hist[..seen].iter().sum::<f32>() / seen as f32
        };
        let rising =
            count > 0 && flux > ONSET_FLOOR && flux > ONSET_FACTOR * mean && flux > prev_flux;
        if rising
            && let Some(p) = locate_onset(mono, start as isize, n)
            && found.last().is_none_or(|l| p - l >= min_gap)
        {
            found.push(p);
        }
        hist[count % FLUX_HISTORY] = flux;
        count += 1;
        prev_flux = flux;
        start += hop;
    }
    found
}

/// Genaue Lage eines Einsatzes im Rahmen ab `start` (Laenge `n`):
/// groesstes Verhaeltnis der Energie danach zu der davor.
fn locate_onset(mono: &[f32], start: isize, n: usize) -> Option<isize> {
    const SPAN: isize = 32;
    let at = |i: isize| -> f32 {
        if i < 0 || i as usize >= mono.len() {
            0.0
        } else {
            mono[i as usize]
        }
    };
    let energy = |from: isize| -> f32 { (0..SPAN).map(|j| at(from + j).powi(2)).sum() };
    let mut best = None;
    let mut best_score = 0.0f32;
    for i in start..(start + n as isize) {
        let score = energy(i) / (energy(i - SPAN) + 1e-6 * SPAN as f32);
        if score > best_score * 1.000_001 && at(i).abs() > 0.0 {
            best_score = score;
            best = Some(i);
        }
    }
    best
}

fn hann(n: usize) -> Vec<f32> {
    (0..n)
        .map(|i| (0.5 - 0.5 * (TAU * i as f64 / n as f64).cos()) as f32)
        .collect()
}

/// Phasen Vocoder mit festen Plaenen und Puffern, dehnt Stuecke des Eingangs.
struct Vocoder {
    n: usize,
    hs: usize,
    ratio: f64,
    fwd: Arc<dyn RealToComplex<f32>>,
    inv: Arc<dyn ComplexToReal<f32>>,
    hann: Vec<f32>,
    omega: Vec<f64>,
}

impl Vocoder {
    fn new(sr: f32, ratio: f32) -> Self {
        let n = ((sr * WINDOW_SECS) as usize).next_power_of_two().max(64);
        let mut planner = RealFftPlanner::<f32>::new();
        Vocoder {
            n,
            hs: n / OVERLAP,
            ratio: ratio as f64,
            fwd: planner.plan_fft_forward(n),
            inv: planner.plan_fft_inverse(n),
            hann: hann(n),
            omega: (0..=n / 2).map(|k| TAU * k as f64 / n as f64).collect(),
        }
    }

    /// Dehnt `input[from..to)` (Rahmen Indizes, Randbereiche zaehlen als Stille)
    /// und legt das Ergebnis ab `out_off` in `out` (ersetzt, nicht addiert).
    #[allow(clippy::too_many_arguments)]
    fn run(
        &mut self,
        input: &[f32],
        ch: usize,
        frames: usize,
        from: isize,
        to: isize,
        out: &mut [f32],
        out_off: isize,
        out_frames: usize,
    ) {
        let (n, hs) = (self.n, self.hs);
        let bins = n / 2 + 1;
        let len = (to - from) as usize;
        let seg_out = (len as f64 * self.ratio).round() as usize;
        if seg_out == 0 {
            return;
        }
        let ana_hop = hs as f64 / self.ratio;
        let mut acc = vec![0.0f32; (seg_out + n) * ch];
        let mut norm = vec![0.0f32; seg_out + n];
        let mut time = vec![0.0f32; n];
        let mut spec = vec![Complex::new(0.0f32, 0.0); bins];
        let mut scratch_f = self.fwd.make_scratch_vec();
        let mut scratch_i = self.inv.make_scratch_vec();
        let mut prev_ana = vec![vec![0.0f64; bins]; ch];
        let mut syn_ph = vec![vec![0.0f64; bins]; ch];
        let mut ana_ph = vec![0.0f64; bins];
        let mut mags = vec![0.0f32; bins];
        let mut peaks: Vec<usize> = Vec::with_capacity(bins / 2);
        let mut prev_centre = 0isize;

        let mut k = 0usize;
        while k * hs < seg_out + n / 2 {
            let centre = (k as f64 * ana_hop).round() as isize;
            let start = from + centre - (n / 2) as isize;
            let hop_a = (centre - prev_centre).max(1) as f64;
            prev_centre = centre;
            for c in 0..ch {
                for (j, t) in time.iter_mut().enumerate() {
                    let i = start + j as isize;
                    *t = if i < from || i >= to || i < 0 || i as usize >= frames {
                        0.0
                    } else {
                        input[i as usize * ch + c] * self.hann[j]
                    };
                }
                let _ = self
                    .fwd
                    .process_with_scratch(&mut time, &mut spec, &mut scratch_f);
                for b in 0..bins {
                    mags[b] = spec[b].norm();
                    ana_ph[b] = spec[b].arg() as f64;
                }
                if k == 0 {
                    syn_ph[c].copy_from_slice(&ana_ph);
                } else {
                    // Spitzen im Betragsspektrum, Phase nach der momentanen Frequenz.
                    peaks.clear();
                    for b in 0..bins {
                        let lo = b.saturating_sub(2);
                        let hi = (b + 2).min(bins - 1);
                        if (lo..=hi).all(|o| o == b || mags[o] <= mags[b]) && mags[b] > 0.0 {
                            peaks.push(b);
                        }
                    }
                    if peaks.is_empty() {
                        peaks.push(0);
                    }
                    let mut region_start = 0usize;
                    for (pi, &p) in peaks.iter().enumerate() {
                        let region_end = if pi + 1 < peaks.len() {
                            (p + peaks[pi + 1]) / 2 + 1
                        } else {
                            bins
                        };
                        let dphi = ana_ph[p] - prev_ana[c][p] - self.omega[p] * hop_a;
                        let dphi = dphi - TAU * (dphi / TAU).round();
                        let inst = self.omega[p] + dphi / hop_a;
                        let rot = syn_ph[c][p] + inst * hs as f64 - ana_ph[p];
                        // Identity Phase Locking: der ganze Bereich dreht mit der Spitze.
                        for b in region_start..region_end {
                            syn_ph[c][b] = ana_ph[b] + rot;
                        }
                        region_start = region_end;
                    }
                }
                prev_ana[c].copy_from_slice(&ana_ph);
                for b in 0..bins {
                    let ph = syn_ph[c][b];
                    spec[b] = Complex::new(mags[b] * ph.cos() as f32, mags[b] * ph.sin() as f32);
                    syn_ph[c][b] = ph - TAU * (ph / TAU).round();
                }
                spec[0].im = 0.0;
                spec[bins - 1].im = 0.0;
                let _ = self
                    .inv
                    .process_with_scratch(&mut spec, &mut time, &mut scratch_i);
                for j in 0..n {
                    let dst = k * hs + j;
                    if dst < n / 2 || dst - n / 2 >= seg_out {
                        continue;
                    }
                    let d = dst - n / 2;
                    // Die inverse FFT skaliert nicht, Faktor 1/n hier.
                    acc[d * ch + c] += time[j] * self.hann[j] / n as f32;
                    if c == 0 {
                        norm[d] += self.hann[j] * self.hann[j];
                    }
                }
            }
            k += 1;
        }

        for d in 0..seg_out {
            let dst = out_off + d as isize;
            if dst < 0 || dst as usize >= out_frames {
                continue;
            }
            let w = norm[d].max(0.25);
            for c in 0..ch {
                out[dst as usize * ch + c] = acc[d * ch + c] / w;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timestretch;

    const SR: f32 = 48_000.0;

    fn sine_stereo(freq: f32, secs: f32, phase_r: f32) -> Vec<f32> {
        let n = (SR * secs) as usize;
        let mut v = Vec::with_capacity(n * 2);
        for i in 0..n {
            let a = TAU * freq as f64 * i as f64 / SR as f64;
            v.push(a.sin() as f32);
            v.push((a + phase_r as f64).sin() as f32);
        }
        v
    }

    fn channel(v: &[f32], c: usize) -> Vec<f32> {
        v.iter().skip(c).step_by(2).copied().collect()
    }

    /// Frequenz aus steigenden Nulldurchgaengen, mit Interpolation.
    fn freq_estimate(x: &[f32]) -> f32 {
        let mut first = None;
        let mut last = 0.0f32;
        let mut count = 0u32;
        for i in 1..x.len() {
            if x[i - 1] < 0.0 && x[i] >= 0.0 {
                let pos = i as f32 - 1.0 + (-x[i - 1]) / (x[i] - x[i - 1]);
                if first.is_none() {
                    first = Some(pos);
                }
                last = pos;
                count += 1;
            }
        }
        (count - 1) as f32 * SR / (last - first.unwrap())
    }

    /// Mono Klick Zug, ein Klick je `period` Samples.
    fn clicks(period: usize, count: usize) -> Vec<f32> {
        let mut v = vec![0.0f32; period * count];
        for k in 0..count {
            v[k * period + 1000] = 0.9;
        }
        v
    }

    /// Anteil der Energie, der in +-1 ms um die `count` groessten, mindestens
    /// 50 ms auseinander liegenden Spitzen liegt.
    fn sharpness(x: &[f32], count: usize) -> f32 {
        let total: f32 = x.iter().map(|v| v * v).sum();
        let mut e = x.iter().map(|v| v * v).collect::<Vec<_>>();
        let (guard, near) = (2_400usize, 48usize);
        let mut sum = 0.0;
        for _ in 0..count {
            let (p, _) = e
                .iter()
                .enumerate()
                .fold((0, 0.0), |a, (i, v)| if *v > a.1 { (i, *v) } else { a });
            let lo = p.saturating_sub(near);
            let hi = (p + near).min(x.len() - 1);
            sum += x[lo..=hi].iter().map(|v| v * v).sum::<f32>();
            let lo = p.saturating_sub(guard);
            let hi = (p + guard).min(x.len() - 1);
            e[lo..=hi].fill(0.0);
        }
        sum / total.max(1e-12)
    }

    #[test]
    fn length_follows_ratio() {
        let input = sine_stereo(440.0, 1.0, 0.0);
        for ratio in [0.5, 0.8, 1.25, 2.0] {
            let out = stretch(&input, 2, SR, ratio);
            let frames = out.len() / 2;
            let want = (48_000.0 * ratio).round() as usize;
            assert_eq!(frames, want, "{ratio}");
        }
    }

    #[test]
    fn sine_keeps_frequency() {
        let input = sine_stereo(440.0, 2.0, 0.0);
        for ratio in [0.5, 0.75, 1.5, 2.0] {
            let out = channel(&stretch(&input, 2, SR, ratio), 0);
            let mid = &out[out.len() / 4..out.len() * 3 / 4];
            let f = freq_estimate(mid);
            assert!((f - 440.0).abs() < 4.4, "{ratio}: {f}");
        }
    }

    #[test]
    fn sine_keeps_level() {
        let input = sine_stereo(440.0, 2.0, 0.0);
        let out = channel(&stretch(&input, 2, SR, 1.5), 0);
        let mid = &out[out.len() / 4..out.len() * 3 / 4];
        let rms = (mid.iter().map(|v| v * v).sum::<f32>() / mid.len() as f32).sqrt();
        assert!((rms - 0.707).abs() < 0.05, "{rms}");
    }

    #[test]
    fn clicks_at_least_as_sharp_as_wsola() {
        let input = clicks(12_000, 8);
        for ratio in [1.5, 2.0] {
            let pv = stretch(&input, 1, SR, ratio);
            let ws = timestretch::stretch(&input, 1, SR, ratio);
            let s_pv = sharpness(&pv, 8);
            let s_ws = sharpness(&ws, 8);
            assert!(s_pv >= s_ws, "{ratio}: pv {s_pv} wsola {s_ws}");
        }
    }

    #[test]
    fn click_count_is_preserved() {
        let input = clicks(12_000, 8);
        let out = stretch(&input, 1, SR, 1.5);
        // Jeder Klick bleibt eine eigene Spitze, ungefaehr bei Vielfachen von 18000.
        for k in 1..7 {
            let c = k * 18_000 + 1_500;
            let w = &out[c - 1_500..c + 1_500];
            let peak = w.iter().fold(0.0f32, |a, v| a.max(v.abs()));
            assert!(peak > 0.3, "{k}: {peak}");
        }
    }

    #[test]
    fn output_is_finite() {
        let mut input = Vec::new();
        let mut s = 12345u32;
        for _ in 0..40_000 {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            input.push((s >> 8) as f32 / 8_388_608.0 - 1.0);
        }
        for ratio in [
            0.25,
            0.5,
            1.0,
            1.7,
            2.0,
            f32::NAN,
            f32::INFINITY,
            100.0,
            -1.0,
        ] {
            let out = stretch(&input, 2, SR, ratio);
            assert!(out.iter().all(|v| v.is_finite()), "{ratio}");
        }
        assert!(stretch(&[], 2, SR, 1.5).is_empty());
        assert!(
            stretch(&[0.5; 10], 2, SR, 1.5)
                .iter()
                .all(|v| v.is_finite())
        );
    }

    #[test]
    fn output_is_deterministic() {
        let input = sine_stereo(523.0, 0.7, 0.4);
        let a = stretch(&input, 2, SR, 1.3);
        let b = stretch(&input, 2, SR, 1.3);
        assert_eq!(a, b);
    }

    #[test]
    fn silence_stays_silence() {
        let out = stretch(&vec![0.0; 2 * 30_000], 2, SR, 1.6);
        assert!(!out.is_empty());
        assert!(out.iter().all(|v| *v == 0.0));
    }

    #[test]
    fn mono_and_stereo_both_work() {
        let m = sine_stereo(300.0, 0.5, 0.0);
        let mono = channel(&m, 0);
        let out = stretch(&mono, 1, SR, 1.5);
        assert_eq!(out.len(), (mono.len() as f64 * 1.5).round() as usize);
    }
}
