//! Tempo Erkennung für die Oberfläche: dekodiert eine Datei zu Mono und fragt `analysis`.
//!
//! WAV liest `hound` (auch 24 und 32 Bit), alles andere `symphonia`. Es zählen nur die ersten
//! [`MAX_SECONDS`], das genügt für das Tempo und hält Zeit und Speicher klein. Der Aufruf läuft
//! im Hintergrund Task der Oberfläche, nie im Audio Thread.

use std::path::Path;

use symphonia::core::codecs::audio::AudioDecoderOptions;
use symphonia::core::errors::Error;
use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;

use rustdaw_dsp::rack::tuner::steady::steady_pitch;
use rustdaw_ui::tempo_detect::{BeatInfo, TempoDetector};
use rustdaw_ui::transients::{TransientDetector, TransientSet};

/// So viele Sekunden liest die Suche nach dem Grundton eines Samples.
const ROOT_SECONDS: f64 = 6.0;

/// So viele Sekunden vom Anfang der Datei gehen in die Analyse.
pub const MAX_SECONDS: f64 = 60.0;

/// Dekodiert die ersten `max_seconds` der Datei zu Mono (Mittel der Kanäle) und gibt die Samples
/// mit der Abtastrate zurück.
pub fn decode_mono(path: &Path, max_seconds: f64) -> Result<(Vec<f32>, u32), String> {
    let is_wav = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    if is_wav {
        decode_wav(path, max_seconds)
    } else {
        decode_other(path, max_seconds)
    }
}

/// Fasst verschränkte Samples frameweise zu Mono zusammen (Mittel der Kanäle). Ein angefangener
/// Frame am Ende fällt weg.
fn push_mono(out: &mut Vec<f32>, interleaved: &[f32], channels: usize, limit: usize) {
    for frame in interleaved.chunks_exact(channels.max(1)) {
        if out.len() >= limit {
            return;
        }
        let sum: f32 = frame.iter().filter(|s| s.is_finite()).sum();
        out.push(sum / frame.len() as f32);
    }
}

/// Anzahl der Frames, die `max_seconds` bei `rate` ausmachen.
fn frame_limit(max_seconds: f64, rate: u32) -> usize {
    (max_seconds.max(0.0) * f64::from(rate)) as usize
}

fn decode_wav(path: &Path, max_seconds: f64) -> Result<(Vec<f32>, u32), String> {
    let mut reader = hound::WavReader::open(path).map_err(|e| e.to_string())?;
    let spec = reader.spec();
    if spec.sample_rate == 0 {
        return Err("Abtastrate 0".to_string());
    }
    let channels = usize::from(spec.channels.max(1));
    let limit = frame_limit(max_seconds, spec.sample_rate);
    let mut out = Vec::new();
    // Je Kanalblock lesen, damit nicht die ganze Datei in den Speicher kommt.
    let mut block: Vec<f32> = Vec::with_capacity(4096 * channels);
    let push = |block: &mut Vec<f32>, out: &mut Vec<f32>| {
        push_mono(out, block, channels, limit);
        block.clear();
    };
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for sample in reader.samples::<f32>() {
                block.push(sample.map_err(|e| e.to_string())?);
                if block.len() == 4096 * channels {
                    push(&mut block, &mut out);
                }
                if out.len() >= limit {
                    break;
                }
            }
        }
        hound::SampleFormat::Int => {
            let full = (1u64 << (u32::from(spec.bits_per_sample).clamp(1, 32) - 1)) as f32;
            for sample in reader.samples::<i32>() {
                block.push(sample.map_err(|e| e.to_string())? as f32 / full);
                if block.len() == 4096 * channels {
                    push(&mut block, &mut out);
                }
                if out.len() >= limit {
                    break;
                }
            }
        }
    }
    push(&mut block, &mut out);
    Ok((out, spec.sample_rate))
}

fn decode_other(path: &Path, max_seconds: f64) -> Result<(Vec<f32>, u32), String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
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
        .map_err(|e| e.to_string())?;
    let track = format.default_track(TrackType::Audio).ok_or("kein Audio")?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or("kein Audio")?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    let mut rate = 0u32;
    let mut limit = usize::MAX;
    let mut interleaved: Vec<f32> = Vec::new();
    while out.len() < limit {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            // Ende des Stroms, oder ein Fehler am Ende einer abgeschnittenen Datei: was bis
            // hierher dekodiert ist, zählt.
            Ok(None) => break,
            Err(_) if rate != 0 => break,
            Err(err) => return Err(err.to_string()),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let spec = buf.spec();
                if rate == 0 {
                    rate = spec.rate();
                    limit = frame_limit(max_seconds, rate);
                }
                buf.copy_to_vec_interleaved::<f32>(&mut interleaved);
                push_mono(&mut out, &interleaved, spec.channels().count(), limit);
            }
            // Ein kaputtes Paket überspringen, der Rest der Datei bleibt brauchbar.
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(err) => return Err(err.to_string()),
        }
    }
    if rate == 0 {
        return Err("kein Audio".to_string());
    }
    Ok((out, rate))
}

/// Die Tempo Erkennung der Oberfläche: [`decode_mono`], dann [`rustdaw_analysis::detect_tempo`].
#[derive(Clone, Copy, Debug, Default)]
pub struct AnalysisDetector;

impl TempoDetector for AnalysisDetector {
    fn root_note(&self, path: &Path) -> Result<f32, String> {
        let (samples, rate) = decode_mono(path, ROOT_SECONDS)?;
        steady_pitch(&samples, rate as f32).ok_or_else(|| "kein klarer Ton".to_string())
    }

    fn detect(&self, path: &Path) -> Result<f64, String> {
        let (samples, rate) = decode_mono(path, MAX_SECONDS)?;
        rustdaw_analysis::detect_tempo(&samples, rate).ok_or_else(|| "kein Tempo".to_string())
    }

    fn beats(&self, path: &Path, bpm: f64, beats_per_bar: u32) -> Result<BeatInfo, String> {
        let (samples, rate) = decode_mono(path, MAX_SECONDS)?;
        let grid = rustdaw_analysis::track_beats(&samples, rate, bpm, beats_per_bar)
            .ok_or_else(|| "keine Schläge".to_string())?;
        Ok(BeatInfo {
            first_downbeat: grid.first_downbeat,
            first_audible: grid.first_audible,
            bar_seconds: grid.beat_period * f64::from(beats_per_bar.max(1)),
            confidence: grid.confidence,
            downbeat_confidence: grid.downbeat_confidence,
        })
    }
}

/// So viele Sekunden einer Datei gehen in die Erkennung der Transienten (ganze Songs bis zu
/// zehn Minuten, damit die Marken zu allen Clips der Datei passen).
pub const TRANSIENT_MAX_SECONDS: f64 = 600.0;

/// Die Transienten Erkennung der Oberfläche: [`decode_mono`], dann
/// [`rustdaw_analysis::detect_transients`]. Eine Datei ohne Einsätze gibt eine leere Liste.
#[derive(Clone, Copy, Debug, Default)]
pub struct AnalysisTransients;

impl TransientDetector for AnalysisTransients {
    fn detect(&self, path: &Path, sensitivity: f32) -> Result<TransientSet, String> {
        let (samples, rate) = decode_mono(path, TRANSIENT_MAX_SECONDS)?;
        let frames = rustdaw_analysis::detect_transients(&samples, 1, rate, sensitivity)
            .into_iter()
            .map(|t| t.frame)
            .collect();
        Ok(TransientSet {
            sample_rate: rate,
            frames,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use hound::{SampleFormat, WavSpec, WavWriter};
    use std::path::PathBuf;

    /// Temporäre WAV Datei, die beim Verwerfen gelöscht wird.
    struct TempWav(PathBuf);

    impl TempWav {
        fn new(name: &str) -> Self {
            Self(
                std::env::temp_dir().join(format!("arpeo-tempo-{}-{name}.wav", std::process::id())),
            )
        }
    }

    impl Drop for TempWav {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn fixture(name: &str) -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(name)
    }

    /// Schreibt eine Klick Spur (Rauschstöße im Schlagabstand) als 16 Bit WAV mit `channels`
    /// gleichen Kanälen.
    fn write_clicks(file: &TempWav, bpm: f64, rate: u32, seconds: f64, channels: u16) {
        let spec = WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut w = WavWriter::create(&file.0, spec).unwrap();
        let len = (seconds * f64::from(rate)) as usize;
        let beat = 60.0 / bpm * f64::from(rate);
        let burst = (0.03 * f64::from(rate)) as usize;
        let mut seed = 99u32;
        for frame in 0..len {
            let since = (frame as f64 % beat) as usize;
            let value = if since < burst {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let noise = (seed >> 8) as f32 / (1 << 24) as f32 - 0.5;
                let decay = (-(since as f32) / (burst as f32 / 4.0)).exp();
                (noise * decay * 24_000.0) as i16
            } else {
                0
            };
            for _ in 0..channels {
                w.write_sample(value).unwrap();
            }
        }
        w.finalize().unwrap();
    }

    #[test]
    fn a_stereo_wav_becomes_mono_at_its_rate() {
        let file = TempWav::new("stereo");
        write_clicks(&file, 120.0, 22_050, 2.0, 2);
        let (samples, rate) = decode_mono(&file.0, 60.0).unwrap();
        assert_eq!(rate, 22_050);
        assert_eq!(samples.len(), 44_100);
        assert!(samples.iter().any(|s| s.abs() > 0.1));
    }

    #[test]
    fn only_the_first_seconds_are_decoded() {
        let file = TempWav::new("cap");
        write_clicks(&file, 120.0, 8_000, 5.0, 1);
        let (samples, rate) = decode_mono(&file.0, 2.0).unwrap();
        assert_eq!(rate, 8_000);
        assert_eq!(samples.len(), 16_000);
    }

    #[test]
    fn other_formats_decode_with_symphonia() {
        let (samples, rate) = decode_mono(&fixture("t.flac"), 60.0).unwrap();
        assert_eq!(rate, 8_000);
        assert!(
            (7_900..=8_100).contains(&samples.len()),
            "{}",
            samples.len()
        );
    }

    #[test]
    fn transients_of_a_click_track_land_on_the_beats() {
        let file = TempWav::new("transients");
        // 120 BPM: ein Klick alle 0,5 s.
        write_clicks(&file, 120.0, 22_050, 4.0, 1);
        let set = AnalysisTransients.detect(&file.0, 0.5).unwrap();
        assert_eq!(set.sample_rate, 22_050);
        assert!(set.frames.len() >= 6, "{:?}", set.frames);
        assert!(set.frames.windows(2).all(|w| w[0] < w[1]));
        // Jeder Einsatz liegt höchstens 30 ms neben einem Schlag.
        for frame in &set.frames {
            let beat = 11_025.0;
            let off = (*frame as f64 % beat).min(beat - *frame as f64 % beat);
            assert!(off < 0.03 * 22_050.0, "Einsatz bei {frame}");
        }
    }

    #[test]
    fn a_silent_file_has_no_transients_and_a_missing_file_is_an_error() {
        let file = TempWav::new("silent");
        write_clicks(&file, 120.0, 22_050, 0.0, 1);
        let set = AnalysisTransients.detect(&file.0, 0.5).unwrap();
        assert!(set.frames.is_empty());
        assert!(
            AnalysisTransients
                .detect(&fixture("gibt-es-nicht.wav"), 0.5)
                .is_err()
        );
    }

    #[test]
    fn missing_files_are_an_error() {
        assert!(decode_mono(&fixture("gibt-es-nicht.wav"), 60.0).is_err());
    }

    #[test]
    fn the_detector_finds_the_tempo_of_a_wav_file() {
        let file = TempWav::new("detect");
        write_clicks(&file, 128.0, 44_100, 9.0, 2);
        let bpm = AnalysisDetector.detect(&file.0).unwrap();
        assert!((bpm - 128.0).abs() <= 1.0, "{bpm}");
    }

    #[test]
    fn the_detector_finds_the_downbeat_after_a_lead_in() {
        let file = TempWav::new("beats");
        let rate = 44_100u32;
        let lead = 0.37;
        let spec = WavSpec {
            channels: 1,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut writer = WavWriter::create(&file.0, spec).unwrap();
        let total = (12.0 * f64::from(rate)) as usize;
        let mut samples = vec![0.0f32; total];
        for k in 0..20 {
            let at = ((lead + k as f64 * 0.5) * f64::from(rate)) as usize;
            for i in 0..400 {
                if let Some(s) = samples.get_mut(at + i) {
                    let t = i as f32 / rate as f32;
                    *s += (std::f32::consts::TAU * 3000.0 * t).sin() * (-t * 900.0).exp();
                }
            }
        }
        for s in samples {
            writer.write_sample((s * 20_000.0) as i16).unwrap();
        }
        writer.finalize().unwrap();
        let info = AnalysisDetector.beats(&file.0, 120.0, 4).unwrap();
        assert!((info.first_downbeat - lead).abs() < 0.005, "{info:?}");
        assert!((info.bar_seconds - 2.0).abs() < 1e-9);
        assert!(info.confidence > 0.8, "{info:?}");
        assert!(
            AnalysisDetector
                .beats(&fixture("gibt-es-nicht.wav"), 120.0, 4)
                .is_err()
        );
    }

    #[test]
    fn the_detector_reports_short_files_as_without_tempo() {
        assert!(AnalysisDetector.detect(&fixture("t.flac")).is_err());
    }
}
