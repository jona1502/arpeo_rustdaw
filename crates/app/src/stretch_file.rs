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
    let _ = (xdg, home);
    None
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
    let _ = (source, ratio, algo, dir, file_name);
    Err("nicht umgesetzt".to_owned())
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
    #[ignore = "bis zur Umsetzung"]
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
    #[ignore = "bis zur Umsetzung"]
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
    #[ignore = "bis zur Umsetzung"]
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
    #[ignore = "bis zur Umsetzung"]
    fn bad_input_is_an_error() {
        let dir = scratch("bad");
        assert!(stretch_to_file(&dir.join("no.wav"), 0.5, Algo::Wsola, &dir, "o.wav").is_err());
        let src = dir.join("in.wav");
        write_tone(&src, 48_000, 1.0);
        assert!(stretch_to_file(&src, 0.0, Algo::Wsola, &dir, "o.wav").is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
