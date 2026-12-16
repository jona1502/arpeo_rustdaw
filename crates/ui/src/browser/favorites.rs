//! Favoriten des Browsers ohne gpui: Liste pflegen, Orte zusammensetzen, fehlende Ordner erkennen.
//!
//! Favoriten sind Ordner, die der Nutzer auf den Browser zieht oder im Baum per Rechtsklick
//! vormerkt. Sie bleiben über `Preferences` erhalten (siehe ADR 0015, Nachtrag). Hier steht nur
//! die Logik, das Dateisystem wird nur über eine übergebene Funktion befragt.

use std::path::{Path, PathBuf};

use super::tree::RowKind;

/// Ergebnis von [`add`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddResult {
    /// Neu in die Liste aufgenommen.
    Added,
    /// Stand schon als Favorit oder Standard Ort da.
    Duplicate,
    /// Pfad nicht speicherbar: nicht absolut, nicht UTF-8 oder mit Zeilenumbruch.
    Invalid,
}

/// Was der Rechtsklick auf eine Zeile anbietet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FavAction {
    /// „Zu Favoriten hinzufügen“.
    Add,
    /// „Aus Favoriten entfernen“.
    Remove,
}

impl FavAction {
    /// Text des Menüeintrags.
    pub fn label(self) -> &'static str {
        match self {
            FavAction::Add => "Zu Favoriten hinzufügen",
            FavAction::Remove => "Aus Favoriten entfernen",
        }
    }
}

/// Ob der Pfad als Favorit taugt und sich in `ui.conf` zeilenweise speichern lässt: absolut,
/// UTF-8, ohne Zeilenumbruch und ohne Leerraum am Rand.
pub fn is_valid(_path: &Path) -> bool {
    true
}

/// Hängt `path` an die Liste, wenn er gültig ist und weder dort noch unter `defaults` steht.
pub fn add(_list: &mut Vec<PathBuf>, _defaults: &[PathBuf], _path: &Path) -> AddResult {
    AddResult::Invalid
}

/// Entfernt `path` aus der Liste, `true` wenn er drin stand.
pub fn remove(_list: &mut Vec<PathBuf>, _path: &Path) -> bool {
    false
}

/// Bereinigt eine gelesene Liste: Ungültige und Doppelte fallen weg, die Reihenfolge bleibt.
pub fn sanitize(_raw: Vec<PathBuf>) -> Vec<PathBuf> {
    Vec::new()
}

/// Die Wurzeln des Baums: erst die Standard Orte, dann die Favoriten ohne die, die schon Standard sind.
pub fn places(_defaults: &[PathBuf], _favorites: &[PathBuf]) -> Vec<PathBuf> {
    Vec::new()
}

/// Die Favoriten, die laut `exists` nicht (mehr) da sind.
pub fn missing(_favorites: &[PathBuf], _exists: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    vec![PathBuf::new()]
}

/// Anzeigename eines Orts: bei einem fehlenden Ordner mit dem Zusatz „(fehlt)“.
pub fn place_label(_name: &str, _missing: bool) -> String {
    String::new()
}

/// Was der Rechtsklick auf eine Baumzeile anbietet, `None` heißt: kein Menü.
///
/// Ein Favorit bietet „entfernen“, ein Standard Ort (Home, Musik) nichts, jeder andere Ordner
/// „hinzufügen“, sofern er nicht schon Favorit oder Standard Ort ist. Dateien und Hinweise nichts.
pub fn action_for(
    _kind: RowKind,
    _path: &Path,
    _defaults: &[PathBuf],
    _favorites: &[PathBuf],
) -> Option<FavAction> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn paths(list: &[&str]) -> Vec<PathBuf> {
        list.iter().map(|s| p(s)).collect()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn only_absolute_single_line_utf8_paths_are_valid() {
        assert!(is_valid(Path::new("/home/u/Samples")));
        assert!(is_valid(Path::new("/home/u/Mein Ordner")));
        assert!(!is_valid(Path::new("relativ/pfad")));
        assert!(!is_valid(Path::new("")));
        assert!(!is_valid(Path::new("/a\nb")));
        assert!(!is_valid(Path::new("/a\rb")));
        assert!(!is_valid(Path::new("/a ")));
        assert!(!is_valid(Path::new(" /a")));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn add_appends_once_and_skips_defaults() {
        let defaults = paths(&["/home/u", "/home/u/Musik"]);
        let mut list = Vec::new();
        assert_eq!(add(&mut list, &defaults, &p("/data/s")), AddResult::Added);
        assert_eq!(
            add(&mut list, &defaults, &p("/data/s")),
            AddResult::Duplicate
        );
        assert_eq!(
            add(&mut list, &defaults, &p("/home/u/Musik")),
            AddResult::Duplicate
        );
        assert_eq!(add(&mut list, &defaults, &p("/data/a")), AddResult::Added);
        assert_eq!(list, paths(&["/data/s", "/data/a"]));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn add_rejects_unsavable_paths() {
        let mut list = Vec::new();
        assert_eq!(add(&mut list, &[], &p("rel")), AddResult::Invalid);
        assert_eq!(add(&mut list, &[], &p("/a\nb")), AddResult::Invalid);
        assert!(list.is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn remove_drops_only_the_named_entry() {
        let mut list = paths(&["/a", "/b", "/c"]);
        assert!(remove(&mut list, &p("/b")));
        assert!(!remove(&mut list, &p("/b")));
        assert_eq!(list, paths(&["/a", "/c"]));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn sanitize_drops_invalid_and_duplicates_in_order() {
        let raw = paths(&["/b", "rel", "/a", "/b", "/x\ny"]);
        assert_eq!(sanitize(raw), paths(&["/b", "/a"]));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn places_put_defaults_first_and_hide_favorites_that_are_defaults() {
        let defaults = paths(&["/home/u", "/home/u/Musik"]);
        let favs = paths(&["/data/s", "/home/u/Musik", "/data/a"]);
        assert_eq!(
            places(&defaults, &favs),
            paths(&["/home/u", "/home/u/Musik", "/data/s", "/data/a"])
        );
        assert_eq!(places(&[], &[]), Vec::<PathBuf>::new());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn missing_asks_the_injected_exists_function() {
        let favs = paths(&["/da", "/weg", "/auch/weg"]);
        let gone = missing(&favs, |path| path == Path::new("/da"));
        assert_eq!(gone, paths(&["/weg", "/auch/weg"]));
        assert!(missing(&favs, |_| true).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_missing_place_is_labelled() {
        assert_eq!(place_label("Samples", false), "Samples");
        assert_eq!(place_label("Samples", true), "Samples (fehlt)");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_menu_offers_add_for_folders_and_remove_for_favorites_only() {
        let defaults = paths(&["/home/u", "/home/u/Musik"]);
        let favs = paths(&["/data/s"]);
        let act = |kind, path: &str| action_for(kind, Path::new(path), &defaults, &favs);
        // Favorit: entfernen.
        assert_eq!(act(RowKind::Place, "/data/s"), Some(FavAction::Remove));
        // Home und Musik: nichts.
        assert_eq!(act(RowKind::Place, "/home/u"), None);
        assert_eq!(act(RowKind::Place, "/home/u/Musik"), None);
        // Beliebiger Ordner im Baum: hinzufügen, außer er ist schon Favorit.
        assert_eq!(act(RowKind::Dir, "/home/u/Kit"), Some(FavAction::Add));
        assert_eq!(act(RowKind::Dir, "/data/s"), None);
        // Dateien und Hinweise: kein Menü.
        assert_eq!(act(RowKind::File, "/home/u/a.wav"), None);
        assert_eq!(act(RowKind::Unreadable, "/home/u"), None);
        assert_eq!(act(RowKind::More(3), "/home/u"), None);
    }

    #[test]
    fn the_menu_labels_name_the_action() {
        assert_eq!(FavAction::Add.label(), "Zu Favoriten hinzufügen");
        assert_eq!(FavAction::Remove.label(), "Aus Favoriten entfernen");
    }
}
