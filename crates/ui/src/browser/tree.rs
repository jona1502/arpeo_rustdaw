//! Ordnerbaum des Browsers ohne gpui: Orte, Auf und Zuklappen, Sortierung und Eintragsgrenze.
//!
//! Ordner werden erst beim Aufklappen gelesen, auf dem UI Thread. Gezeigt werden nur Ordner,
//! Audio und MIDI Dateien, versteckte Einträge (Punkt am Namensanfang) bleiben weg.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use crate::dnd::is_song_file;

/// Höchstzahl der Einträge, die ein aufgeklappter Ordner zeigt.
pub const MAX_ENTRIES: usize = 500;

/// Art eines Eintrags im Baum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryKind {
    /// Ein Ordner.
    Dir,
    /// Eine Audio oder MIDI Datei.
    File,
}

/// Ein Ordner oder eine Datei in einem Ordner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// Voller Pfad.
    pub path: PathBuf,
    /// Anzeigename, nur der Dateiname.
    pub name: String,
    /// Ordner oder Datei.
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
    /// Audio oder MIDI Datei.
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
pub fn sort_entries(entries: &mut [Entry]) {
    entries.sort_by_cached_key(|e| (e.kind != EntryKind::Dir, e.name.to_lowercase()));
}

/// Liest einen Ordner: Audio und MIDI Dateien und Ordner, ohne versteckte, sortiert, auf [`MAX_ENTRIES`] begrenzt.
///
/// Es liest alle Einträge, sortiert sie und kürzt erst dann. So bleiben Ordner auch in sehr
/// großen Ordnern oben sichtbar (siehe ADR 0015).
pub fn read_listing(dir: &Path) -> Listing {
    let Ok(read) = std::fs::read_dir(dir) else {
        return Listing::Unreadable;
    };
    let mut entries = Vec::new();
    for item in read.flatten() {
        let name = item.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = item.path();
        // Der Dateityp kommt meist ohne Zugriff aus dem Verzeichniseintrag. Nur eine Verknüpfung
        // wird verfolgt, ein kaputter Link zählt als Datei und fällt am Test der Endung durch.
        let is_dir = match item.file_type() {
            Ok(t) if t.is_dir() => true,
            Ok(t) if t.is_symlink() => path.is_dir(),
            _ => false,
        };
        let kind = if is_dir {
            EntryKind::Dir
        } else if is_song_file(&path) {
            EntryKind::File
        } else {
            continue;
        };
        entries.push(Entry { path, name, kind });
    }
    sort_entries(&mut entries);
    let more = entries.len().saturating_sub(MAX_ENTRIES);
    entries.truncate(MAX_ENTRIES);
    Listing::Entries { entries, more }
}

/// Die Orte, die der Browser von Anfang an zeigt: Home und, falls vorhanden, der Musikordner.
///
/// `xdg_music` ist der Wert von `XDG_MUSIC_DIR`, ein führendes `$HOME` wird ersetzt. Ohne Treffer
/// gelten `~/Musik` und `~/Music`. `exists` fragt, ob ein Ordner da ist.
pub fn default_places(
    home: Option<&Path>,
    xdg_music: Option<&str>,
    exists: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let mut places: Vec<PathBuf> = Vec::new();
    if let Some(home) = home {
        places.push(home.to_path_buf());
    }
    let candidates: Vec<PathBuf> = match xdg_music.map(str::trim).filter(|s| !s.is_empty()) {
        Some(value) => {
            let value = value.trim_matches('"');
            let resolved = match (value.strip_prefix("$HOME"), home) {
                (Some(rest), Some(home)) => home.join(rest.trim_start_matches('/')),
                _ => PathBuf::from(value),
            };
            vec![resolved]
        }
        None => home
            .map(|h| vec![h.join("Musik"), h.join("Music")])
            .unwrap_or_default(),
    };
    if let Some(music) = candidates
        .into_iter()
        .find(|c| c.is_absolute() && !places.contains(c) && exists(c))
    {
        places.push(music);
    }
    places
}

/// Ob `name` den Filter trifft: Teilzeichenfolge ohne Rücksicht auf Groß und Kleinschreibung.
///
/// Ein leerer Filter trifft alles.
pub fn name_matches(name: &str, filter: &str) -> bool {
    filter.is_empty() || name.to_lowercase().contains(&filter.to_lowercase())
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
    pub fn add_place(&mut self, path: &Path) -> bool {
        if !path.is_dir() || self.places.iter().any(|p| p == path) {
            return false;
        }
        self.places.push(path.to_path_buf());
        true
    }

    /// Ersetzt die Orte. Aufgeklappte Ordner unter Orten, die bleiben, bleiben offen, der Rest
    /// wird vergessen. Die Orte werden nicht auf Existenz geprüft (Favoriten dürfen fehlen).
    pub fn set_places(&mut self, places: Vec<PathBuf>) {
        self.open
            .retain(|path, _| places.iter().any(|place| path.starts_with(place)));
        self.places = places;
    }

    /// Ob der Ordner aufgeklappt ist.
    pub fn is_expanded(&self, path: &Path) -> bool {
        self.open.contains_key(path)
    }

    /// Klappt einen Ordner auf (liest ihn) oder zu (vergisst ihn samt allem darunter).
    pub fn toggle(&mut self, path: &Path) {
        if self.open.contains_key(path) {
            self.open.retain(|p, _| !p.starts_with(path));
        } else {
            self.open.insert(path.to_path_buf(), read_listing(path));
        }
    }

    /// Der sichtbare Baum als flache Liste.
    pub fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        for place in &self.places {
            let name = place
                .file_name()
                .unwrap_or(place.as_os_str())
                .to_string_lossy()
                .into_owned();
            self.push_row(&mut rows, place, name, 0, RowKind::Place);
        }
        rows
    }

    /// Der Baum nach Filter: Dateien, die treffen, und Ordner, die treffen oder unter denen
    /// ein bereits geladener Eintrag trifft. Zugeklappte Ordner werden nicht gelesen. Hinweiszeilen
    /// („nicht lesbar“, „… N weitere“) entfallen. Ein leerer Filter liefert [`TreeState::rows`].
    pub fn rows_filtered(&self, filter: &str) -> Vec<Row> {
        let rows = self.rows();
        if filter.is_empty() {
            return rows;
        }
        let hit = |r: &Row| {
            matches!(r.kind, RowKind::File | RowKind::Dir | RowKind::Place)
                && name_matches(&r.name, filter)
        };
        let keep: Vec<bool> = rows
            .iter()
            .enumerate()
            .map(|(i, r)| match r.kind {
                RowKind::File => hit(r),
                RowKind::Place | RowKind::Dir => {
                    hit(r)
                        || rows[i + 1..]
                            .iter()
                            .take_while(|d| d.depth > r.depth)
                            .any(|d| d.kind != RowKind::Place && hit(d))
                }
                RowKind::Unreadable | RowKind::More(_) => false,
            })
            .collect();
        rows.into_iter()
            .zip(keep)
            .filter_map(|(r, k)| k.then_some(r))
            .collect()
    }

    /// Hängt eine Zeile an und, wenn der Ordner offen ist, darunter seinen Inhalt.
    fn push_row(
        &self,
        rows: &mut Vec<Row>,
        path: &Path,
        name: String,
        depth: usize,
        kind: RowKind,
    ) {
        let listing = self.open.get(path);
        rows.push(Row {
            path: path.to_path_buf(),
            name,
            depth,
            kind,
            expanded: listing.is_some(),
        });
        let child_depth = depth + 1;
        match listing {
            None => {}
            Some(Listing::Unreadable) => rows.push(Row {
                path: path.to_path_buf(),
                name: "nicht lesbar".to_string(),
                depth: child_depth,
                kind: RowKind::Unreadable,
                expanded: false,
            }),
            Some(Listing::Entries { entries, more }) => {
                for e in entries {
                    match e.kind {
                        EntryKind::Dir => {
                            self.push_row(rows, &e.path, e.name.clone(), child_depth, RowKind::Dir)
                        }
                        EntryKind::File => rows.push(Row {
                            path: e.path.clone(),
                            name: e.name.clone(),
                            depth: child_depth,
                            kind: RowKind::File,
                            expanded: false,
                        }),
                    }
                }
                if *more > 0 {
                    rows.push(Row {
                        path: path.to_path_buf(),
                        name: format!("… {more} weitere"),
                        depth: child_depth,
                        kind: RowKind::More(*more),
                        expanded: false,
                    });
                }
            }
        }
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
                .join(format!("arpeo-browser-{}-{n}-{tag}", std::process::id()));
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
    fn set_places_keeps_open_folders_of_kept_places_and_allows_missing_ones() {
        let dir = TempDir::new("setplaces");
        let keep = dir.path().join("keep");
        let drop = dir.path().join("drop");
        fs::create_dir_all(keep.join("sub")).unwrap();
        fs::create_dir_all(drop.join("sub")).unwrap();
        let mut tree = TreeState::new(vec![keep.clone(), drop.clone()]);
        tree.toggle(&keep);
        tree.toggle(&drop);
        let gone = dir.path().join("fehlt");
        tree.set_places(vec![keep.clone(), gone.clone()]);
        assert_eq!(tree.places(), [keep.clone(), gone]);
        assert!(tree.is_expanded(&keep));
        assert!(!tree.is_expanded(&drop));
    }

    #[test]
    fn sort_puts_folders_first_and_ignores_case() {
        let mut v = vec![
            entry("b.wav", EntryKind::File),
            entry("Zeta", EntryKind::Dir),
            entry("A.wav", EntryKind::File),
            entry("alpha", EntryKind::Dir),
        ];
        sort_entries(&mut v);
        let got: Vec<_> = v.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(got, ["alpha", "Zeta", "A.wav", "b.wav"]);
    }

    #[test]
    fn listing_keeps_only_folders_audio_and_midi_and_skips_hidden() {
        let t = TempDir::new("filter");
        t.file("kick.wav");
        t.file("riff.mid");
        t.file("notes.txt");
        t.file(".hidden.wav");
        t.dir(".git");
        t.dir("Drums");
        let l = read_listing(t.path());
        assert_eq!(names(&l), ["Drums", "kick.wav", "riff.mid"]);
    }

    #[test]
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
    fn folders_stay_visible_in_folders_over_the_cap() {
        let t = TempDir::new("capdirs");
        for i in 0..MAX_ENTRIES + 5 {
            t.file(&format!("s{i:04}.wav"));
        }
        t.dir("zz Ordner");
        match read_listing(t.path()) {
            Listing::Entries { entries, more } => {
                assert_eq!(entries.len(), MAX_ENTRIES);
                assert_eq!(more, 6);
                assert_eq!(entries[0].name, "zz Ordner");
                assert_eq!(entries[1].name, "s0000.wav");
                assert_eq!(
                    entries[MAX_ENTRIES - 1].name,
                    format!("s{:04}.wav", MAX_ENTRIES - 2)
                );
            }
            Listing::Unreadable => panic!("lesbar erwartet"),
        }
    }

    #[test]
    fn rest_counts_only_folders_and_audio_that_are_not_hidden() {
        let t = TempDir::new("capcount");
        for i in 0..MAX_ENTRIES {
            t.file(&format!("s{i:04}.wav"));
        }
        t.file("extra.wav");
        t.dir("Ordner");
        t.file("notes.txt");
        t.file(".versteckt.wav");
        t.dir(".git");
        match read_listing(t.path()) {
            Listing::Entries { entries, more } => {
                assert_eq!(entries.len(), MAX_ENTRIES);
                assert_eq!(more, 2);
            }
            Listing::Unreadable => panic!("lesbar erwartet"),
        }
    }

    #[test]
    fn missing_folder_is_unreadable_not_a_panic() {
        let t = TempDir::new("missing");
        assert_eq!(
            read_listing(&t.path().join("gibt-es-nicht")),
            Listing::Unreadable
        );
    }

    #[cfg(unix)]
    #[test]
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

    #[cfg(unix)]
    #[test]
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

    /// Baum mit /r (offen: Drums offen mit kick.wav und snare.wav, Vocals zu, loop.wav).
    fn filter_tree() -> (TempDir, TreeState) {
        let t = TempDir::new("rowsfilter");
        t.file("Drums/kick.wav");
        t.file("Drums/Snare.wav");
        t.dir("Vocals");
        t.file("loop.wav");
        let mut tree = TreeState::new(vec![t.path().to_path_buf()]);
        tree.toggle(t.path());
        tree.toggle(&t.path().join("Drums"));
        (t, tree)
    }

    fn row_names(rows: &[Row]) -> Vec<&str> {
        rows.iter().map(|r| r.name.as_str()).collect()
    }

    #[test]
    fn name_matches_ignores_case_and_empty_matches_all() {
        assert!(name_matches("Kick.WAV", "kick"));
        assert!(name_matches("kick.wav", "ICK.w"));
        assert!(name_matches("kick.wav", ""));
        assert!(!name_matches("kick.wav", "snare"));
    }

    #[test]
    fn empty_filter_is_the_plain_tree() {
        let (_t, tree) = filter_tree();
        assert_eq!(tree.rows_filtered(""), tree.rows());
    }

    #[test]
    fn filter_keeps_matching_files_and_their_ancestors() {
        let (t, tree) = filter_tree();
        let rows = tree.rows_filtered("SNARE");
        let place = t.path().file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(row_names(&rows), [place.as_str(), "Drums", "Snare.wav"]);
        assert!(rows.iter().all(|r| r.kind != RowKind::More(0)));
    }

    #[test]
    fn filter_matching_a_folder_shows_that_folder_only() {
        let (t, tree) = filter_tree();
        let rows = tree.rows_filtered("vocal");
        let place = t.path().file_name().unwrap().to_string_lossy().into_owned();
        assert_eq!(row_names(&rows), [place.as_str(), "Vocals"]);
    }

    #[test]
    fn filter_does_not_read_closed_folders() {
        let t = TempDir::new("rowslazy");
        t.file("Closed/hidden-match.wav");
        let mut tree = TreeState::new(vec![t.path().to_path_buf()]);
        tree.toggle(t.path());
        assert!(tree.rows_filtered("hidden-match").is_empty());
        assert!(!tree.is_expanded(&t.path().join("Closed")));
    }

    #[test]
    fn filter_without_hits_is_empty_and_hides_hints() {
        let (_t, tree) = filter_tree();
        assert!(tree.rows_filtered("zzz").is_empty());
    }
}
