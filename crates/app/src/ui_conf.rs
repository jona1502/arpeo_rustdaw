//! Gemerkte Einstellungen der Oberfläche in `$XDG_CONFIG_HOME/rustdaw/ui.conf`.
//!
//! Eine einfache Schlüssel=Wert Datei nur mit `std`, wie `audio.conf` (siehe [`crate::audio_conf`]):
//! `bpm_answer` (`detect`, `skip` oder leer für "immer fragen") und `favorite=<Pfad>`, eine Zeile
//! je Favorit des Browsers in ihrer Reihenfolge. Pfade mit Zeilenumbruch, relative und solche mit
//! Leerraum am Rand lassen sich in einer Zeile nicht sicher ablegen und werden nicht geschrieben.
//! Eine kaputte Datei ergibt die Voreinstellung und eine Warnung, nie einen Fehler.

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
    /// Favoriten des Browsers (`favorite=<Pfad>`, eine Zeile je Eintrag), in ihrer Reihenfolge.
    pub favorites: Vec<PathBuf>,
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
    let mut loaded = Loaded::default();
    for (number, raw) in text.lines().enumerate() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            loaded.warnings.push(format!(
                "ui.conf Zeile {}: kein Schlüssel=Wert, übergangen",
                number + 1
            ));
            continue;
        };
        let (key, value) = (key.trim(), value.trim());
        match key {
            "bpm_answer" => {}
            "favorite" => {
                parse_favorite(&mut loaded, number, value);
                continue;
            }
            // Schlüssel späterer Versionen sind kein Fehler.
            _ => continue,
        }
        match value {
            "" => loaded.conf.bpm_answer = None,
            "detect" => loaded.conf.bpm_answer = Some(Answer::Detect),
            "skip" => loaded.conf.bpm_answer = Some(Answer::Skip),
            _ => loaded.warnings.push(format!(
                "ui.conf Zeile {}: \"bpm_answer\" ist detect, skip oder leer, übergangen",
                number + 1
            )),
        }
    }
    loaded
}

/// Nimmt einen Favoriten auf: leer wird übergangen, ein relativer Pfad ergibt eine Warnung,
/// Doppelte fallen weg.
fn parse_favorite(loaded: &mut Loaded, number: usize, value: &str) {
    if value.is_empty() {
        return;
    }
    let path = PathBuf::from(value);
    if !path.is_absolute() {
        loaded.warnings.push(format!(
            "ui.conf Zeile {}: \"favorite\" braucht einen absoluten Pfad, übergangen",
            number + 1
        ));
    } else if !loaded.conf.favorites.contains(&path) {
        loaded.conf.favorites.push(path);
    }
}

/// Ob sich der Pfad als eine Zeile `favorite=<Pfad>` ablegen und unverändert wieder lesen lässt.
fn storable(path: &Path) -> Option<&str> {
    let text = path.to_str()?;
    (path.is_absolute() && !text.contains(['\n', '\r']) && text.trim() == text).then_some(text)
}

/// Der Inhalt der Datei für `conf`.
pub fn render(conf: &UiConf) -> String {
    let value = match conf.bpm_answer {
        None => "",
        Some(Answer::Detect) => "detect",
        Some(Answer::Skip) => "skip",
    };
    let mut text = format!("# rustdaw Oberfläche, leer heißt Standard\nbpm_answer={value}\n");
    for text_path in conf.favorites.iter().filter_map(|p| storable(p)) {
        text.push_str("favorite=");
        text.push_str(text_path);
        text.push('\n');
    }
    text
}

/// Pfad der Datei: `$XDG_CONFIG_HOME/rustdaw/ui.conf`, sonst `~/.config/rustdaw/ui.conf`.
/// Ein relativer oder leerer `xdg` Wert gilt nicht. `None`, wenn beides fehlt.
pub fn conf_path(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let base = match xdg.map(Path::new).filter(|p| p.is_absolute()) {
        Some(dir) => dir.to_path_buf(),
        None => Path::new(home.filter(|h| !h.is_empty())?).join(".config"),
    };
    Some(base.join("rustdaw").join("ui.conf"))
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
    match std::fs::read_to_string(path) {
        Ok(text) => parse(&text),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Loaded::default(),
        Err(err) => Loaded {
            conf: UiConf::default(),
            warnings: vec![format!("ui.conf ({}) nicht lesbar: {err}", path.display())],
        },
    }
}

/// Schreibt die Datei über eine Nebendatei und `rename` und legt den Ordner an.
pub fn save(path: &Path, conf: &UiConf) -> std::io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".tmp");
    let tmp = PathBuf::from(tmp);
    std::fs::write(&tmp, render(conf))?;
    std::fs::rename(&tmp, path).inspect_err(|_| {
        let _ = std::fs::remove_file(&tmp);
    })
}

/// [`Preferences`] über einer Datei, nur mit Feature `gui`.
#[cfg(feature = "gui")]
mod file_prefs {
    use std::cell::RefCell;
    use std::path::PathBuf;

    use rustdaw_ui::bpm_ask::BpmAnswer;
    use rustdaw_ui::prefs::Preferences;

    use super::{Answer, UiConf, load, save};

    /// [`Preferences`] über einer Datei. Ohne Pfad (kein `HOME`) bleibt alles im Arbeitsspeicher.
    pub struct FilePreferences {
        path: Option<PathBuf>,
        conf: RefCell<UiConf>,
    }

    impl FilePreferences {
        /// Liest `path` (falls vorhanden) und meldet Warnungen auf stderr.
        pub fn open(path: Option<PathBuf>) -> Self {
            let loaded = path.as_deref().map(load).unwrap_or_default();
            for warning in &loaded.warnings {
                eprintln!("rustdaw: {warning}");
            }
            Self {
                path,
                conf: RefCell::new(loaded.conf),
            }
        }
    }

    impl FilePreferences {
        /// Ändert eine Kopie der ganzen Konfiguration und schreibt sie, so verliert ein Schreiber
        /// nie die Werte des anderen. Ein Schreibfehler ist kein Grund, die Arbeit zu stören: der
        /// Wert gilt bis zum Ende der Sitzung, die Meldung steht auf stderr.
        fn update(&self, change: impl FnOnce(&mut UiConf)) {
            let mut conf = self.conf.borrow().clone();
            change(&mut conf);
            if let Some(path) = &self.path
                && let Err(err) = save(path, &conf)
            {
                eprintln!(
                    "rustdaw: ui.conf ({}) nicht schreibbar: {err}",
                    path.display()
                );
            }
            *self.conf.borrow_mut() = conf;
        }
    }

    impl Preferences for FilePreferences {
        fn bpm_answer(&self) -> Option<BpmAnswer> {
            self.conf.borrow().bpm_answer.map(|a| match a {
                Answer::Detect => BpmAnswer::Detect,
                Answer::Skip => BpmAnswer::Skip,
            })
        }

        fn favorites(&self) -> Vec<PathBuf> {
            self.conf.borrow().favorites.clone()
        }

        fn set_favorites(&self, favorites: &[PathBuf]) {
            self.update(|conf| conf.favorites = favorites.to_vec());
        }

        fn set_bpm_answer(&self, answer: Option<BpmAnswer>) {
            self.update(|conf| {
                conf.bpm_answer = answer.map(|a| match a {
                    BpmAnswer::Detect => Answer::Detect,
                    BpmAnswer::Skip => Answer::Skip,
                });
            });
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use crate::ui_conf::tests::TempDir;

        #[test]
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
        fn favorites_and_the_answer_survive_each_others_writes() {
            let dir = TempDir::new("prefs-both");
            let path = dir.0.join("ui.conf");
            let prefs = FilePreferences::open(Some(path.clone()));
            prefs.set_favorites(&[PathBuf::from("/data/s"), PathBuf::from("/data/a")]);
            prefs.set_bpm_answer(Some(BpmAnswer::Detect));
            let again = FilePreferences::open(Some(path.clone()));
            assert_eq!(again.bpm_answer(), Some(BpmAnswer::Detect));
            assert_eq!(
                again.favorites(),
                [PathBuf::from("/data/s"), PathBuf::from("/data/a")]
            );
            again.set_favorites(&[]);
            let last = FilePreferences::open(Some(path));
            assert_eq!(last.bpm_answer(), Some(BpmAnswer::Detect));
            assert!(last.favorites().is_empty());
        }

        #[test]
        fn favorites_without_a_path_stay_in_memory() {
            let prefs = FilePreferences::open(None);
            prefs.set_favorites(&[PathBuf::from("/x")]);
            assert_eq!(prefs.favorites(), [PathBuf::from("/x")]);
        }

        #[test]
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
        UiConf {
            bpm_answer: answer,
            favorites: Vec::new(),
        }
    }

    #[test]
    fn render_then_parse_gives_every_answer_back() {
        for answer in [None, Some(Answer::Detect), Some(Answer::Skip)] {
            let loaded = parse(&render(&conf(answer)));
            assert_eq!(loaded.conf, conf(answer));
            assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
        }
    }

    #[test]
    fn comments_blank_lines_unknown_keys_and_crlf_are_fine() {
        let loaded = parse("# Kommentar\n\nfarbe=rot\r\nbpm_answer = detect \r\n");
        assert_eq!(loaded.conf.bpm_answer, Some(Answer::Detect));
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    }

    #[test]
    fn bad_lines_and_values_warn_and_ask_again() {
        let loaded = parse("kaputt ohne gleichheitszeichen\nbpm_answer=vielleicht\n");
        assert_eq!(loaded.conf.bpm_answer, None);
        assert_eq!(loaded.warnings.len(), 2, "{:?}", loaded.warnings);
    }

    #[test]
    fn the_last_of_equal_keys_wins_and_empty_means_ask() {
        let loaded = parse("bpm_answer=skip\nbpm_answer=detect\n");
        assert_eq!(loaded.conf.bpm_answer, Some(Answer::Detect));
        let loaded = parse("bpm_answer=skip\nbpm_answer=\n");
        assert_eq!(loaded.conf.bpm_answer, None);
        assert!(loaded.warnings.is_empty());
    }

    fn favs(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(PathBuf::from).collect()
    }

    #[test]
    fn favorites_round_trip_in_order_next_to_the_answer() {
        let original = UiConf {
            bpm_answer: Some(Answer::Skip),
            favorites: favs(&["/data/Mein Ordner", "/a=b/c", "/home/u/Müll #1"]),
        };
        let loaded = parse(&render(&original));
        assert_eq!(loaded.conf, original);
        assert!(loaded.warnings.is_empty(), "{:?}", loaded.warnings);
    }

    #[test]
    fn paths_that_a_line_cannot_hold_are_not_written() {
        let conf = UiConf {
            bpm_answer: None,
            favorites: favs(&["/ok", "/zwei\nzeilen", "/cr\rhier", "relativ"]),
        };
        let text = render(&conf);
        assert_eq!(text.matches("favorite=").count(), 1, "{text}");
        assert_eq!(parse(&text).conf.favorites, favs(&["/ok"]));
    }

    #[test]
    fn favorites_ignore_empty_relative_and_duplicate_lines() {
        let loaded = parse("favorite=/a\nfavorite=\nfavorite=rel\nfavorite=/b\nfavorite=/a\n");
        assert_eq!(loaded.conf.favorites, favs(&["/a", "/b"]));
        assert_eq!(loaded.warnings.len(), 1, "{:?}", loaded.warnings);
    }

    #[test]
    fn an_old_file_without_favorites_still_loads() {
        let loaded = parse("bpm_answer=detect\n");
        assert_eq!(loaded.conf.bpm_answer, Some(Answer::Detect));
        assert!(loaded.conf.favorites.is_empty());
    }

    #[test]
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
    fn a_missing_file_is_the_default_without_warning() {
        let dir = TempDir::new("missing");
        let loaded = load(&dir.0.join("nope").join("ui.conf"));
        assert_eq!(loaded, Loaded::default());
    }

    #[test]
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
    fn an_unreadable_file_gives_the_default_with_a_warning() {
        let dir = TempDir::new("unreadable");
        // Ein Ordner statt einer Datei lässt sich nicht lesen.
        let loaded = load(&dir.0);
        assert_eq!(loaded.conf, UiConf::default());
        assert_eq!(loaded.warnings.len(), 1);
    }
}
