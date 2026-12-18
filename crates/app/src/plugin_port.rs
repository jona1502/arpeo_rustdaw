//! Der Port der Einstellungen für die Plugin Suche: [`UiPluginPort`] setzt
//! `rustdaw_ui::plugin_settings::PluginPort` über [`ScannedCatalog`] um.
//!
//! Der Scan blockiert (er startet je Datei einen Scanner Prozess), deshalb läuft er auf einem
//! eigenen Thread. Weder der Oberflächen Thread noch der Audio Thread warten darauf: die
//! Oberfläche fragt mit `poll` nach dem Ergebnis.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use rustdaw_ui::plugin_settings::{
    BlockedEntry, EntryFormat, EntryKind, PluginEntry, PluginPort, ScanReport,
};

use crate::plugin_catalog::{PluginCatalog, PluginFormat, PluginInfo, PluginKind, ScannedCatalog};

/// Der Katalog als Port der Oberfläche.
pub struct UiPluginPort {
    catalog: Arc<ScannedCatalog>,
    running: Arc<AtomicBool>,
    done: Arc<Mutex<Option<ScanReport>>>,
}

impl UiPluginPort {
    /// Über einem Katalog.
    pub fn new(catalog: Arc<ScannedCatalog>) -> Self {
        Self {
            catalog,
            running: Arc::new(AtomicBool::new(false)),
            done: Arc::new(Mutex::new(None)),
        }
    }

    /// Über dem Katalog des Nutzers ([`ScannedCatalog::for_user`]).
    pub fn for_user() -> Self {
        Self::new(Arc::new(ScannedCatalog::for_user()))
    }
}

fn entry(info: PluginInfo) -> PluginEntry {
    PluginEntry {
        kind: match info.kind() {
            PluginKind::Instrument => EntryKind::Instrument,
            PluginKind::AudioEffect => EntryKind::AudioEffect,
            PluginKind::NoteEffect => EntryKind::NoteEffect,
            PluginKind::NoteDetector => EntryKind::NoteDetector,
            PluginKind::Analyzer => EntryKind::Analyzer,
            PluginKind::Other => EntryKind::Other,
        },
        format: match info.format {
            PluginFormat::Clap => EntryFormat::Clap,
        },
        name: info.name,
        vendor: info.vendor,
        path: info.path,
    }
}

impl PluginPort for UiPluginPort {
    fn default_dirs(&self) -> Vec<PathBuf> {
        self.catalog.default_dirs().to_vec()
    }

    fn plugins(&self) -> Vec<PluginEntry> {
        self.catalog.plugins().into_iter().map(entry).collect()
    }

    fn blocked(&self) -> Vec<BlockedEntry> {
        self.catalog
            .blocked()
            .into_iter()
            .map(|(path, reason)| BlockedEntry { path, reason })
            .collect()
    }

    fn unblock(&self, path: &Path) -> bool {
        self.catalog.unblock(path)
    }

    fn start_scan(&self, custom: &[PathBuf]) {
        if self.running.swap(true, Ordering::AcqRel) {
            return;
        }
        self.catalog.set_custom_dirs(custom);
        let catalog = self.catalog.clone();
        let running = self.running.clone();
        let done = self.done.clone();
        let spawned = std::thread::Builder::new()
            .name("plugin-scan".into())
            .spawn(move || {
                let report = catalog.rescan();
                let summary = ScanReport {
                    added: report.updated.len(),
                    removed: report.removed.len(),
                    blocked: report.newly_blocked.len(),
                    failed: report.not_scanned.len(),
                };
                *done.lock().unwrap_or_else(|e| e.into_inner()) = Some(summary);
                running.store(false, Ordering::Release);
            });
        if spawned.is_err() {
            // Ohne Thread gibt es keinen Scan, die Oberfläche soll nicht ewig warten.
            *self.done.lock().unwrap_or_else(|e| e.into_inner()) = Some(ScanReport::default());
            self.running.store(false, Ordering::Release);
        }
    }

    fn poll(&self) -> Option<ScanReport> {
        self.done.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_plugins::scanner::ScanCommand;
    use std::time::{Duration, Instant};

    /// Ein Scanner, der immer abstürzt: jede Datei wird gesperrt.
    fn crashing() -> ScanCommand {
        ScanCommand {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), "kill -SEGV $$".into(), "fake-scan".into()],
        }
    }

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("arpeo-port-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn wait(port: &UiPluginPort) -> ScanReport {
        let end = Instant::now() + Duration::from_secs(20);
        loop {
            if let Some(report) = port.poll() {
                return report;
            }
            assert!(Instant::now() < end, "Scan wurde nicht fertig");
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn a_scan_runs_in_the_background_and_reports_once_with_custom_folders() {
        let root = temp_dir("scan");
        let custom = root.join("mine");
        std::fs::create_dir_all(&custom).unwrap();
        std::fs::write(custom.join("bad.clap"), b"x").unwrap();
        let catalog = Arc::new(ScannedCatalog::open(
            vec![root.join("leer")],
            crashing(),
            Duration::from_secs(10),
            None,
        ));
        let port = UiPluginPort::new(catalog);
        assert_eq!(port.default_dirs(), [root.join("leer")]);
        assert!(port.poll().is_none());
        port.start_scan(std::slice::from_ref(&custom));
        let report = wait(&port);
        assert_eq!(report.blocked, 1);
        assert!(port.poll().is_none());
        let blocked = port.blocked();
        assert_eq!(blocked.len(), 1);
        assert_eq!(blocked[0].path, custom.join("bad.clap"));
        assert!(port.plugins().is_empty());
        // Ohne den eigenen Ordner fällt der Eintrag beim nächsten Scan weg.
        port.start_scan(&[]);
        let report = wait(&port);
        assert_eq!(report.removed, 1);
        assert!(port.blocked().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unblocking_a_file_removes_it_from_the_blocked_list() {
        let root = temp_dir("unblock");
        std::fs::write(root.join("bad.clap"), b"x").unwrap();
        let catalog = Arc::new(ScannedCatalog::open(
            vec![root.clone()],
            crashing(),
            Duration::from_secs(10),
            None,
        ));
        let port = UiPluginPort::new(catalog);
        port.start_scan(&[]);
        wait(&port);
        assert_eq!(port.blocked().len(), 1);
        assert!(port.unblock(&root.join("bad.clap")));
        assert!(!port.unblock(&root.join("bad.clap")));
        assert!(port.blocked().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }
}
