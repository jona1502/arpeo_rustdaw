//! Spektrum fuer die Anzeige im EQ Fenster (ADR 0047).
//!
//! Ein [`SpectrumAnalyzer`] sammelt einen Strom Mono Samples, haelt die letzten [`FFT_SIZE`]
//! davon und rechnet nach jedem [`HOP`] neuen Samples auf Wunsch ein Spektrum: Hann Fenster,
//! FFT mit `realfft`, Betrag in dBFS je Bin. Ein Sinus der Amplitude A steht auf seinem Bin
//! bei `20 log10(A)` dB, Vollaussteuerung ist also 0 dB. Alles, was die Rechnung braucht, wird
//! beim Anlegen angelegt, `push` und `compute` allokieren nicht. Die Rechnung laeuft nie im
//! Audio Thread.

use std::sync::Arc;

use realfft::num_complex::Complex;
use realfft::{RealFftPlanner, RealToComplex};

/// Punkte der FFT.
pub const FFT_SIZE: usize = 4096;
/// Bins eines Spektrums (0 Hz bis Nyquist).
pub const BINS: usize = FFT_SIZE / 2 + 1;
/// Neue Samples, nach denen wieder ein Spektrum bereit ist (75 Prozent Ueberlappung).
pub const HOP: usize = FFT_SIZE / 4;
/// Untergrenze der Pegel in dBFS, Stille liegt genau dort.
pub const FLOOR_DB: f32 = -120.0;

/// Strom Mono Samples zu Spektren.
pub struct SpectrumAnalyzer {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    /// Faktor von |X| zur Amplitude: 2 durch die Summe des Fensters.
    scale: f32,
    /// Die letzten `FFT_SIZE` Samples, das neueste hinten.
    history: Vec<f32>,
    filled: usize,
    since_hop: usize,
    input: Vec<f32>,
    output: Vec<Complex<f32>>,
    scratch: Vec<Complex<f32>>,
    mags: Vec<f32>,
}

impl Default for SpectrumAnalyzer {
    fn default() -> Self {
        Self::new()
    }
}

impl SpectrumAnalyzer {
    /// Legt Fenster, FFT Plan und alle Puffer an.
    pub fn new() -> Self {
        let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT_SIZE);
        // Periodisches Hann Fenster.
        let window: Vec<f32> = (0..FFT_SIZE)
            .map(|i| 0.5 - 0.5 * (std::f32::consts::TAU * i as f32 / FFT_SIZE as f32).cos())
            .collect();
        let sum: f32 = window.iter().sum();
        Self {
            input: fft.make_input_vec(),
            output: fft.make_output_vec(),
            scratch: fft.make_scratch_vec(),
            fft,
            scale: 2.0 / sum,
            window,
            history: vec![0.0; FFT_SIZE],
            filled: 0,
            since_hop: 0,
            mags: vec![FLOOR_DB; BINS],
        }
    }

    /// Haengt Samples an. Nicht endliche Werte zaehlen als Stille.
    pub fn push(&mut self, samples: &[f32]) {
        // Nur die letzten FFT_SIZE Samples koennen noch zaehlen.
        let samples = samples
            .get(samples.len().saturating_sub(FFT_SIZE)..)
            .unwrap_or_default();
        let n = samples.len();
        if n == 0 {
            return;
        }
        self.history.copy_within(n.., 0);
        if let Some(tail) = self.history.get_mut(FFT_SIZE - n..) {
            for (dst, &s) in tail.iter_mut().zip(samples) {
                *dst = if s.is_finite() { s } else { 0.0 };
            }
        }
        self.filled = (self.filled + n).min(FFT_SIZE);
        self.since_hop = self.since_hop.saturating_add(n);
    }

    /// Ob ein volles Fenster da ist und seit dem letzten Spektrum mindestens [`HOP`] neue
    /// Samples kamen.
    pub fn ready(&self) -> bool {
        self.filled >= FFT_SIZE && self.since_hop >= HOP
    }

    /// Rechnet das Spektrum der letzten [`FFT_SIZE`] Samples: [`BINS`] Pegel in dBFS, mindestens
    /// [`FLOOR_DB`]. Beginnt den Hop neu.
    pub fn compute(&mut self) -> &[f32] {
        self.since_hop = 0;
        for ((dst, &x), &w) in self.input.iter_mut().zip(&self.history).zip(&self.window) {
            *dst = x * w;
        }
        // Die Laengen stimmen von `new` her, ein Fehler kann nicht vorkommen.
        if self
            .fft
            .process_with_scratch(&mut self.input, &mut self.output, &mut self.scratch)
            .is_err()
        {
            self.mags.fill(FLOOR_DB);
            return &self.mags;
        }
        for (m, c) in self.mags.iter_mut().zip(&self.output) {
            let amp = c.norm() * self.scale;
            *m = if amp > 0.0 {
                (20.0 * amp.log10()).max(FLOOR_DB)
            } else {
                FLOOR_DB
            };
        }
        &self.mags
    }

    /// Vergisst alle Samples, etwa beim Wechsel des Platzes.
    pub fn reset(&mut self) {
        self.history.fill(0.0);
        self.filled = 0;
        self.since_hop = 0;
        self.mags.fill(FLOOR_DB);
    }
}
