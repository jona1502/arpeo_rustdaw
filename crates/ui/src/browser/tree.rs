//! Ordnerbaum des Browsers ohne gpui: Orte, Auf und Zuklappen, Sortierung und Eintragsgrenze.
//!
//! Ordner werden erst beim Aufklappen gelesen, auf dem UI Thread. Gezeigt werden nur Ordner und
//! Audio Dateien, versteckte Einträge (Punkt am Namensanfang) bleiben weg.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// Höchstzahl der Einträge, die ein aufgeklappter Ordner zeigt.
pub const MAX_ENTRIES: usize = 500;

/// Art eines Eintrags im Baum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// Ein Ordner.
    Dir,
    /// Eine Audio Datei.
    Audio,
}

/// Ein Ordner oder eine Audio Datei in einem Ordner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Voller Pfad.
    pub path: PathBuf,
    /// Anzeigename, nur der Dateiname.
    pub name: String,
    /// Ordner oder Audio Datei.
    pub kind: EntryKind,
}

/// Inhalt eines gelesenen Ordners.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Listing {
    /// Sortierte Einträge, höchstens [`MAX_ENTRIES`], und die Zahl der weggelassenen.
    Entries {
        /// Ordner zuerst, dann Dateien, ohne Rücksicht auf Groß und Kleinschreibung.
        entries: Vec<Entry>,
        /// Wie viele Einträge über der Grenze lagen.
        more: usize,
    },
    /// Der Ordner ließ sich nicht lesen.
    Unreadable,
}

/// Art einer Zeile in der flachen Darstellung des Baums.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowKind {
    /// Wurzel: ein Ort.
    Place,
    /// Ordner.
    Dir,
    /// Audio Datei.
    File,
    /// Hinweis „nicht lesbar“.
    Unreadable,
    /// Hinweis „… N weitere“.
    More(usize),
}

/// Eine Zeile des Baums, so wie die Ansicht sie zeichnet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// Pfad des Eintrags, bei Hinweisen der des Ordners.
    pub path: PathBuf,
    /// Anzeigename.
    pub name: String,
    /// Einrückung, 0 bei Orten.
    pub depth: usize,
    /// Art der Zeile.
    pub kind: RowKind,
    /// Ob ein Ordner oder Ort aufgeklappt ist.
    pub expanded: bool,
}

/// Sortiert Ordner vor Dateien, innerhalb davon nach Name ohne Rücksicht auf Groß und Kleinschreibung.
pub fn sort_entries(_entries: &mut [Entry]) {
    unimplemented!("next commit")
}

/// Liest einen Ordner: Audio Dateien und Ordner, ohne versteckte, sortiert, auf [`MAX_ENTRIES`] begrenzt.
pub fn read_listing(_dir: &Path) -> Listing {
    unimplemented!("next commit")
}

/// Die Orte, die der Browser von Anfang an zeigt: Home und, falls vorhanden, der Musikordner.
///
/// `xdg_music` ist der Wert von `XDG_MUSIC_DIR`, ein führendes `$HOME` wird ersetzt. Ohne Treffer
/// gelten `~/Musik` und `~/Music`. `exists` fragt, ob ein Ordner da ist.
pub fn default_places(
    _home: Option<&Path>,
    _xdg_music: Option<&str>,
    _exists: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    unimplemented!("next commit")
}

/// Zustand des Baums: die Orte und die aufgeklappten Ordner mit ihrem gelesenen Inhalt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TreeState {
    places: Vec<PathBuf>,
    open: BTreeMap<PathBuf, Listing>,
}

impl TreeState {
    /// Baum mit diesen Orten, alles zugeklappt.
    pub fn new(places: Vec<PathBuf>) -> Self {
        Self {
            places,
            open: BTreeMap::new(),
        }
    }

    /// Die Orte in ihrer Reihenfolge.
    pub fn places(&self) -> &[PathBuf] {
        &self.places
    }

    /// Fügt einen Ordner als Ort an. Gibt `false` zurück, wenn er kein Ordner ist oder schon da steht.
    pub fn add_place(&mut self, _path: &Path) -> bool {
        unimplemented!("next commit")
    }

    /// Ob der Ordner aufgeklappt ist.
    pub fn is_expanded(&self, _path: &Path) -> bool {
        unimplemented!("next commit")
    }

    /// Klappt einen Ordner auf (liest ihn) oder zu (vergisst ihn samt allem darunter).
    pub fn toggle(&mut self, _path: &Path) {
        unimplemented!("next commit")
    }

    /// Der sichtbare Baum als flache Liste.
    pub fn rows(&self) -> Vec<Row> {
        unimplemented!("next commit")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// Temporärer Ordner mit eindeutigem Namen, wird beim Drop gelöscht.
    struct TempDir(PathBuf);

    impl TempDir {
        fn new(tag: &str) -> Self {
            static N: AtomicUsize = AtomicUsize::new(0);
            let n = N.fetch_add(1, Ordering::Relaxed);
            let dir = std::env::temp_dir()
                .join(format!("rustdaw-browser-{}-{n}-{tag}", std::process::id()));
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }

        fn file(&self, rel: &str) {
            let p = self.0.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(p, b"").unwrap();
        }

        fn dir(&self, rel: &str) {
            fs::create_dir_all(self.0.join(rel)).unwrap();
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn entry(name: &str, kind: EntryKind) -> Entry {
        Entry {
            path: PathBuf::from(name),
            name: name.to_string(),
            kind,
        }
    }

    fn names(l: &Listing) -> Vec<&str> {
        match l {
            Listing::Entries { entries, .. } => entries.iter().map(|e| e.name.as_str()).collect(),
            Listing::Unreadable => vec![],
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn sort_puts_folders_first_and_ignores_case() {
        let mut v = vec![
            entry("b.wav", EntryKind::Audio),
            entry("Zeta", EntryKind::Dir),
            entry("A.wav", EntryKind::Audio),
            entry("alpha", EntryKind::Dir),
        ];
        sort_entries(&mut v);
        let got: Vec<_> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(got, ["alpha", "Zeta", "A.wav", "b.wav"]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn listing_keeps_only_folders_and_audio_and_skips_hidden() {
        let t = TempDir::new("filter");
        t.file("kick.wav");
        t.file("notes.txt");
        t.file(".hidden.wav");
        t.dir(".git");
        t.dir("Drums");
        let l = read_listing(t.path());
        assert_eq!(names(&l), ["Drums", "kick.wav"]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn listing_is_capped_and_counts_the_rest() {
        let t = TempDir::new("cap");
        for i in 0..MAX_ENTRIES + 3 {
            t.file(&format!("s{i:04}.wav"));
        }
        match read_listing(t.path()) {
            Listing::Entries { entries, more } => {
                assert_eq!(entries.len(), MAX_ENTRIES);
                assert_eq!(more, 3);
                assert_eq!(entries[0].name, "s0000.wav");
            }
            Listing::Unreadable => panic!("lesbar erwartet"),
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn missing_folder_is_unreadable_not_a_panic() {
        let t = TempDir::new("missing");
        assert_eq!(
            read_listing(&t.path().join("gibt-es-nicht")),
            Listing::Unreadable
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn places_are_home_and_the_first_existing_music_folder() {
        let home = Path::new("/home/u");
        let exists = |p: &Path| p == Path::new("/home/u") || p == Path::new("/home/u/Musik");
        assert_eq!(
            default_places(Some(home), None, exists),
            [PathBuf::from("/home/u"), PathBuf::from("/home/u/Musik")]
        );
        let only_music = |p: &Path| p == Path::new("/home/u/Music");
        assert_eq!(
            default_places(Some(home), None, only_music),
            [PathBuf::from("/home/u"), PathBuf::from("/home/u/Music")]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn xdg_music_dir_wins_and_expands_home() {
        let home = Path::new("/home/u");
        let all = |_: &Path| true;
        assert_eq!(
            default_places(Some(home), Some("$HOME/Klang"), all),
            [PathBuf::from("/home/u"), PathBuf::from("/home/u/Klang")]
        );
        assert_eq!(
            default_places(Some(home), Some("/srv/audio"), all),
            [PathBuf::from("/home/u"), PathBuf::from("/srv/audio")]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn places_skip_missing_home_and_duplicates() {
        assert!(default_places(None, None, |_| true).is_empty());
        let home = Path::new("/home/u");
        // XDG ohne Eintrag zeigt auf Home selbst: kein zweiter Ort.
        assert_eq!(
            default_places(Some(home), Some("$HOME"), |_| true),
            [PathBuf::from("/home/u")]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn add_place_accepts_folders_once() {
        let t = TempDir::new("place");
        t.file("a.wav");
        let mut s = TreeState::default();
        assert!(s.add_place(t.path()));
        assert!(!s.add_place(t.path()));
        assert!(!s.add_place(&t.path().join("a.wav")));
        assert_eq!(s.places(), [t.path().to_path_buf()]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn toggle_expands_lazily_and_collapses_with_descendants() {
        let t = TempDir::new("toggle");
        t.file("Drums/kick.wav");
        t.file("Drums/Sub/deep.wav");
        let mut s = TreeState::new(vec![t.path().to_path_buf()]);
        assert_eq!(s.rows().len(), 1);
        assert!(!s.is_expanded(t.path()));

        s.toggle(t.path());
        let drums = t.path().join("Drums");
        let rows = s.rows();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].kind, RowKind::Place);
        assert!(rows[0].expanded);
        assert_eq!((rows[1].kind, rows[1].depth), (RowKind::Dir, 1));

        s.toggle(&drums);
        let rows = s.rows();
        let got: Vec<_> = rows.iter().map(|r| (r.name.as_str(), r.depth)).collect();
        assert_eq!(
            got,
            [
                (t.path().file_name().unwrap().to_str().unwrap(), 0),
                ("Drums", 1),
                ("Sub", 2),
                ("kick.wav", 2)
            ]
        );
        assert_eq!(rows[3].kind, RowKind::File);

        s.toggle(&drums.join("Sub"));
        assert_eq!(s.rows().len(), 5);

        // Zuklappen vergisst auch die offenen Unterordner.
        s.toggle(t.path());
        assert_eq!(s.rows().len(), 1);
        s.toggle(t.path());
        assert!(!s.is_expanded(&drums));
        assert_eq!(s.rows().len(), 2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn unreadable_and_more_become_hint_rows() {
        let t = TempDir::new("hints");
        for i in 0..MAX_ENTRIES + 2 {
            t.file(&format!("s{i:04}.wav"));
        }
        let gone = t.path().join("weg");
        let mut s = TreeState::new(vec![t.path().to_path_buf(), gone.clone()]);
        s.toggle(t.path());
        s.toggle(&gone);
        let rows = s.rows();
        let more = rows
            .iter()
            .find(|r| matches!(r.kind, RowKind::More(_)))
            .unwrap();
        assert_eq!(more.kind, RowKind::More(2));
        assert_eq!(more.depth, 1);
        assert_eq!(rows.last().unwrap().kind, RowKind::Unreadable);
        assert_eq!(rows.last().unwrap().depth, 1);
    }
}
