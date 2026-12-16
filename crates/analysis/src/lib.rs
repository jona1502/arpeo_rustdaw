//! Tempo Erkennung, Transienten, Peaks und Lautheit.

/// Kürzeste Eingabe in Sekunden, für die ein Tempo erkannt wird.
pub const MIN_SECONDS: f64 = 4.0;

/// Erkennt das Tempo in BPM aus Mono Samples, oder `None` bei Stille und zu kurzer Eingabe.
pub fn detect_tempo(samples: &[f32], sample_rate: u32) -> Option<f64> {
    let _ = (samples, sample_rate);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Klick Spur: kurze, abklingende Rauschstöße (mit Ton) im Abstand eines Schlags.
    fn click_track(bpm: f64, sample_rate: u32, seconds: f64) -> Vec<f32> {
        let len = (seconds * f64::from(sample_rate)) as usize;
        let mut out = vec![0.0f32; len];
        let beat = 60.0 / bpm * f64::from(sample_rate);
        let burst = (0.03 * f64::from(sample_rate)) as usize;
        let mut seed = 12345u32;
        let mut k = 0u32;
        loop {
            let start = (f64::from(k) * beat).round() as usize;
            if start >= len {
                break;
            }
            for i in 0..burst.min(len - start) {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 8) as f32 / (1 << 24) as f32 - 0.5;
                let tone = (i as f32 * 0.14).sin();
                let decay = (-(i as f32) / (burst as f32 / 4.0)).exp();
                out[start + i] += 0.8 * decay * (noise + tone) * 0.5;
            }
            k += 1;
        }
        out
    }

    fn check(bpm: f64, sample_rate: u32) {
        let samples = click_track(bpm, sample_rate, 9.0);
        let found = detect_tempo(&samples, sample_rate)
            .unwrap_or_else(|| panic!("kein Tempo bei {bpm} BPM, {sample_rate} Hz"));
        assert!(
            (found - bpm).abs() <= 1.0,
            "{bpm} BPM, {sample_rate} Hz erkannt als {found}"
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn detects_clicks_at_44100_hz() {
        for bpm in [90.0, 120.0, 128.0, 140.0] {
            check(bpm, 44_100);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn detects_clicks_at_48000_hz() {
        for bpm in [90.0, 120.0, 128.0, 140.0] {
            check(bpm, 48_000);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn folds_slow_and_fast_tempi_into_range() {
        check(75.0, 44_100);
        check(170.0, 44_100);
    }

    #[test]
    fn silence_has_no_tempo() {
        assert_eq!(detect_tempo(&vec![0.0; 44_100 * 8], 44_100), None);
    }

    #[test]
    fn too_short_input_has_no_tempo() {
        let samples = click_track(120.0, 44_100, 3.0);
        assert_eq!(detect_tempo(&samples, 44_100), None);
        assert_eq!(detect_tempo(&[], 44_100), None);
        assert_eq!(detect_tempo(&samples, 0), None);
    }
}
