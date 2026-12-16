//! Lader für die Wiedergabe von Audio Clips (ADR 0019, Schritt 4, Seite der app).
//!
//! [`ClipLoader`] macht aus importierten Dateien fertige Puffer für den Wiedergabeplan: Er
//! nimmt Aufträge an (`AssetId` und Pfad), dekodiert sie in eigenen Lader Threads mit
//! [`rustdaw_io::load_audio`] auf die Rate der Engine und hält das Ergebnis als
//! `Arc<AudioBuffer>`. Jede Quelle wird einmal geladen und von allen Bereichen des Plans geteilt.
//!
//! Threads und Besitz:
//!
//! * Der Besitzer (später der Plan Bauer der app) ruft [`ClipLoader::request`] und
//!   [`ClipLoader::poll`]. Beides kehrt sofort zurück, dekodiert wird nur in den Lader Threads.
//!   Nie im UI Thread, nie im Audio Thread.
//! * Mit dem Audio Thread teilt der Lader nichts. Die Engine sieht die Puffer nur als `Arc` in
//!   einem Plan, der über einen Ring kommt und über einen Rückgabe Ring freigegeben wird.
//! * Die Zuordnung `AssetId` zu Puffer liegt nur beim Besitzer, ohne Sperre. Lader Threads
//!   bekommen Aufträge über einen Kanal und melden Ergebnisse über einen zweiten. Die einzige
//!   Sperre schützt die gemeinsame Auftragswarteschlange der Lader Threads untereinander.
//!
//! Jeder Auftrag trägt eine Nummer. Ein Ergebnis zählt nur, wenn der Eintrag noch auf diese
//! Nummer wartet. So verfallen Ergebnisse für einen alten Pfad, eine alte Rate oder einen
//! entfernten Eintrag still.
//!
//! Speicher: Der Lader meldet die Größe je Quelle ([`ClipLoader::bytes`]) und die Summe
//! ([`ClipLoader::total_bytes`]). Eine Obergrenze gibt es in diesem Schritt nicht (ADR 0019,
//! Antwort 9).

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use rustdaw_io::AudioBuffer;
use rustdaw_model::AssetId;

/// Anzahl der Lader Threads, wenn die app nichts anderes wählt.
pub const DEFAULT_WORKERS: usize = 2;

/// Zustand einer Quelle im Lader.
#[derive(Clone, Debug)]
pub enum LoadState {
    /// Auftrag läuft oder wartet. Der Bereich im Plan spielt so lange Stille.
    Loading,
    /// Dekodiert und auf die Rate des Laders gewandelt.
    Ready(Arc<AudioBuffer>),
    /// Laden ist gescheitert, mit lesbarem Grund. Bleibt so, bis Pfad oder Rate wechseln oder
    /// der Eintrag entfernt wird.
    Failed(String),
}

/// Ergebnis eines Auftrags, wie [`ClipLoader::poll`] es meldet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum LoadOutcome {
    /// Bereit, mit der Größe des Puffers in Bytes.
    Ready { bytes: usize },
    /// Gescheitert, mit Grund.
    Failed(String),
}

/// Meldung über eine Quelle, deren Zustand sich geändert hat.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadEvent {
    pub asset: AssetId,
    pub outcome: LoadOutcome,
}

/// Lädt Quellen im Hintergrund und hält sie als geteilte Puffer bereit. Gerüst, die Umsetzung
/// folgt im nächsten Commit.
pub struct ClipLoader {
    rate: u32,
}

impl ClipLoader {
    pub fn new(sample_rate: u32, _workers: usize) -> std::io::Result<Self> {
        Ok(Self { rate: sample_rate })
    }

    pub fn sample_rate(&self) -> u32 {
        self.rate
    }

    pub fn request(&mut self, _asset: AssetId, _path: impl AsRef<Path>) -> bool {
        false
    }

    pub fn set_sample_rate(&mut self, _sample_rate: u32) -> bool {
        false
    }

    pub fn retain(&mut self, _keep: impl FnMut(AssetId) -> bool) {}

    pub fn poll(&mut self) -> Vec<LoadEvent> {
        Vec::new()
    }

    pub fn wait_idle(&mut self, _timeout: Duration) -> Vec<LoadEvent> {
        Vec::new()
    }

    pub fn state(&self, _asset: AssetId) -> Option<&LoadState> {
        None
    }

    pub fn buffer(&self, _asset: AssetId) -> Option<Arc<AudioBuffer>> {
        None
    }

    pub fn bytes(&self, _asset: AssetId) -> Option<usize> {
        None
    }

    pub fn total_bytes(&self) -> usize {
        0
    }

    pub fn pending(&self) -> usize {
        0
    }

    pub fn is_idle(&self) -> bool {
        true
    }

    pub fn generation(&self) -> u64 {
        0
    }

    pub fn loads_started(&self) -> u64 {
        0
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_io::{WavFormat, write_wav};
    use std::path::PathBuf;

    const WAIT: Duration = Duration::from_secs(20);

    /// Eigener Ordner im Temp Ordner je Test, damit parallele Tests sich nicht stören.
    fn temp_dir(name: &str) -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("rustdaw-cliploader-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// Schreibt `frames` Frames Stereo als 32 Bit Float WAV: links eine Rampe, rechts deren
    /// Gegenteil.
    fn write_fixture(dir: &Path, name: &str, rate: u32, frames: usize) -> PathBuf {
        let left: Vec<f32> = (0..frames)
            .map(|i| (i as f32 / frames as f32) - 0.5)
            .collect();
        let right = left.iter().map(|v| -v).collect();
        let path = dir.join(name);
        let buffer = AudioBuffer {
            sample_rate: rate,
            left,
            right,
        };
        write_wav(&path, &buffer, WavFormat::Float32).unwrap();
        path
    }

    fn loader(rate: u32) -> ClipLoader {
        ClipLoader::new(rate, DEFAULT_WORKERS).unwrap()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn loads_a_wav_into_a_ready_buffer() {
        let dir = temp_dir("ok");
        let path = write_fixture(&dir, "a.wav", 48_000, 4_800);
        let mut l = loader(48_000);
        assert!(l.request(AssetId(1), &path));
        assert!(matches!(l.state(AssetId(1)), Some(LoadState::Loading)));
        let events = l.wait_idle(WAIT);
        let bytes = 4_800 * 2 * 4;
        assert_eq!(
            events,
            vec![LoadEvent {
                asset: AssetId(1),
                outcome: LoadOutcome::Ready { bytes },
            }]
        );
        let buf = l.buffer(AssetId(1)).expect("bereit");
        assert_eq!(buf.sample_rate, 48_000);
        assert_eq!(buf.left.len(), 4_800);
        assert_eq!(buf.right.len(), 4_800);
        assert!((buf.left[0] + 0.5).abs() < 1e-6);
        assert!((buf.right[0] - 0.5).abs() < 1e-6);
        assert_eq!(l.bytes(AssetId(1)), Some(bytes));
        assert_eq!(l.total_bytes(), bytes);
        assert!(l.is_idle());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn resamples_to_the_loader_rate() {
        let dir = temp_dir("rate");
        let path = write_fixture(&dir, "a.wav", 44_100, 44_100);
        let mut l = loader(48_000);
        l.request(AssetId(1), &path);
        l.wait_idle(WAIT);
        let buf = l.buffer(AssetId(1)).expect("bereit");
        assert_eq!(buf.sample_rate, 48_000);
        assert!(
            (buf.left.len() as i64 - 48_000).abs() <= 4,
            "Länge {}",
            buf.left.len()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn missing_and_corrupt_files_fail() {
        let dir = temp_dir("fail");
        let corrupt = dir.join("kaputt.wav");
        std::fs::write(&corrupt, b"das ist kein RIFF").unwrap();
        let mut l = loader(48_000);
        l.request(AssetId(1), dir.join("fehlt.wav"));
        l.request(AssetId(2), &corrupt);
        let events = l.wait_idle(WAIT);
        assert_eq!(events.len(), 2);
        for asset in [AssetId(1), AssetId(2)] {
            assert!(
                matches!(l.state(asset), Some(LoadState::Failed(reason)) if !reason.is_empty()),
                "{asset:?}: {:?}",
                l.state(asset)
            );
            assert_eq!(l.buffer(asset), None);
            assert_eq!(l.bytes(asset), None);
        }
        assert!(
            events
                .iter()
                .all(|e| matches!(e.outcome, LoadOutcome::Failed(_)))
        );
        assert_eq!(l.total_bytes(), 0);
        // Gescheitert bleibt gescheitert, ohne erneuten Versuch bei gleichem Pfad.
        assert!(!l.request(AssetId(2), &corrupt));
        assert_eq!(l.loads_started(), 2);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_source_is_loaded_once() {
        let dir = temp_dir("dedupe");
        let path = write_fixture(&dir, "a.wav", 48_000, 480);
        let mut l = loader(48_000);
        assert!(l.request(AssetId(1), &path));
        assert!(!l.request(AssetId(1), &path));
        assert_eq!(l.loads_started(), 1);
        assert_eq!(l.pending(), 1);
        let events = l.wait_idle(WAIT);
        assert_eq!(events.len(), 1);
        assert!(!l.request(AssetId(1), &path));
        assert_eq!(l.loads_started(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_new_path_replaces_the_old_load() {
        let dir = temp_dir("path");
        let short = write_fixture(&dir, "kurz.wav", 48_000, 480);
        let long = write_fixture(&dir, "lang.wav", 48_000, 960);
        let mut l = loader(48_000);
        l.request(AssetId(1), &short);
        assert!(l.request(AssetId(1), &long));
        let events = l.wait_idle(WAIT);
        assert_eq!(events.len(), 1, "das Ergebnis des alten Pfads verfällt");
        assert_eq!(l.buffer(AssetId(1)).expect("bereit").left.len(), 960);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_rate_change_reloads_everything() {
        let dir = temp_dir("reload");
        let a = write_fixture(&dir, "a.wav", 48_000, 4_800);
        let b = write_fixture(&dir, "b.wav", 44_100, 4_410);
        let mut l = loader(48_000);
        l.request(AssetId(1), &a);
        l.request(AssetId(2), &b);
        l.wait_idle(WAIT);
        let before = l.generation();
        assert!(!l.set_sample_rate(48_000));
        assert!(!l.set_sample_rate(0));
        assert!(l.set_sample_rate(44_100));
        assert_eq!(l.sample_rate(), 44_100);
        assert!(l.generation() > before, "bereite Puffer sind weggefallen");
        assert!(matches!(l.state(AssetId(1)), Some(LoadState::Loading)));
        assert_eq!(l.buffer(AssetId(2)), None);
        assert_eq!(l.loads_started(), 4);
        l.wait_idle(WAIT);
        for asset in [AssetId(1), AssetId(2)] {
            let buf = l.buffer(asset).expect("bereit");
            assert_eq!(buf.sample_rate, 44_100);
            assert!((buf.left.len() as i64 - 4_410).abs() <= 4, "{asset:?}");
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn generation_counts_changes_of_ready_buffers() {
        let dir = temp_dir("generation");
        let a = write_fixture(&dir, "a.wav", 48_000, 480);
        let b = write_fixture(&dir, "b.wav", 48_000, 480);
        let mut l = loader(48_000);
        assert_eq!(l.generation(), 0);
        l.request(AssetId(1), &a);
        l.request(AssetId(2), &b);
        assert_eq!(l.generation(), 0, "wartende Einträge ändern den Plan nicht");
        l.wait_idle(WAIT);
        assert_eq!(l.generation(), 2);
        assert_eq!(l.poll(), vec![]);
        assert_eq!(l.generation(), 2);
        // Unbenutzte Quelle entfernen.
        l.retain(|asset| asset == AssetId(2));
        assert_eq!(l.generation(), 3);
        assert!(l.state(AssetId(1)).is_none());
        assert_eq!(l.total_bytes(), 480 * 2 * 4);
        // Nichts entfernt, nichts geändert.
        l.retain(|_| true);
        assert_eq!(l.generation(), 3);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn removed_entries_ignore_late_results() {
        let dir = temp_dir("late");
        let a = write_fixture(&dir, "a.wav", 48_000, 480);
        let mut l = loader(48_000);
        l.request(AssetId(1), &a);
        l.retain(|_| false);
        assert!(l.is_idle());
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!(l.poll(), vec![]);
        assert!(l.state(AssetId(1)).is_none());
        assert_eq!(l.generation(), 0);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
