//! Zeit Dehnung Version 2: Phasen Vocoder mit Identity Phase Locking und
//! Erhalt der Einsaetze, offline. Geruest, die Umsetzung folgt.

/// Dehnt interleaved Audio um `ratio`, Signatur wie `timestretch::stretch`.
pub fn stretch(_input: &[f32], _channels: usize, _sample_rate: f32, _ratio: f32) -> Vec<f32> {
    Vec::new()
}

use std::f64::consts::TAU;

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
