//! Laufende Lautheitsmessung nach ITU-R BS.1770 und EBU R128 fuer einen Stereo Strom.
//!
//! Anders als [`crate::loudness`], das ein fertiges Signal misst, nimmt [`LiveLoudness`] den
//! Strom in beliebig grossen Stuecken auf und liefert jederzeit integrierte, Kurzzeit und
//! Momentan Lautheit und den groessten True Peak seit dem letzten [`LiveLoudness::reset`].
//! Gedacht fuer einen Messthread neben der Wiedergabe, nicht fuer den Audio Thread: das
//! Aufnehmen allokiert (Puffer fuer bereinigte Samples, Histogramm von ebur128 beim Anlegen).

/// Messwerte eines laufenden Stroms. Werte ohne Messung sind `f64::NEG_INFINITY`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveReading {
    /// Integrierte Lautheit mit Gating in LUFS seit dem letzten Zuruecksetzen.
    pub integrated_lufs: f64,
    /// Kurzzeit Lautheit (Fenster 3 s) in LUFS.
    pub short_term_lufs: f64,
    /// Momentan Lautheit (Fenster 400 ms) in LUFS.
    pub momentary_lufs: f64,
    /// Groesster True Peak (4fach ueberabgetastet) beider Kanaele in dBTP seit dem letzten
    /// Zuruecksetzen.
    pub true_peak_dbtp: f64,
}

impl LiveReading {
    /// Ergebnis ohne Messung.
    pub const NONE: Self = Self {
        integrated_lufs: f64::NEG_INFINITY,
        short_term_lufs: f64::NEG_INFINITY,
        momentary_lufs: f64::NEG_INFINITY,
        true_peak_dbtp: f64::NEG_INFINITY,
    };
}

/// Laufende Messung eines verschachtelten Stereo Stroms (links, rechts, links, rechts ...).
pub struct LiveLoudness {
    meter: ebur128::EbuR128,
    sample_rate: u32,
    /// Bereinigte Kopie der Eingabe, waechst mit dem groessten Stueck.
    clean: Vec<f32>,
}

impl std::fmt::Debug for LiveLoudness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveLoudness")
            .field("sample_rate", &self.sample_rate)
            .finish_non_exhaustive()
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
        let mode = Mode::I | Mode::S | Mode::M | Mode::TRUE_PEAK | Mode::HISTOGRAM;
        let meter = EbuR128::new(2, sample_rate, mode).ok()?;
        Some(Self {
            meter,
            sample_rate,
            clean: Vec::new(),
        })
    }

    /// Rate der Messung in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Nimmt verschachtelte Stereo Frames auf. Ein ungerades letztes Sample wird ignoriert,
    /// `NaN` und unendliche Werte zaehlen als 0.
    pub fn add_interleaved(&mut self, frames: &[f32]) {
        let (pairs, _) = frames.as_chunks::<2>();
        let samples = pairs.as_flattened();
        if samples.is_empty() {
            return;
        }
        self.clean.clear();
        self.clean
            .extend(samples.iter().map(|&x| if x.is_finite() { x } else { 0.0 }));
        // Fehler gibt es nur bei falscher Kanalzahl oder Laenge, beides ist hier ausgeschlossen.
        let _ = self.meter.add_frames_f32(&self.clean);
    }

    /// Verwirft alles Gemessene, die naechste Messung beginnt bei null.
    pub fn reset(&mut self) {
        self.meter.reset();
    }

    /// Die aktuellen Werte.
    pub fn reading(&self) -> LiveReading {
        let lufs = |r: Result<f64, ebur128::Error>| match r {
            Ok(v) if v.is_finite() => v,
            _ => f64::NEG_INFINITY,
        };
        let peak = (0..2)
            .filter_map(|c| self.meter.true_peak(c).ok())
            .filter(|p| p.is_finite())
            .fold(0.0, f64::max);
        LiveReading {
            integrated_lufs: lufs(self.meter.loudness_global()),
            short_term_lufs: lufs(self.meter.loudness_shortterm()),
            momentary_lufs: lufs(self.meter.loudness_momentary()),
            true_peak_dbtp: if peak > 0.0 {
                20.0 * peak.log10()
            } else {
                f64::NEG_INFINITY
            },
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
