//! Audio Dateien lesen, Streaming, Resampling und MIDI.

use std::fmt;
use std::path::Path;

mod diskstream;
mod streampool;
mod streamresample;
mod symstream;
mod write;

pub use diskstream::{DiskStream, StreamReader, read_span, read_span_resampled};
pub use streamresample::resampled_frames;
pub use write::{WavFormat, WriteError, WriteOptions, write_wav, write_wav_with};

/// Laedt eine WAV Datei und mischt sie auf Mono herunter.
pub fn load_wav(path: impl AsRef<Path>) -> Result<Vec<f32>, hound::Error> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    let ch = spec.channels.max(1) as usize;
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader.samples::<f32>().collect::<Result<_, _>>()?,
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max))
                .collect::<Result<_, _>>()?
        }
    };
    Ok(interleaved
        .chunks(ch)
        .map(|f| f.iter().sum::<f32>() / ch as f32)
        .collect())
}

/// Dekodiertes Audio als zwei getrennte Kanäle (planar), immer Stereo.
///
/// Planar, weil die Engine pro Kanal rechnet. Mono Dateien stehen in beiden Kanälen, mehr als
/// zwei Kanäle sind auf Stereo heruntergemischt. Beide Vektoren sind gleich lang.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioBuffer {
    pub sample_rate: u32,
    pub left: Vec<f32>,
    pub right: Vec<f32>,
}

/// Fehler beim Laden einer Audio Datei.
#[derive(Debug)]
pub enum LoadError {
    /// Die Datei lässt sich nicht öffnen oder lesen.
    Io(std::io::Error),
    /// Das Format ist unbekannt oder wird nicht unterstützt.
    Unsupported,
    /// Die Datei ist beschädigt oder enthält kein Audio.
    Decode(String),
    /// Die Zielrate oder die Rate der Datei ist 0.
    InvalidRate,
    /// Beim Resampling ist ein Fehler aufgetreten.
    Resample(String),
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "Datei nicht lesbar: {e}"),
            Self::Unsupported => write!(f, "Format nicht unterstützt"),
            Self::Decode(e) => write!(f, "Dekodieren fehlgeschlagen: {e}"),
            Self::InvalidRate => write!(f, "ungültige Abtastrate"),
            Self::Resample(e) => write!(f, "Resampling fehlgeschlagen: {e}"),
        }
    }
}

impl std::error::Error for LoadError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

/// Lädt WAV, FLAC, MP3 oder OGG als Stereo und wandelt auf `target_rate`, falls die Datei eine
/// andere Rate hat. Läuft auf dem Disk oder Lade Thread, nie im Audio Thread.
pub fn load_audio(path: impl AsRef<Path>, target_rate: u32) -> Result<AudioBuffer, LoadError> {
    let path = path.as_ref();
    if target_rate == 0 {
        return Err(LoadError::InvalidRate);
    }
    let is_wav = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    let decoded = if is_wav {
        decode_wav(path)?
    } else {
        decode_symphonia(path)?
    };
    if decoded.rate == 0 {
        return Err(LoadError::InvalidRate);
    }
    if decoded.interleaved.is_empty() || decoded.channels == 0 {
        return Err(LoadError::Decode("kein Audio".to_string()));
    }
    let (left, right) = to_stereo(&decoded.interleaved, decoded.channels);
    if decoded.rate == target_rate {
        return Ok(AudioBuffer {
            sample_rate: target_rate,
            left,
            right,
        });
    }
    resample(&left, &right, decoded.rate, target_rate)
}

/// Rohe Samples einer Datei, verschränkt und in der Kanalzahl der Datei.
struct Decoded {
    rate: u32,
    channels: usize,
    interleaved: Vec<f32>,
}

fn decode_wav(path: &Path) -> Result<Decoded, LoadError> {
    let mut reader = hound::WavReader::open(path).map_err(|e| match e {
        hound::Error::IoError(e) => LoadError::Io(e),
        hound::Error::FormatError(_) => LoadError::Unsupported,
        other => LoadError::Decode(other.to_string()),
    })?;
    let spec = reader.spec();
    let decode = |e: hound::Error| LoadError::Decode(e.to_string());
    let interleaved: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Float => reader
            .samples::<f32>()
            .collect::<Result<_, _>>()
            .map_err(decode)?,
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            reader
                .samples::<i32>()
                .map(|s| s.map(|v| v as f32 / max))
                .collect::<Result<_, _>>()
                .map_err(decode)?
        }
    };
    Ok(Decoded {
        rate: spec.sample_rate,
        channels: spec.channels as usize,
        interleaved,
    })
}

fn map_symphonia(err: symphonia::core::errors::Error) -> LoadError {
    use symphonia::core::errors::Error;
    match err {
        Error::Unsupported(_) => LoadError::Unsupported,
        Error::IoError(e) => LoadError::Io(e),
        other => LoadError::Decode(other.to_string()),
    }
}

fn decode_symphonia(path: &Path) -> Result<Decoded, LoadError> {
    use symphonia::core::codecs::audio::AudioDecoderOptions;
    use symphonia::core::errors::Error;
    use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
    use symphonia::core::io::MediaSourceStream;
    use symphonia::core::meta::MetadataOptions;

    let file = std::fs::File::open(path).map_err(LoadError::Io)?;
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
        .map_err(map_symphonia)?;
    let track = format
        .default_track(TrackType::Audio)
        .ok_or(LoadError::Unsupported)?;
    let track_id = track.id;
    let params = track
        .codec_params
        .as_ref()
        .and_then(|p| p.audio())
        .ok_or(LoadError::Unsupported)?;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(params, &AudioDecoderOptions::default())
        .map_err(map_symphonia)?;

    let mut out = Decoded {
        rate: 0,
        channels: 0,
        interleaved: Vec::new(),
    };
    let mut chunk: Vec<f32> = Vec::new();
    loop {
        let packet = match format.next_packet() {
            Ok(Some(packet)) => packet,
            // Ende des Stroms, oder ein Fehler am Ende einer abgeschnittenen Datei: was bis
            // hierher dekodiert ist, zählt.
            Ok(None) => break,
            Err(_) if out.channels != 0 => break,
            Err(err) => return Err(map_symphonia(err)),
        };
        if packet.track_id != track_id {
            continue;
        }
        match decoder.decode(&packet) {
            Ok(buf) => {
                let spec = buf.spec();
                // Rate und Kanalzahl gelten ab dem ersten Paket, spätere Wechsel gibt es bei
                // den unterstützten Formaten nicht.
                if out.channels == 0 {
                    out.rate = spec.rate();
                    out.channels = spec.channels().count();
                }
                if spec.channels().count() != out.channels {
                    continue;
                }
                buf.copy_to_vec_interleaved::<f32>(&mut chunk);
                out.interleaved.extend_from_slice(&chunk);
            }
            // Ein kaputtes Paket überspringen, der Rest der Datei bleibt brauchbar.
            Err(Error::DecodeError(_) | Error::IoError(_)) => continue,
            Err(err) => return Err(map_symphonia(err)),
        }
    }
    Ok(out)
}

/// Gewicht der Mitte und der Surround Kanäle beim Heruntermischen (-3 dB, ITU-R BS.775).
const MIX_GAIN: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Teilt verschränkte Samples in links und rechts. Mono wird verdoppelt, Stereo übernommen,
/// mehr Kanäle werden nach der üblichen Belegung gemischt (L R C LFE Ls Rs), der LFE Kanal
/// fällt weg. Die Summe wird so skaliert, dass der Pegel nicht über 1 steigt.
fn to_stereo(interleaved: &[f32], channels: usize) -> (Vec<f32>, Vec<f32>) {
    let frames = interleaved.chunks_exact(channels);
    match channels {
        1 => {
            let mono: Vec<f32> = frames.map(|f| f[0]).collect();
            (mono.clone(), mono)
        }
        2 => frames.map(|f| (f[0], f[1])).unzip(),
        _ => {
            // Index von Mitte, linkem und rechtem Surround je nach Kanalzahl.
            let (center, sl, sr) = match channels {
                3 => (Some(2), None, None),
                4 => (None, Some(2), Some(3)),
                5 => (Some(2), Some(3), Some(4)),
                6 => (Some(2), Some(4), Some(5)),
                // 7.1 (L R C LFE Lb Rb Ls Rs): hinten und seitlich zusammen.
                _ => (Some(2), Some(4), Some(5)),
            };
            let wide = channels >= 8;
            let extras = center.is_some() as u8 + sl.is_some() as u8 + wide as u8;
            let norm = 1.0 / (1.0 + MIX_GAIN * f32::from(extras));
            frames
                .map(|f| {
                    let c = center.map_or(0.0, |i| f[i]) * MIX_GAIN;
                    let mut l = f[0] + c + sl.map_or(0.0, |i| f[i]) * MIX_GAIN;
                    let mut r = f[1] + c + sr.map_or(0.0, |i| f[i]) * MIX_GAIN;
                    if wide {
                        l += f[6] * MIX_GAIN;
                        r += f[7] * MIX_GAIN;
                    }
                    (l * norm, r * norm)
                })
                .unzip()
        }
    }
}

/// Wandelt mit dem FFT Resampler von `rubato`. `process_all` rechnet die Verzögerung des Filters
/// heraus, das Ergebnis ist also nicht verschoben und hat `ceil(frames * to / from)` Frames.
fn resample(left: &[f32], right: &[f32], from: u32, to: u32) -> Result<AudioBuffer, LoadError> {
    use rubato::audioadapter_buffers::owned::InterleavedOwned;
    use rubato::{Fft, FixedSync, Resampler};

    let err = |e: &dyn std::fmt::Display| LoadError::Resample(e.to_string());
    let frames = left.len();
    let interleaved: Vec<f32> = left.iter().zip(right).flat_map(|(l, r)| [*l, *r]).collect();
    let input = InterleavedOwned::new_from(interleaved, 2, frames).map_err(|e| err(&e))?;
    let mut resampler = Fft::<f32>::new(from as usize, to as usize, 1024, 2, FixedSync::Input)
        .map_err(|e| err(&e))?;
    let output = resampler
        .process_all(&input, frames, None)
        .map_err(|e| err(&e))?
        .take_data();
    let (left, right) = output
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| (f[0], f[1]))
        .unzip();
    Ok(AudioBuffer {
        sample_rate: to,
        left,
        right,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;
    use std::path::PathBuf;

    const FREQ: f32 = 440.0;
    const AMP: f32 = 0.5;

    /// Eindeutiger Pfad im Temp Ordner, damit parallele Tests sich nicht stören.
    fn temp_path(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("arpeo-io-{}-{name}", std::process::id()))
    }

    /// Schreibt eine Sekunde Sinus (440 Hz) als 16 Bit WAV.
    fn write_sine(name: &str, rate: u32, channels: u16) -> PathBuf {
        let path = temp_path(name);
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for n in 0..rate {
            let v = (AMP * (TAU * FREQ * n as f32 / rate as f32).sin() * 32767.0) as i16;
            for _ in 0..channels {
                writer.write_sample(v).unwrap();
            }
        }
        writer.finalize().unwrap();
        path
    }

    fn zero_crossings(samples: &[f32]) -> usize {
        samples
            .windows(2)
            .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
            .count()
    }

    fn peak(samples: &[f32]) -> f32 {
        samples.iter().fold(0.0f32, |m, s| m.max(s.abs()))
    }

    /// Prüft Länge, Frequenz, Amplitude und den Anfang eines geladenen Sinus.
    fn check_sine(buf: &AudioBuffer, rate: u32) {
        assert_eq!(buf.sample_rate, rate);
        assert_eq!(buf.left.len(), buf.right.len());
        let expected = rate as i64;
        assert!(
            (buf.left.len() as i64 - expected).abs() <= 4,
            "Länge {}",
            buf.left.len()
        );
        // Aufsteigende Nulldurchgänge entsprechen der Frequenz (eine Sekunde, 440 Hz).
        let crossings = zero_crossings(&buf.left) as i64;
        assert!((crossings - 440).abs() <= 1, "Nulldurchgänge {crossings}");
        let max = peak(&buf.left);
        assert!((AMP * 0.95..=AMP * 1.05).contains(&max), "Spitze {max}");
        // Kein Versatz: der Sinus startet bei 0 und steigt, nach einer Periode (rate/440
        // Samples) ist der Wert wieder nahe 0.
        assert!(buf.left[0].abs() < 0.05, "Anfang {}", buf.left[0]);
        let period = rate as f32 / FREQ;
        let quarter = (period / 4.0).round() as usize;
        assert!(
            (buf.left[quarter] - AMP).abs() < 0.05,
            "Viertelperiode {}",
            buf.left[quarter]
        );
    }

    #[test]
    fn mono_44100_to_48000() {
        let path = write_sine("m44-48.wav", 44100, 1);
        let buf = load_audio(&path, 48000).unwrap();
        let _ = std::fs::remove_file(&path);
        check_sine(&buf, 48000);
    }

    #[test]
    fn stereo_48000_to_44100() {
        let path = write_sine("s48-44.wav", 48000, 2);
        let buf = load_audio(&path, 44100).unwrap();
        let _ = std::fs::remove_file(&path);
        check_sine(&buf, 44100);
    }

    #[test]
    fn same_rate_is_not_resampled() {
        let path = write_sine("s48-48.wav", 48000, 2);
        let buf = load_audio(&path, 48000).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(buf.left.len(), 48000);
        check_sine(&buf, 48000);
    }

    #[test]
    fn mono_is_duplicated_to_both_channels() {
        let path = write_sine("m48-dup.wav", 48000, 1);
        let buf = load_audio(&path, 48000).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(buf.left, buf.right);
        assert!(peak(&buf.left) > 0.4);
    }

    #[test]
    fn three_channels_are_downmixed_to_stereo() {
        let path = temp_path("c3.wav");
        let spec = hound::WavSpec {
            channels: 3,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for _ in 0..800 {
            // Nur links, nur rechts gleich Null, Mitte leise.
            writer.write_sample(16000i16).unwrap();
            writer.write_sample(0i16).unwrap();
            writer.write_sample(0i16).unwrap();
        }
        writer.finalize().unwrap();
        let buf = load_audio(&path, 8000).unwrap();
        let _ = std::fs::remove_file(&path);
        assert_eq!(buf.left.len(), 800);
        assert!(peak(&buf.left) > 0.1);
        assert!(peak(&buf.right) < 1e-6);
    }

    #[test]
    fn fixtures_mp3_flac_ogg_load() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/tests/fixtures");
        for name in ["t.mp3", "t.flac", "t.ogg"] {
            let buf = load_audio(dir.join(name), 48000).unwrap();
            assert_eq!(buf.sample_rate, 48000, "{name}");
            // Eine Sekunde, MP3 und OGG haben etwas Verzögerung und Auffüllung.
            assert!(
                (buf.left.len() as i64 - 48000).abs() < 48000 / 8,
                "{name} Länge {}",
                buf.left.len()
            );
            assert_eq!(buf.left, buf.right, "{name} ist Mono");
            let max = peak(&buf.left);
            assert!((0.04..=0.09).contains(&max), "{name} Spitze {max}");
        }
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(load_audio(temp_path("gibt-es-nicht.wav"), 48000).is_err());
    }

    #[test]
    fn garbage_file_is_an_error() {
        for name in ["muell.wav", "muell.mp3", "muell.xyz"] {
            let path = temp_path(name);
            std::fs::write(&path, b"das ist kein Audio, nur Text").unwrap();
            let result = load_audio(&path, 48000);
            let _ = std::fs::remove_file(&path);
            assert!(result.is_err(), "{name}");
        }
    }

    #[test]
    fn target_rate_zero_is_an_error() {
        let path = write_sine("rate0.wav", 8000, 1);
        let result = load_audio(&path, 0);
        let _ = std::fs::remove_file(&path);
        assert!(matches!(result, Err(LoadError::InvalidRate)));
    }
}
