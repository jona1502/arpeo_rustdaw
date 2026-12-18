//! Hält den [`ClipLoader`] auf dem Stand der Quellen, die der Song benutzt (ADR 0019, Schritt 5
//! vorbereitet).
//!
//! [`ClipSync::sync`] bekommt nach jedem neuen Song Stand die Liste der benutzten Quellen
//! (`AssetId` und Pfad). Jede wird beim Lader verlangt, was nicht mehr vorkommt, gibt
//! [`ClipLoader::release_unused`] frei: fertige Puffer bleiben als warmer Puffer liegen (Undo und
//! Redo laden nicht neu), bis das Budget des Laders sie braucht. Gescheiterte Ladevorgänge meldet [`ClipSync::poll`] je Quelle und Pfad
//! nur einmal, auch wenn dieselbe Datei nach Undo und Redo wieder verlangt wird.
//!
//! Ohne gpui und ohne `ui`, damit es auch ohne das Feature `gui` getestet wird.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use rustdaw_model::AssetId;

use crate::clip_loader::{ClipLoader, LoadEvent, LoadOutcome};

/// Der Lader und was zu ihm gehört: die Pfade des letzten Stands und die schon gemeldeten
/// Fehler.
pub struct ClipSync {
    loader: ClipLoader,
    /// Pfad je Quelle, für die Meldung eines Fehlers.
    paths: HashMap<AssetId, PathBuf>,
    /// Schon gemeldete Fehler.
    reported: HashSet<(AssetId, PathBuf)>,
}

impl ClipSync {
    /// Übernimmt den Lader.
    pub fn new(loader: ClipLoader) -> Self {
        Self {
            loader,
            paths: HashMap::new(),
            reported: HashSet::new(),
        }
    }

    /// Der Lader, etwa für [`ClipLoader::buffer`] und [`ClipLoader::generation`] beim Bau des
    /// Plans.
    pub fn loader(&self) -> &ClipLoader {
        &self.loader
    }

    /// Wechselt die Rate des Laders (siehe [`ClipLoader::set_sample_rate`]). Das Ergebnis sagt,
    /// ob neu geladen wird.
    pub fn set_sample_rate(&mut self, sample_rate: u32) -> bool {
        self.loader.set_sample_rate(sample_rate)
    }

    /// Gleicht den Lader mit den Quellen eines neuen Stands ab: verlangt jede (eine schon
    /// bekannte mit demselben Pfad lädt nicht neu) und gibt alle anderen frei (siehe
    /// [`ClipLoader::release_unused`]). Gibt die Zahl der
    /// neu gestarteten Ladevorgänge zurück.
    pub fn sync<'a>(&mut self, sources: impl IntoIterator<Item = (AssetId, &'a Path)>) -> usize {
        let mut started = 0;
        let paths: HashMap<AssetId, PathBuf> = sources
            .into_iter()
            .map(|(asset, path)| (asset, path.to_path_buf()))
            .collect();
        // Zuerst sagen, was gebraucht wird: nur Puffer, die der Song noch braucht, zählen beim
        // neuen Auftrag als belegt, die übrigen weichen ihm.
        self.loader.release_unused(paths.keys().copied().collect());
        for (asset, path) in &paths {
            if self.loader.request(*asset, path) {
                started += 1;
            }
        }
        self.paths = paths;
        started
    }

    /// Holt fertige Ergebnisse ab, ohne zu warten. Gibt die neuen Fehler als lesbare Zeilen
    /// zurück ("Pfad: Grund"), jeden nur einmal.
    pub fn poll(&mut self) -> Vec<String> {
        let events = self.loader.poll();
        self.failures(events)
    }

    /// Wie [`ClipSync::poll`], wartet aber, bis nichts mehr lädt oder `timeout` um ist. Für
    /// Tests, nie im UI Thread.
    pub fn wait_idle(&mut self, timeout: Duration) -> Vec<String> {
        let events = self.loader.wait_idle(timeout);
        self.failures(events)
    }

    fn failures(&mut self, events: Vec<LoadEvent>) -> Vec<String> {
        let mut lines = Vec::new();
        for event in events {
            let LoadOutcome::Failed(reason) = event.outcome else {
                continue;
            };
            let path = self.paths.get(&event.asset).cloned().unwrap_or_default();
            let line = format!("{}: {reason}", path.display());
            if self.reported.insert((event.asset, path)) {
                lines.push(line);
            }
        }
        lines
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::clip_loader::{DEFAULT_WORKERS, LoadState};
    use rustdaw_io::{AudioBuffer, WavFormat, write_wav};

    pub(crate) const WAIT: Duration = Duration::from_secs(20);

    /// Eigener Ordner im Temp Ordner je Test, damit parallele Tests sich nicht stören.
    pub(crate) fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("arpeo-clipsync-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Schreibt `frames` Frames Stereo Stille bei 48 kHz als WAV.
    pub(crate) fn write_fixture(dir: &Path, name: &str, frames: usize) -> PathBuf {
        let path = dir.join(name);
        let buffer = AudioBuffer {
            sample_rate: 48_000,
            left: vec![0.25; frames],
            right: vec![-0.25; frames],
        };
        write_wav(&path, &buffer, WavFormat::Float32).unwrap();
        path
    }

    fn sync() -> ClipSync {
        ClipSync::new(ClipLoader::new(48_000, DEFAULT_WORKERS).unwrap())
    }

    fn ready(s: &ClipSync, asset: AssetId) -> bool {
        matches!(s.loader().state(asset), Some(LoadState::Ready(_)))
    }

    #[test]
    fn every_used_source_is_requested_and_loaded() {
        let dir = temp_dir("request");
        let a = write_fixture(&dir, "a.wav", 480);
        let b = write_fixture(&dir, "b.wav", 960);
        let mut s = sync();
        let started = s.sync([(AssetId(1), a.as_path()), (AssetId(2), b.as_path())]);
        assert_eq!(started, 2);
        assert!(s.wait_idle(WAIT).is_empty());
        assert!(ready(&s, AssetId(1)));
        assert!(ready(&s, AssetId(2)));
        assert_eq!(s.loader().buffer(AssetId(2)).unwrap().len(), 960);
    }

    #[test]
    fn the_same_sources_do_not_load_again() {
        let dir = temp_dir("again");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut s = sync();
        s.sync([(AssetId(1), a.as_path())]);
        s.wait_idle(WAIT);
        assert_eq!(s.sync([(AssetId(1), a.as_path())]), 0);
        assert_eq!(s.loader().loads_started(), 1);
        assert!(ready(&s, AssetId(1)));
    }

    #[test]
    fn sources_no_longer_used_stay_warm_until_the_budget_needs_them() {
        let dir = temp_dir("retain");
        let a = write_fixture(&dir, "a.wav", 480);
        let b = write_fixture(&dir, "b.wav", 480);
        let mut s = sync();
        s.sync([(AssetId(1), a.as_path()), (AssetId(2), b.as_path())]);
        s.wait_idle(WAIT);
        s.sync([(AssetId(2), b.as_path())]);
        // Warm: der Puffer liegt noch da, der Song braucht ihn nicht.
        assert!(ready(&s, AssetId(1)));
        assert!(!s.loader().is_needed(AssetId(1)));
        assert!(s.loader().is_needed(AssetId(2)));
        // Redo: kein neuer Ladevorgang.
        assert_eq!(
            s.sync([(AssetId(1), a.as_path()), (AssetId(2), b.as_path())]),
            0
        );
        assert_eq!(s.loader().loads_started(), 2);
        // Ein leerer Song, dann kein Platz mehr: nichts bleibt übrig.
        s.sync(std::iter::empty());
        assert_eq!(s.loader().total_bytes(), 480 * 2 * 2 * 4);
        s.loader.set_budget_bytes(0);
        assert!(s.loader().state(AssetId(1)).is_none());
        assert!(s.loader().state(AssetId(2)).is_none());
        assert_eq!(s.loader().total_bytes(), 0);
    }

    #[test]
    fn a_failure_is_reported_once_per_source() {
        let dir = temp_dir("fail");
        let missing = dir.join("fehlt.wav");
        let mut s = sync();
        s.sync([(AssetId(3), missing.as_path())]);
        let lines = s.wait_idle(WAIT);
        assert_eq!(lines.len(), 1);
        assert!(
            lines[0].starts_with(&missing.display().to_string()),
            "{lines:?}"
        );
        // Derselbe Stand noch einmal: kein neuer Versuch, keine neue Meldung.
        s.sync([(AssetId(3), missing.as_path())]);
        assert!(s.wait_idle(WAIT).is_empty());
        // Undo entfernt die Quelle, Redo verlangt sie neu: sie scheitert wieder, gemeldet wird
        // sie nicht noch einmal.
        s.sync(std::iter::empty());
        assert_eq!(s.sync([(AssetId(3), missing.as_path())]), 1);
        assert!(s.wait_idle(WAIT).is_empty());
        assert!(matches!(
            s.loader().state(AssetId(3)),
            Some(LoadState::Failed(_))
        ));
    }
}
