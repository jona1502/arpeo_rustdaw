//! Port für die Liste der fremden Plugins: [`PluginCatalog`], umgesetzt von [`ScannedCatalog`]
//! über `rustdaw-plugins` (Stufe 1 aus ADR 0023).
//!
//! Gescannt wird jede CLAP Datei in einem eigenen Prozess (`rustdaw-plugin-scan`) mit Frist.
//! Ergebnisse und Sperrliste liegen in `$XDG_CONFIG_HOME/arpeo/plugins.cache`, sonst
//! `~/.config/arpeo/plugins.cache`. Nichts davon läuft im Audio Thread, und
//! [`PluginCatalog::rescan`] blockiert bis alle neuen Dateien gescannt sind, gehört also in einen
//! Hintergrund Task.
//!
//! Die Oberfläche kennt `plugins` nie: für die Einstellungen setzt
//! [`crate::plugin_port::UiPluginPort`] den Port `rustdaw_ui::plugin_settings::PluginPort` mit
//! eigenen Typen über diesen Katalog um, so wie `AudioDevices` über cpal. Zu den Standardordnern
//! kommen eigene Ordner des Nutzers ([`ScannedCatalog::set_custom_dirs`]).
//!
//! TODO(M6 Spur B): Die Insert Auswahl der Oberfläche (Effektfenster, `rustdaw_ui::popup::effect`)
//! soll hier die Effekt Plugins auflisten ([`PluginCatalog::effects`]). Dafür braucht sie einen
//! eigenen Port in `ui`, die Einstellungen sind schon angebunden.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use rustdaw_plugins::cache::ScanCache;
use rustdaw_plugins::catalog::{RefreshReport, refresh};
use rustdaw_plugins::discover::{default_search_paths, find_plugins};
use rustdaw_plugins::scanner::{DEFAULT_TIMEOUT, ScanCommand, run_scan};

pub use rustdaw_plugins::{PluginFormat, PluginInfo, PluginKind};

/// Liste der fremden Plugins für die Oberfläche. Die Methoden nehmen `&self`, damit Oberfläche
/// und Hintergrund Task dasselbe Objekt teilen können.
pub trait PluginCatalog: Send + Sync {
    /// Alle bekannten Plugins aus dem letzten Scan, nach Name sortiert. Scannt nicht.
    fn plugins(&self) -> Vec<PluginInfo>;

    /// Gesperrte Plugin Dateien mit Grund, nach Pfad sortiert.
    fn blocked(&self) -> Vec<(PathBuf, String)>;

    /// Sucht alle Plugin Dateien und scannt neue und geänderte. Blockiert, bis alles fertig ist.
    fn rescan(&self) -> RefreshReport;

    /// Gibt eine gesperrte Datei frei, die nächste Suche scannt sie neu. `false`, wenn sie nicht
    /// gesperrt war.
    fn unblock(&self, path: &Path) -> bool;

    /// Plugins für einen Audio Insert (siehe [`PluginInfo::is_effect`]), nach Name sortiert.
    fn effects(&self) -> Vec<PluginInfo> {
        self.plugins()
            .into_iter()
            .filter(PluginInfo::is_effect)
            .collect()
    }

    /// Instrumente, nach Name sortiert.
    fn instruments(&self) -> Vec<PluginInfo> {
        self.plugins()
            .into_iter()
            .filter(PluginInfo::is_instrument)
            .collect()
    }
}

/// Ein Katalog ohne Plugins, etwa wenn es kein `HOME` gibt.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoPlugins;

impl PluginCatalog for NoPlugins {
    fn plugins(&self) -> Vec<PluginInfo> {
        Vec::new()
    }

    fn blocked(&self) -> Vec<(PathBuf, String)> {
        Vec::new()
    }

    fn rescan(&self) -> RefreshReport {
        RefreshReport::default()
    }

    fn unblock(&self, _path: &Path) -> bool {
        false
    }
}

/// Pfad des Caches: `$XDG_CONFIG_HOME/arpeo/plugins.cache`, sonst
/// `~/.config/arpeo/plugins.cache`. Ein relativer oder leerer `xdg` Wert gilt nicht. `None`,
/// wenn beides fehlt.
pub fn cache_path(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let base = match xdg.map(Path::new).filter(|p| p.is_absolute()) {
        Some(dir) => dir.to_path_buf(),
        None => Path::new(home.filter(|h| !h.is_empty())?).join(".config"),
    };
    Some(base.join("arpeo").join("plugins.cache"))
}

/// [`cache_path`] aus der Umgebung des Prozesses.
pub fn default_cache_path() -> Option<PathBuf> {
    cache_path(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// [`PluginCatalog`] über Suchordner, Scanner Prozess und Cache Datei.
pub struct ScannedCatalog {
    search_dirs: Vec<PathBuf>,
    /// Eigene Ordner des Nutzers, nach `search_dirs` durchsucht.
    custom_dirs: Mutex<Vec<PathBuf>>,
    command: ScanCommand,
    timeout: Duration,
    cache_path: Option<PathBuf>,
    /// Der gültige Cache. Nur kurz gesperrt, nie während eines Scans oder beim Schreiben.
    cache: Mutex<ScanCache>,
    /// Hält Suchen nacheinander, damit zwei Suchen nicht dieselben Dateien scannen.
    rescan_turn: Mutex<()>,
    /// Hält das Schreiben der Datei nacheinander, damit ein älterer Stand nie einen neueren
    /// überschreibt.
    save_turn: Mutex<()>,
}

impl ScannedCatalog {
    /// Über `search_dirs` mit dem Scanner `command` und der Frist `timeout` je Datei. Der Cache
    /// wird aus `cache_path` gelesen und nach jeder Änderung dorthin geschrieben, ohne Pfad
    /// bleibt er im Arbeitsspeicher. Eine kaputte Cache Datei ergibt eine Warnung auf stderr und
    /// einen leeren Cache.
    pub fn open(
        search_dirs: Vec<PathBuf>,
        command: ScanCommand,
        timeout: Duration,
        cache_path: Option<PathBuf>,
    ) -> Self {
        let cache = match &cache_path {
            Some(path) => {
                let loaded = ScanCache::load(path);
                if let Some(warning) = loaded.warning {
                    eprintln!("arpeo: {warning}");
                }
                loaded.cache
            }
            None => ScanCache::new(),
        };
        Self {
            search_dirs,
            custom_dirs: Mutex::new(Vec::new()),
            command,
            timeout,
            cache_path,
            cache: Mutex::new(cache),
            rescan_turn: Mutex::new(()),
            save_turn: Mutex::new(()),
        }
    }

    /// Der Katalog des Nutzers: Suchordner aller Formate aus der Umgebung, der Scanner aus
    /// [`ScanCommand::locate`] (neben dem Programm, in der Entwicklung nach
    /// `cargo build -p rustdaw-plugins` in `target/<profil>`, sonst über `PATH`),
    /// [`DEFAULT_TIMEOUT`] und [`default_cache_path`].
    pub fn for_user() -> Self {
        Self::open(
            default_search_paths(),
            ScanCommand::locate(),
            DEFAULT_TIMEOUT,
            default_cache_path(),
        )
    }

    /// Setzt die eigenen Ordner, die die nächste Suche nach den Standardordnern durchsucht.
    /// Relative Pfade und schon bekannte Ordner zählen nicht. Scannt nicht.
    pub fn set_custom_dirs(&self, dirs: &[PathBuf]) {
        *self.custom_dirs.lock().unwrap_or_else(|e| e.into_inner()) = dirs.to_vec();
    }

    /// Alle Ordner der nächsten Suche: die Standardordner, dann die eigenen.
    pub fn search_dirs(&self) -> Vec<PathBuf> {
        let custom = self.custom_dirs.lock().unwrap_or_else(|e| e.into_inner());
        let mut dirs = self.search_dirs.clone();
        for dir in custom.iter() {
            if dir.is_absolute() && !dirs.contains(dir) {
                dirs.push(dir.clone());
            }
        }
        dirs
    }

    /// Die Standardordner, die immer durchsucht werden.
    pub fn default_dirs(&self) -> &[PathBuf] {
        &self.search_dirs
    }

    fn lock(&self) -> MutexGuard<'_, ScanCache> {
        // Eine Panik in einem anderen Thread lässt den Cache gültig zurück, jede Änderung ist
        // ein einzelnes Einfügen oder Entfernen.
        self.cache.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Schreibt den aktuellen Stand. Die Datei wird außerhalb der Cache Sperre geschrieben.
    fn save(&self) {
        let Some(path) = &self.cache_path else {
            return;
        };
        let _turn = self.save_turn.lock().unwrap_or_else(|e| e.into_inner());
        let snapshot = self.lock().clone();
        if let Err(e) = snapshot.save(path) {
            eprintln!(
                "arpeo: Plugin Cache {} nicht geschrieben: {e}",
                path.display()
            );
        }
    }
}

impl PluginCatalog for ScannedCatalog {
    fn plugins(&self) -> Vec<PluginInfo> {
        let mut list = self.lock().plugins();
        list.sort_by(|a, b| {
            a.name
                .to_lowercase()
                .cmp(&b.name.to_lowercase())
                .then_with(|| a.id.cmp(&b.id))
        });
        list
    }

    fn blocked(&self) -> Vec<(PathBuf, String)> {
        self.lock().blocked()
    }

    fn rescan(&self) -> RefreshReport {
        let _turn = self.rescan_turn.lock().unwrap_or_else(|e| e.into_inner());
        let files = find_plugins(&self.search_dirs());
        // Der Scan dauert, deshalb läuft er auf einer Kopie, damit `plugins` solange antwortet.
        // Danach kommen nur die geänderten Einträge in den gültigen Cache, so überlebt ein
        // `unblock` während des Scans.
        let mut work = self.lock().clone();
        let report = refresh(&mut work, &files, |file| {
            run_scan(&self.command, file, self.timeout)
        });
        {
            let mut live = self.lock();
            for path in &report.updated {
                if let Some((stamp, entry)) = work.entry(path) {
                    live.insert(path.clone(), stamp, entry.clone());
                }
            }
            for path in &report.removed {
                live.remove(path);
            }
        }
        for (path, reason) in &report.not_scanned {
            eprintln!("arpeo: Plugin {} nicht gescannt: {reason}", path.display());
        }
        self.save();
        report
    }

    fn unblock(&self, path: &Path) -> bool {
        let changed = self.lock().unblock(path);
        if changed {
            self.save();
        }
        changed
    }
}

// Der falsche Scanner ist ein Shell Skript, und gescannt wird nur unter Linux (ADR 0078).
#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::*;
    use rustdaw_plugins::record::encode_scan;

    fn temp_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("arpeo-catalog-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn info(id: &str, name: &str, features: &[&str]) -> PluginInfo {
        PluginInfo {
            format: PluginFormat::Clap,
            path: PathBuf::new(),
            id: id.into(),
            name: name.into(),
            vendor: String::new(),
            version: String::new(),
            features: features.iter().map(|f| (*f).to_owned()).collect(),
            audio_ports: None,
        }
    }

    /// Ein Plugin Ordner mit `good.clap` (ein Effekt, ein Instrument) und `bad.clap`, dazu ein
    /// falscher Scanner, der bei `bad` abstürzt und sonst die vorbereitete Ausgabe schreibt.
    fn setup(name: &str) -> (PathBuf, ScanCommand) {
        let root = temp_dir(name);
        let plugins = root.join("clap");
        std::fs::create_dir_all(&plugins).unwrap();
        std::fs::write(plugins.join("good.clap"), b"x").unwrap();
        std::fs::write(plugins.join("bad.clap"), b"x").unwrap();
        let out = root.join("scan.txt");
        std::fs::write(
            &out,
            encode_scan(&[
                info("org.z", "zeta Hall", &["audio-effect", "reverb"]),
                info("org.s", "Synth", &["instrument"]),
                info("org.a", "Alpha EQ", &["audio-effect"]),
            ]),
        )
        .unwrap();
        // Der Scanner bekommt `--timeout-ms <ms> --out <ausgabe> <datei>`, also `$4` und `$5`.
        // `slow` im Pfad lässt ihn eine Sekunde warten.
        let script = format!(
            "case \"$5\" in *bad*) kill -SEGV $$ ;; *slow*) sleep 1; cat '{0}' > \"$4\" ;; \
             *) cat '{0}' > \"$4\" ;; esac",
            out.display()
        );
        let command = ScanCommand {
            program: PathBuf::from("/bin/sh"),
            args: vec!["-c".into(), script.into(), "fake-scan".into()],
        };
        (root, command)
    }

    fn catalog(root: &Path, command: ScanCommand) -> ScannedCatalog {
        ScannedCatalog::open(
            vec![root.join("clap")],
            command,
            Duration::from_secs(10),
            Some(root.join("config/plugins.cache")),
        )
    }

    #[test]
    fn custom_dirs_are_searched_after_the_defaults_and_can_be_dropped_again() {
        let (root, command) = setup("custom-dirs");
        let extra = root.join("extra");
        std::fs::create_dir_all(&extra).unwrap();
        std::fs::write(extra.join("more.clap"), b"x").unwrap();
        let cat = catalog(&root, command);
        cat.set_custom_dirs(&[extra.clone(), PathBuf::from("relativ"), root.join("clap")]);
        assert_eq!(cat.search_dirs(), [root.join("clap"), extra.clone()]);
        let report = cat.rescan();
        assert_eq!(report.scanned, 3);
        cat.set_custom_dirs(&[]);
        let report = cat.rescan();
        assert_eq!(report.removed, vec![extra.join("more.clap")]);
    }

    #[test]
    fn cache_path_follows_xdg_config_home() {
        assert_eq!(
            cache_path(Some(OsStr::new("/x")), Some(OsStr::new("/home/u"))),
            Some(PathBuf::from("/x/arpeo/plugins.cache"))
        );
        assert_eq!(
            cache_path(Some(OsStr::new("rel")), Some(OsStr::new("/home/u"))),
            Some(PathBuf::from("/home/u/.config/arpeo/plugins.cache"))
        );
        assert_eq!(cache_path(None, Some(OsStr::new(""))), None);
        assert_eq!(cache_path(None, None), None);
    }

    #[test]
    fn rescan_lists_effects_sorted_and_blocks_the_crash() {
        let (root, command) = setup("rescan");
        let catalog = catalog(&root, command);
        assert!(catalog.plugins().is_empty());
        let report = catalog.rescan();
        assert_eq!(report.scanned, 2);
        let names: Vec<String> = catalog.effects().into_iter().map(|p| p.name).collect();
        assert_eq!(names, ["Alpha EQ", "zeta Hall"]);
        let instruments: Vec<String> = catalog.instruments().into_iter().map(|p| p.id).collect();
        assert_eq!(instruments, ["org.s"]);
        let blocked = catalog.blocked();
        assert_eq!(blocked.len(), 1);
        assert_eq!(blocked[0].0, root.join("clap/bad.clap"));
        assert!(blocked[0].1.contains("Signal 11"), "{}", blocked[0].1);
        assert!(
            catalog
                .plugins()
                .iter()
                .all(|p| p.path == root.join("clap/good.clap"))
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_reopened_catalog_lists_from_the_cache_file_without_scanning() {
        let (root, command) = setup("reopen");
        catalog(&root, command).rescan();
        // Ein Scanner, den es nicht gibt: jeder Scan schlüge fehl und sperrte die Datei.
        let missing = ScanCommand::new("/nirgends/rustdaw-plugin-scan");
        let reopened = catalog(&root, missing);
        assert_eq!(reopened.plugins().len(), 3);
        let report = reopened.rescan();
        assert_eq!((report.scanned, report.from_cache), (0, 2));
        assert_eq!(reopened.blocked().len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn unblock_is_saved_and_the_file_is_scanned_again() {
        let (root, command) = setup("unblock");
        let first = catalog(&root, command.clone());
        first.rescan();
        let bad = root.join("clap/bad.clap");
        assert!(first.unblock(&bad));
        assert!(!first.unblock(&bad));
        let reopened = catalog(&root, command);
        assert!(reopened.blocked().is_empty());
        let report = reopened.rescan();
        assert_eq!(report.scanned, 1);
        assert_eq!(reopened.blocked().len(), 1);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_unblock_during_a_rescan_survives_it() {
        let (root, command) = setup("unblock-race");
        let catalog = std::sync::Arc::new(catalog(&root, command));
        catalog.rescan();
        let bad = root.join("clap/bad.clap");
        assert_eq!(catalog.blocked().len(), 1);
        // Eine neue Datei, deren Scan eine Sekunde dauert.
        std::fs::write(root.join("clap/slow.clap"), b"x").unwrap();
        let scanning = {
            let catalog = std::sync::Arc::clone(&catalog);
            std::thread::spawn(move || catalog.rescan())
        };
        std::thread::sleep(Duration::from_millis(300));
        assert!(catalog.unblock(&bad));
        let report = scanning.join().unwrap();
        assert_eq!(report.scanned, 1);
        assert!(catalog.blocked().is_empty());
        assert_eq!(catalog.plugins().len(), 6);
        let reopened = ScannedCatalog::open(
            vec![root.join("clap")],
            ScanCommand::new("/nirgends"),
            Duration::from_secs(1),
            Some(root.join("config/plugins.cache")),
        );
        assert!(reopened.blocked().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_missing_scanner_blocks_nothing() {
        let (root, _) = setup("missing");
        let catalog = catalog(&root, ScanCommand::new("/nirgends/rustdaw-plugin-scan"));
        let report = catalog.rescan();
        assert_eq!(report.not_scanned.len(), 2);
        assert!(catalog.blocked().is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn no_plugins_is_empty() {
        let none = NoPlugins;
        assert!(none.plugins().is_empty() && none.effects().is_empty());
        assert_eq!(none.rescan(), RefreshReport::default());
        assert!(!none.unblock(Path::new("/x")));
    }
}
