//! Empfang der Song Stände aus der Oberfläche (ADR 0019, Schritt 3 und Vorbereitung von 5).
//!
//! Die Oberfläche meldet über [`SongSink`] gedrosselt einen [`SongSnapshot`]. [`ChannelSink`]
//! reicht ihn über einen Kanal an einen eigenen Thread weiter, der UI Thread wartet nie. Dort
//! hält [`SongOwner`] den letzten Stand und gleicht den [`ClipLoader`] damit ab: jede benutzte
//! Audio Datei wird verlangt, unbenutzte fallen heraus. Fehler beim Laden landen einmal auf
//! stderr.
//!
//! Noch ohne Plan: Den Plan der Engine baut erst der Integrationsschritt (ADR 0019, Schritt 5).
//! Der Haken dafür ist [`SongOwner::plan_due`], er meldet, wann der Plan neu zu bauen wäre.

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::thread::JoinHandle;
use std::time::Duration;

use rustdaw_ui::song::publish::{SongSink, SongSnapshot};

use crate::clip_loader::{ClipLoader, DEFAULT_WORKERS};
use crate::clip_sync::ClipSync;

/// Wie oft der Thread nach fertigen Ladevorgängen schaut, solange etwas lädt.
pub const LOAD_POLL: Duration = Duration::from_millis(20);

/// Schickt jeden Stand über einen Kanal an den Thread von [`spawn`]. Kehrt sofort zurück.
pub struct ChannelSink {
    tx: Sender<SongSnapshot>,
}

impl ChannelSink {
    /// Sender und Empfänger eines neuen Kanals.
    pub fn channel() -> (Self, Receiver<SongSnapshot>) {
        let (tx, rx) = mpsc::channel();
        (Self { tx }, rx)
    }
}

impl SongSink for ChannelSink {
    fn publish(&self, snapshot: SongSnapshot) {
        // Ist der Thread weg, gibt es niemanden mehr, der den Stand braucht.
        let _ = self.tx.send(snapshot);
    }
}

/// Besitzer des letzten Stands und des Laders, außerhalb des UI Threads.
pub struct SongOwner {
    sync: ClipSync,
    latest: Option<SongSnapshot>,
    /// Revision des Stands und Generation des Laders beim letzten [`SongOwner::plan_due`].
    planned: Option<(u64, u64)>,
}

impl SongOwner {
    /// Besitzer über einem Lader.
    pub fn new(loader: ClipLoader) -> Self {
        Self {
            sync: ClipSync::new(loader),
            latest: None,
            planned: None,
        }
    }

    /// Übernimmt einen neuen Stand und gleicht den Lader damit ab. Gibt die Zahl der neu
    /// gestarteten Ladevorgänge zurück.
    pub fn receive(&mut self, snapshot: SongSnapshot) -> usize {
        let started = self.sync.sync(
            snapshot
                .assets
                .iter()
                .map(|asset| (asset.id, asset.path.as_path())),
        );
        self.latest = Some(snapshot);
        started
    }

    /// Holt fertige Ladevorgänge ab. Gibt neue Fehler zurück, jeden einmal.
    pub fn poll(&mut self) -> Vec<String> {
        self.sync.poll()
    }

    /// Wie [`SongOwner::poll`], wartet aber, bis nichts mehr lädt. Für Tests.
    pub fn wait_idle(&mut self, timeout: Duration) -> Vec<String> {
        self.sync.wait_idle(timeout)
    }

    /// Der letzte Stand, `None` vor dem ersten.
    pub fn latest(&self) -> Option<&SongSnapshot> {
        self.latest.as_ref()
    }

    /// Lader und Pfade.
    pub fn sync(&self) -> &ClipSync {
        &self.sync
    }

    /// Der Stand, wenn sich seit dem letzten Aufruf Song (Revision) oder bereite Puffer
    /// (Generation des Laders) geändert haben, sonst `None`.
    ///
    /// Haken für ADR 0019, Schritt 5: Dort baut die app aus diesem Stand und den Puffern des
    /// Laders den Plan und schickt ihn an die Engine.
    pub fn plan_due(&mut self) -> Option<&SongSnapshot> {
        let latest = self.latest.as_ref()?;
        let inputs = (latest.revision, self.sync.loader().generation());
        if self.planned == Some(inputs) {
            return None;
        }
        self.planned = Some(inputs);
        Some(latest)
    }
}

/// Startet den Besitzer in einem eigenen Thread mit einem Lader für die Engine Rate
/// `sample_rate`. Der Thread endet, sobald der zurückgegebene Sender fallen gelassen ist.
pub fn spawn(sample_rate: u32) -> std::io::Result<(ChannelSink, JoinHandle<()>)> {
    let loader = ClipLoader::new(sample_rate, DEFAULT_WORKERS)?;
    let (sink, rx) = ChannelSink::channel();
    let mut owner = SongOwner::new(loader);
    let thread = std::thread::Builder::new()
        .name("rustdaw-song".to_string())
        .spawn(move || run(&mut owner, &rx))?;
    Ok((sink, thread))
}

/// Schleife des Threads: wartet auf Stände, schaut nach Ladevorgängen, solange etwas lädt, und
/// endet, wenn der Sender weg ist.
fn run(owner: &mut SongOwner, rx: &Receiver<SongSnapshot>) {
    loop {
        let message = if owner.sync().loader().is_idle() {
            rx.recv().map_err(|_| RecvTimeoutError::Disconnected)
        } else {
            rx.recv_timeout(LOAD_POLL)
        };
        match message {
            Ok(mut snapshot) => {
                // Nur der neueste Stand zählt.
                while let Ok(newer) = rx.try_recv() {
                    snapshot = newer;
                }
                owner.receive(snapshot);
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => break,
        }
        for line in owner.poll() {
            eprintln!("rustdaw: Audio Datei nicht geladen: {line}");
        }
        if owner.plan_due().is_some() {
            // TODO(ADR 0019, Schritt 5): Plan aus dem Stand und den Puffern des Laders bauen
            // und über den Plan Ring an die Engine schicken.
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;

    use rustdaw_model::{AssetId, Project, Tick};
    use rustdaw_ui::song::publish::AssetSource;

    use crate::clip_loader::LoadState;
    use crate::clip_sync::tests::{WAIT, temp_dir, write_fixture};

    fn owner() -> SongOwner {
        SongOwner::new(ClipLoader::new(48_000, DEFAULT_WORKERS).unwrap())
    }

    fn source(id: u32, path: &Path) -> AssetSource {
        AssetSource {
            id: AssetId(id),
            path: path.to_path_buf(),
            duration_seconds: 0.01,
            nominal_ticks: Tick(10),
        }
    }

    fn snapshot(revision: u64, assets: Vec<AssetSource>) -> SongSnapshot {
        SongSnapshot {
            revision,
            project: Arc::new(Project::new("t")),
            assets,
        }
    }

    fn ready(o: &SongOwner, id: u32) -> bool {
        matches!(
            o.sync().loader().state(AssetId(id)),
            Some(LoadState::Ready(_))
        )
    }

    #[test]
    fn a_snapshot_requests_its_files_and_drops_old_ones() {
        let dir = temp_dir("owner");
        let a = write_fixture(&dir, "a.wav", 480);
        let b = write_fixture(&dir, "b.wav", 480);
        let mut o = owner();
        assert_eq!(
            o.receive(snapshot(1, vec![source(1, &a), source(2, &b)])),
            2
        );
        assert!(o.wait_idle(WAIT).is_empty());
        assert!(ready(&o, 1) && ready(&o, 2));
        assert_eq!(o.receive(snapshot(2, vec![source(2, &b)])), 0);
        assert!(o.sync().loader().state(AssetId(1)).is_none());
        assert!(ready(&o, 2));
        assert_eq!(o.latest().map(|s| s.revision), Some(2));
    }

    #[test]
    fn the_plan_is_due_on_a_new_revision_and_on_loaded_buffers() {
        let dir = temp_dir("due");
        let a = write_fixture(&dir, "a.wav", 480);
        let mut o = owner();
        assert!(o.plan_due().is_none(), "vor dem ersten Stand");
        o.receive(snapshot(1, vec![source(1, &a)]));
        assert_eq!(o.plan_due().map(|s| s.revision), Some(1));
        assert!(o.plan_due().is_none());
        // Der Puffer wird bereit: die Generation steigt, der Plan ist wieder fällig.
        o.wait_idle(WAIT);
        assert_eq!(o.plan_due().map(|s| s.revision), Some(1));
        assert!(o.plan_due().is_none());
        o.receive(snapshot(2, vec![source(1, &a)]));
        assert_eq!(o.plan_due().map(|s| s.revision), Some(2));
    }

    #[test]
    fn a_missing_file_is_reported_once() {
        let dir = temp_dir("missing");
        let missing: PathBuf = dir.join("fehlt.wav");
        let mut o = owner();
        o.receive(snapshot(1, vec![source(5, &missing)]));
        assert_eq!(o.wait_idle(WAIT).len(), 1);
        o.receive(snapshot(2, vec![source(5, &missing)]));
        assert!(o.wait_idle(WAIT).is_empty());
    }

    #[test]
    fn the_thread_takes_snapshots_and_ends_with_the_sink() {
        let dir = temp_dir("thread");
        let a = write_fixture(&dir, "a.wav", 480);
        let (sink, thread) = spawn(48_000).unwrap();
        sink.publish(snapshot(1, vec![source(1, &a)]));
        sink.publish(snapshot(2, Vec::new()));
        drop(sink);
        thread.join().expect("Thread endet ohne Panic");
    }
}
