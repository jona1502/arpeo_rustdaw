//! Tempo Erkennung, Transienten, Peaks und Lautheit.
//!
//! Das Tempo kommt aus einer Hüllkurve der Einsätze (Spektralfluss), deren Autokorrelation und
//! einer Bewertung der Kandidaten mit Kammfilter über die Vielfachen des Schlagabstands.

use realfft::RealFftPlanner;

/// Kürzeste Eingabe in Sekunden, für die ein Tempo erkannt wird.
pub const MIN_SECONDS: f64 = 4.0;

/// Fenstergröße der FFT in Samples.
const WINDOW: usize = 1024;
/// Schrittweite zwischen zwei Fenstern in Samples.
const HOP: usize = 256;
/// Suchbereich der Kandidaten in BPM.
const SEARCH_MIN: f64 = 60.0;
const SEARCH_MAX: f64 = 200.0;
/// Bereich, in den das Ergebnis gefaltet wird (Verdopplung oder Halbierung).
const FOLD_MIN: f64 = 70.0;
const FOLD_MAX: f64 = 180.0;
/// Schrittweite der Kandidaten in BPM, zugleich die Rundung des Ergebnisses.
const STEP: f64 = 0.1;
/// Gewichte der ersten Vielfachen des Schlagabstands im Kammfilter. Fallende Gewichte lassen
/// den Schlag vor seiner halben Geschwindigkeit gewinnen.
const WEIGHTS: [f64; 4] = [1.0, 0.6, 0.4, 0.3];
const HARMONICS: usize = WEIGHTS.len();
/// Unter dieser Bewertung (normierte Autokorrelation) gilt der Verlauf als ohne Tempo.
const MIN_SCORE: f64 = 0.05;

/// Erkennt das Tempo in BPM aus Mono Samples, oder `None` bei Stille und zu kurzer Eingabe.
///
/// Das Ergebnis liegt in 70 bis 180 BPM und ist auf 0,1 BPM gerundet.
pub fn detect_tempo(samples: &[f32], sample_rate: u32) -> Option<f64> {
    if sample_rate == 0 || (samples.len() as f64) < MIN_SECONDS * f64::from(sample_rate) {
        return None;
    }
    let flux = onset_envelope(samples)?;
    let frame_rate = f64::from(sample_rate) / HOP as f64;
    let acf = autocorrelation(&flux, (HARMONICS as f64 * frame_rate) as usize + 2)?;
    let bpm = best_tempo(&acf, frame_rate)?;
    Some(fold(bpm))
}

/// Hüllkurve der Einsätze für die Tempo Erkennung: Spektralfluss, `None` bei Stille.
fn onset_envelope(samples: &[f32]) -> Option<Vec<f64>> {
    let flux = spectral_flux(samples)?;
    let peak = flux.iter().cloned().fold(0.0, f64::max);
    (peak > 1e-3).then_some(flux)
}

/// Spektralfluss: je Fenster die Summe der Zunahmen der (log gestauchten) Beträge gegenüber dem
/// Fenster davor. Fenster `i` beginnt bei `i * HOP`. `None`, wenn die FFT scheitert.
fn spectral_flux(samples: &[f32]) -> Option<Vec<f64>> {
    let window: Vec<f32> = (0..WINDOW)
        .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / WINDOW as f32).cos())
        .collect();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(WINDOW);
    let mut input = fft.make_input_vec();
    let mut spectrum = fft.make_output_vec();
    let mut scratch = fft.make_scratch_vec();
    let mut previous = vec![0.0f32; spectrum.len()];
    let mut flux = Vec::new();
    let mut start = 0;
    while start + WINDOW <= samples.len() {
        for ((slot, sample), w) in input.iter_mut().zip(&samples[start..]).zip(&window) {
            *slot = if sample.is_finite() { sample * w } else { 0.0 };
        }
        fft.process_with_scratch(&mut input, &mut spectrum, &mut scratch)
            .ok()?;
        let mut sum = 0.0f32;
        for (bin, prev) in spectrum.iter().zip(previous.iter_mut()) {
            let level = (1.0 + 100.0 * bin.norm() / WINDOW as f32).ln();
            sum += (level - *prev).max(0.0);
            *prev = level;
        }
        flux.push(f64::from(sum));
        start += HOP;
    }
    // Das erste Fenster hat keinen Vorgänger, sein Fluss ist der ganze Pegel und kein Einsatz.
    if !flux.is_empty() {
        flux[0] = 0.0;
    }
    Some(flux)
}

/// Autokorrelation der um den Mittelwert bereinigten Hüllkurve für die Verschiebungen
/// `0..max_lag`, bezogen auf Verschiebung 0 und je Verschiebung nach der Überlappung gewichtet.
fn autocorrelation(flux: &[f64], max_lag: usize) -> Option<Vec<f64>> {
    let n = flux.len();
    let mean = flux.iter().sum::<f64>() / n as f64;
    let centered: Vec<f64> = flux.iter().map(|v| v - mean).collect();
    let max_lag = max_lag.min(n);
    let zero: f64 = centered.iter().map(|v| v * v).sum::<f64>() / n as f64;
    if zero <= 1e-12 {
        return None;
    }
    let raw: Vec<f64> = (0..max_lag)
        .map(|lag| {
            let sum: f64 = centered[lag..]
                .iter()
                .zip(&centered)
                .map(|(a, b)| a * b)
                .sum();
            sum / (n - lag) as f64 / zero
        })
        .collect();
    // Leicht glätten: Einsätze fallen je nach Lage zum Fenster auf ein oder zwei Fenster.
    Some(
        (0..raw.len())
            .map(|i| {
                let left = raw[i.saturating_sub(1)];
                let right = raw[(i + 1).min(raw.len() - 1)];
                0.25 * left + 0.5 * raw[i] + 0.25 * right
            })
            .collect(),
    )
}

/// Wert der Autokorrelation bei gebrochener Verschiebung (linear), `None` hinter dem Ende.
fn at(acf: &[f64], lag: f64) -> Option<f64> {
    let i = lag.floor() as usize;
    let frac = lag - lag.floor();
    let a = *acf.get(i)?;
    let b = *acf.get(i + 1)?;
    Some(a + (b - a) * frac)
}

/// Der Kandidat mit der höchsten Bewertung: Mittel der Autokorrelation bei den ersten Vielfachen
/// seines Schlagabstands. Vielfache hinter dem Ende der Autokorrelation zählen nicht.
fn best_tempo(acf: &[f64], frame_rate: f64) -> Option<f64> {
    let steps = ((SEARCH_MAX - SEARCH_MIN) / STEP).round() as usize;
    let mut best: Option<(f64, f64)> = None;
    for k in 0..=steps {
        let bpm = SEARCH_MIN + k as f64 * STEP;
        let lag = 60.0 * frame_rate / bpm;
        let mut sum = 0.0;
        let mut weights = 0.0;
        let mut found = 0;
        for (h, weight) in WEIGHTS.iter().enumerate() {
            if let Some(value) = at(acf, lag * (h + 1) as f64) {
                sum += weight * value;
                weights += weight;
                found += 1;
            }
        }
        // Mindestens zwei Vielfache, sonst fehlt der Kamm.
        if found < 2 {
            continue;
        }
        let score = sum / weights;
        if best.is_none_or(|(_, s)| score > s) {
            best = Some((bpm, score));
        }
    }
    best.filter(|&(_, score)| score >= MIN_SCORE)
        .map(|(bpm, _)| bpm)
}

/// Faltet das Tempo durch Verdoppeln oder Halbieren in 70 bis 180 BPM und rundet auf 0,1.
fn fold(mut bpm: f64) -> f64 {
    while bpm < FOLD_MIN {
        bpm *= 2.0;
    }
    while bpm > FOLD_MAX {
        bpm /= 2.0;
    }
    (bpm / STEP).round() * STEP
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
    fn detects_clicks_at_44100_hz() {
        for bpm in [90.0, 120.0, 128.0, 140.0] {
            check(bpm, 44_100);
        }
    }

    #[test]
    fn detects_clicks_at_48000_hz() {
        for bpm in [90.0, 120.0, 128.0, 140.0] {
            check(bpm, 48_000);
        }
    }

    #[test]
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
