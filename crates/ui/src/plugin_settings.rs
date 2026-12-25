//! Plugin Suche für die Einstellungen: der Port [`PluginPort`] zur app, seine eigenen Typen und
//! der Zustand des Bereichs "Plugins" ohne gpui ([`PluginSettings`]).
//!
//! `ui` kennt die Crate `plugins` nie: die app setzt [`PluginPort`] über ihren Katalog um, so
//! wie sie [`crate::audio_settings::AudioDevices`] über cpal umsetzt. Der Scan blockiert, die
//! app führt ihn deshalb im Hintergrund aus. Die Oberfläche startet ihn mit
//! [`PluginPort::start_scan`] und fragt das Ergebnis mit [`PluginPort::poll`] ab, nie
//! blockierend und nie im Audio Thread.

use std::path::{Path, PathBuf};

/// Format einer Plugin Datei.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryFormat {
    /// CLAP.
    Clap,
    /// LV2.
    Lv2,
    /// VST3.
    Vst3,
}

impl EntryFormat {
    /// Beschriftung in der Liste.
    pub fn label(self) -> &'static str {
        match self {
            Self::Clap => "CLAP",
            Self::Lv2 => "LV2",
            Self::Vst3 => "VST3",
        }
    }
}

/// Hauptkategorie eines Plugins.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// Erzeugt Klang aus Noten.
    Instrument,
    /// Bearbeitet Audio.
    AudioEffect,
    /// Bearbeitet Noten.
    NoteEffect,
    /// Macht aus Audio Noten.
    NoteDetector,
    /// Misst nur.
    Analyzer,
    /// Keine der Hauptkategorien.
    Other,
}

impl EntryKind {
    /// Beschriftung in der Liste.
    pub fn label(self) -> &'static str {
        match self {
            Self::Instrument => "Instrument",
            Self::AudioEffect => "Effekt",
            Self::NoteEffect => "Noten Effekt",
            Self::NoteDetector => "Noten Erkennung",
            Self::Analyzer => "Analyse",
            Self::Other => "Sonstiges",
        }
    }
}

/// Ein gefundenes Plugin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginEntry {
    /// Kennung des Plugins, in seiner Datei eindeutig.
    pub id: String,
    /// Angezeigter Name.
    pub name: String,
    /// Hersteller, leer wenn unbekannt.
    pub vendor: String,
    /// Hauptkategorie.
    pub kind: EntryKind,
    /// Format der Datei.
    pub format: EntryFormat,
    /// Pfad der Plugin Datei.
    pub path: PathBuf,
}

/// Eine gesperrte Plugin Datei: sie ist beim Scan abgestürzt oder hat die Frist überschritten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BlockedEntry {
    /// Pfad der Datei.
    pub path: PathBuf,
    /// Grund der Sperre.
    pub reason: String,
}

/// Ergebnis eines Scans.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ScanReport {
    /// Dateien, die neu oder geändert waren und neu gescannt wurden.
    pub added: usize,
    /// Dateien, die nicht mehr da sind.
    pub removed: usize,
    /// Dateien, die bei diesem Scan gesperrt wurden.
    pub blocked: usize,
    /// Dateien, die nicht gescannt werden konnten (der Scanner startete nicht).
    pub failed: usize,
}

impl ScanReport {
    /// Der Text für die Anzeige, etwa "2 neu, 1 entfernt, 1 gesperrt". Ohne Änderung
    /// "Keine Änderung".
    pub fn text(&self) -> String {
        let mut parts = Vec::new();
        if self.added > 0 {
            parts.push(format!("{} neu", self.added));
        }
        if self.removed > 0 {
            parts.push(format!("{} entfernt", self.removed));
        }
        if self.blocked > 0 {
            parts.push(format!("{} gesperrt", self.blocked));
        }
        if self.failed > 0 {
            parts.push(format!("{} nicht gescannt", self.failed));
        }
        if parts.is_empty() {
            "Keine Änderung".to_owned()
        } else {
            parts.join(", ")
        }
    }
}

/// Die Liste der fremden Plugins für die Einstellungen. Die Methoden nehmen `&self`, die app
/// hält ihren Zustand hinter einer Sperre. Alles außer dem Scan antwortet sofort.
pub trait PluginPort {
    /// Die Standardordner, die immer durchsucht werden (je Format Umgebungsvariable,
    /// Ordner des Nutzers und Systemordner).
    fn default_dirs(&self) -> Vec<PathBuf>;
    /// Alle bekannten Plugins aus dem letzten Scan, nach Name sortiert. Scannt nicht.
    fn plugins(&self) -> Vec<PluginEntry>;
    /// Gesperrte Dateien mit Grund, nach Pfad sortiert.
    fn blocked(&self) -> Vec<BlockedEntry>;
    /// Gibt eine gesperrte Datei frei. `false`, wenn sie nicht gesperrt war.
    fn unblock(&self, path: &Path) -> bool;
    /// Startet einen Scan der Standardordner und der eigenen Ordner `custom` im Hintergrund und
    /// kehrt sofort zurück. Läuft schon einer, passiert nichts.
    fn start_scan(&self, custom: &[PathBuf]);
    /// Das Ergebnis eines fertigen Scans, genau einmal. `None`, solange keiner fertig ist.
    fn poll(&self) -> Option<ScanReport>;
    /// Zählt jede Änderung an [`PluginPort::plugins`]. So merkt die Shell einen fertigen Scan, auch
    /// wenn das Ergebnis an ein Fenster ging.
    fn revision(&self) -> u64 {
        0
    }
}

/// Ohne Anbindung: keine Plugins, der Scan findet nichts.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoPlugins;

impl PluginPort for NoPlugins {
    fn default_dirs(&self) -> Vec<PathBuf> {
        Vec::new()
    }
    fn plugins(&self) -> Vec<PluginEntry> {
        Vec::new()
    }
    fn blocked(&self) -> Vec<BlockedEntry> {
        Vec::new()
    }
    fn unblock(&self, _path: &Path) -> bool {
        false
    }
    fn start_scan(&self, _custom: &[PathBuf]) {}
    fn poll(&self) -> Option<ScanReport> {
        None
    }
}

/// Zustand des Bereichs "Plugins": die Listen, ob gerade gescannt wird und das letzte Ergebnis.
/// Die Ordner Liste selbst liegt in [`crate::settings::Settings`], die Methoden bekommen sie
/// als Argument.
pub struct PluginSettings {
    port: std::rc::Rc<dyn PluginPort>,
    defaults: Vec<PathBuf>,
    plugins: Vec<PluginEntry>,
    blocked: Vec<BlockedEntry>,
    scanning: bool,
    /// Die Ordner haben sich während eines Scans geändert, danach folgt noch einer.
    again: Option<Vec<PathBuf>>,
    last: Option<ScanReport>,
}

impl PluginSettings {
    /// Liest die Listen vom Port. Scannt nicht.
    pub fn new(port: std::rc::Rc<dyn PluginPort>) -> Self {
        let mut state = Self {
            port,
            defaults: Vec::new(),
            plugins: Vec::new(),
            blocked: Vec::new(),
            scanning: false,
            again: None,
            last: None,
        };
        state.defaults = state.port.default_dirs();
        state.reload();
        state
    }

    fn reload(&mut self) {
        self.plugins = self.port.plugins();
        self.blocked = self.port.blocked();
    }

    /// Die Standardordner, nur zum Lesen.
    pub fn defaults(&self) -> &[PathBuf] {
        &self.defaults
    }

    /// Die gefundenen Plugins.
    pub fn plugins(&self) -> &[PluginEntry] {
        &self.plugins
    }

    /// Die gesperrten Dateien.
    pub fn blocked(&self) -> &[BlockedEntry] {
        &self.blocked
    }

    /// Ob ein Scan läuft.
    pub fn scanning(&self) -> bool {
        self.scanning
    }

    /// Startet einen Scan über die Standardordner und `custom`. Läuft schon einer, merkt er sich
    /// die neuen Ordner und scannt danach noch einmal, so geht keine Änderung verloren.
    pub fn rescan(&mut self, custom: &[PathBuf]) {
        if self.scanning {
            self.again = Some(custom.to_vec());
        } else {
            self.scanning = true;
            self.port.start_scan(custom);
        }
    }

    /// Fragt den Port nach einem fertigen Scan und frischt die Listen auf. Gibt zurück, ob sich
    /// etwas für die Anzeige geändert hat.
    pub fn poll(&mut self) -> bool {
        if !self.scanning {
            return false;
        }
        let Some(report) = self.port.poll() else {
            return false;
        };
        self.reload();
        self.scanning = false;
        self.last = Some(report);
        if let Some(custom) = self.again.take() {
            self.rescan(&custom);
        }
        true
    }

    /// Gibt eine gesperrte Datei frei und scannt neu, damit sie gelesen wird. `false`, wenn sie
    /// nicht gesperrt war.
    pub fn unblock(&mut self, path: &Path, custom: &[PathBuf]) -> bool {
        if !self.port.unblock(path) {
            return false;
        }
        self.reload();
        self.rescan(custom);
        true
    }

    /// Eine Zeile über dem Stand: "Scannt …", das letzte Ergebnis oder die Anzahl.
    pub fn status(&self) -> String {
        if self.scanning {
            "Scannt …".to_owned()
        } else if let Some(report) = &self.last {
            format!("Zuletzt: {}", report.text())
        } else {
            format!("{} Plugins bekannt", self.plugins.len())
        }
    }
}

/// Ob `dir` als eigener Plugin Ordner taugt: absolut, nicht schon unter den Standardordnern
/// oder den eigenen.
pub fn can_add_dir(dir: &Path, defaults: &[PathBuf], custom: &[PathBuf]) -> bool {
    dir.is_absolute() && !defaults.iter().chain(custom).any(|d| d == dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::{Cell, RefCell};
    use std::rc::Rc;

    /// Ein Port, der Scans mitzählt und das Ergebnis erst auf Abruf liefert.
    #[derive(Default)]
    struct Fake {
        plugins: RefCell<Vec<PluginEntry>>,
        blocked: RefCell<Vec<BlockedEntry>>,
        scans: RefCell<Vec<Vec<PathBuf>>>,
        done: RefCell<Option<ScanReport>>,
        unblocked: Cell<usize>,
    }

    impl PluginPort for Fake {
        fn default_dirs(&self) -> Vec<PathBuf> {
            vec![PathBuf::from("/usr/lib/clap")]
        }
        fn plugins(&self) -> Vec<PluginEntry> {
            self.plugins.borrow().clone()
        }
        fn blocked(&self) -> Vec<BlockedEntry> {
            self.blocked.borrow().clone()
        }
        fn unblock(&self, path: &Path) -> bool {
            let mut blocked = self.blocked.borrow_mut();
            let before = blocked.len();
            blocked.retain(|b| b.path != path);
            self.unblocked.set(self.unblocked.get() + 1);
            blocked.len() != before
        }
        fn start_scan(&self, custom: &[PathBuf]) {
            self.scans.borrow_mut().push(custom.to_vec());
        }
        fn poll(&self) -> Option<ScanReport> {
            self.done.borrow_mut().take()
        }
    }

    fn entry(name: &str) -> PluginEntry {
        PluginEntry {
            id: name.into(),
            name: name.into(),
            vendor: "V".into(),
            kind: EntryKind::AudioEffect,
            format: EntryFormat::Clap,
            path: PathBuf::from(format!("/p/{name}.clap")),
        }
    }

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn opening_reads_the_lists_without_scanning() {
        let fake = Rc::new(Fake::default());
        fake.plugins.borrow_mut().push(entry("EQ"));
        let state = PluginSettings::new(fake.clone());
        assert_eq!(state.plugins().len(), 1);
        assert_eq!(state.defaults(), [p("/usr/lib/clap")]);
        assert!(!state.scanning());
        assert!(fake.scans.borrow().is_empty());
        assert_eq!(state.status(), "1 Plugins bekannt");
    }

    #[test]
    fn a_scan_runs_until_the_port_reports_and_then_refreshes_the_lists() {
        let fake = Rc::new(Fake::default());
        let mut state = PluginSettings::new(fake.clone());
        state.rescan(&[p("/opt/a")]);
        assert!(state.scanning());
        assert_eq!(state.status(), "Scannt …");
        assert_eq!(*fake.scans.borrow(), [vec![p("/opt/a")]]);
        assert!(!state.poll());
        fake.plugins.borrow_mut().push(entry("Hall"));
        *fake.done.borrow_mut() = Some(ScanReport {
            added: 1,
            removed: 2,
            blocked: 1,
            failed: 0,
        });
        assert!(state.poll());
        assert!(!state.scanning());
        assert_eq!(state.plugins().len(), 1);
        assert_eq!(state.status(), "Zuletzt: 1 neu, 2 entfernt, 1 gesperrt");
        assert!(!state.poll());
    }

    #[test]
    fn a_change_during_a_scan_triggers_one_more_scan_with_the_latest_folders() {
        let fake = Rc::new(Fake::default());
        let mut state = PluginSettings::new(fake.clone());
        state.rescan(&[p("/a")]);
        state.rescan(&[p("/a"), p("/b")]);
        state.rescan(&[p("/a"), p("/b"), p("/c")]);
        assert_eq!(fake.scans.borrow().len(), 1);
        *fake.done.borrow_mut() = Some(ScanReport::default());
        assert!(state.poll());
        assert!(state.scanning());
        assert_eq!(fake.scans.borrow().len(), 2);
        assert_eq!(fake.scans.borrow()[1], [p("/a"), p("/b"), p("/c")]);
        *fake.done.borrow_mut() = Some(ScanReport::default());
        state.poll();
        assert!(!state.scanning());
        assert_eq!(fake.scans.borrow().len(), 2);
    }

    #[test]
    fn unblocking_frees_the_file_and_rescans() {
        let fake = Rc::new(Fake::default());
        fake.blocked.borrow_mut().push(BlockedEntry {
            path: p("/p/bad.clap"),
            reason: "Absturz".into(),
        });
        let mut state = PluginSettings::new(fake.clone());
        assert_eq!(state.blocked().len(), 1);
        assert!(!state.unblock(&p("/p/other.clap"), &[]));
        assert!(!state.scanning());
        assert!(state.unblock(&p("/p/bad.clap"), &[p("/x")]));
        assert!(state.blocked().is_empty());
        assert!(state.scanning());
        assert_eq!(*fake.scans.borrow(), [vec![p("/x")]]);
    }

    #[test]
    fn report_texts_name_only_what_happened() {
        assert_eq!(ScanReport::default().text(), "Keine Änderung");
        let r = ScanReport {
            added: 3,
            ..ScanReport::default()
        };
        assert_eq!(r.text(), "3 neu");
        let r = ScanReport {
            failed: 2,
            ..ScanReport::default()
        };
        assert_eq!(r.text(), "2 nicht gescannt");
    }

    #[cfg(unix)]
    #[test]
    fn only_new_absolute_folders_can_be_added() {
        let defaults = [p("/usr/lib/clap")];
        let custom = [p("/opt/a")];
        assert!(can_add_dir(&p("/opt/b"), &defaults, &custom));
        assert!(!can_add_dir(&p("/opt/a"), &defaults, &custom));
        assert!(!can_add_dir(&p("/usr/lib/clap"), &defaults, &custom));
        assert!(!can_add_dir(&p("relativ"), &defaults, &custom));
    }

    #[test]
    fn no_plugins_is_empty_and_never_reports() {
        let mut state = PluginSettings::new(Rc::new(NoPlugins));
        state.rescan(&[]);
        assert!(!state.poll());
        assert!(state.plugins().is_empty());
    }
}
