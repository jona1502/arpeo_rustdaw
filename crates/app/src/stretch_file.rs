//! Zeit Dehnung einer Audio Datei in eine neue 32 Bit Float WAV Datei.
//!
//! Die Original Datei bleibt unberührt, die gedehnte Datei liegt im Ordner
//! `~/.local/share/rustdaw/stretched/`. Läuft im Hintergrund Task der Oberfläche, nie im Audio
//! Thread. Die Datei wird stereo mit [`RATE`] geschrieben (wie die Engine sie lädt).

use std::path::{Path, PathBuf};

/// Abtastrate der geschriebenen Datei.
pub const RATE: u32 = 48_000;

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

/// [`stretched_dir`] aus der Umgebung.
pub fn default_dir() -> Option<PathBuf> {
    stretched_dir(
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Dehnt `source` um `ratio` (neue durch alte Dauer) und schreibt `dir/file_name`. Ein
/// vorhandener Name wird nie überschrieben, es kommt `-2`, `-3` davor an die Endung.
pub fn stretch_to_file(
    source: &Path,
    ratio: f64,
    algo: Algo,
    dir: &Path,
    file_name: &str,
) -> Result<PathBuf, String> {
    if !ratio.is_finite() || ratio <= 0.0 {
        return Err("ungültiges Dehnungsverhältnis".to_owned());
    }
    let audio = rustdaw_io::load_audio(source, RATE).map_err(|e| e.to_string())?;
    let mut interleaved = Vec::with_capacity(audio.left.len() * 2);
    for (l, r) in audio.left.iter().zip(&audio.right) {
        interleaved.push(*l);
        interleaved.push(*r);
    }
    let rate = RATE as f32;
    let ratio = ratio as f32;
    let out = match algo {
        Algo::Wsola => rustdaw_dsp::timestretch::stretch(&interleaved, 2, rate, ratio),
        Algo::PhaseVocoder => rustdaw_dsp::timestretch_pv::stretch(&interleaved, 2, rate, ratio),
    };
    let buffer = rustdaw_io::AudioBuffer {
        sample_rate: RATE,
        left: out.iter().step_by(2).copied().collect(),
        right: out.iter().skip(1).step_by(2).copied().collect(),
    };
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let path = free_path(dir, file_name);
    rustdaw_io::write_wav(&path, &buffer, rustdaw_io::WavFormat::Float32)
        .map_err(|e| e.to_string())?;
    Ok(path)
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
        stretch_to_file(source, ratio, algo, &self.dir, file_name)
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
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: rate,
            bits_per_sample: 16,
            sample_format: hound::SampleFormat::Int,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..(rate as f32 * seconds) as usize {
            let v =
                ((i as f32 * 440.0 * std::f32::consts::TAU / rate as f32).sin() * 12_000.0) as i16;
            w.write_sample(v).unwrap();
            w.write_sample(v).unwrap();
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
            let out = stretch_to_file(&src, 0.5, algo, &dir.join("out"), "o.wav").unwrap();
            assert!(out.starts_with(dir.join("out")));
            let r = hound::WavReader::open(&out).unwrap();
            let spec = r.spec();
            assert_eq!(spec.sample_format, hound::SampleFormat::Float);
            assert_eq!(spec.bits_per_sample, 32);
            assert_eq!(spec.channels, 2);
            assert_eq!(spec.sample_rate, RATE);
            let frames = r.duration() as f64;
            let expected = 2.0 * 0.5 * f64::from(RATE);
            assert!((frames - expected).abs() < 2.0, "{algo:?} {frames}");
        }
        assert_eq!(std::fs::read(&src).unwrap(), before);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn an_existing_name_is_never_overwritten() {
        let dir = scratch("uniq");
        let src = dir.join("in.wav");
        write_tone(&src, 48_000, 1.0);
        let a = stretch_to_file(&src, 1.0, Algo::Wsola, &dir, "o.wav").unwrap();
        let b = stretch_to_file(&src, 1.0, Algo::Wsola, &dir, "o.wav").unwrap();
        assert_ne!(a, b);
        assert!(a.exists() && b.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn bad_input_is_an_error() {
        let dir = scratch("bad");
        assert!(stretch_to_file(&dir.join("no.wav"), 0.5, Algo::Wsola, &dir, "o.wav").is_err());
        let src = dir.join("in.wav");
        write_tone(&src, 48_000, 1.0);
        assert!(stretch_to_file(&src, 0.0, Algo::Wsola, &dir, "o.wav").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
