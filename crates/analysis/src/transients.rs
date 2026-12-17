//! Offline Transienten Erkennung (Einsätze) mit Stärke und grober Tempo Schätzung.
//!
//! Läuft nie im Audio Thread, es wird allokiert. Gedacht für Audio Quantisierung, Zerlegen in
//! Slices (Drum Rack) und die Tempo Erkennung beim Import, siehe
//! [0029-transients.md](../../../docs/decisions/0029-transients.md).

use crate::{HOP, backtrack, median, spectral_flux};

/// Ein erkannter Einsatz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transient {
    /// Position des Einsatzes in Frames (ein Frame hat alle Kanäle), Beginn des Anstiegs.
    pub frame: u64,
    /// Stärke in `(0, 1]`, bezogen auf den stärksten Einsatz der Eingabe.
    pub strength: f32,
}

/// Fenster des gleitenden Medians und Mittelwerts beiderseits eines Frames, in Sekunden.
const THRESHOLD_SECONDS: f64 = 0.1;
/// Mindestabstand zweier Einsätze in Sekunden.
const MIN_DISTANCE_SECONDS: f64 = 0.03;
/// Kleinste Schwelle des Flusses.
const FLOOR: f64 = 1e-3;
/// Liegt der größte Fluss darunter, gibt es keine Einsätze (Stille, gleichmäßige Töne).
const SILENCE: f64 = 0.05;
/// Bereich der Tempo Schätzung in BPM.
const TEMPO_MIN: f64 = 60.0;
const TEMPO_MAX: f64 = 200.0;

/// Findet Einsätze in interleaved Samples, aufsteigend nach `frame`.
///
/// Verfahren: Spektralfluss, adaptive Schwelle `Median + k * Mittelwert` über ein gleitendes
/// Fenster (`k` fällt mit der Empfindlichkeit), Spitzenwahl im Mindestabstand von 30 ms und
/// Zurückverfolgen zum Beginn des Anstiegs. `sensitivity` liegt in 0 bis 1 (NaN gilt als
/// 0,5), höhere Werte finden nie weniger Einsätze. Leer bei Stille, zu kurzer Eingabe,
/// 0 Kanälen oder Abtastrate 0. Nicht für den Audio Thread (allokiert).
pub fn detect_transients(
    samples: &[f32],
    channels: usize,
    sample_rate: u32,
    sensitivity: f32,
) -> Vec<Transient> {
    if channels == 0 || sample_rate == 0 {
        return Vec::new();
    }
    let mono: Vec<f32> = samples
        .chunks_exact(channels)
        .map(|f| {
            f.iter()
                .map(|&s| if s.is_finite() { s } else { 0.0 })
                .sum::<f32>()
                / channels as f32
        })
        .collect();
    let Some(flux) = spectral_flux(&mono) else {
        return Vec::new();
    };
    let max_flux = flux.iter().copied().fold(0.0, f64::max);
    if max_flux <= SILENCE {
        return Vec::new();
    }
    let sensitivity = if sensitivity.is_nan() {
        0.5
    } else {
        f64::from(sensitivity.clamp(0.0, 1.0))
    };
    let k = 1.0 + 6.0 * (1.0 - sensitivity);
    let per_second = f64::from(sample_rate) / HOP as f64;
    let half = (THRESHOLD_SECONDS * per_second) as usize;
    let min_distance = ((MIN_DISTANCE_SECONDS * per_second).ceil() as usize).max(1);

    let mut out: Vec<Transient> = Vec::new();
    for (i, &value) in flux.iter().enumerate() {
        let (from, to) = (i.saturating_sub(half), (i + half + 1).min(flux.len()));
        let local = &flux[from..to];
        let mean = local.iter().sum::<f64>() / local.len() as f64;
        let threshold = (median(local) + k * mean)
            .max(FLOOR)
            .max((0.02 + 0.2 * (1.0 - sensitivity)) * max_flux);
        if value <= threshold {
            continue;
        }
        // Die Spitzenwahl hängt nicht von der Schwelle ab, das hält die Zählung monoton.
        let (lo, hi) = (
            i.saturating_sub(min_distance),
            (i + min_distance + 1).min(flux.len()),
        );
        if flux[lo..i].iter().all(|&v| v <= value) && flux[i + 1..hi].iter().all(|&v| v < value) {
            let frame = backtrack(&mono, i * HOP) as u64;
            if out.last().is_none_or(|l| l.frame < frame) {
                out.push(Transient {
                    frame,
                    strength: (value / max_flux) as f32,
                });
            }
        }
    }
    out
}

/// Schätzt das Tempo in BPM (60 bis 200) aus den Abständen der Einsätze, `None` bei zu wenigen
/// Einsätzen oder ohne klare Häufung.
///
/// Histogramm der Abstände zu den nächsten drei Einsätzen (Gewicht Stärken Produkt durch
/// Abstand in Einsätzen), geglättet über Nachbarfächer; das Ergebnis ist der gewichtete
/// Mittelwert um das Maximum, auf 0,1 gerundet.
pub fn estimate_tempo(transients: &[Transient], sample_rate: u32) -> Option<f32> {
    if sample_rate == 0 || transients.len() < 4 {
        return None;
    }
    let rate = f64::from(sample_rate);
    // (bpm, Gewicht) je Abstand im Suchbereich.
    let mut votes: Vec<(f64, f64)> = Vec::new();
    for (i, a) in transients.iter().enumerate() {
        for (n, b) in transients.iter().skip(i + 1).take(3).enumerate() {
            let seconds = b.frame.saturating_sub(a.frame) as f64 / rate;
            if seconds <= 0.0 {
                continue;
            }
            let bpm = 60.0 / seconds;
            if (TEMPO_MIN..=TEMPO_MAX).contains(&bpm) {
                votes.push((bpm, f64::from(a.strength * b.strength) / (n + 1) as f64));
            }
        }
    }
    let score = |center: f64| -> f64 {
        votes
            .iter()
            .filter(|(b, _)| (b - center).abs() <= 2.0)
            .map(|(b, w)| w * (1.0 - (b - center).abs() / 2.5))
            .sum()
    };
    let mut best = (0.0, 0.0);
    let mut c = TEMPO_MIN;
    while c <= TEMPO_MAX {
        let s = score(c);
        if s > best.1 {
            best = (c, s);
        }
        c += 0.5;
    }
    if best.1 <= 0.0 {
        return None;
    }
    let (sum, weight) = votes
        .iter()
        .filter(|(b, _)| (b - best.0).abs() <= 2.0)
        .fold((0.0, 0.0), |(s, w), (b, v)| (s + b * v, w + v));
    let bpm = (sum / weight * 10.0).round() / 10.0;
    bpm.is_finite().then_some(bpm as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// Mono Signal mit kurzen Klicks (abklingender Sinus mit 3 kHz) an den gegebenen Frames.
    fn clicks(frames: &[usize], len: usize) -> Vec<f32> {
        let mut out = vec![0.0f32; len];
        for &f in frames {
            for i in 0..400 {
                if let Some(s) = out.get_mut(f + i) {
                    let t = i as f32 / RATE as f32;
                    *s += (std::f32::consts::TAU * 3000.0 * t).sin() * (-t * 900.0).exp();
                }
            }
        }
        out
    }

    #[test]
    fn finds_clicks_within_tolerance() {
        let at = [22_050, 66_150, 110_250, 154_350];
        let found = detect_transients(&clicks(&at, 200_000), 1, RATE, 0.5);
        assert_eq!(found.len(), at.len(), "{found:?}");
        for (t, &a) in found.iter().zip(&at) {
            assert!(t.frame.abs_diff(a as u64) <= 64, "{t:?} vs {a}");
            assert!(t.strength > 0.0 && t.strength <= 1.0);
        }
    }

    #[test]
    fn interleaved_stereo_uses_frames() {
        let mono = clicks(&[30_000, 90_000], 150_000);
        let stereo: Vec<f32> = mono.iter().flat_map(|&s| [s, -s * 0.5]).collect();
        let found = detect_transients(&stereo, 2, RATE, 0.5);
        assert_eq!(found.len(), 2, "{found:?}");
        assert!(found[0].frame.abs_diff(30_000) <= 64);
        assert!(found[1].frame.abs_diff(90_000) <= 64);
    }

    #[test]
    fn sensitivity_is_monotonic() {
        // Klicks mit fallender Lautstärke.
        let mut x = vec![0.0f32; 300_000];
        for (k, gain) in [1.0f32, 0.5, 0.25, 0.12, 0.06, 0.03].iter().enumerate() {
            let c = clicks(&[20_000 + k * 40_000], 300_000);
            for (o, s) in x.iter_mut().zip(c) {
                *o += s * gain;
            }
        }
        let mut last = 0;
        for step in 0..=10 {
            let n = detect_transients(&x, 1, RATE, step as f32 / 10.0).len();
            assert!(n >= last, "step {step}: {n} < {last}");
            last = n;
        }
        let low = detect_transients(&x, 1, RATE, 0.0).len();
        let high = detect_transients(&x, 1, RATE, 1.0).len();
        assert!(high > low, "{low} {high}");
    }

    #[test]
    fn silence_gives_none() {
        assert!(detect_transients(&vec![0.0; 100_000], 1, RATE, 1.0).is_empty());
    }

    #[test]
    fn steady_sine_gives_at_most_initial_onset() {
        let x: Vec<f32> = (0..100_000)
            .map(|i| (std::f32::consts::TAU * 440.0 * i as f32 / RATE as f32).sin() * 0.5)
            .collect();
        let f = detect_transients(&x, 1, RATE, 1.0);
        assert!(f.len() <= 1, "{f:?}");
    }

    #[test]
    fn degenerate_input_does_not_panic() {
        assert!(detect_transients(&[], 1, RATE, 0.5).is_empty());
        assert!(detect_transients(&[1.0; 10], 0, RATE, 0.5).is_empty());
        assert!(detect_transients(&[1.0; 5000], 1, 0, 0.5).is_empty());
        let mut x = clicks(&[10_000, 30_000], 60_000);
        x[100] = f32::NAN;
        x[200] = f32::INFINITY;
        x[300] = f32::MAX;
        for s in [f32::NAN, -1.0, 2.0] {
            for t in detect_transients(&x, 1, RATE, s) {
                assert!(t.strength.is_finite());
            }
        }
    }

    #[test]
    fn tempo_of_120_bpm_click_train() {
        let at: Vec<usize> = (0..16).map(|k| 10_000 + k * 22_050).collect();
        let x = clicks(&at, 400_000);
        let found = detect_transients(&x, 1, RATE, 0.5);
        let bpm = estimate_tempo(&found, RATE).expect("tempo");
        assert!((bpm - 120.0).abs() <= 1.0, "{bpm}");
    }

    #[test]
    fn tempo_needs_enough_onsets() {
        let one = [Transient {
            frame: 0,
            strength: 1.0,
        }];
        assert_eq!(estimate_tempo(&one, RATE), None);
        assert_eq!(estimate_tempo(&[], 0), None);
    }
}
