//! Ladezustand der Audio Quellen für die Oberfläche (ADR 0019, Nachtrag Ladeanzeige).
//!
//! Der Thread des Songs ([`crate::song_port`]) besitzt den [`ClipLoader`]. Nach jeder Runde, in
//! der er einen Plan oder Live Werte an die Brücke geschickt hat (oder nichts zu schicken war),
//! schreibt er mit [`LoadStatus::publish`] auf, was noch lädt oder gescheitert ist und welche
//! Revision des Song Stands damit verarbeitet ist. Die Oberfläche liest das über
//! [`rustdaw_ui::song::clip_load::ClipLoadPort`]: in jedem Takt nur einen atomaren Zähler, die
//! Liste nur, wenn er sich geändert hat.
//!
//! Weil der Thread erst nach dem Senden des Plans meldet, heißt "nichts lädt mehr" für die
//! Oberfläche auch: der Plan mit allen Clips liegt schon im Kanal zur Brücke. Die Brücke reicht
//! ihn vor einem Play an die Engine ([`crate::bridge::BridgeCore::send`]).
//!
//! Die einzige Sperre schützt die Liste zwischen dem Thread des Songs und dem UI Thread, nie
//! den Audio Thread.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use rustdaw_model::AssetId;
use rustdaw_ui::song::clip_load::{ClipLoad, ClipLoadPort, ClipLoads};

use crate::clip_loader::{ClipLoader, LoadState};

#[derive(Debug)]
struct Board {
    version: AtomicU64,
    loads: Mutex<ClipLoads>,
}

/// Geteilter Ladezustand: der Thread des Songs schreibt, die Oberfläche liest. Klone teilen
/// denselben Stand.
#[derive(Clone, Debug)]
pub struct LoadStatus {
    board: Arc<Board>,
}

impl Default for LoadStatus {
    fn default() -> Self {
        Self::new()
    }
}

impl LoadStatus {
    /// Leerer Stand: meldet (`tracking`), Revision 0, nichts lädt.
    pub fn new() -> Self {
        Self {
            board: Arc::new(Board {
                version: AtomicU64::new(0),
                loads: Mutex::new(ClipLoads {
                    tracking: true,
                    revision: 0,
                    entries: Vec::new(),
                }),
            }),
        }
    }

    /// Schreibt den Stand des Laders und die verarbeitete Revision `revision` auf. Der Zähler
    /// steigt nur, wenn sich etwas geändert hat. Thread des Songs, nie im UI Thread.
    pub fn publish(&self, revision: u64, loader: &ClipLoader) {
        let mut entries: Vec<(AssetId, ClipLoad)> = loader
            .states()
            .filter_map(|(asset, state)| match state {
                LoadState::Loading => Some((asset, ClipLoad::Loading)),
                LoadState::Failed(reason) => Some((asset, ClipLoad::Failed(Arc::from(&**reason)))),
                LoadState::Ready(_) | LoadState::Streamed(_) => None,
            })
            .collect();
        entries.sort_unstable_by_key(|(asset, _)| *asset);
        let mut loads = self
            .board
            .loads
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if loads.revision == revision && loads.entries == entries {
            return;
        }
        loads.revision = revision;
        loads.entries = entries;
        // Unter der Sperre erhöht: wer die neue Version sieht, liest danach mindestens diesen
        // Stand.
        self.board.version.fetch_add(1, Ordering::Release);
    }

    /// Die aktuelle Meldung, für Tests.
    pub fn snapshot(&self) -> ClipLoads {
        let mut out = ClipLoads::default();
        self.read(&mut out);
        out
    }
}

impl ClipLoadPort for LoadStatus {
    fn version(&self) -> u64 {
        self.board.version.load(Ordering::Acquire)
    }

    fn read(&self, out: &mut ClipLoads) {
        let loads = self
            .board
            .loads
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        out.clone_from(&loads);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip_loader::DEFAULT_WORKERS;
    use crate::clip_sync::tests::{WAIT, temp_dir, write_fixture};

    fn loader() -> ClipLoader {
        ClipLoader::new(48_000, DEFAULT_WORKERS).unwrap()
    }

    #[test]
    fn a_new_status_tracks_and_reports_nothing_loading() {
        let s = LoadStatus::new();
        let loads = s.snapshot();
        assert!(loads.tracking);
        assert_eq!(loads.revision, 0);
        assert!(loads.entries.is_empty());
    }

    #[test]
    fn loading_then_ready_sources_are_reported_and_the_version_moves_only_on_change() {
        let dir = temp_dir("loadstatus");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut l = loader();
        let s = LoadStatus::new();
        let v0 = s.version();
        l.request(AssetId(4), &a);
        s.publish(1, &l);
        let v1 = s.version();
        assert_ne!(v1, v0);
        let loads = s.snapshot();
        assert_eq!(loads.revision, 1);
        assert_eq!(loads.entries, vec![(AssetId(4), ClipLoad::Loading)]);
        // Gleicher Stand: kein neuer Zähler.
        s.publish(1, &l);
        assert_eq!(s.version(), v1);
        l.wait_idle(WAIT);
        s.publish(1, &l);
        assert_ne!(s.version(), v1);
        assert!(s.snapshot().entries.is_empty(), "bereit fehlt in der Liste");
        // Eine neue Revision allein zählt auch.
        let v2 = s.version();
        s.publish(2, &l);
        assert_ne!(s.version(), v2);
        assert_eq!(s.snapshot().revision, 2);
    }

    #[test]
    fn failed_sources_carry_their_reason_and_entries_are_sorted() {
        let dir = temp_dir("loadstatusfail");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut l = loader();
        l.request(AssetId(9), dir.join("fehlt.wav"));
        l.wait_idle(WAIT);
        l.request(AssetId(2), &a);
        let s = LoadStatus::new();
        s.publish(3, &l);
        let loads = s.snapshot();
        let ids: Vec<AssetId> = loads.entries.iter().map(|(id, _)| *id).collect();
        assert_eq!(ids, vec![AssetId(2), AssetId(9)]);
        assert!(
            matches!(&loads.entries[1].1, ClipLoad::Failed(reason) if !reason.is_empty()),
            "{loads:?}"
        );
    }
}
