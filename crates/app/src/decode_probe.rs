//! Leseschicht für MP3, FLAC und OGG Vorbis mit `symphonia`, dazu [`AnyProbe`], der je nach
//! Endung zwischen `hound` (WAV) und `symphonia` (alles andere) wählt.
//!
//! Das Dekodieren läuft im Hintergrund Task der Oberfläche, nie im Audio Thread. Die Wiedergabe
//! der importierten Dateien ist Spur A, hier geht es nur um Dauer und Spitzenwerte für die
//! Anzeige.

use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use rustdaw_ui::song::import::{AudioInfo, AudioProbe, MAX_ASSET_PEAKS, ProbeError};
use rustdaw_ui::song::peak_levels::PeakLevels;

use crate::audio_probe::{HoundProbe, PEAK_FRAMES};
use crate::peak_detail::DetailBuilder;

/// Dekodiert MP3, FLAC und OGG Vorbis mit `symphonia`.
#[derive(Clone, Copy, Debug, Default)]
pub struct SymphoniaProbe;

/// Sammelt Spitzenwerte in festen Blöcken von [`PEAK_FRAMES`] Frames. Die Gesamtlänge ist beim
/// Dekodieren noch unbekannt (MP3 ohne Kopfzeile), deshalb wird erst am Ende zusammengefasst.
struct PeakCollector {
    channels: usize,
    peaks: Vec<f32>,
    peak: f32,
    in_frame: usize,
    in_block: usize,
    frames: u64,
    detail: DetailBuilder,
}

impl PeakCollector {
    fn new(channels: usize) -> Self {
        Self {
            channels: channels.max(1),
            peaks: Vec::new(),
            peak: 0.0,
            in_frame: 0,
            in_block: 0,
            frames: 0,
            detail: DetailBuilder::new(channels),
        }
    }

    /// Nimmt verschränkte Samples auf. Nicht endliche Werte zählen nicht, Werte über 1 werden
    /// auf 1 begrenzt.
    fn push(&mut self, interleaved: &[f32]) {
        self.detail.push(interleaved);
        for sample in interleaved {
            let value = sample.abs();
            if value.is_finite() {
                self.peak = self.peak.max(value);
            }
            self.in_frame += 1;
            if self.in_frame == self.channels {
                self.in_frame = 0;
                self.frames += 1;
                self.in_block += 1;
                if self.in_block == PEAK_FRAMES {
                    self.peaks.push(self.peak.min(1.0));
                    self.peak = 0.0;
                    self.in_block = 0;
                }
            }
        }
    }

    /// Schließt den letzten Block ab und fasst die Blöcke so zusammen, dass höchstens
    /// `max_peaks` Werte bleiben (größter Wert je Gruppe). Dazu kommt die feine Min/Max Wellenform.
    fn finish(mut self, max_peaks: usize) -> (u64, Vec<f32>, Option<PeakLevels>) {
        if self.in_block > 0 {
            self.peaks.push(self.peak.min(1.0));
        }
        let group = self.peaks.len().div_ceil(max_peaks.max(1)).max(1);
        let peaks = if group == 1 {
            self.peaks
        } else {
            self.peaks
                .chunks(group)
                .map(|c| c.iter().cloned().fold(0.0f32, f32::max))
                .collect()
        };
        (self.frames, peaks, self.detail.finish())
    }
}

/// Übersetzt einen Fehler von `symphonia`: ein unbekanntes Format ist "nicht unterstützt", alles
/// andere ist eine Datei, die sich nicht lesen lässt.
fn map_error(err: Error) -> ProbeError {
    match err {
        Error::Unsupported(_) => ProbeError::Unsupported,
        other => ProbeError::Unreadable(other.to_string()),
    }
}

impl AudioProbe for SymphoniaProbe {
    fn probe(&self, path: &Path) -> Result<AudioInfo, ProbeError> {
        let file = std::fs::File::open(path).map_err(|e| ProbeError::Unreadable(e.to_string()))?;
        let stream = MediaSourceStream::new(Box::new(file), Default::default());
        let mut hint = Hint::new();
        if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
            hint.with_extension(ext);
        }
        let mut format = symphonia::default::get_probe()
            .probe(
                &hint,
                stream,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(map_error)?;
        let track = format
            .default_track(TrackType::Audio)
            .ok_or(ProbeError::Unsupported)?;
        let track_id = track.id;
        let params = track
            .codec_params
            .as_ref()
            .and_then(|p| p.audio())
            .ok_or(ProbeError::Unsupported)?;
        let mut decoder = symphonia::default::get_codecs()
            .make_audio_decoder(params, &AudioDecoderOptions::default())
            .map_err(map_error)?;

        let mut collector: Option<PeakCollector> = None;
        let mut rate = 0u32;
        let mut samples: Vec<f32> = Vec::new();
        loop {
            let packet = match format.next_packet() {
                Ok(Some(packet)) => packet,
                // Ende des Stroms, oder ein Fehler am Ende einer abgeschnittenen Datei: was bis
                // hierher dekodiert ist, zählt.
                Ok(None) => break,
                Err(_) if collector.is_some() => break,
                Err(err) => return Err(map_error(err)),
            };
            if packet.track_id != track_id {
                continue;
            }
            match decoder.decode(&packet) {
                Ok(buf) => {
                    let spec = buf.spec();
                    rate = spec.rate();
                    let collector = collector
                        .get_or_insert_with(|| PeakCollector::new(spec.channels().count()));
                    buf.copy_to_vec_interleaved::<f32>(&mut samples);
                    collector.push(&samples);
                }
                // Ein kaputtes Paket überspringen, der Rest der Datei bleibt brauchbar.
                Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
                Err(err) => return Err(map_error(err)),
            }
        }
        let collector =
            collector.ok_or_else(|| ProbeError::Unreadable("kein Audio".to_string()))?;
        if rate == 0 {
            return Err(ProbeError::Unreadable("Abtastrate 0".to_string()));
        }
        let (frames, peaks, detail) = collector.finish(MAX_ASSET_PEAKS);
        Ok(AudioInfo {
            duration_seconds: frames as f64 / f64::from(rate),
            peaks,
            detail,
        })
    }
}

/// Die Leseschicht der Oberfläche: WAV über [`HoundProbe`] (geprüft, nimmt auch 24 und 32 Bit),
/// alles andere über [`SymphoniaProbe`].
#[derive(Clone, Copy, Debug, Default)]
pub struct AnyProbe;

impl AudioProbe for AnyProbe {
    fn probe(&self, path: &Path) -> Result<AudioInfo, ProbeError> {
        let is_wav = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
        if is_wav {
            HoundProbe.probe(path)
        } else {
            SymphoniaProbe.probe(path)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    /// Die Fixtures sind eine Sekunde Sinus (440 Hz, Amplitude 0,0625, 8 kHz, mono).
    fn check_sine(info: &AudioInfo, tolerance_s: f64) {
        assert!(
            (info.duration_seconds - 1.0).abs() < tolerance_s,
            "Dauer {}",
            info.duration_seconds
        );
        assert!(!info.peaks.is_empty());
        let max = info.peaks.iter().cloned().fold(0.0f32, f32::max);
        assert!((0.05..=0.08).contains(&max), "Spitze {max}");
        assert!(info.peaks.iter().all(|p| (0.0..=1.0).contains(p)));
    }

    #[test]
    fn mp3_duration_and_peaks() {
        let info = SymphoniaProbe.probe(&fixture("t.mp3")).unwrap();
        // MP3 Rahmen und Encoder Verzögerung machen die Dauer etwas ungenau.
        check_sine(&info, 0.15);
    }

    #[test]
    fn flac_duration_and_peaks() {
        let info = SymphoniaProbe.probe(&fixture("t.flac")).unwrap();
        check_sine(&info, 0.001);
        assert_eq!(info.peaks.len(), 8000usize.div_ceil(PEAK_FRAMES));
    }

    #[test]
    fn flac_detail_covers_the_whole_sine() {
        let info = SymphoniaProbe.probe(&fixture("t.flac")).unwrap();
        let detail = info.detail.expect("Feindaten");
        assert_eq!(detail.frames(), 8000);
        let last = detail.level(detail.level_count() - 1).unwrap();
        // Ein Sinus mit Amplitude 0,0625: echtes Minimum und Maximum, nicht nur Beträge.
        assert!((last[0].0 + 0.0625).abs() < 0.005, "{last:?}");
        assert!((last[0].1 - 0.0625).abs() < 0.005, "{last:?}");
    }

    #[test]
    fn ogg_duration_and_peaks() {
        let info = SymphoniaProbe.probe(&fixture("t.ogg")).unwrap();
        check_sine(&info, 0.15);
    }

    #[test]
    fn text_with_an_audio_extension_is_not_readable() {
        let path = std::env::temp_dir().join(format!("rustdaw-fake-{}.mp3", std::process::id()));
        std::fs::write(&path, b"das ist kein MP3").unwrap();
        let result = SymphoniaProbe.probe(&path);
        let _ = std::fs::remove_file(&path);
        assert!(result.is_err());
    }

    #[test]
    fn a_missing_file_is_unreadable() {
        let result = SymphoniaProbe.probe(&fixture("gibt-es-nicht.mp3"));
        assert!(matches!(result, Err(ProbeError::Unreadable(_))));
    }

    #[test]
    fn any_probe_routes_by_extension() {
        for name in ["t.mp3", "t.flac", "t.ogg"] {
            assert!(AnyProbe.probe(&fixture(name)).is_ok(), "{name}");
        }
    }
}
