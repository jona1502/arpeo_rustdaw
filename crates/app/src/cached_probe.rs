//! Leseschicht mit Wellenform Cache: [`CachedProbe`] legt sich um eine andere [`AudioProbe`]
//! (in der Oberfläche [`crate::decode_probe::AnyProbe`]) und merkt sich Dauer, grobe
//! Spitzenwerte und feine Wellenform jeder Datei im [`PeakCache`] aus `rustdaw-analysis`.
//! Ein zweiter Import derselben, unveränderten Datei liest nur noch die kleine Cache Datei.
//!
//! Der Cache liegt in `$XDG_CACHE_HOME/rustdaw/peaks`, sonst `~/.cache/rustdaw/peaks`, und ist
//! auf [`DEFAULT_MAX_BYTES`] begrenzt. Alles läuft im Hintergrund Task des Imports, in dem auch
//! dekodiert wird, nie im UI Thread und nie im Audio Thread. Fehler des Caches sind nie Fehler
//! des Imports: dann wird wie ohne Cache dekodiert.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use rustdaw_analysis::PeakPyramid;
use rustdaw_analysis::peak_cache::{CachedPeaks, PeakCache, SourceKey};
use rustdaw_ui::song::import::{AudioInfo, AudioProbe, ProbeError};
use rustdaw_ui::song::peak_levels::PeakLevels;

/// Obergrenze für alle Cache Dateien zusammen. Ein Eintrag ist höchstens gut 8 MiB groß (die
/// feinste Ebene, siehe [`crate::peak_detail::MAX_BASE_BLOCKS`]), meist viel kleiner.
pub const DEFAULT_MAX_BYTES: u64 = 512 << 20;

/// Ordner des Caches: `$XDG_CACHE_HOME/rustdaw/peaks`, sonst `~/.cache/rustdaw/peaks`. Ein
/// relativer oder leerer `xdg` Wert gilt nicht. `None`, wenn beides fehlt.
pub fn cache_dir(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let base = match xdg.map(Path::new).filter(|p| p.is_absolute()) {
        Some(dir) => dir.to_path_buf(),
        None => Path::new(home.filter(|h| !h.is_empty())?).join(".cache"),
    };
    Some(base.join("rustdaw").join("peaks"))
}

/// [`cache_dir`] aus der Umgebung des Prozesses.
pub fn default_dir() -> Option<PathBuf> {
    cache_dir(
        std::env::var_os("XDG_CACHE_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Leseschicht, die vor `inner` im Cache nachsieht und neue Ergebnisse dort ablegt.
pub struct CachedProbe<P> {
    inner: P,
    cache: Option<PeakCache>,
}

impl<P> CachedProbe<P> {
    /// Über `inner` mit `cache`. Ohne Cache reicht sie nur durch.
    pub fn new(inner: P, cache: Option<PeakCache>) -> Self {
        Self { inner, cache }
    }

    /// Über `inner` mit dem Cache des Nutzers ([`default_dir`], [`DEFAULT_MAX_BYTES`]).
    pub fn for_user(inner: P) -> Self {
        let cache = default_dir().map(|dir| PeakCache::new(dir).with_max_bytes(DEFAULT_MAX_BYTES));
        Self::new(inner, cache)
    }
}

impl<P: AudioProbe> AudioProbe for CachedProbe<P> {
    fn probe(&self, path: &Path) -> Result<AudioInfo, ProbeError> {
        // Ohne Cache, oder wenn die Datei keinen Schlüssel hat (fehlt), meldet `inner` selbst.
        let Some((cache, key)) = self
            .cache
            .as_ref()
            .and_then(|cache| Some((cache, SourceKey::of(path).ok()?)))
        else {
            return self.inner.probe(path);
        };
        if let Some(cached) = cache.load(&key) {
            return Ok(from_cached(cached));
        }
        // Der Schlüssel stammt von vor dem Dekodieren. Ändert sich die Datei währenddessen,
        // passt der Eintrag beim nächsten Mal nicht mehr und wird neu gebaut.
        let info = self.inner.probe(path)?;
        let _ = cache.store(&key, &to_cached(&info));
        Ok(info)
    }
}

/// Was von einem Ergebnis in den Cache geht: Dauer, grobe Spitzenwerte und die feinste Ebene.
/// Die höheren Ebenen baut [`PeakPyramid::from_base`] beim Laden genauso wie
/// [`crate::peak_detail::DetailBuilder`] beim Dekodieren.
fn to_cached(info: &AudioInfo) -> CachedPeaks {
    let (frames, pyramid) = match &info.detail {
        Some(detail) => (
            detail.frames(),
            PeakPyramid::from_base(
                detail.bucket_size(0),
                detail
                    .level(0)
                    .map(<[(f32, f32)]>::to_vec)
                    .unwrap_or_default(),
            ),
        ),
        None => (0, PeakPyramid::from_base(1, Vec::new())),
    };
    CachedPeaks {
        duration_seconds: info.duration_seconds,
        frames,
        overview: info.peaks.clone(),
        pyramid,
    }
}

/// Umkehrung von [`to_cached`]. Eine Wellenform ohne Ebenen wird zu `detail: None`.
fn from_cached(cached: CachedPeaks) -> AudioInfo {
    let pyramid = &cached.pyramid;
    let detail = (pyramid.level_count() > 0).then(|| {
        let levels = (0..pyramid.level_count())
            .filter_map(|level| pyramid.level(level).map(<[(f32, f32)]>::to_vec))
            .collect();
        PeakLevels::new(pyramid.bucket_size(0), cached.frames, levels)
    });
    AudioInfo {
        duration_seconds: cached.duration_seconds,
        peaks: cached.overview,
        detail,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio_probe::HoundProbe;
    use hound::{SampleFormat, WavSpec, WavWriter};
    use std::fs;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Temporärer Ordner, der beim Verwerfen samt Inhalt gelöscht wird.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir = std::env::temp_dir()
                .join(format!("rustdaw-cachedprobe-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn cache(&self) -> PeakCache {
            PeakCache::new(self.0.join("cache"))
        }

        fn cache_files(&self) -> usize {
            fs::read_dir(self.0.join("cache")).map_or(0, |d| d.count())
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// Schreibt eine Mono WAV mit `frames` Frames, ein Sägezahn zwischen -0,5 und 0,5.
    fn write_wav(path: &Path, frames: u32) {
        let spec = WavSpec {
            channels: 1,
            sample_rate: 8000,
            bits_per_sample: 16,
            sample_format: SampleFormat::Int,
        };
        let mut w = WavWriter::create(path, spec).unwrap();
        for i in 0..frames {
            let v = ((i % 200) as i32 - 100) * 160;
            w.write_sample(v as i16).unwrap();
        }
        w.finalize().unwrap();
    }

    /// Zählt die Aufrufe der inneren Leseschicht.
    struct Counting<P> {
        inner: P,
        calls: Arc<AtomicUsize>,
    }

    impl<P> Counting<P> {
        fn new(inner: P) -> (Self, Arc<AtomicUsize>) {
            let calls = Arc::new(AtomicUsize::new(0));
            (
                Self {
                    inner,
                    calls: calls.clone(),
                },
                calls,
            )
        }
    }

    impl<P: AudioProbe> AudioProbe for Counting<P> {
        fn probe(&self, path: &Path) -> Result<AudioInfo, ProbeError> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            self.inner.probe(path)
        }
    }

    /// Liefert immer dasselbe Ergebnis, ohne die Datei zu lesen.
    struct Fixed(Result<AudioInfo, ProbeError>);

    impl AudioProbe for Fixed {
        fn probe(&self, _path: &Path) -> Result<AudioInfo, ProbeError> {
            self.0.clone()
        }
    }

    #[test]
    fn cache_dir_follows_xdg_then_home() {
        let os = |s: &'static str| Some(OsStr::new(s));
        assert_eq!(
            cache_dir(os("/x/cache"), os("/home/j")),
            Some(PathBuf::from("/x/cache/rustdaw/peaks"))
        );
        assert_eq!(
            cache_dir(os("relativ"), os("/home/j")),
            Some(PathBuf::from("/home/j/.cache/rustdaw/peaks"))
        );
        assert_eq!(
            cache_dir(os(""), os("/home/j")),
            Some(PathBuf::from("/home/j/.cache/rustdaw/peaks"))
        );
        assert_eq!(
            cache_dir(None, os("/home/j")),
            Some(PathBuf::from("/home/j/.cache/rustdaw/peaks"))
        );
        assert_eq!(cache_dir(None, os("")), None);
        assert_eq!(cache_dir(None, None), None);
    }

    #[test]
    fn second_probe_comes_from_the_cache_and_matches_the_decoder() {
        let tmp = TempDir::new("hit");
        let wav = tmp.0.join("a.wav");
        write_wav(&wav, 5000);
        let fresh = HoundProbe.probe(&wav).unwrap();
        assert!(fresh.detail.is_some());

        let (inner, calls) = Counting::new(HoundProbe);
        let probe = CachedProbe::new(inner, Some(tmp.cache()));
        assert_eq!(probe.probe(&wav).unwrap(), fresh);
        assert_eq!(probe.probe(&wav).unwrap(), fresh);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        assert_eq!(tmp.cache_files(), 1);
    }

    #[test]
    fn the_cache_survives_a_restart() {
        let tmp = TempDir::new("restart");
        let wav = tmp.0.join("a.wav");
        write_wav(&wav, 3000);
        let first = CachedProbe::new(HoundProbe, Some(tmp.cache()))
            .probe(&wav)
            .unwrap();
        let (inner, calls) = Counting::new(HoundProbe);
        let again = CachedProbe::new(inner, Some(tmp.cache()));
        assert_eq!(again.probe(&wav).unwrap(), first);
        assert_eq!(calls.load(Ordering::SeqCst), 0);
    }

    #[test]
    fn a_changed_file_is_decoded_again() {
        let tmp = TempDir::new("changed");
        let wav = tmp.0.join("a.wav");
        write_wav(&wav, 4000);
        let (inner, calls) = Counting::new(HoundProbe);
        let probe = CachedProbe::new(inner, Some(tmp.cache()));
        let before = probe.probe(&wav).unwrap();
        write_wav(&wav, 8000);
        let after = probe.probe(&wav).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert!((before.duration_seconds - 0.5).abs() < 1e-9);
        assert!((after.duration_seconds - 1.0).abs() < 1e-9);
        assert_eq!(probe.probe(&wav).unwrap(), after);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_corrupt_entry_is_decoded_again_and_repaired() {
        let tmp = TempDir::new("corrupt");
        let wav = tmp.0.join("a.wav");
        write_wav(&wav, 2000);
        let (inner, calls) = Counting::new(HoundProbe);
        let probe = CachedProbe::new(inner, Some(tmp.cache()));
        let fresh = probe.probe(&wav).unwrap();
        let entry = tmp.cache().entry_path(&SourceKey::of(&wav).unwrap());
        fs::write(&entry, b"kaputt").unwrap();
        assert_eq!(probe.probe(&wav).unwrap(), fresh);
        assert_eq!(probe.probe(&wav).unwrap(), fresh);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn info_without_detail_round_trips() {
        let tmp = TempDir::new("nodetail");
        let file = tmp.0.join("a.mp3");
        fs::write(&file, b"egal").unwrap();
        let info = AudioInfo {
            duration_seconds: 1.5,
            peaks: vec![0.25, 0.75, 1.0],
            detail: None,
        };
        let (inner, calls) = Counting::new(Fixed(Ok(info.clone())));
        let probe = CachedProbe::new(inner, Some(tmp.cache()));
        assert_eq!(probe.probe(&file).unwrap(), info);
        assert_eq!(probe.probe(&file).unwrap(), info);
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn errors_are_not_cached() {
        let tmp = TempDir::new("errors");
        let file = tmp.0.join("kaputt.wav");
        fs::write(&file, b"keine WAV").unwrap();
        let (inner, calls) = Counting::new(HoundProbe);
        let probe = CachedProbe::new(inner, Some(tmp.cache()));
        assert!(probe.probe(&file).is_err());
        assert!(probe.probe(&file).is_err());
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(tmp.cache_files(), 0);
        // Fehlt die Datei, meldet die innere Leseschicht den Fehler.
        assert!(matches!(
            probe.probe(&tmp.0.join("fehlt.wav")),
            Err(ProbeError::Unreadable(_))
        ));
    }

    #[test]
    fn an_unusable_cache_still_decodes() {
        let tmp = TempDir::new("unusable");
        let wav = tmp.0.join("a.wav");
        write_wav(&wav, 1000);
        // Eine Datei am Platz des Cache Ordners: Schreiben scheitert, Lesen findet nichts.
        fs::write(tmp.0.join("cache"), b"kein Ordner").unwrap();
        let (inner, calls) = Counting::new(HoundProbe);
        let probe = CachedProbe::new(inner, Some(tmp.cache()));
        let fresh = HoundProbe.probe(&wav).unwrap();
        assert_eq!(probe.probe(&wav).unwrap(), fresh);
        assert_eq!(probe.probe(&wav).unwrap(), fresh);
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn without_a_cache_every_probe_decodes() {
        let tmp = TempDir::new("nocache");
        let wav = tmp.0.join("a.wav");
        write_wav(&wav, 1000);
        let (inner, calls) = Counting::new(HoundProbe);
        let probe = CachedProbe::new(inner, None);
        probe.probe(&wav).unwrap();
        probe.probe(&wav).unwrap();
        assert_eq!(calls.load(Ordering::SeqCst), 2);
        assert_eq!(tmp.cache_files(), 0);
    }
}
