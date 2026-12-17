//! Offline Transienten Erkennung (Einsätze) mit Stärke und grober Tempo Schätzung.
//!
//! Läuft nie im Audio Thread, es wird allokiert. Gedacht für Audio Quantisierung, Zerlegen in
//! Slices (Drum Rack) und die Tempo Erkennung beim Import, siehe
//! [0029-transients.md](../../../docs/decisions/0029-transients.md).

/// Ein erkannter Einsatz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Transient {
    /// Position des Einsatzes in Frames (ein Frame hat alle Kanäle), Beginn des Anstiegs.
    pub frame: u64,
    /// Stärke in `(0, 1]`, bezogen auf den stärksten Einsatz der Eingabe.
    pub strength: f32,
}

/// Findet Einsätze in interleaved Samples, aufsteigend nach `frame`.
///
/// `sensitivity` liegt in 0 bis 1 (NaN gilt als 0,5), höhere Werte finden nie weniger
/// Einsätze. Leer bei Stille, zu kurzer Eingabe, 0 Kanälen oder Abtastrate 0.
pub fn detect_transients(
    samples: &[f32],
    channels: usize,
    sample_rate: u32,
    sensitivity: f32,
) -> Vec<Transient> {
    let _ = (samples, channels, sample_rate, sensitivity);
    Vec::new()
}

/// Schätzt das Tempo in BPM (60 bis 200) aus den Abständen der Einsätze, `None` bei zu wenigen
/// Einsätzen oder ohne klare Häufung.
pub fn estimate_tempo(transients: &[Transient], sample_rate: u32) -> Option<f32> {
    let _ = (transients, sample_rate);
    None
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
        assert!(detect_transients(&x, 1, RATE, 1.0).len() <= 1);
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
