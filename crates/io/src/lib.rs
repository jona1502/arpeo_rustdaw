//! Audio Dateien lesen, Streaming, Resampling und MIDI.

use std::fmt;
use std::path::Path;

mod diskstream;
mod flac;
mod midifile;
mod streampool;
mod streamresample;
mod symstream;
mod write;

pub use diskstream::{DiskStream, StreamReader, read_span, read_span_resampled};
pub use flac::{FlacDepth, write_flac};
pub use midifile::{
    MAX_MIDI_BYTES, MAX_MIDI_CHANGES, MAX_MIDI_NOTES, MAX_MIDI_QUARTERS, MAX_MIDI_TRACKS,
    MidiError, MidiFile, MidiNote, MidiSkipped, MidiTempo, MidiTimeSig, MidiTrack, default_channel,
    encode_midi, parse_midi, read_midi, write_midi,
};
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
    /// Die Datei ist länger als erlaubt, gezählt in Frames der Zielrate (oder, vor dem
    /// Resampling, der entsprechenden Frames der Dateirate).
    TooLong {
        /// Die Obergrenze in Frames der Zielrate.
        max_frames: u64,
    },
    /// Der Speicher für das dekodierte Audio ist nicht zu bekommen.
    OutOfMemory,
}

impl fmt::Display for LoadError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "Datei nicht lesbar: {e}"),
            Self::Unsupported => write!(f, "Format nicht unterstützt"),
            Self::Decode(e) => write!(f, "Dekodieren fehlgeschlagen: {e}"),
            Self::InvalidRate => write!(
                f,
                "ungültige Abtastrate (erlaubt: {MIN_SAMPLE_RATE} bis {MAX_SAMPLE_RATE} Hz)"
            ),
            Self::Resample(e) => write!(f, "Resampling fehlgeschlagen: {e}"),
            Self::TooLong { max_frames } => write!(
                f,
                "Datei zu lang oder beschädigt (mehr als {max_frames} Frames, Obergrenze)"
            ),
            Self::OutOfMemory => write!(f, "nicht genug Speicher für die Datei"),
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

/// Obergrenze der Dauer beim Laden in den Speicher, in Sekunden (30 Minuten). Längere Dateien
/// gehören auf die Platte (Strom), nicht in den Speicher.
pub const MAX_DECODE_SECONDS: u64 = 30 * 60;

/// Kleinste erlaubte Abtastrate, in Hz. Darunter ist die Datei kein Audio, und das Resampling
/// auf die Zielrate würde den Speicher um ein Vielfaches aufblähen.
pub const MIN_SAMPLE_RATE: u32 = 1_000;

/// Größte erlaubte Abtastrate, in Hz (768 kHz, die höchste gebräuchliche PCM Rate).
pub const MAX_SAMPLE_RATE: u32 = 768_000;

fn rate_ok(rate: u32) -> bool {
    (MIN_SAMPLE_RATE..=MAX_SAMPLE_RATE).contains(&rate)
}

/// Standardgrenze in Frames der Zielrate: [`MAX_DECODE_SECONDS`] bei `target_rate`.
pub fn default_max_frames(target_rate: u32) -> u64 {
    MAX_DECODE_SECONDS * u64::from(target_rate)
}

/// Lädt WAV, FLAC, MP3 oder OGG als Stereo und wandelt auf `target_rate`, falls die Datei eine
/// andere Rate hat. Läuft auf dem Disk oder Lade Thread, nie im Audio Thread.
///
/// Begrenzt auf [`MAX_DECODE_SECONDS`] bei `target_rate` und auf Dateiraten von
/// [`MIN_SAMPLE_RATE`] bis [`MAX_SAMPLE_RATE`], siehe [`load_audio_limited`].
pub fn load_audio(path: impl AsRef<Path>, target_rate: u32) -> Result<AudioBuffer, LoadError> {
    load_audio_limited(path, target_rate, default_max_frames(target_rate))
}

/// Wie [`load_audio`] mit eigener Obergrenze `max_frames` (Frames der Zielrate). Eine längere
/// Datei gibt [`LoadError::TooLong`], bevor der Speicher dafür belegt ist, soweit der Kopf es
/// verrät, und sonst beim Dekodieren, sobald die Grenze überschritten wird. Der Kopf der Datei
/// wird nicht geglaubt: gezählt wird, was der Dekoder wirklich liefert.
pub fn load_audio_limited(
    path: impl AsRef<Path>,
    target_rate: u32,
    max_frames: u64,
) -> Result<AudioBuffer, LoadError> {
    let path = path.as_ref();
    if !rate_ok(target_rate) {
        return Err(LoadError::InvalidRate);
    }
    let is_wav = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    let decoded = if is_wav {
        decode_wav(path, target_rate, max_frames)?
    } else {
        decode_symphonia(path, target_rate, max_frames)?
    };
    if decoded.interleaved.is_empty() || decoded.channels == 0 {
        return Err(LoadError::Decode("kein Audio".to_string()));
    }
    let (left, right) = to_stereo_checked(&decoded.interleaved, decoded.channels)?;
    drop(decoded.interleaved);
    if decoded.rate == target_rate {
        return Ok(AudioBuffer {
            sample_rate: target_rate,
            left,
            right,
        });
    }
    resample(&left, &right, decoded.rate, target_rate, max_frames)
}

/// Höchste Zahl Frames der Dateirate `from`, die nach der Wandlung auf `to` noch in
/// `max_frames` Frames passt (aufgerundet).
fn max_source_frames(max_frames: u64, from: u32, to: u32) -> u64 {
    let n = u128::from(max_frames) * u128::from(from);
    u64::try_from(n.div_ceil(u128::from(to))).unwrap_or(u64::MAX)
}

/// Reserviert Platz für `extra` weitere Elemente, ein Fehlschlag ist ein Fehler, kein Abort.
fn reserve<T>(v: &mut Vec<T>, extra: usize) -> Result<(), LoadError> {
    v.try_reserve(extra).map_err(|_| LoadError::OutOfMemory)
}

/// Rohe Samples einer Datei, verschränkt und in der Kanalzahl der Datei.
struct Decoded {
    rate: u32,
    channels: usize,
    interleaved: Vec<f32>,
}

fn decode_wav(path: &Path, target_rate: u32, max_frames: u64) -> Result<Decoded, LoadError> {
    let mut reader = hound::WavReader::open(path).map_err(|e| match e {
        hound::Error::IoError(e) => LoadError::Io(e),
        hound::Error::FormatError(_) => LoadError::Unsupported,
        other => LoadError::Decode(other.to_string()),
    })?;
    let spec = reader.spec();
    if !rate_ok(spec.sample_rate) {
        return Err(LoadError::InvalidRate);
    }
    let channels = usize::from(spec.channels);
    let too_long = LoadError::TooLong { max_frames };
    // Obergrenze in Samples. Die Länge im Kopf zählt nur als Hinweis: sie kann gelogen sein.
    let max_samples = usize::try_from(max_source_frames(max_frames, spec.sample_rate, target_rate))
        .unwrap_or(usize::MAX)
        .saturating_mul(channels);
    if usize::try_from(reader.len()).map_or(true, |n| n > max_samples) {
        return Err(too_long);
    }
    // Nie mehr reservieren, als die Datei Bytes hat.
    let file_bytes = std::fs::metadata(path).map_or(0, |m| m.len());
    let per_sample = u64::from(spec.bits_per_sample.div_ceil(8).max(1));
    let by_file = usize::try_from(file_bytes / per_sample).unwrap_or(usize::MAX);
    let mut interleaved: Vec<f32> = Vec::new();
    reserve(&mut interleaved, (reader.len() as usize).min(by_file))?;
    let decode = |e: hound::Error| LoadError::Decode(e.to_string());
    match spec.sample_format {
        hound::SampleFormat::Float => {
            for s in reader.samples::<f32>() {
                interleaved.push(s.map_err(decode)?);
            }
        }
        hound::SampleFormat::Int => {
            let max = (1i64 << (spec.bits_per_sample.clamp(1, 32) - 1)) as f32;
            for s in reader.samples::<i32>() {
                interleaved.push(s.map_err(decode)? as f32 / max);
            }
        }
    }
    Ok(Decoded {
        rate: spec.sample_rate,
        channels,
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

fn decode_symphonia(path: &Path, target_rate: u32, max_frames: u64) -> Result<Decoded, LoadError> {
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
    let mut max_samples = 0usize;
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
                    if !rate_ok(out.rate) {
                        return Err(LoadError::InvalidRate);
                    }
                    if out.channels == 0 {
                        return Err(LoadError::Unsupported);
                    }
                    max_samples =
                        usize::try_from(max_source_frames(max_frames, out.rate, target_rate))
                            .unwrap_or(usize::MAX)
                            .saturating_mul(out.channels);
                }
                if spec.channels().count() != out.channels {
                    continue;
                }
                buf.copy_to_vec_interleaved::<f32>(&mut chunk);
                // Gezählt wird, was der Dekoder liefert, nicht, was der Kopf verspricht.
                if out.interleaved.len().saturating_add(chunk.len()) > max_samples {
                    return Err(LoadError::TooLong { max_frames });
                }
                reserve(&mut out.interleaved, chunk.len())?;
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
fn to_stereo_checked(
    interleaved: &[f32],
    channels: usize,
) -> Result<(Vec<f32>, Vec<f32>), LoadError> {
    let frames = interleaved.chunks_exact(channels);
    let n = frames.len();
    let mut left = Vec::new();
    let mut right = Vec::new();
    reserve(&mut left, n)?;
    reserve(&mut right, n)?;
    // Index von Mitte, linkem und rechtem Surround je nach Kanalzahl (nur ab 3 Kanälen).
    let (center, sl, sr) = match channels {
        1 | 2 => (None, None, None),
        3 => (Some(2), None, None),
        4 => (None, Some(2), Some(3)),
        5 => (Some(2), Some(3), Some(4)),
        // 5.1 und 7.1 (L R C LFE Lb Rb Ls Rs): hinten und seitlich zusammen.
        _ => (Some(2), Some(4), Some(5)),
    };
    let wide = channels >= 8;
    let extras = center.is_some() as u8 + sl.is_some() as u8 + wide as u8;
    let norm = 1.0 / (1.0 + MIX_GAIN * f32::from(extras));
    for f in frames {
        let (l, r) = match channels {
            1 => (f[0], f[0]),
            2 => (f[0], f[1]),
            _ => {
                let c = center.map_or(0.0, |i| f[i]) * MIX_GAIN;
                let mut l = f[0] + c + sl.map_or(0.0, |i| f[i]) * MIX_GAIN;
                let mut r = f[1] + c + sr.map_or(0.0, |i| f[i]) * MIX_GAIN;
                if wide {
                    l += f[6] * MIX_GAIN;
                    r += f[7] * MIX_GAIN;
                }
                (l * norm, r * norm)
            }
        };
        left.push(l);
        right.push(r);
    }
    Ok((left, right))
}

/// Wie [`to_stereo_checked`] für die kleinen Blöcke der Ströme: ein Speicherfehler ist dort
/// nicht zu erwarten und gibt leere Kanäle.
fn to_stereo(interleaved: &[f32], channels: usize) -> (Vec<f32>, Vec<f32>) {
    to_stereo_checked(interleaved, channels).unwrap_or_default()
}

/// Wandelt mit dem FFT Resampler von `rubato`. `process_all` rechnet die Verzögerung des Filters
/// heraus, das Ergebnis ist also nicht verschoben und hat `ceil(frames * to / from)` Frames.
fn resample(
    left: &[f32],
    right: &[f32],
    from: u32,
    to: u32,
    max_frames: u64,
) -> Result<AudioBuffer, LoadError> {
    use rubato::audioadapter_buffers::owned::InterleavedOwned;
    use rubato::{Fft, FixedSync, Resampler};

    let err = |e: &dyn std::fmt::Display| LoadError::Resample(e.to_string());
    let frames = left.len();
    // Zielgröße vor dem Rechnen prüfen, nicht erst danach.
    if resampled_frames(frames as u64, from, to)? > max_frames {
        return Err(LoadError::TooLong { max_frames });
    }
    let mut interleaved: Vec<f32> = Vec::new();
    reserve(&mut interleaved, frames.saturating_mul(2))?;
    interleaved.extend(left.iter().zip(right).flat_map(|(l, r)| [*l, *r]));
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

    /// WAV mit gegebener Rate und Länge, 16 Bit Mono, Stille.
    fn write_silence(name: &str, rate: u32, frames: u32) -> PathBuf {
        let path = temp_path(name);
        let spec = hound::WavSpec {
            channels: 1,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut writer = hound::WavWriter::create(&path, spec).unwrap();
        for _ in 0..frames {
            writer.write_sample(0i16).unwrap();
        }
        writer.finalize().unwrap();
        path
    }

    #[test]
    fn wav_with_absurd_rate_is_rejected() {
        // 1 Hz auf 48 kHz wäre ein Faktor 48000 im Speicher.
        let low = write_silence("rate1.wav", 1, 20_000);
        assert!(matches!(
            load_audio(&low, 48000),
            Err(LoadError::InvalidRate)
        ));
        let high = write_silence("rate-high.wav", MAX_SAMPLE_RATE + 1, 100);
        assert!(matches!(
            load_audio(&high, 48000),
            Err(LoadError::InvalidRate)
        ));
        let edge = write_silence("rate-edge.wav", MIN_SAMPLE_RATE, 1000);
        assert!(load_audio(&edge, 48000).is_ok());
        assert!(matches!(
            load_audio(&edge, MAX_SAMPLE_RATE + 1),
            Err(LoadError::InvalidRate)
        ));
        for p in [low, high, edge] {
            std::fs::remove_file(p).unwrap();
        }
    }

    #[test]
    fn wav_with_huge_length_field_is_rejected_without_allocating() {
        let path = write_silence("huge.wav", 48000, 1000);
        let mut bytes = std::fs::read(&path).unwrap();
        // Das Feld "data" Länge steht nach dem 36 Byte langen Kopf, mit Platz für den Namen.
        let at = bytes.windows(4).position(|w| w == b"data").unwrap() + 4;
        bytes[at..at + 4].copy_from_slice(&0xFFFF_FFF0u32.to_le_bytes());
        std::fs::write(&path, &bytes).unwrap();
        let result = load_audio(&path, 48000);
        std::fs::remove_file(&path).unwrap();
        assert!(
            matches!(result, Err(LoadError::TooLong { .. })),
            "{result:?}"
        );
    }

    #[test]
    fn frame_limit_applies_to_wav_and_to_resampled_size() {
        let path = write_silence("limit.wav", 48000, 10_000);
        assert!(load_audio_limited(&path, 48000, 10_000).is_ok());
        let over = load_audio_limited(&path, 48000, 9_999);
        assert!(matches!(
            over,
            Err(LoadError::TooLong { max_frames: 9_999 })
        ));
        // Auf 96 kHz verdoppelt sich die Länge, die Grenze zählt in Frames der Zielrate.
        let resampled = load_audio_limited(&path, 96000, 15_000);
        assert!(matches!(resampled, Err(LoadError::TooLong { .. })));
        assert!(load_audio_limited(&path, 96000, 20_100).is_ok());
        std::fs::remove_file(&path).unwrap();
    }

    #[test]
    fn flac_with_forged_total_samples_is_limited_by_real_length() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../app/tests/fixtures");
        let mut bytes = std::fs::read(dir.join("t.flac")).unwrap();
        // STREAMINFO: "fLaC", Blockkopf (4 Byte), 10 Byte bis zu den 36 Bit total_samples.
        // Die unteren 4 Bit von Byte 21 gehören zu den 36 Bit, dann Bytes 22 bis 25.
        assert_eq!(&bytes[..4], b"fLaC");
        bytes[21] &= 0xF0;
        bytes[22..26].copy_from_slice(&1000u32.to_be_bytes());
        let path = temp_path("forged.flac");
        std::fs::write(&path, &bytes).unwrap();
        let honest = load_audio(&path, 48000).unwrap();
        assert!(honest.left.len() > 40_000, "echte Länge zählt");
        let limited = load_audio_limited(&path, 48000, 2_000);
        std::fs::remove_file(&path).unwrap();
        assert!(
            matches!(limited, Err(LoadError::TooLong { .. })),
            "{limited:?}"
        );
    }

    #[test]
    fn limit_messages_are_readable() {
        let text = LoadError::TooLong { max_frames: 5 }.to_string();
        assert!(text.contains("zu lang"), "{text}");
        assert!(LoadError::OutOfMemory.to_string().contains("Speicher"));
    }
}
