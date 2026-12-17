//! Zeit Dehnung ohne Tonhoehen Aenderung (WSOLA), offline.
//!
//! Nur fuer Hintergrund Threads gedacht (Laden eines Clips, Cache wie bei
//! den Peaks). Die Funktion allokiert und darf nie im Audio Thread laufen.

/// Dehnt interleaved Audio um `ratio` (Ausgabe Laenge = Eingabe Laenge * ratio).
/// `ratio` wird auf 0.25 bis 4.0 begrenzt, ungueltige Werte zaehlen als 1.0.
/// Alle Kanaele teilen dieselben Schnittpunkte, die Stereo Lage bleibt erhalten.
pub fn stretch(input: &[f32], channels: usize, sample_rate: f32, ratio: f32) -> Vec<f32> {
    let _ = (input, channels, sample_rate, ratio);
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    fn sine_stereo(freq: f32, secs: f32, phase_r: f32) -> Vec<f32> {
        let n = (SR * secs) as usize;
        let mut v = Vec::with_capacity(n * 2);
        for i in 0..n {
            let t = i as f64 / SR as f64;
            let a = std::f64::consts::TAU * freq as f64 * t;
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

    #[test]
    fn length_follows_ratio() {
        let input = sine_stereo(440.0, 1.0, 0.0);
        for ratio in [0.5, 0.8, 1.25, 2.0] {
            let out = stretch(&input, 2, SR, ratio);
            let frames = out.len() / 2;
            let want = (48_000.0 * ratio) as f32;
            assert!((frames as f32 - want).abs() <= 2_000.0, "{ratio}: {frames}");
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
    fn ratio_one_is_near_identity() {
        let input = sine_stereo(330.0, 0.5, 0.3);
        let out = stretch(&input, 2, SR, 1.0);
        assert_eq!(out.len(), input.len());
        let n = input.len() - 4_000;
        let err = input[..n]
            .iter()
            .zip(&out[..n])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0, f32::max);
        assert!(err < 1e-3, "{err}");
    }

    #[test]
    fn output_is_finite() {
        let mut input = Vec::new();
        let mut s = 12345u32;
        for _ in 0..40_000 {
            s = s.wrapping_mul(1664525).wrapping_add(1013904223);
            input.push((s >> 8) as f32 / 8_388_608.0 - 1.0);
        }
        for ratio in [0.5, 1.0, 1.7, 2.0, f32::NAN, 100.0, -1.0] {
            let out = stretch(&input, 2, SR, ratio);
            assert!(out.iter().all(|v| v.is_finite()), "{ratio}");
        }
        assert!(stretch(&[], 2, SR, 1.5).is_empty());
    }

    #[test]
    fn stereo_channels_stay_aligned() {
        // Rechts ist links mit Faktor 0.5: gleiche Schnittpunkte ergeben exakt dieses Verhaeltnis.
        let n = 48_000;
        let mut input = Vec::new();
        for i in 0..n {
            let t = i as f32 / SR;
            let l = (440.0 * std::f32::consts::TAU * t).sin()
                + 0.3 * (1_130.0 * std::f32::consts::TAU * t).sin();
            input.push(l);
            input.push(0.5 * l);
        }
        let out = stretch(&input, 2, SR, 1.4);
        for f in out.chunks(2) {
            assert!((f[1] - 0.5 * f[0]).abs() < 1e-5);
        }
    }

    #[test]
    fn silence_stays_silence() {
        let out = stretch(&vec![0.0; 2 * 30_000], 2, SR, 1.6);
        assert!(!out.is_empty());
        assert!(out.iter().all(|v| *v == 0.0));
    }
}
