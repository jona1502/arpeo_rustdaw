//! WAV Dateien schreiben: 16 und 24 Bit mit TPDF Dither, 32 Bit Float, atomar.

use crate::AudioBuffer;
use std::fmt;
use std::path::Path;

/// Sampleformat der geschriebenen WAV Datei.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WavFormat {
    /// 16 Bit Ganzzahl.
    Pcm16,
    /// 24 Bit Ganzzahl.
    Pcm24,
    /// 32 Bit Fließkomma, ohne Dither und ohne Begrenzung.
    Float32,
}

/// Optionen für den Export.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WriteOptions {
    /// TPDF Dither bei den Ganzzahlformaten, Standard ist an.
    pub dither: bool,
    /// Startwert des Zufallsgenerators, gleicher Wert gibt gleiche Datei.
    pub seed: u64,
}

impl Default for WriteOptions {
    fn default() -> Self {
        Self {
            dither: true,
            seed: 0x5EED_DA7A_0001,
        }
    }
}

/// Fehler beim Schreiben einer Audio Datei.
#[derive(Debug)]
pub enum WriteError {
    /// Die Datei lässt sich nicht anlegen, schreiben oder umbenennen.
    Io(std::io::Error),
    /// Der Encoder meldet einen Fehler.
    Encode(String),
    /// Linker und rechter Kanal sind unterschiedlich lang.
    LengthMismatch,
    /// Die Abtastrate ist 0.
    InvalidRate,
}

impl fmt::Display for WriteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "Datei nicht schreibbar: {e}"),
            Self::Encode(e) => write!(f, "Kodieren fehlgeschlagen: {e}"),
            Self::LengthMismatch => write!(f, "Kanäle sind unterschiedlich lang"),
            Self::InvalidRate => write!(f, "ungültige Abtastrate"),
        }
    }
}

impl std::error::Error for WriteError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Io(e) => Some(e),
            _ => None,
        }
    }
}

/// Schreibt `buffer` als Stereo WAV, mit Dither und Standard Seed.
pub fn write_wav(
    path: impl AsRef<Path>,
    buffer: &AudioBuffer,
    format: WavFormat,
) -> Result<(), WriteError> {
    write_wav_with(path, buffer, format, &WriteOptions::default())
}

/// Wie [`write_wav`], mit einstellbarem Dither und Seed.
pub fn write_wav_with(
    path: impl AsRef<Path>,
    buffer: &AudioBuffer,
    format: WavFormat,
    options: &WriteOptions,
) -> Result<(), WriteError> {
    if buffer.left.len() != buffer.right.len() {
        return Err(WriteError::LengthMismatch);
    }
    if buffer.sample_rate == 0 {
        return Err(WriteError::InvalidRate);
    }
    atomic(path.as_ref(), |tmp| write_to(tmp, buffer, format, options))
}

/// Erst in `<Pfad>.tmp` schreiben, dann umbenennen: ein Fehler hinterlässt keine halbe Datei.
pub(crate) fn atomic(
    path: &Path,
    write: impl FnOnce(&Path) -> Result<(), WriteError>,
) -> Result<(), WriteError> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = std::path::PathBuf::from(tmp);
    let result = write(&tmp).and_then(|()| std::fs::rename(&tmp, path).map_err(WriteError::Io));
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

/// Kleiner, schneller Zufallsgenerator (SplitMix64), nur für Dither, kein Krypto.
pub(crate) struct Rng(pub(crate) u64);

impl Rng {
    pub(crate) fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Gleichverteilt in [0, 1), 24 Bit Auflösung.
    fn uniform(&mut self) -> f32 {
        (self.next_u64() >> 40) as f32 / (1u32 << 24) as f32
    }

    /// Dreieckverteilt in (-1, 1) LSB, Differenz zweier gleichverteilter Werte.
    fn tpdf(&mut self) -> f32 {
        self.uniform() - self.uniform()
    }
}

/// Wandelt einen Sample in eine Ganzzahl mit `bits` Bit, mit Begrenzung und optionalem Dither.
pub(crate) fn quantize(x: f32, bits: u32, rng: Option<&mut Rng>) -> i32 {
    let x = if x.is_nan() { 0.0 } else { x.clamp(-1.0, 1.0) };
    let scale = (1i64 << (bits - 1)) as f64;
    let dither = rng.map_or(0.0, |r| r.tpdf() as f64);
    let q = (x as f64 * scale + dither).round();
    // Dither darf nicht über den Zahlenbereich hinausschieben
    q.clamp(-scale, scale - 1.0) as i32
}

fn write_to(
    path: &Path,
    buffer: &AudioBuffer,
    format: WavFormat,
    options: &WriteOptions,
) -> Result<(), WriteError> {
    let (bits, sample_format) = match format {
        WavFormat::Pcm16 => (16, hound::SampleFormat::Int),
        WavFormat::Pcm24 => (24, hound::SampleFormat::Int),
        WavFormat::Float32 => (32, hound::SampleFormat::Float),
    };
    let spec = hound::WavSpec {
        channels: 2,
        sample_rate: buffer.sample_rate,
        bits_per_sample: bits,
        sample_format,
    };
    let file = std::fs::File::create(path).map_err(WriteError::Io)?;
    let mut writer = hound::WavWriter::new(std::io::BufWriter::new(file), spec).map_err(encode)?;
    let mut rng = Rng(options.seed);
    for (&l, &r) in buffer.left.iter().zip(&buffer.right) {
        for x in [l, r] {
            match format {
                WavFormat::Float32 => writer.write_sample(if x.is_nan() { 0.0 } else { x }),
                _ => writer.write_sample(quantize(
                    x,
                    bits as u32,
                    options.dither.then_some(&mut rng),
                )),
            }
            .map_err(encode)?;
        }
    }
    writer.finalize().map_err(encode)
}

fn encode(e: hound::Error) -> WriteError {
    match e {
        hound::Error::IoError(e) => WriteError::Io(e),
        other => WriteError::Encode(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::load_audio;
    use std::f32::consts::TAU;
    use std::path::PathBuf;

    const RATE: u32 = 48_000;

    /// Eigener Ordner pro Test, damit parallele Tests sich nicht stören.
    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("arpeo-iowrite-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Eine Sekunde Sinus, rechts mit anderer Frequenz, damit Kanalvertauschung auffällt.
    fn sine_buffer() -> AudioBuffer {
        let tone = |f: f32| -> Vec<f32> {
            (0..RATE)
                .map(|n| 0.5 * (TAU * f * n as f32 / RATE as f32).sin())
                .collect()
        };
        AudioBuffer {
            sample_rate: RATE,
            left: tone(440.0),
            right: tone(660.0),
        }
    }

    fn constant_buffer(value: f32, frames: usize) -> AudioBuffer {
        AudioBuffer {
            sample_rate: RATE,
            left: vec![value; frames],
            right: vec![value; frames],
        }
    }

    fn lsb(format: WavFormat) -> f32 {
        match format {
            WavFormat::Pcm16 => 1.0 / 32768.0,
            WavFormat::Pcm24 => 1.0 / 8_388_608.0,
            WavFormat::Float32 => 0.0,
        }
    }

    fn max_error(a: &[f32], b: &[f32]) -> f32 {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0, f32::max)
    }

    fn no_dither() -> WriteOptions {
        WriteOptions {
            dither: false,
            ..WriteOptions::default()
        }
    }

    #[test]
    fn roundtrip_without_dither_is_within_half_lsb() {
        let dir = temp_dir("rt-nodither");
        let src = sine_buffer();
        for format in [WavFormat::Pcm16, WavFormat::Pcm24] {
            let path = dir.join("a.wav");
            write_wav_with(&path, &src, format, &no_dither()).unwrap();
            let back = load_audio(&path, RATE).unwrap();
            let tol = lsb(format) * 0.5 + 1e-7;
            assert!(max_error(&src.left, &back.left) <= tol, "{format:?} links");
            assert!(
                max_error(&src.right, &back.right) <= tol,
                "{format:?} rechts"
            );
        }
    }

    #[test]
    fn roundtrip_with_dither_is_within_two_lsb() {
        let dir = temp_dir("rt-dither");
        let src = sine_buffer();
        for format in [WavFormat::Pcm16, WavFormat::Pcm24] {
            let path = dir.join("a.wav");
            write_wav(&path, &src, format).unwrap();
            let back = load_audio(&path, RATE).unwrap();
            // Rundung 0.5 LSB plus Dither bis 1 LSB
            let tol = lsb(format) * 1.5 + 1e-7;
            assert!(max_error(&src.left, &back.left) <= tol, "{format:?} links");
            assert!(
                max_error(&src.right, &back.right) <= tol,
                "{format:?} rechts"
            );
        }
    }

    #[test]
    fn float32_roundtrip_is_exact() {
        let dir = temp_dir("rt-float");
        let path = dir.join("a.wav");
        let src = sine_buffer();
        write_wav(&path, &src, WavFormat::Float32).unwrap();
        let back = load_audio(&path, RATE).unwrap();
        assert_eq!(back, src);
    }

    #[test]
    fn length_rate_and_channels_are_preserved() {
        let dir = temp_dir("shape");
        let mut src = sine_buffer();
        src.left.truncate(12_345);
        src.right.truncate(12_345);
        for format in [WavFormat::Pcm16, WavFormat::Pcm24, WavFormat::Float32] {
            let path = dir.join("a.wav");
            write_wav(&path, &src, format).unwrap();
            let reader = hound::WavReader::open(&path).unwrap();
            assert_eq!(reader.spec().channels, 2);
            assert_eq!(reader.spec().sample_rate, RATE);
            assert_eq!(reader.duration(), 12_345);
            let back = load_audio(&path, RATE).unwrap();
            assert_eq!(back.left.len(), 12_345);
            assert_eq!(back.right.len(), 12_345);
            // Kanäle nicht vertauscht oder zusammengelegt
            assert_ne!(back.left, back.right);
        }
    }

    #[test]
    fn bit_depth_in_header_matches_format() {
        let dir = temp_dir("header");
        let src = constant_buffer(0.1, 16);
        for (format, bits, float) in [
            (WavFormat::Pcm16, 16, false),
            (WavFormat::Pcm24, 24, false),
            (WavFormat::Float32, 32, true),
        ] {
            let path = dir.join("a.wav");
            write_wav(&path, &src, format).unwrap();
            let spec = hound::WavReader::open(&path).unwrap().spec();
            assert_eq!(spec.bits_per_sample, bits);
            assert_eq!(spec.sample_format == hound::SampleFormat::Float, float);
        }
    }

    #[test]
    fn integer_formats_clamp_out_of_range() {
        let dir = temp_dir("clamp");
        let src = AudioBuffer {
            sample_rate: RATE,
            left: vec![2.0, -2.0, 1.0, -1.0, f32::INFINITY, f32::NEG_INFINITY],
            right: vec![1e9, -1e9, 0.0, 0.0, 0.0, 0.0],
        };
        for format in [WavFormat::Pcm16, WavFormat::Pcm24] {
            for options in [no_dither(), WriteOptions::default()] {
                let path = dir.join("a.wav");
                write_wav_with(&path, &src, format, &options).unwrap();
                let back = load_audio(&path, RATE).unwrap();
                let top = 1.0 - lsb(format);
                assert!(
                    back.left
                        .iter()
                        .chain(&back.right)
                        .all(|v| (-1.0..=top).contains(v))
                );
                assert_eq!(back.left[0], top, "{format:?} oben");
                assert_eq!(back.left[1], -1.0, "{format:?} unten");
                assert_eq!(back.left[4], top);
                assert_eq!(back.left[5], -1.0);
            }
        }
    }

    #[test]
    fn nan_becomes_silence() {
        let dir = temp_dir("nan");
        let src = AudioBuffer {
            sample_rate: RATE,
            left: vec![f32::NAN; 64],
            right: vec![f32::NAN; 64],
        };
        for format in [WavFormat::Pcm16, WavFormat::Pcm24, WavFormat::Float32] {
            let path = dir.join("a.wav");
            write_wav_with(&path, &src, format, &no_dither()).unwrap();
            let back = load_audio(&path, RATE).unwrap();
            assert!(
                back.left.iter().chain(&back.right).all(|&v| v == 0.0),
                "{format:?}"
            );
        }
    }

    #[test]
    fn float32_keeps_values_above_full_scale() {
        let dir = temp_dir("float-over");
        let path = dir.join("a.wav");
        let src = constant_buffer(2.5, 8);
        write_wav(&path, &src, WavFormat::Float32).unwrap();
        assert_eq!(load_audio(&path, RATE).unwrap(), src);
    }

    #[test]
    fn dither_noise_is_bounded_and_centered() {
        let dir = temp_dir("dither-stats");
        let path = dir.join("a.wav");
        let src = constant_buffer(0.0, 100_000);
        write_wav(&path, &src, WavFormat::Pcm16).unwrap();
        let back = load_audio(&path, RATE).unwrap();
        let one = lsb(WavFormat::Pcm16);
        let all: Vec<f32> = back.left.iter().chain(&back.right).copied().collect();
        assert!(
            all.iter().all(|v| v.abs() <= one + 1e-9),
            "Rauschen über 1 LSB"
        );
        assert!(all.iter().any(|&v| v != 0.0), "Dither fehlt");
        let mean = all.iter().sum::<f32>() / all.len() as f32 / one;
        assert!(mean.abs() < 0.02, "Mittelwert {mean} LSB");
        let rms = (all.iter().map(|v| (v / one).powi(2)).sum::<f32>() / all.len() as f32).sqrt();
        // TPDF mit Rundung: Varianz ungefähr 1/3 LSB², also rms um 0.58
        assert!((0.4..0.8).contains(&rms), "rms {rms} LSB");
    }

    #[test]
    fn dither_off_keeps_silence_exact() {
        let dir = temp_dir("dither-off");
        let path = dir.join("a.wav");
        let src = constant_buffer(0.0, 4096);
        write_wav_with(&path, &src, WavFormat::Pcm16, &no_dither()).unwrap();
        let back = load_audio(&path, RATE).unwrap();
        assert!(back.left.iter().chain(&back.right).all(|&v| v == 0.0));
    }

    #[test]
    fn same_seed_gives_identical_files_other_seed_differs() {
        let dir = temp_dir("seed");
        let src = sine_buffer();
        let write = |name: &str, seed: u64| {
            let path = dir.join(name);
            let options = WriteOptions { dither: true, seed };
            write_wav_with(&path, &src, WavFormat::Pcm16, &options).unwrap();
            std::fs::read(path).unwrap()
        };
        assert_eq!(write("a.wav", 7), write("b.wav", 7));
        assert_ne!(write("a.wav", 7), write("c.wav", 8));
    }

    #[test]
    fn success_leaves_no_tmp_file() {
        let dir = temp_dir("atomic-ok");
        let path = dir.join("out.wav");
        write_wav(&path, &sine_buffer(), WavFormat::Pcm24).unwrap();
        let names: Vec<_> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        assert_eq!(names, vec!["out.wav".to_string()]);
    }

    #[test]
    fn overwrite_replaces_existing_file() {
        let dir = temp_dir("overwrite");
        let path = dir.join("out.wav");
        std::fs::write(&path, b"alt").unwrap();
        let src = constant_buffer(0.25, 32);
        write_wav(&path, &src, WavFormat::Float32).unwrap();
        assert_eq!(load_audio(&path, RATE).unwrap(), src);
    }

    #[test]
    fn failed_export_leaves_no_half_file() {
        let dir = temp_dir("atomic-fail");
        // Ziel ist ein Ordner, das Umbenennen scheitert
        let target = dir.join("ziel.wav");
        std::fs::create_dir(&target).unwrap();
        let result = write_wav(&target, &sine_buffer(), WavFormat::Pcm16);
        assert!(matches!(result, Err(WriteError::Io(_))));
        assert!(target.is_dir());
        assert!(!dir.join("ziel.wav.tmp").exists());
        // Ordner des Ziels fehlt
        let missing = dir.join("fehlt").join("a.wav");
        assert!(matches!(
            write_wav(&missing, &sine_buffer(), WavFormat::Pcm16),
            Err(WriteError::Io(_))
        ));
        assert!(!dir.join("fehlt").exists());
    }

    #[test]
    fn invalid_buffers_are_rejected_without_creating_files() {
        let dir = temp_dir("invalid");
        let path = dir.join("a.wav");
        let mut src = sine_buffer();
        src.right.pop();
        assert!(matches!(
            write_wav(&path, &src, WavFormat::Pcm16),
            Err(WriteError::LengthMismatch)
        ));
        let mut src = sine_buffer();
        src.sample_rate = 0;
        assert!(matches!(
            write_wav(&path, &src, WavFormat::Pcm16),
            Err(WriteError::InvalidRate)
        ));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 0);
    }
}
