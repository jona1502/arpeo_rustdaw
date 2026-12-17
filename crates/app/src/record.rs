//! Aufnahme vom Eingang in eine WAV Datei.
//!
//! Der Eingabe Callback (Audio Thread) ruft nur [`InputSink::push`]: das schreibt in einen
//! vorab angelegten Ringpuffer und zählt, was nicht mehr hineinpasst. Ein eigener Thread
//! ([`start`]) leert den Ring und schreibt eine 32 Bit Float WAV. Ein Rückstau im Schreiber
//! kostet Samples (gezählt), nie den Callback.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicU64;
use std::thread::JoinHandle;

/// Format der Aufnahme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Format {
    /// Kanalzahl, interleaved.
    pub channels: u16,
    /// Sample Rate in Hz.
    pub sample_rate: u32,
}

/// Die Seite des Audio Threads.
pub struct InputSink {
    _overruns: Arc<AtomicU64>,
}

impl InputSink {
    /// Legt einen Block interleaved Samples in den Ring und liefert, wie viele hineinpassten.
    /// Der Rest geht verloren und wird gezählt.
    pub fn push(&mut self, _data: &[f32]) -> usize {
        0
    }
}

/// Die Seite der Oberfläche: die laufende Aufnahme.
pub struct Recording {
    _thread: Option<JoinHandle<()>>,
}

/// Ergebnis einer beendeten Aufnahme.
#[derive(Debug, PartialEq, Eq)]
pub struct Finished {
    /// Die geschriebene Datei.
    pub path: PathBuf,
    /// Geschriebene Frames.
    pub frames: u64,
    /// Verlorene Samples (Ring voll).
    pub dropped: u64,
}

/// Startet den Schreiber. `capacity` ist die Größe des Rings in Samples.
pub fn start(
    _path: &Path,
    _format: Format,
    _capacity: usize,
) -> Result<(InputSink, Recording), String> {
    Err("nicht implementiert".to_owned())
}

impl Recording {
    /// Bisher verlorene Samples.
    pub fn dropped(&self) -> u64 {
        0
    }

    /// Beendet die Aufnahme: leert den Ring, schließt die Datei.
    pub fn finish(self) -> Result<Finished, String> {
        Err("nicht implementiert".to_owned())
    }
}

/// Ordner für Aufnahmen: `$XDG_DATA_HOME/rustdaw/recordings`, sonst
/// `~/.local/share/rustdaw/recordings`. Ein relativer oder leerer Wert gilt nicht.
pub fn recordings_dir(
    _xdg: Option<&std::ffi::OsStr>,
    _home: Option<&std::ffi::OsStr>,
) -> Option<PathBuf> {
    None
}

/// Ein Dateiname `rec-<sekunden>.wav` in `dir`, der noch nicht existiert.
pub fn unique_path(_dir: &Path, _unix_secs: u64) -> PathBuf {
    PathBuf::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::ffi::OsStr;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("rustdaw-rec-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn read(path: &Path) -> (hound::WavSpec, Vec<f32>) {
        let mut r = hound::WavReader::open(path).unwrap();
        let spec = r.spec();
        (spec, r.samples::<f32>().map(Result::unwrap).collect())
    }

    #[test]
    fn written_wav_equals_pushed_samples() {
        let dir = tmp("equal");
        let path = dir.join("a.wav");
        let fmt = Format {
            channels: 2,
            sample_rate: 48_000,
        };
        let (mut sink, rec) = start(&path, fmt, 1024).unwrap();
        let all: Vec<f32> = (0..20_000).map(|i| (i as f32 * 0.001).sin()).collect();
        // Der Test ist ein Erzeuger, der wartet: ein Rest geht erneut hinein, nichts fällt weg.
        for block in all.chunks(256) {
            let mut rest = block;
            while !rest.is_empty() {
                let n = sink.push(rest);
                rest = &rest[n..];
                std::thread::sleep(std::time::Duration::from_micros(100));
            }
        }
        let done = rec.finish().unwrap();
        let (spec, got) = read(&path);
        assert_eq!(spec.channels, 2);
        assert_eq!(spec.sample_rate, 48_000);
        assert_eq!(spec.sample_format, hound::SampleFormat::Float);
        assert_eq!(spec.bits_per_sample, 32);
        assert_eq!(got, all);
        assert_eq!(done.frames, 10_000);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn overrun_is_counted_when_writer_is_blocked() {
        let dir = tmp("overrun");
        // Der Ring ist winzig und wird in einem Stoß überfüllt, bevor der Schreiber helfen kann.
        let path = dir.join("b.wav");
        let fmt = Format {
            channels: 1,
            sample_rate: 44_100,
        };
        let (mut sink, rec) = start(&path, fmt, 8).unwrap();
        let taken = sink.push(&vec![0.5; 100_000]);
        assert!(taken <= 8);
        assert!(rec.dropped() > 0, "ein Stoß über die Ringgröße muss zählen");
        let done = rec.finish().unwrap();
        assert_eq!(done.dropped, 100_000 - taken as u64);
        let (_, got) = read(&path);
        assert_eq!(got.len() as u64, done.frames);
        assert!(got.iter().all(|s| *s == 0.5));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn start_fails_for_a_missing_folder() {
        let fmt = Format {
            channels: 1,
            sample_rate: 44_100,
        };
        let bad = Path::new("/nonexistent-rustdaw-dir/x.wav");
        assert!(start(bad, fmt, 64).is_err());
    }

    #[test]
    fn recordings_dir_prefers_absolute_xdg_then_home() {
        let d = recordings_dir(Some(OsStr::new("/x/data")), Some(OsStr::new("/h"))).unwrap();
        assert_eq!(d, PathBuf::from("/x/data/rustdaw/recordings"));
        let d = recordings_dir(Some(OsStr::new("rel")), Some(OsStr::new("/h"))).unwrap();
        assert_eq!(d, PathBuf::from("/h/.local/share/rustdaw/recordings"));
        let d = recordings_dir(Some(OsStr::new("")), Some(OsStr::new("/h"))).unwrap();
        assert_eq!(d, PathBuf::from("/h/.local/share/rustdaw/recordings"));
        assert_eq!(recordings_dir(None, None), None);
    }

    #[test]
    fn unique_path_skips_existing_files() {
        let dir = tmp("unique");
        assert_eq!(unique_path(&dir, 7), dir.join("rec-7.wav"));
        std::fs::write(dir.join("rec-7.wav"), b"").unwrap();
        assert_eq!(unique_path(&dir, 7), dir.join("rec-7-2.wav"));
        std::fs::write(dir.join("rec-7-2.wav"), b"").unwrap();
        assert_eq!(unique_path(&dir, 7), dir.join("rec-7-3.wav"));
        let _ = std::fs::remove_dir_all(dir);
    }
}
