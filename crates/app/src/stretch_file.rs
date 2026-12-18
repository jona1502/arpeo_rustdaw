//! Zeit Dehnung einer Audio Datei in eine neue 32 Bit Float WAV Datei.
//!
//! Die Original Datei bleibt unberührt, die gedehnte Datei liegt im Ordner
//! `~/.local/share/rustdaw/stretched/`. Läuft im Hintergrund Task der Oberfläche, nie im Audio
//! Thread. Die Datei hat die Abtastrate der Engine (ist sie unbekannt, die der Quelle, zuletzt
//! [`FALLBACK_RATE`]) und die Kanalzahl der Quelle: Mono bleibt Mono, sonst Stereo.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

/// Abtastrate, wenn weder die Engine noch die Quelle eine nennt.
pub const FALLBACK_RATE: u32 = 48_000;

/// Rate der laufenden Engine, 0 solange unbekannt.
static ENGINE_RATE: AtomicU32 = AtomicU32::new(0);

/// Merkt die Rate der laufenden Engine (0 für unbekannt), sie gilt für die nächsten Dehnungen.
pub fn set_engine_rate(rate: u32) {
    ENGINE_RATE.store(rate, Ordering::Relaxed);
}

/// Die gemerkte Rate der Engine, `None` solange unbekannt.
pub fn engine_rate() -> Option<u32> {
    Some(ENGINE_RATE.load(Ordering::Relaxed)).filter(|r| *r > 0)
}

/// Rate und Kanalzahl im Kopf einer WAV Datei. Andere Formate geben `None` (dann Stereo).
fn wav_format(path: &Path) -> Option<(u32, u16)> {
    let is_wav = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"));
    if !is_wav {
        return None;
    }
    let spec = hound::WavReader::open(path).ok()?.spec();
    Some((spec.sample_rate, spec.channels))
}

/// Welches Verfahren dehnt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Algo {
    /// WSOLA (`rustdaw_dsp::timestretch`).
    Wsola,
    /// Phasen Vocoder (`rustdaw_dsp::timestretch_pv`).
    PhaseVocoder,
}

/// Ordner für gedehnte Dateien: `$XDG_DATA_HOME/rustdaw/stretched`, sonst
/// `~/.local/share/rustdaw/stretched`.
pub fn stretched_dir(
    xdg: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    let absolute = |v: Option<&std::ffi::OsStr>| v.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg).or_else(|| absolute(home).map(|h| h.join(".local/share")))?;
    Some(base.join("rustdaw").join("stretched"))
}

/// Zielordner: `Audio Files` der Sitzung (ADR 0051, [`crate::project_dirs`]), ohne Sitzung der
/// alte globale Ordner [`stretched_dir`] aus der Umgebung.
pub fn default_dir() -> Option<PathBuf> {
    crate::project_dirs::audio_dir_or(stretched_dir(
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    ))
}

/// Dehnt `source` um `ratio` (neue durch alte Dauer) und schreibt `dir/file_name`. Ein
/// vorhandener Name wird nie überschrieben, es kommt `-2`, `-3` davor an die Endung.
pub fn stretch_to_file(
    source: &Path,
    ratio: f64,
    algo: Algo,
    dir: &Path,
    file_name: &str,
    engine_rate: Option<u32>,
) -> Result<PathBuf, String> {
    if !ratio.is_finite() || ratio <= 0.0 {
        return Err("ungültiges Dehnungsverhältnis".to_owned());
    }
    let (src_rate, src_channels) = wav_format(source).unzip();
    let rate_hz = engine_rate
        .filter(|r| *r > 0)
        .or(src_rate)
        .unwrap_or(FALLBACK_RATE);
    let mono = src_channels == Some(1);
    let audio = rustdaw_io::load_audio(source, rate_hz).map_err(|e| e.to_string())?;
    let rate = rate_hz as f32;
    let ratio = ratio as f32;
    let run = |input: &[f32], channels: usize| match algo {
        Algo::Wsola => rustdaw_dsp::timestretch::stretch(input, channels, rate, ratio),
        Algo::PhaseVocoder => rustdaw_dsp::timestretch_pv::stretch(input, channels, rate, ratio),
    };
    let (left, right) = if mono {
        let out = run(&audio.left, 1);
        (out, Vec::new())
    } else {
        let mut interleaved = Vec::with_capacity(audio.left.len() * 2);
        for (l, r) in audio.left.iter().zip(&audio.right) {
            interleaved.push(*l);
            interleaved.push(*r);
        }
        let out = run(&interleaved, 2);
        (
            out.iter().step_by(2).copied().collect(),
            out.iter().skip(1).step_by(2).copied().collect(),
        )
    };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = free_path(dir, file_name);
    if mono {
        write_mono(&path, &left, rate_hz)?;
    } else {
        let buffer = rustdaw_io::AudioBuffer {
            sample_rate: rate_hz,
            left,
            right,
        };
        rustdaw_io::write_wav(&path, &buffer, rustdaw_io::WavFormat::Float32)
            .map_err(|e| e.to_string())?;
    }
    Ok(path)
}

/// Schreibt `samples` als Mono WAV mit 32 Bit Fließkomma.
fn write_mono(path: &Path, samples: &[f32], rate: u32) -> Result<(), String> {
    let spec = hound::WavSpec {
        channels: 1,
        sample_rate: rate,
        bits_per_sample: 32,
        sample_format: hound::SampleFormat::Float,
    };
    let mut writer = hound::WavWriter::create(path, spec).map_err(|e| e.to_string())?;
    for s in samples {
        writer.write_sample(*s).map_err(|e| e.to_string())?;
    }
    writer.finalize().map_err(|e| e.to_string())
}

/// `dir/name`, bei Kollision `dir/<stamm>-2.<endung>`, `-3` und so weiter.
fn free_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let p = Path::new(name);
    let stem = p
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let ext = p
        .extension()
        .map(|e| format!(".{}", e.to_string_lossy()))
        .unwrap_or_default();
    (2u32..)
        .map(|n| dir.join(format!("{stem}-{n}{ext}")))
        .find(|c| !c.exists())
        .unwrap_or(first)
}

/// Die Dehnung der Oberfläche: schreibt in den Ordner `dir` (siehe [`stretched_dir`]).
#[cfg(feature = "gui")]
#[derive(Clone, Debug)]
pub struct FileStretcher {
    dir: PathBuf,
}

#[cfg(feature = "gui")]
impl FileStretcher {
    /// Dehnung mit Ausgabeordner `dir`.
    pub fn new(dir: PathBuf) -> Self {
        Self { dir }
    }

    /// Dehnung im Standardordner, `None` ohne `HOME` und `XDG_DATA_HOME`.
    pub fn for_user() -> Option<Self> {
        default_dir().map(Self::new)
    }
}

#[cfg(feature = "gui")]
impl rustdaw_ui::song::stretch::ClipStretcher for FileStretcher {
    fn stretch(
        &self,
        source: &Path,
        ratio: f64,
        algo: rustdaw_ui::song::stretch::StretchAlgo,
        file_name: &str,
    ) -> Result<PathBuf, String> {
        use rustdaw_ui::song::stretch::StretchAlgo;
        let algo = match algo {
            StretchAlgo::Beats => Algo::Wsola,
            StretchAlgo::Tonal => Algo::PhaseVocoder,
        };
        stretch_to_file(source, ratio, algo, &self.dir, file_name, engine_rate())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn scratch(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("rustdaw-stretch-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d
    }

    fn write_tone(path: &Path, rate: u32, seconds: f32) {
        write_tone_ch(path, rate, seconds, 2);
    }

    fn write_tone_ch(path: &Path, rate: u32, seconds: f32, channels: u16) {
        let spec = hound::WavSpec {
            channels,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..(rate as f32 * seconds) as usize {
            let v =
                ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12_000.0) as i16;
            for _ in 0..channels {
                w.write_sample(v).unwrap();
            }
        }
        w.finalize().unwrap();
    }

    #[test]
    fn the_dir_is_below_xdg_data_or_home() {
        assert_eq!(
            stretched_dir(Some(OsStr::new("/x/data")), Some(OsStr::new("/h"))),
            Some(PathBuf::from("/x/data/rustdaw/stretched"))
        );
        assert_eq!(
            stretched_dir(Some(OsStr::new("rel")), Some(OsStr::new("/h"))),
            Some(PathBuf::from("/h/.local/share/rustdaw/stretched"))
        );
        assert_eq!(stretched_dir(None, None), None);
    }

    #[test]
    fn the_output_is_float32_with_the_stretched_length_and_the_original_is_untouched() {
        let dir = scratch("len");
        let src = dir.join("in.wav");
        write_tone(&src, 44_100, 2.0);
        let before = std::fs::read(&src).unwrap();
        for algo in [Algo::Wsola, Algo::PhaseVocoder] {
            let out = stretch_to_file(&src, 0.5, algo, &dir.join("out"), "o.wav", None).unwrap();
            assert!(out.starts_with(dir.join("out")));
            let r = hound::WavReader::open(&out).unwrap();
            let spec = r.spec();
            assert_eq!(spec.sample_format, hound::SampleFormat::Float);
            assert_eq!(spec.bits_per_sample, 32);
            assert_eq!(spec.channels, 2);
            assert_eq!(spec.sample_rate, 44_100);
            let frames = r.duration() as f64;
            let expected = 2.0 * 0.5 * 44_100.0;
            assert!((frames - expected).abs() < 2.0, "{algo:?} {frames}");
        }
        assert_eq!(std::fs::read(&src).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    fn spec_of(path: &Path) -> (hound::WavSpec, u32) {
        let r = hound::WavReader::open(path).unwrap();
        (r.spec(), r.duration())
    }

    #[test]
    fn the_output_uses_the_engine_rate() {
        let dir = scratch("rate");
        let src = dir.join("in.wav");
        write_tone(&src, 48_000, 1.0);
        let out = stretch_to_file(&src, 1.0, Algo::Wsola, &dir, "o.wav", Some(44_100)).unwrap();
        let (spec, frames) = spec_of(&out);
        assert_eq!(spec.sample_rate, 44_100);
        assert!((i64::from(frames) - 44_100).abs() < 4, "{frames}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_unknown_engine_rate_falls_back_to_the_source_rate() {
        let dir = scratch("srcrate");
        let src = dir.join("in.wav");
        write_tone(&src, 44_100, 1.0);
        for unknown in [None, Some(0)] {
            let out = stretch_to_file(&src, 1.0, Algo::Wsola, &dir, "o.wav", unknown).unwrap();
            let (spec, frames) = spec_of(&out);
            assert_eq!(spec.sample_rate, 44_100);
            assert!((i64::from(frames) - 44_100).abs() < 4, "{frames}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_mono_source_stays_mono_and_a_stereo_source_stays_stereo() {
        let dir = scratch("mono");
        let mono = dir.join("mono.wav");
        write_tone_ch(&mono, 48_000, 1.0, 1);
        for algo in [Algo::Wsola, Algo::PhaseVocoder] {
            let out = stretch_to_file(&mono, 2.0, algo, &dir, "m.wav", Some(48_000)).unwrap();
            let (spec, frames) = spec_of(&out);
            assert_eq!(spec.channels, 1);
            assert_eq!(spec.sample_format, hound::SampleFormat::Float);
            assert!((i64::from(frames) - 96_000).abs() < 4, "{algo:?} {frames}");
        }
        let stereo = dir.join("stereo.wav");
        write_tone_ch(&stereo, 48_000, 1.0, 2);
        let out = stretch_to_file(&stereo, 1.0, Algo::Wsola, &dir, "s.wav", None).unwrap();
        assert_eq!(spec_of(&out).0.channels, 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_existing_name_is_never_overwritten() {
        let dir = scratch("uniq");
        let src = dir.join("in.wav");
        write_tone(&src, 48_000, 1.0);
        let a = stretch_to_file(&src, 1.0, Algo::Wsola, &dir, "o.wav", None).unwrap();
        let b = stretch_to_file(&src, 1.0, Algo::Wsola, &dir, "o.wav", None).unwrap();
        assert_ne!(a, b);
        assert!(a.exists() && b.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_input_is_an_error() {
        let dir = scratch("bad");
        assert!(
            stretch_to_file(&dir.join("no.wav"), 0.5, Algo::Wsola, &dir, "o.wav", None).is_err()
        );
        let src = dir.join("in.wav");
        write_tone(&src, 48_000, 1.0);
        assert!(stretch_to_file(&src, 0.0, Algo::Wsola, &dir, "o.wav", None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
