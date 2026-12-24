//! Laufende Lautheitsmessung nach ITU-R BS.1770 und EBU R128 fuer einen Stereo Strom.
//!
//! Anders als [`crate::loudness`], das ein fertiges Signal misst, nimmt [`LiveLoudness`] den
//! Strom in beliebig grossen Stuecken auf und liefert jederzeit integrierte, Kurzzeit und
//! Momentan Lautheit und den groessten True Peak seit dem letzten [`LiveLoudness::reset`].
//! Gedacht fuer einen Messthread neben der Wiedergabe, nicht fuer den Audio Thread: das
//! Aufnehmen allokiert (Puffer fuer bereinigte Samples, Histogramm von ebur128 beim Anlegen).

/// Schritte je Sekunde, in denen die groessten Werte gesucht werden: 10 ms. Ein Anschlag, der so
/// lang ist wie das Fenster, liest damit hoechstens 0,06 dB zu leise.
const STEPS_PER_SECOND: u32 = 100;
/// Schritte zwischen zwei Blicken auf die Kurzzeit Lautheit, ihr Fenster ist lang.
const SHORT_TERM_STEPS: u32 = 5;
/// Schritte zwischen zwei Eintraegen der Verteilung.
const DISTRIBUTION_STEPS: u32 = 10;
/// Schritte im Fenster der Kurzzeit Lautheit (3 s), so weit schaut die Spitze fuer PSR zurueck.
const WINDOW_STEPS: usize = 300;
/// Faecher der Verteilung, eines je LU von -60 bis 0 LUFS.
pub const DISTRIBUTION_BINS: usize = 60;

/// Messwerte eines laufenden Stroms. Werte ohne Messung sind `f64::NEG_INFINITY`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveReading {
    /// Integrierte Lautheit mit Gating in LUFS seit dem letzten Zuruecksetzen.
    pub integrated_lufs: f64,
    /// Kurzzeit Lautheit (Fenster 3 s) in LUFS.
    pub short_term_lufs: f64,
    /// Momentan Lautheit (Fenster 400 ms) in LUFS.
    pub momentary_lufs: f64,
    /// Groesste Kurzzeit Lautheit seit dem letzten Zuruecksetzen.
    pub max_short_term_lufs: f64,
    /// Groesste Momentan Lautheit seit dem letzten Zuruecksetzen.
    pub max_momentary_lufs: f64,
    /// Lautheitsspanne (LRA) in LU, 0 ohne Messung.
    pub range_lu: f64,
    /// Groesster True Peak (4fach ueberabgetastet) beider Kanaele in dBTP seit dem letzten
    /// Zuruecksetzen.
    pub true_peak_dbtp: f64,
    /// Dasselbe je Kanal, links und rechts.
    pub true_peaks_dbtp: [f64; 2],
    /// Groesster Abtastwert je Kanal in dBFS seit dem letzten Zuruecksetzen.
    pub sample_peaks_dbfs: [f64; 2],
    /// Groesster True Peak der letzten 3 s in dBTP.
    pub recent_true_peak_dbtp: f64,
}

impl LiveReading {
    /// Ergebnis ohne Messung.
    pub const NONE: Self = Self {
        integrated_lufs: f64::NEG_INFINITY,
        short_term_lufs: f64::NEG_INFINITY,
        momentary_lufs: f64::NEG_INFINITY,
        max_short_term_lufs: f64::NEG_INFINITY,
        max_momentary_lufs: f64::NEG_INFINITY,
        range_lu: 0.0,
        true_peak_dbtp: f64::NEG_INFINITY,
        true_peaks_dbtp: [f64::NEG_INFINITY; 2],
        sample_peaks_dbfs: [f64::NEG_INFINITY; 2],
        recent_true_peak_dbtp: f64::NEG_INFINITY,
    };

    /// Abstand der groessten Spitze zur integrierten Lautheit in LU (PLR).
    pub fn plr(&self) -> Option<f64> {
        let plr = self.true_peak_dbtp - self.integrated_lufs;
        plr.is_finite().then_some(plr)
    }

    /// Abstand der Spitze der letzten 3 s zur Kurzzeit Lautheit in LU (PSR).
    pub fn psr(&self) -> Option<f64> {
        let psr = self.recent_true_peak_dbtp - self.short_term_lufs;
        psr.is_finite().then_some(psr)
    }
}

/// Ein Schritt von 10 ms, siehe [`LiveLoudness::add_each`]. Werte ohne Messung sind
/// `f64::NEG_INFINITY`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveStep {
    /// Frame hinter dem Schritt, gezaehlt ab dem Anfang des uebergebenen Stuecks.
    pub end: usize,
    /// Momentan Lautheit am Ende des Schritts.
    pub momentary_lufs: f64,
    /// Kurzzeit Lautheit, hoechstens 40 ms alt.
    pub short_term_lufs: f64,
    /// Groesster True Peak im Schritt in dBTP.
    pub true_peak_dbtp: f64,
}

/// Laufende Messung eines verschachtelten Stereo Stroms (links, rechts, links, rechts ...).
pub struct LiveLoudness {
    meter: ebur128::EbuR128,
    /// Nur fuer den True Peak. ebur128 tastet ab 96 kHz weniger als 4fach ueber, deshalb nennt
    /// diese Messung immer 48 kHz: ihr Filter rechnet in Samples und kennt die Rate sonst nicht.
    peaks: ebur128::EbuR128,
    sample_rate: u32,
    /// Bereinigte Kopie der Eingabe, waechst mit dem groessten Stueck.
    clean: Vec<f32>,
    /// Frames je Schritt und Frames, die dem laufenden noch fehlen.
    step: usize,
    left: usize,
    /// Fertige Schritte.
    steps: u32,
    /// Groesste Spitze im laufenden Schritt, linear.
    step_peak: f64,
    /// Spitzen der letzten Schritte, linear, im Kreis.
    recent: Box<[f64; WINDOW_STEPS]>,
    short: f64,
    max_short: f64,
    max_momentary: f64,
    distribution: [u32; DISTRIBUTION_BINS],
}

impl std::fmt::Debug for LiveLoudness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveLoudness")
            .field("sample_rate", &self.sample_rate)
            .finish_non_exhaustive()
    }
}

/// Ein Ergebnis von ebur128 in LUFS, ohne Messung `-inf`.
fn lufs(value: Result<f64, ebur128::Error>) -> f64 {
    value
        .ok()
        .filter(|v| v.is_finite())
        .unwrap_or(f64::NEG_INFINITY)
}

/// Linearer Spitzenwert in dB, 0 wird `-inf`.
fn peak_db(peak: f64) -> f64 {
    if peak > 0.0 && peak.is_finite() {
        20.0 * peak.log10()
    } else {
        f64::NEG_INFINITY
    }
}

impl LiveLoudness {
    /// Neue Messung fuer `sample_rate`, `None` bei einer Rate, die ebur128 nicht annimmt.
    pub fn new(sample_rate: u32) -> Option<Self> {
        use ebur128::{EbuR128, Mode};
        if sample_rate == 0 {
            return None;
        }
        // Das Histogramm haelt Speicher und Rechenzeit der integrierten Lautheit fest, egal wie
        // lange gemessen wird, und rundet dafuer auf 0,1 LU.
        let mode = Mode::I | Mode::S | Mode::M | Mode::LRA | Mode::SAMPLE_PEAK | Mode::HISTOGRAM;
        let meter = EbuR128::new(2, sample_rate, mode).ok()?;
        let peaks = EbuR128::new(2, 48_000, Mode::TRUE_PEAK).ok()?;
        let step = (sample_rate / STEPS_PER_SECOND).max(1) as usize;
        Some(Self {
            meter,
            peaks,
            sample_rate,
            clean: Vec::new(),
            step,
            left: step,
            steps: 0,
            step_peak: 0.0,
            recent: Box::new([0.0; WINDOW_STEPS]),
            short: f64::NEG_INFINITY,
            max_short: f64::NEG_INFINITY,
            max_momentary: f64::NEG_INFINITY,
            distribution: [0; DISTRIBUTION_BINS],
        })
    }

    /// Rate der Messung in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Nimmt verschachtelte Stereo Frames auf. Ein ungerades letztes Sample wird ignoriert,
    /// `NaN` und unendliche Werte zaehlen als 0.
    pub fn add_interleaved(&mut self, frames: &[f32]) {
        self.add_each(frames, |_| {});
    }

    /// Wie [`Self::add_interleaved`], meldet dabei jeden fertigen Schritt von 10 ms.
    pub fn add_each(&mut self, frames: &[f32], mut each: impl FnMut(LiveStep)) {
        let (pairs, _) = frames.as_chunks::<2>();
        let mut clean = std::mem::take(&mut self.clean);
        clean.clear();
        let samples = pairs.as_flattened().iter();
        clean.extend(samples.map(|&x| if x.is_finite() { x } else { 0.0 }));
        let mut rest = &clean[..];
        let mut end = 0;
        while !rest.is_empty() {
            let n = self.left.min(rest.len() / 2);
            let (now, later) = rest.split_at(2 * n);
            // Fehler gibt es nur bei falscher Kanalzahl oder Laenge, beides ist hier
            // ausgeschlossen.
            let _ = self.meter.add_frames_f32(now);
            let _ = self.peaks.add_frames_f32(now);
            self.step_peak = (0..2)
                .filter_map(|c| self.peaks.prev_true_peak(c).ok())
                .fold(self.step_peak, f64::max);
            rest = later;
            end += n;
            self.left -= n;
            if self.left == 0 {
                each(self.finish_step(end));
            }
        }
        self.clean = clean;
    }

    /// Schliesst einen Schritt ab und merkt sich die groessten Werte.
    fn finish_step(&mut self, end: usize) -> LiveStep {
        self.left = self.step;
        let at = self.steps as usize % WINDOW_STEPS;
        self.steps = self.steps.wrapping_add(1);
        let peak = std::mem::take(&mut self.step_peak);
        self.recent[at] = peak;
        let momentary = lufs(self.meter.loudness_momentary());
        self.max_momentary = self.max_momentary.max(momentary);
        if self.steps.is_multiple_of(SHORT_TERM_STEPS) {
            self.short = lufs(self.meter.loudness_shortterm());
            self.max_short = self.max_short.max(self.short);
        }
        if self.steps.is_multiple_of(DISTRIBUTION_STEPS) {
            // `as` rundet nach unten und saettigt, `-inf` liegt vor dem ersten Fach.
            let bin = (self.short + DISTRIBUTION_BINS as f64).floor();
            if bin >= 0.0 {
                let bin = (bin as usize).min(DISTRIBUTION_BINS - 1);
                self.distribution[bin] = self.distribution[bin].saturating_add(1);
            }
        }
        LiveStep {
            end,
            momentary_lufs: momentary,
            short_term_lufs: self.short,
            true_peak_dbtp: peak_db(peak),
        }
    }

    /// Verwirft alles Gemessene, die naechste Messung beginnt bei null.
    pub fn reset(&mut self) {
        self.meter.reset();
        self.peaks.reset();
        self.left = self.step;
        self.steps = 0;
        self.step_peak = 0.0;
        self.recent.fill(0.0);
        self.short = f64::NEG_INFINITY;
        self.max_short = f64::NEG_INFINITY;
        self.max_momentary = f64::NEG_INFINITY;
        self.distribution.fill(0);
    }

    /// Wie oft die Kurzzeit Lautheit in jedem LU lag, das erste Fach ist -60 bis -59 LUFS.
    /// Gezaehlt wird zehnmal je Sekunde, leiser als -60 LUFS nicht.
    pub fn distribution(&self) -> &[u32; DISTRIBUTION_BINS] {
        &self.distribution
    }

    /// Die aktuellen Werte.
    pub fn reading(&self) -> LiveReading {
        let peaks = [0, 1].map(|c| self.peaks.true_peak(c).unwrap_or(0.0));
        let samples = [0, 1].map(|c| self.meter.sample_peak(c).unwrap_or(0.0));
        let recent = self.recent.iter().copied().fold(self.step_peak, f64::max);
        let range = self.meter.loudness_range().ok();
        let short = lufs(self.meter.loudness_shortterm());
        let momentary = lufs(self.meter.loudness_momentary());
        LiveReading {
            integrated_lufs: lufs(self.meter.loudness_global()),
            short_term_lufs: short,
            momentary_lufs: momentary,
            max_short_term_lufs: self.max_short,
            max_momentary_lufs: self.max_momentary,
            range_lu: range.filter(|r| r.is_finite()).unwrap_or(0.0),
            true_peak_dbtp: peak_db(peaks[0].max(peaks[1])),
            true_peaks_dbtp: peaks.map(peak_db),
            sample_peaks_dbfs: samples.map(peak_db),
            recent_true_peak_dbtp: peak_db(recent),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stereo Sinus mit `dbfs` Spitzenpegel je Kanal, verschachtelt.
    fn stereo_sine(freq: f64, dbfs: f64, sample_rate: u32, seconds: f64) -> Vec<f32> {
        let amp = 10f64.powf(dbfs / 20.0);
        let n = (seconds * f64::from(sample_rate)) as usize;
        let mut out = Vec::with_capacity(2 * n);
        for i in 0..n {
            let x = (amp * (std::f64::consts::TAU * freq * i as f64 / f64::from(sample_rate)).sin())
                as f32;
            out.extend_from_slice(&[x, x]);
        }
        out
    }

    fn fed_in_chunks(signal: &[f32], sample_rate: u32, chunk: usize) -> LiveLoudness {
        let mut m = LiveLoudness::new(sample_rate).unwrap();
        for part in signal.chunks(chunk) {
            m.add_interleaved(part);
        }
        m
    }

    #[test]
    fn stereo_sine_at_minus_23_dbfs_reads_minus_23_lufs() {
        // EBU Tech 3341, Fall 1: 1 kHz Sinus, -23 dBFS auf beiden Kanaelen, -23 LUFS.
        for sample_rate in [44_100u32, 48_000, 96_000] {
            let signal = stereo_sine(1000.0, -23.0, sample_rate, 20.0);
            let r = fed_in_chunks(&signal, sample_rate, 2 * 333).reading();
            assert!(
                (r.integrated_lufs + 23.0).abs() <= 0.1,
                "{sample_rate}: {r:?}"
            );
            assert!(
                (r.short_term_lufs + 23.0).abs() <= 0.1,
                "{sample_rate}: {r:?}"
            );
            assert!(
                (r.momentary_lufs + 23.0).abs() <= 0.1,
                "{sample_rate}: {r:?}"
            );
            assert!(
                (r.true_peak_dbtp + 23.0).abs() <= 0.3,
                "{sample_rate}: {r:?}"
            );
        }
    }

    #[test]
    fn full_scale_sine_peaks_near_zero_dbtp() {
        let signal = stereo_sine(997.0, 0.0, 48_000, 3.0);
        let r = fed_in_chunks(&signal, 48_000, 2 * 64).reading();
        assert!(r.true_peak_dbtp.abs() <= 0.3, "{r:?}");
    }

    #[test]
    fn chunk_size_does_not_change_the_result_and_matches_the_offline_measure() {
        let signal = stereo_sine(440.0, -14.0, 48_000, 6.0);
        let a = fed_in_chunks(&signal, 48_000, 2).reading();
        let b = fed_in_chunks(&signal, 48_000, 2 * 4096).reading();
        assert!(
            (a.integrated_lufs - b.integrated_lufs).abs() < 1e-9,
            "{a:?} {b:?}"
        );
        assert!(
            (a.true_peak_dbtp - b.true_peak_dbtp).abs() < 1e-9,
            "{a:?} {b:?}"
        );
        let (left, right): (Vec<f32>, Vec<f32>) = signal
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&[l, r]| (l, r))
            .unzip();
        let offline = crate::loudness(&left, &right, 48_000);
        // Das Histogramm der laufenden Messung rundet auf 0,1 LU genau.
        assert!(
            (a.integrated_lufs - offline.integrated_lufs).abs() <= 0.1,
            "{a:?} {offline:?}"
        );
        assert!((a.true_peak_dbtp - offline.true_peak_dbtp).abs() <= 0.05);
    }

    #[test]
    fn reset_forgets_everything_measured() {
        let loud = stereo_sine(1000.0, -6.0, 48_000, 3.0);
        let quiet = stereo_sine(1000.0, -30.0, 48_000, 3.0);
        let mut m = fed_in_chunks(&loud, 48_000, 2 * 512);
        assert!(m.reading().integrated_lufs > -7.0);
        m.reset();
        assert_eq!(m.reading(), LiveReading::NONE);
        for part in quiet.chunks(2 * 512) {
            m.add_interleaved(part);
        }
        let r = m.reading();
        assert!((r.integrated_lufs + 30.0).abs() <= 0.1, "{r:?}");
        assert!((r.true_peak_dbtp + 30.0).abs() <= 0.3, "{r:?}");
    }

    #[test]
    fn silence_and_bad_input_stay_unmeasured_and_finite_where_measured() {
        let mut m = LiveLoudness::new(48_000).unwrap();
        m.add_interleaved(&[0.0; 2 * 48_000]);
        assert_eq!(m.reading(), LiveReading::NONE);
        // Ein loses Sample und NaN stoeren nicht.
        m.add_interleaved(&[0.5]);
        let mut signal = stereo_sine(1000.0, -20.0, 48_000, 2.0);
        signal[100] = f32::NAN;
        signal[101] = f32::INFINITY;
        m.add_interleaved(&signal);
        let r = m.reading();
        assert!(
            r.integrated_lufs.is_finite() && r.true_peak_dbtp.is_finite(),
            "{r:?}"
        );
        assert!(LiveLoudness::new(0).is_none());
    }
}
