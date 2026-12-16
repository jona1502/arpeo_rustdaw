//! Gemerkte Einstellungen der Oberfläche in `$XDG_CONFIG_HOME/rustdaw/ui.conf`.
//!
//! Eine einfache Schlüssel=Wert Datei nur mit `std`, wie `audio.conf` (siehe [`crate::audio_conf`]):
//! bisher nur `bpm_answer` (`detect`, `skip` oder leer für "immer fragen"). Eine kaputte Datei
//! ergibt die Voreinstellung und eine Warnung, nie einen Fehler.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Die gemerkte Antwort in der Datei. Die Oberfläche kennt dafür `BpmAnswer`, das Modul ist ohne
/// Feature `gui` baubar und testbar, deshalb steht hier ein eigener Typ.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Answer {
    /// `detect`: immer erkennen.
    Detect,
    /// `skip`: nie erkennen.
    Skip,
}

/// Die gemerkten Einstellungen. Leer heißt Standard.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct UiConf {
    /// Antwort auf "BPM automatisch erkennen?", `None` heißt immer fragen.
    pub bpm_answer: Option<Answer>,
}

/// Eine gelesene Konfiguration samt Warnungen über unbrauchbare Zeilen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Loaded {
    /// Was sich lesen ließ.
    pub conf: UiConf,
    /// Eine Warnung je unbrauchbare Zeile oder für die ganze Datei.
    pub warnings: Vec<String>,
}

/// Liest den Inhalt einer Datei. Unbekannte Schlüssel und Kommentare (`#`) werden übergangen,
/// unbrauchbare Zeilen ergeben eine Warnung. Der letzte von mehreren gleichen Schlüsseln gilt.
pub fn parse(text: &str) -> Loaded {
    let _ = text;
    todo!("implemented in next commit")
}

/// Der Inhalt der Datei für `conf`.
pub fn render(conf: &UiConf) -> String {
    let _ = conf;
    todo!("implemented in next commit")
}

/// Pfad der Datei: `$XDG_CONFIG_HOME/rustdaw/ui.conf`, sonst `~/.config/rustdaw/ui.conf`.
/// Ein relativer oder leerer `xdg` Wert gilt nicht. `None`, wenn beides fehlt.
pub fn conf_path(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let _ = (xdg, home);
    todo!("implemented in next commit")
}

/// [`conf_path`] aus der Umgebung des Prozesses.
pub fn default_path() -> Option<PathBuf> {
    conf_path(
        std::env::var_os("XDG_CONFIG_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )
}

/// Liest die Datei. Fehlt sie, ist das die Voreinstellung ohne Warnung.
pub fn load(path: &Path) -> Loaded {
    let _ = path;
    todo!("implemented in next commit")
}

/// Schreibt die Datei über eine Nebendatei und `rename` und legt den Ordner an.
pub fn save(path: &Path, conf: &UiConf) -> std::io::Result<()> {
    let _ = (path, conf);
    todo!("implemented in next commit")
}

/// [`Preferences`] über einer Datei, nur mit Feature `gui`.
#[cfg(feature = "gui")]
mod file_prefs {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use rustdaw_ui::bpm_ask::{BpmAnswer, Preferences};

    use super::{Answer, UiConf, load, save};

    /// [`Preferences`] über einer Datei. Ohne Pfad (kein `HOME`) bleibt alles im Arbeitsspeicher.
    pub struct FilePreferences {
        path: Option<PathBuf>,
        conf: RefCell<UiConf>,
    }

    impl FilePreferences {
        /// Liest `path` (falls vorhanden) und meldet Warnungen auf stderr.
        pub fn open(path: Option<PathBuf>) -> Self {
            let _ = (&path, load);
            todo!("implemented in next commit")
        }
    }

    impl Preferences for FilePreferences {
        fn bpm_answer(&self) -> Option<BpmAnswer> {
            self.conf.borrow().bpm_answer.map(|a| match a {
                Answer::Detect => BpmAnswer::Detect,
                Answer::Skip => BpmAnswer::Skip,
            })
        }

        fn set_bpm_answer(&self, answer: Option<BpmAnswer>) {
            let _ = (answer, &self.path, save);
            todo!("implemented in next commit")
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::ui_conf::tests::TempDir;

        #[test]
        #[ignore = "implemented in next commit"]
        fn file_preferences_persist_across_a_restart() {
            let dir = TempDir::new("prefs");
            let path = dir.0.join("ui.conf");
            let prefs = FilePreferences::open(Some(path.clone()));
            assert_eq!(prefs.bpm_answer(), None);
            prefs.set_bpm_answer(Some(BpmAnswer::Detect));
            let again = FilePreferences::open(Some(path.clone()));
            assert_eq!(again.bpm_answer(), Some(BpmAnswer::Detect));
            again.set_bpm_answer(None);
            assert_eq!(FilePreferences::open(Some(path)).bpm_answer(), None);
        }

        #[test]
        #[ignore = "implemented in next commit"]
        fn file_preferences_without_a_path_stay_in_memory() {
            let prefs = FilePreferences::open(None);
            prefs.set_bpm_answer(Some(BpmAnswer::Skip));
            assert_eq!(prefs.bpm_answer(), Some(BpmAnswer::Skip));
        }
    }
}

#[cfg(feature = "gui")]
pub use file_prefs::FilePreferences;

#[cfg(test)]
mod tests {
    use super::*;

    /// Temporärer Ordner, der beim Verwerfen gelöscht wird.
    pub(crate) struct TempDir(pub(crate) PathBuf);

    impl TempDir {
        pub(crate) fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rustdaw-ui-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn conf(answer: Option<Answer>) -> UiConf {
        UiConf { bpm_answer: answer }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn render_then_parse_gives_every_answer_back() {
        for answer in [None, Some(Answer::Detect), Some(Answer::Skip)] {
            let loaded = parse(&render(&conf(answer)));
            assert_eq!(loaded.conf, conf(answer));
            assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn comments_blank_lines_unknown_keys_and_crlf_are_fine() {
        let loaded = parse("# Kommentar\n\nfarbe=rot\r\nbpm_answer = detect \r\n");
        assert_eq!(loaded.conf.bpm_answer, Some(Answer::Detect));
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bad_lines_and_values_warn_and_ask_again() {
        let loaded = parse("kaputt ohne gleichheitszeichen\nbpm_answer=vielleicht\n");
        assert_eq!(loaded.conf.bpm_answer, None);
        assert_eq!(loaded.warnings.len(), 2, "{:?}", loaded.warnings);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_last_of_equal_keys_wins_and_empty_means_ask() {
        let loaded = parse("bpm_answer=skip\nbpm_answer=detect\n");
        assert_eq!(loaded.conf.bpm_answer, Some(Answer::Detect));
        let loaded = parse("bpm_answer=skip\nbpm_answer=\n");
        assert_eq!(loaded.conf.bpm_answer, None);
        assert!(loaded.warnings.is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn path_prefers_an_absolute_xdg_dir_then_home() {
        let p = conf_path(Some(OsStr::new("/x/cfg")), Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/x/cfg/rustdaw/ui.conf")));
        let p = conf_path(None, Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/home/u/.config/rustdaw/ui.conf")));
        let p = conf_path(Some(OsStr::new("rel")), Some(OsStr::new("/home/u")));
        assert_eq!(p, Some(PathBuf::from("/home/u/.config/rustdaw/ui.conf")));
        assert_eq!(conf_path(None, None), None);
        assert_eq!(conf_path(None, Some(OsStr::new(""))), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_missing_file_is_the_default_without_warning() {
        let dir = TempDir::new("missing");
        let loaded = load(&dir.0.join("nope").join("ui.conf"));
        assert_eq!(loaded, Loaded::default());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn save_creates_the_folder_and_load_reads_it_back() {
        let dir = TempDir::new("save");
        let path = dir.0.join("rustdaw").join("ui.conf");
        save(&path, &conf(Some(Answer::Skip))).unwrap();
        assert_eq!(load(&path).conf, conf(Some(Answer::Skip)));
        assert!(
            !path.with_extension("conf.tmp").exists(),
            "keine Nebendatei"
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn an_unreadable_file_gives_the_default_with_a_warning() {
        let dir = TempDir::new("unreadable");
        // Ein Ordner statt einer Datei lässt sich nicht lesen.
        let loaded = load(&dir.0);
        assert_eq!(loaded.conf, UiConf::default());
        assert_eq!(loaded.warnings.len(), 1);
    }
}
