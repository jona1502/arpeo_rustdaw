//! Tempo Erkennung, Transienten, Peaks und Lautheit.
//!
//! Das Tempo kommt aus einer Hüllkurve der Einsätze (Spektralfluss), deren Autokorrelation und
//! einer Bewertung der Kandidaten mit Kammfilter über die Vielfachen des Schlagabstands.

use realfft::RealFftPlanner;

pub mod beats;
pub mod chord_labels;
pub mod chords;
pub mod live_loudness;
pub mod peak_cache;
pub mod spectrum;
pub mod theory;
pub mod transients;

pub use beats::{BeatGrid, track_beats};
pub use chord_labels::{chord_label, key_label};
pub use chords::{Chord, ChordAnalysis, ChordSegment, Key, Mode, Quality, analyze_chords};
pub use live_loudness::{DISTRIBUTION_BINS, LiveLoudness, LiveReading, LiveStep};
pub use transients::{Transient, detect_transients, estimate_tempo};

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

/// Findet Einsätze (Transienten) in Mono Samples und liefert ihre Positionen in Samples,
/// aufsteigend sortiert. `sensitivity` liegt in 0 bis 1, höhere Werte finden mehr Einsätze.
/// Bei Stille, zu kurzer Eingabe oder Abtastrate 0 ist das Ergebnis leer. Ein Einsatz im ersten
/// Fenster (die ersten 1024 Samples) wird nicht gefunden, weil ihm der Vorgänger fehlt.
pub fn detect_onsets(samples: &[f32], sample_rate: u32, sensitivity: f32) -> Vec<usize> {
    if sample_rate == 0 {
        return Vec::new();
    }
    let Some(flux) = spectral_flux(samples) else {
        return Vec::new();
    };
    let max_flux = flux.iter().cloned().fold(0.0, f64::max);
    if max_flux <= ONSET_FLOOR {
        return Vec::new();
    }
    let sensitivity = if sensitivity.is_nan() {
        0.5
    } else {
        f64::from(sensitivity.clamp(0.0, 1.0))
    };
    // Abstand der Schwelle vom gleitenden Median, bezogen auf den größten Fluss.
    let offset = max_flux * (0.02 + 0.5 * (1.0 - sensitivity));
    let frames_per_second = f64::from(sample_rate) / HOP as f64;
    let half_median = (MEDIAN_SECONDS * frames_per_second) as usize;
    let min_distance = ((MIN_DISTANCE_SECONDS * frames_per_second).ceil() as usize).max(1);

    let mut onsets = Vec::new();
    for (i, &value) in flux.iter().enumerate() {
        let from = i.saturating_sub(half_median);
        let to = (i + half_median + 1).min(flux.len());
        let threshold = (median(&flux[from..to]) + offset).max(ONSET_FLOOR);
        if value <= threshold {
            continue;
        }
        // Spitze nur, wenn sie im Mindestabstand die größte ist. Das hängt nicht von der
        // Schwelle ab, deshalb findet höhere Empfindlichkeit nie weniger Einsätze.
        let lo = i.saturating_sub(min_distance);
        let hi = (i + min_distance + 1).min(flux.len());
        let is_peak =
            flux[lo..i].iter().all(|&v| v <= value) && flux[i + 1..hi].iter().all(|&v| v < value);
        if is_peak {
            onsets.push(backtrack(samples, i * HOP));
        }
    }
    onsets.sort_unstable();
    onsets.dedup();
    onsets
}

/// Unter diesem Fluss gilt das Signal als still.
const ONSET_FLOOR: f64 = 1e-3;
/// Halbe Breite des Fensters für den gleitenden Median in Sekunden.
const MEDIAN_SECONDS: f64 = 0.1;
/// Mindestabstand zweier Einsätze in Sekunden.
const MIN_DISTANCE_SECONDS: f64 = 0.05;
/// Blockgröße in Samples, mit der die Hüllkurve beim Zurückverfolgen abgetastet wird.
const BACKTRACK_BLOCK: usize = 16;
/// Anteil des größten Betrags im Bereich, ab dem der Anstieg als Einsatz zählt.
const BACKTRACK_RATIO: f32 = 0.1;

/// Median einer nicht leeren Folge (Mittel der beiden mittleren Werte bei gerader Länge).
fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_unstable_by(f64::total_cmp);
    let mid = sorted.len() / 2;
    match sorted.len() {
        0 => 0.0,
        n if n % 2 == 1 => sorted[mid],
        _ => 0.5 * (sorted[mid - 1] + sorted[mid]),
    }
}

/// Genaue Lage des Einsatzes zu einem Flussmaximum: Das Fenster ab `start` umfasst `WINDOW`
/// Samples. Darin liegt der erste Block, dessen Betrag den Anteil `BACKTRACK_RATIO` des
/// größten Betrags erreicht, und darin das erste Sample über dieser Schwelle.
fn backtrack(samples: &[f32], start: usize) -> usize {
    let end = (start + WINDOW).min(samples.len());
    let start = start.min(end);
    let level = |x: f32| if x.is_finite() { x.abs() } else { 0.0 };
    let peak = samples[start..end]
        .iter()
        .map(|&x| level(x))
        .fold(0.0, f32::max);
    if peak <= 0.0 {
        return start;
    }
    let threshold = peak * BACKTRACK_RATIO;
    let mut block = start;
    while block < end {
        let block_end = (block + BACKTRACK_BLOCK).min(end);
        if let Some(offset) = samples[block..block_end]
            .iter()
            .position(|&x| level(x) >= threshold)
        {
            return block + offset;
        }
        block = block_end;
    }
    start
}

/// Lautheit eines Stereo Signals nach ITU-R BS.1770 und EBU R128.
///
/// Werte ohne Messung (Stille, zu kurze Eingabe) sind `f64::NEG_INFINITY`, die Lautheitsspanne
/// ist dann 0.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Loudness {
    /// Integrierte Lautheit mit Gating in LUFS.
    pub integrated_lufs: f64,
    /// Größte Kurzzeit Lautheit (Fenster von 3 s) in LUFS, erst ab 3 s Länge messbar.
    pub short_term_max_lufs: f64,
    /// Lautheitsspanne (LRA) in LU.
    pub loudness_range: f64,
    /// Größter True Peak (4fach überabgetastet) beider Kanäle in dBTP.
    pub true_peak_dbtp: f64,
    /// Größter Sample Peak beider Kanäle in dBFS.
    pub sample_peak_dbfs: f64,
}

/// Misst die Lautheit von linkem und rechtem Kanal. Bei ungleicher Länge zählt die kürzere,
/// `NaN` und unendliche Werte zählen als 0.
pub fn loudness(left: &[f32], right: &[f32], sample_rate: u32) -> Loudness {
    measure_loudness(left, right, sample_rate).unwrap_or(NO_LOUDNESS)
}

/// Ergebnis ohne Messung.
const NO_LOUDNESS: Loudness = Loudness {
    integrated_lufs: f64::NEG_INFINITY,
    short_term_max_lufs: f64::NEG_INFINITY,
    loudness_range: 0.0,
    true_peak_dbtp: f64::NEG_INFINITY,
    sample_peak_dbfs: f64::NEG_INFINITY,
};

/// Länge eines Blocks in Sekunden, nach dem die Kurzzeit Lautheit abgelesen wird.
const LOUDNESS_STEP_SECONDS: f64 = 0.1;
/// Länge des Kurzzeit Fensters in Sekunden.
const SHORT_TERM_SECONDS: f64 = 3.0;

/// Wie `loudness`, aber `None` bei Fehlern der Bibliothek oder ungültiger Abtastrate.
fn measure_loudness(left: &[f32], right: &[f32], sample_rate: u32) -> Option<Loudness> {
    use ebur128::{EbuR128, Mode};

    let len = left.len().min(right.len());
    if len == 0 || sample_rate == 0 {
        return None;
    }
    let clean = |x: f32| if x.is_finite() { x } else { 0.0 };
    let left: Vec<f32> = left[..len].iter().map(|&x| clean(x)).collect();
    let right: Vec<f32> = right[..len].iter().map(|&x| clean(x)).collect();

    let mode = Mode::I | Mode::S | Mode::LRA | Mode::TRUE_PEAK | Mode::SAMPLE_PEAK;
    let mut meter = EbuR128::new(2, sample_rate, mode).ok()?;
    let step = ((LOUDNESS_STEP_SECONDS * f64::from(sample_rate)) as usize).max(1);
    let short_term_len = (SHORT_TERM_SECONDS * f64::from(sample_rate)) as usize;
    let mut short_term_max = f64::NEG_INFINITY;
    let mut fed = 0;
    while fed < len {
        let end = (fed + step).min(len);
        meter
            .add_frames_planar_f32(&[&left[fed..end], &right[fed..end]])
            .ok()?;
        fed = end;
        if fed >= short_term_len
            && let Ok(value) = meter.loudness_shortterm()
        {
            short_term_max = short_term_max.max(value);
        }
    }

    let integrated_lufs = meter.loudness_global().ok()?;
    let loudness_range = meter.loudness_range().ok()?;
    let to_db = |linear: f64| {
        if linear > 0.0 {
            20.0 * linear.log10()
        } else {
            f64::NEG_INFINITY
        }
    };
    let peak = |f: &dyn Fn(u32) -> Result<f64, ebur128::Error>| {
        (0..2).filter_map(|c| f(c).ok()).fold(0.0, f64::max)
    };
    Some(Loudness {
        integrated_lufs,
        short_term_max_lufs: short_term_max,
        loudness_range: if loudness_range.is_finite() {
            loudness_range
        } else {
            0.0
        },
        true_peak_dbtp: to_db(peak(&|c| meter.true_peak(c))),
        sample_peak_dbfs: to_db(peak(&|c| meter.sample_peak(c))),
    })
}

/// Minimum und Maximum je Block von `bucket` Samples (der letzte Block darf kürzer sein).
/// `NaN` und unendliche Werte zählen als 0, `bucket` 0 gilt als 1.
pub fn peaks(samples: &[f32], bucket: usize) -> Vec<(f32, f32)> {
    let clean = |x: f32| if x.is_finite() { x } else { 0.0 };
    samples
        .chunks(bucket.max(1))
        .map(|chunk| {
            chunk
                .iter()
                .map(|&x| clean(x))
                .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), x| {
                    (lo.min(x), hi.max(x))
                })
        })
        .collect()
}

/// Peak Zwischenspeicher mit mehreren Auflösungen für die Wellenform: Ebene 0 hat Blöcke von
/// `base_bucket` Samples, jede weitere Ebene fasst je zwei Blöcke der vorigen zusammen.
#[derive(Debug, Clone, PartialEq)]
pub struct PeakPyramid {
    base_bucket: usize,
    levels: Vec<Vec<(f32, f32)>>,
}

impl PeakPyramid {
    /// Baut alle Ebenen bis hinauf zu einem einzigen Block. Leere Eingabe ergibt keine Ebene.
    pub fn new(samples: &[f32], base_bucket: usize) -> Self {
        let base_bucket = base_bucket.max(1);
        Self::from_base(base_bucket, peaks(samples, base_bucket))
    }

    /// Baut die Ebenen über fertigen Blöcken der Ebene 0 (je `base_bucket` Samples), etwa aus
    /// einem Strom, dessen Samples nicht komplett im Speicher liegen. Leere Blöcke ergeben keine
    /// Ebene.
    pub fn from_base(base_bucket: usize, base: Vec<(f32, f32)>) -> Self {
        let base_bucket = base_bucket.max(1);
        let mut levels = Vec::new();
        let mut current = base;
        while !current.is_empty() {
            let next: Vec<(f32, f32)> = if current.len() > 1 {
                current
                    .chunks(2)
                    .map(|pair| {
                        pair.iter()
                            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), &(a, b)| {
                                (lo.min(a), hi.max(b))
                            })
                    })
                    .collect()
            } else {
                Vec::new()
            };
            levels.push(current);
            current = next;
        }
        Self {
            base_bucket,
            levels,
        }
    }

    /// Anzahl der Ebenen.
    pub fn level_count(&self) -> usize {
        self.levels.len()
    }

    /// Blöcke der Ebene `level`, `None` hinter der letzten Ebene.
    pub fn level(&self, level: usize) -> Option<&[(f32, f32)]> {
        self.levels.get(level).map(Vec::as_slice)
    }

    /// Samples je Block auf Ebene `level`.
    pub fn bucket_size(&self, level: usize) -> usize {
        self.base_bucket.saturating_mul(1 << level.min(63))
    }

    /// Gröbste Ebene, deren Blöcke höchstens `samples_per_pixel` Samples umfassen, sonst
    /// Ebene 0. `None` ohne Ebenen.
    pub fn level_for(&self, samples_per_pixel: usize) -> Option<usize> {
        if self.levels.is_empty() {
            return None;
        }
        let level = (0..self.levels.len())
            .rev()
            .find(|&level| self.bucket_size(level) <= samples_per_pixel);
        Some(level.unwrap_or(0))
    }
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

    /// Kurzer Stoß mit schnellem Anstieg (1 ms) und Abklingen, Rauschen plus Ton, ab `start`.
    fn add_burst(out: &mut [f32], start: usize, sample_rate: u32, amp: f32, seed: &mut u32) {
        let attack = (0.001 * f64::from(sample_rate)) as usize;
        let len = (0.04 * f64::from(sample_rate)) as usize;
        for i in 0..len.min(out.len().saturating_sub(start)) {
            *seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let noise = (*seed >> 8) as f32 / (1 << 24) as f32 - 0.5;
            let tone = (i as f32 * 0.2).sin();
            let rise = ((i + 1) as f32 / attack.max(1) as f32).min(1.0);
            let decay = (-(i as f32) / (len as f32 / 5.0)).exp();
            out[start + i] += amp * rise * decay * (noise + tone) * 0.5;
        }
    }

    fn bursts_at(positions: &[usize], amps: &[f32], sample_rate: u32, seconds: f64) -> Vec<f32> {
        let mut out = vec![0.0f32; (seconds * f64::from(sample_rate)) as usize];
        let mut seed = 777u32;
        for (&pos, &amp) in positions.iter().zip(amps) {
            add_burst(&mut out, pos, sample_rate, amp, &mut seed);
        }
        out
    }

    #[test]
    fn onsets_land_on_known_positions() {
        for sample_rate in [44_100u32, 48_000] {
            let ms = |t: f64| (t * f64::from(sample_rate)) as usize;
            let truth = [ms(0.3), ms(0.75), ms(1.4), ms(1.9), ms(2.6)];
            let samples = bursts_at(&truth, &[0.8; 5], sample_rate, 3.2);
            let found = detect_onsets(&samples, sample_rate, 0.5);
            assert_eq!(found.len(), truth.len(), "{sample_rate} Hz: {found:?}");
            let tolerance = ms(0.005);
            for (f, t) in found.iter().zip(&truth) {
                assert!(
                    f.abs_diff(*t) <= tolerance,
                    "{f} statt {t} bei {sample_rate} Hz"
                );
            }
        }
    }

    #[test]
    fn onsets_follow_a_click_track() {
        let sample_rate = 44_100;
        let samples = click_track(120.0, sample_rate, 6.0);
        let found = detect_onsets(&samples, sample_rate, 0.5);
        let beat = 0.5 * f64::from(sample_rate);
        // Ein Einsatz im allerersten Fenster hat keinen Vorgänger und wird nicht gefunden.
        assert_eq!(found.len(), 11, "{found:?}");
        for (k, f) in found.iter().enumerate() {
            let truth = ((k + 1) as f64 * beat).round() as usize;
            assert!(f.abs_diff(truth) <= 221, "{f} statt {truth}");
        }
    }

    #[test]
    fn silence_has_no_onsets() {
        assert!(detect_onsets(&vec![0.0; 44_100 * 3], 44_100, 1.0).is_empty());
    }

    #[test]
    fn degenerate_input_has_no_onsets_and_does_not_panic() {
        assert!(detect_onsets(&[], 44_100, 0.5).is_empty());
        assert!(detect_onsets(&[0.5; 100], 44_100, 0.5).is_empty());
        assert!(detect_onsets(&vec![0.5; 44_100], 0, 0.5).is_empty());
        let nan = vec![f32::NAN; 44_100];
        assert!(detect_onsets(&nan, 44_100, 0.5).is_empty());
        let samples = bursts_at(&[10_000], &[0.8], 44_100, 1.0);
        for s in [f32::NAN, -3.0, 7.0, f32::INFINITY] {
            let _ = detect_onsets(&samples, 44_100, s);
        }
    }

    #[test]
    fn nan_samples_count_as_silence_between_onsets() {
        let mut samples = bursts_at(&[13_000, 40_000], &[0.8, 0.8], 44_100, 2.0);
        samples[25_000] = f32::NAN;
        samples[26_000] = f32::INFINITY;
        assert_eq!(detect_onsets(&samples, 44_100, 0.5).len(), 2);
    }

    #[test]
    fn higher_sensitivity_never_finds_fewer_onsets() {
        let sample_rate = 44_100;
        let ms = |t: f64| (t * f64::from(sample_rate)) as usize;
        let truth = [ms(0.3), ms(0.8), ms(1.3), ms(1.8), ms(2.3), ms(2.8)];
        let amps = [0.9, 0.5, 0.25, 0.1, 0.04, 0.015];
        let samples = bursts_at(&truth, &amps, sample_rate, 3.4);
        let counts: Vec<usize> = (0..=10)
            .map(|k| detect_onsets(&samples, sample_rate, k as f32 / 10.0).len())
            .collect();
        assert!(counts.windows(2).all(|w| w[0] <= w[1]), "{counts:?}");
        assert!(counts[0] < counts[10], "{counts:?}");
        assert!(counts[10] <= 6, "{counts:?}");
    }

    fn sine(freq: f64, dbfs: f64, sample_rate: u32, seconds: f64) -> Vec<f32> {
        let amp = 10f64.powf(dbfs / 20.0);
        (0..(seconds * f64::from(sample_rate)) as usize)
            .map(|i| {
                (amp * (std::f64::consts::TAU * freq * i as f64 / f64::from(sample_rate)).sin())
                    as f32
            })
            .collect()
    }

    #[test]
    fn stereo_sine_at_minus_20_dbfs_measures_minus_20_lufs() {
        for sample_rate in [44_100u32, 48_000] {
            let ch = sine(997.0, -20.0, sample_rate, 8.0);
            let l = loudness(&ch, &ch, sample_rate);
            assert!((l.integrated_lufs + 20.0).abs() <= 0.5, "{l:?}");
            assert!((l.short_term_max_lufs + 20.0).abs() <= 0.5, "{l:?}");
            assert!(l.loudness_range < 1.0, "{l:?}");
            assert!((l.sample_peak_dbfs + 20.0).abs() <= 0.1, "{l:?}");
            assert!((l.true_peak_dbtp + 20.0).abs() <= 0.3, "{l:?}");
        }
    }

    #[test]
    fn full_scale_sine_on_one_channel_is_about_minus_3_lufs() {
        let ch = sine(997.0, 0.0, 48_000, 6.0);
        let silent = vec![0.0; ch.len()];
        let l = loudness(&ch, &silent, 48_000);
        assert!((l.integrated_lufs + 3.01).abs() <= 0.5, "{l:?}");
    }

    #[test]
    fn full_scale_sine_peaks_near_zero_dbtp() {
        let ch = sine(997.0, 0.0, 48_000, 4.0);
        let l = loudness(&ch, &ch, 48_000);
        assert!(l.true_peak_dbtp.abs() <= 0.3, "{l:?}");
        assert!(
            l.sample_peak_dbfs <= 0.0 && l.sample_peak_dbfs > -0.1,
            "{l:?}"
        );
        assert!((l.integrated_lufs).abs() <= 0.5, "{l:?}");
    }

    #[test]
    fn true_peak_is_not_below_sample_peak() {
        // Ein Ton bei einem Viertel der Abtastrate mit Phase 45 Grad trifft nie den Scheitel.
        let sample_rate = 48_000;
        let ch: Vec<f32> = (0..sample_rate as usize * 4)
            .map(|i| {
                (std::f64::consts::FRAC_PI_4 + std::f64::consts::FRAC_PI_2 * i as f64).sin() as f32
            })
            .collect();
        let l = loudness(&ch, &ch, sample_rate);
        assert!(l.true_peak_dbtp >= l.sample_peak_dbfs, "{l:?}");
        assert!(l.true_peak_dbtp > l.sample_peak_dbfs + 1.0, "{l:?}");
    }

    #[test]
    fn loudness_range_reflects_quiet_and_loud_sections() {
        let mut ch = sine(997.0, -40.0, 48_000, 12.0);
        ch.extend(sine(997.0, -20.0, 48_000, 12.0));
        let l = loudness(&ch, &ch, 48_000);
        assert!(l.loudness_range > 10.0, "{l:?}");
        assert!((l.short_term_max_lufs + 20.0).abs() <= 0.5, "{l:?}");
    }

    #[test]
    fn silence_has_no_loudness() {
        let silent = vec![0.0f32; 48_000 * 4];
        let l = loudness(&silent, &silent, 48_000);
        assert_eq!(l.integrated_lufs, f64::NEG_INFINITY);
        assert_eq!(l.short_term_max_lufs, f64::NEG_INFINITY);
        assert_eq!(l.true_peak_dbtp, f64::NEG_INFINITY);
        assert_eq!(l.sample_peak_dbfs, f64::NEG_INFINITY);
        assert_eq!(l.loudness_range, 0.0);
    }

    #[test]
    fn degenerate_loudness_input_does_not_panic() {
        let _ = loudness(&[], &[], 48_000);
        let _ = loudness(&[0.5; 10], &[0.5; 10], 0);
        let _ = loudness(&[0.5; 100], &[], 48_000);
        let nan = vec![f32::NAN; 48_000];
        let l = loudness(&nan, &nan, 48_000);
        assert_eq!(l.integrated_lufs, f64::NEG_INFINITY);
        assert_eq!(l.sample_peak_dbfs, f64::NEG_INFINITY);
    }

    #[test]
    fn unequal_channel_lengths_use_the_shorter() {
        let long = sine(997.0, -20.0, 48_000, 6.0);
        let short = &long[..48_000 * 4];
        let a = loudness(&long, short, 48_000);
        let b = loudness(short, short, 48_000);
        assert_eq!(a, b);
        assert!(a.integrated_lufs.is_finite());
    }

    #[test]
    fn peaks_are_exact_min_and_max_per_bucket() {
        let samples = [0.1, -0.5, 0.3, 0.9, -0.2, 0.0, 0.4, 0.4, -1.0, 0.25];
        assert_eq!(
            peaks(&samples, 4),
            vec![(-0.5, 0.9), (-0.2, 0.4), (-1.0, 0.25)]
        );
        assert_eq!(peaks(&samples, 1).len(), samples.len());
        assert_eq!(peaks(&samples, 1)[1], (-0.5, -0.5));
        assert_eq!(peaks(&samples, 100), vec![(-1.0, 0.9)]);
    }

    #[test]
    fn peaks_treat_nan_as_zero_and_bucket_zero_as_one() {
        let samples = [f32::NAN, 0.5, f32::INFINITY, -0.5];
        assert_eq!(peaks(&samples, 2), vec![(0.0, 0.5), (-0.5, 0.0)]);
        assert_eq!(peaks(&samples, 0).len(), 4);
    }

    #[test]
    fn peaks_of_empty_input_are_empty() {
        assert!(peaks(&[], 8).is_empty());
        assert_eq!(PeakPyramid::new(&[], 8).level_count(), 0);
        assert_eq!(PeakPyramid::new(&[], 8).level_for(100), None);
    }

    #[test]
    fn pyramid_levels_halve_in_size() {
        let samples: Vec<f32> = (0..1000).map(|i| (i as f32 * 0.01).sin()).collect();
        let pyramid = PeakPyramid::new(&samples, 10);
        assert_eq!(pyramid.level(0).unwrap().len(), 100);
        assert_eq!(pyramid.level(1).unwrap().len(), 50);
        assert_eq!(pyramid.level(2).unwrap().len(), 25);
        assert_eq!(pyramid.level(3).unwrap().len(), 13);
        assert_eq!(pyramid.level(4).unwrap().len(), 7);
        assert_eq!(pyramid.level(7).unwrap().len(), 1);
        assert_eq!(pyramid.level_count(), 8);
        assert!(pyramid.level(8).is_none());
        assert_eq!(pyramid.bucket_size(0), 10);
        assert_eq!(pyramid.bucket_size(3), 80);
    }

    #[test]
    fn pyramid_levels_match_direct_peaks() {
        let samples: Vec<f32> = (0..777)
            .map(|i| ((i * 37 % 101) as f32 - 50.0) / 50.0)
            .collect();
        let pyramid = PeakPyramid::new(&samples, 5);
        for level in 0..pyramid.level_count() {
            assert_eq!(
                pyramid.level(level).unwrap(),
                peaks(&samples, pyramid.bucket_size(level)).as_slice(),
                "Ebene {level}"
            );
        }
    }

    #[test]
    fn pyramid_picks_level_by_zoom() {
        let samples = vec![0.5f32; 4096];
        let pyramid = PeakPyramid::new(&samples, 16);
        assert_eq!(pyramid.level_for(1), Some(0));
        assert_eq!(pyramid.level_for(16), Some(0));
        assert_eq!(pyramid.level_for(31), Some(0));
        assert_eq!(pyramid.level_for(32), Some(1));
        assert_eq!(pyramid.level_for(500), Some(4));
        assert_eq!(
            pyramid.level_for(usize::MAX),
            Some(pyramid.level_count() - 1)
        );
        assert_eq!(pyramid.level_for(0), Some(0));
    }

    #[test]
    fn pyramid_from_base_equals_new() {
        let samples: Vec<f32> = (0..777)
            .map(|i| ((i * 37 % 101) as f32 - 50.0) / 50.0)
            .collect();
        let direct = PeakPyramid::new(&samples, 5);
        let from_base = PeakPyramid::from_base(5, peaks(&samples, 5));
        assert_eq!(direct, from_base);
    }

    #[test]
    fn pyramid_from_empty_base_has_no_levels() {
        let pyramid = PeakPyramid::from_base(8, Vec::new());
        assert_eq!(pyramid.level_count(), 0);
        assert_eq!(pyramid.level_for(10), None);
    }

    #[test]
    fn pyramid_from_base_keeps_extremes_in_the_top_level() {
        let base = vec![(-0.2, 0.3), (-0.9, 0.1), (-0.1, 0.8)];
        let pyramid = PeakPyramid::from_base(256, base);
        assert_eq!(pyramid.bucket_size(1), 512);
        let top = pyramid.level(pyramid.level_count() - 1).unwrap();
        assert_eq!(top, &[(-0.9, 0.8)]);
    }
}
