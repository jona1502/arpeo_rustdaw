//! Projekt Ordner (ADR 0051, Schritt 1): feste Gliederung mit `Audio Files`, `Backup` und
//! `Bounced Files`, dazu der Sitzungs Ordner des noch nicht gespeicherten Projekts unter
//! `$XDG_DATA_HOME/arpeo/unsaved/<Zeitstempel>/`.
//!
//! Aufnahme, Dehnen, Einfrieren und die Mitschnitte der Erfassung schreiben in das `Audio
//! Files` des laufenden Projekts ([`current`]): vor dem ersten Speichern in die Sitzung aus
//! [`start_session`], danach in den gewählten Ordner. Ohne beides (Tests, Mock ohne HOME)
//! bleibt der alte globale Ordner der Rückfall. Alte Dateien in den globalen Ordnern werden
//! weder verschoben noch gelöscht. Die Projektdatei selbst liegt in [`crate::project_file`].

use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, SystemTime};

/// Unterordner für alle Audiodateien des Projekts.
pub const AUDIO_FILES: &str = "Audio Files";
/// Unterordner für ältere Stände der Projektdatei.
pub const BACKUP: &str = "Backup";
/// Unterordner für Exporte, Bounces und Stems.
pub const BOUNCED_FILES: &str = "Bounced Files";

/// So alt muss ein leerer Sitzungs Ordner sein, bevor der Start ihn löscht. Schützt die
/// Sitzung einer zweiten, gleichzeitig laufenden Instanz.
pub const STALE_AFTER: Duration = Duration::from_secs(24 * 3600);

/// Ein Projekt Ordner mit seinen drei Unterordnern.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProjectDirs {
    root: PathBuf,
}

impl ProjectDirs {
    /// Projekt Ordner mit Wurzel `root`. Legt nichts an, siehe [`Self::create`].
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }

    /// Die Wurzel des Projekts.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// `<Wurzel>/Audio Files`.
    pub fn audio_files(&self) -> PathBuf {
        self.root.join(AUDIO_FILES)
    }

    /// `<Wurzel>/Backup`.
    pub fn backup(&self) -> PathBuf {
        self.root.join(BACKUP)
    }

    /// `<Wurzel>/Bounced Files`.
    pub fn bounced_files(&self) -> PathBuf {
        self.root.join(BOUNCED_FILES)
    }

    /// Legt Wurzel und die drei Unterordner mit 0700 an, vorhandene bleiben unberührt.
    pub fn create(&self) -> std::io::Result<()> {
        for dir in [self.audio_files(), self.backup(), self.bounced_files()] {
            private_dir_all(&dir)?;
        }
        Ok(())
    }
}

/// Legt einen Ordner samt fehlenden Eltern mit 0700 an, damit Aufnahmen privat bleiben.
fn private_dir_all(dir: &Path) -> std::io::Result<()> {
    rustdaw_plugins::private_fs::create_private_dir_all(dir)
}

/// Legt genau einen neuen Ordner mit 0700 an, ein vorhandener ist `AlreadyExists`.
fn private_dir(dir: &Path) -> std::io::Result<()> {
    rustdaw_plugins::private_fs::create_private_dir(dir)
}

/// Wurzel der Sitzungen: `$XDG_DATA_HOME/arpeo/unsaved`, sonst
/// `~/.local/share/arpeo/unsaved`. Ein relativer oder leerer Wert gilt nicht.
pub fn unsaved_root(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    data_root(xdg, home).map(|d| d.join("unsaved"))
}

/// Wurzel der eigenen Effekt Presets: `presets` neben [`unsaved_root`].
pub fn presets_root(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    data_root(xdg, home).map(|d| d.join("presets"))
}

/// Ordner der eigenen Effektketten: `chains` neben [`presets_root`].
pub fn chains_root(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    data_root(xdg, home).map(|d| d.join("chains"))
}

/// Der Datenordner von Arpeo, `None` ohne absoluten Pfad.
fn data_root(xdg: Option<&OsStr>, home: Option<&OsStr>) -> Option<PathBuf> {
    let absolute = |v: Option<&OsStr>| v.map(PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg).or_else(|| absolute(home).map(|h| h.join(".local/share")))?;
    Some(base.join("arpeo"))
}

/// Zeitstempel `YYYY-MM-DD_HH-MM-SS` (UTC) aus Unix Sekunden.
pub fn timestamp_name(unix_secs: u64) -> String {
    let days = (unix_secs / 86_400) as i64;
    let rest = unix_secs % 86_400;
    // Bürgerliches Datum aus Tagen seit 1970 (Algorithmus von Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}_{:02}-{:02}-{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}

/// Legt einen neuen Sitzungs Ordner `<unsaved>/<Zeitstempel>` mit den drei Unterordnern an.
/// Ein vorhandener Name wird nie wiederverwendet, es kommt `-2`, `-3` dazu.
pub fn create_session(unsaved: &Path, unix_secs: u64) -> std::io::Result<ProjectDirs> {
    private_dir_all(unsaved)?;
    let stamp = timestamp_name(unix_secs);
    for n in 1u32.. {
        let name = if n == 1 {
            stamp.clone()
        } else {
            format!("{stamp}-{n}")
        };
        let root = unsaved.join(name);
        match private_dir(&root) {
            Ok(()) => {
                let dirs = ProjectDirs::new(root);
                dirs.create()?;
                return Ok(dirs);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    unreachable!("die Schleife endet nur mit return")
}

/// Liegt in `dir` oder darunter irgendeine Datei?
fn has_files(dir: &Path) -> bool {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return false;
    };
    entries.flatten().any(|e| match e.file_type() {
        Ok(t) if t.is_dir() => has_files(&e.path()),
        Ok(_) => true,
        Err(_) => true,
    })
}

/// Hat die Sitzung etwas zu verlieren: Aufnahmen, Exporte oder Sicherungen (auch in
/// Unterordnern)?
fn has_content(session: &Path) -> bool {
    [AUDIO_FILES, BOUNCED_FILES, BACKUP]
        .iter()
        .any(|d| has_files(&session.join(d)))
}

/// Löscht alte Sitzungs Ordner unter `unsaved` ohne Aufnahmen, Exporte und Sicherungen.
/// Ausgenommen sind `current` und Ordner, die jünger als `min_age` sind. Gibt die gelöschten
/// Ordner zurück.
pub fn cleanup_unused(unsaved: &Path, current: &Path, min_age: Duration) -> Vec<PathBuf> {
    let Ok(entries) = std::fs::read_dir(unsaved) else {
        return Vec::new();
    };
    let now = SystemTime::now();
    let mut removed = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path == current || !entry.file_type().is_ok_and(|t| t.is_dir()) || has_content(&path) {
            continue;
        }
        let old_enough = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| now.duration_since(t).ok())
            .is_some_and(|age| age >= min_age);
        if old_enough && std::fs::remove_dir_all(&path).is_ok() {
            removed.push(path);
        }
    }
    removed
}

/// Der Ordner des laufenden Projekts, gemeinsam für alle, die Audiodateien schreiben. Er
/// wechselt mit "Neu", "Öffnen" und "Speichern unter".
#[derive(Clone, Debug, Default)]
pub struct CurrentProject {
    state: Arc<Mutex<State>>,
}

#[derive(Debug, Default)]
struct State {
    /// Wurzel der Sitzungen, `None` legt nie eine an (Mock Engine, Tests).
    unsaved: Option<PathBuf>,
    /// Ordner des laufenden Projekts und ob er ein Sitzungs Ordner ist.
    dirs: Option<(ProjectDirs, bool)>,
}

impl CurrentProject {
    /// Ein Projekt, das unter `unsaved` Sitzungen anlegt.
    pub fn with_sessions(unsaved: PathBuf) -> Self {
        let current = Self::default();
        current.enable_sessions(unsaved);
        current
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Ab jetzt entstehen neue Sitzungen unter `unsaved`.
    pub fn enable_sessions(&self, unsaved: PathBuf) {
        self.lock().unsaved = Some(unsaved);
    }

    /// Ordner des laufenden Projekts.
    pub fn dirs(&self) -> Option<ProjectDirs> {
        self.lock().dirs.as_ref().map(|(dirs, _)| dirs.clone())
    }

    /// Der Sitzungs Ordner, solange das Projekt nicht gespeichert ist.
    pub fn unsaved_session(&self) -> Option<ProjectDirs> {
        self.lock()
            .dirs
            .as_ref()
            .filter(|(_, unsaved)| *unsaved)
            .map(|(dirs, _)| dirs.clone())
    }

    /// Das nie gespeicherte Projekt der Sitzung `dirs` läuft weiter (Wiederherstellung).
    pub fn resume_unsaved(&self, dirs: ProjectDirs) {
        self.lock().dirs = Some((dirs, true));
    }

    /// Das Projekt liegt jetzt in `dirs` (gespeichert oder geöffnet).
    pub fn saved_at(&self, dirs: ProjectDirs) {
        self.lock().dirs = Some((dirs, false));
    }

    /// Ein neues Projekt: eine Sitzung ohne Dateien bleibt, sonst entsteht eine neue. Ohne
    /// Wurzel für Sitzungen gibt es keinen Ordner, es gelten die globalen.
    pub fn start_new(&self, unix_secs: u64) {
        let mut state = self.lock();
        if let Some((dirs, true)) = &state.dirs
            && !has_files(dirs.root())
        {
            return;
        }
        state.dirs = state
            .unsaved
            .as_deref()
            .and_then(|unsaved| create_session(unsaved, unix_secs).ok())
            .map(|dirs| (dirs, true));
    }
}

/// Der Ordner des laufenden Projekts dieses Prozesses.
pub fn current() -> &'static CurrentProject {
    static CURRENT: OnceLock<CurrentProject> = OnceLock::new();
    CURRENT.get_or_init(CurrentProject::default)
}

/// Legt die Sitzung dieses Prozesses an und räumt alte leere Sitzungen weg. Ohne Datenordner
/// oder bei einem Fehler bleibt es bei den globalen Ordnern.
pub fn start_session() -> Option<ProjectDirs> {
    let unsaved = unsaved_root(
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )?;
    current().enable_sessions(unsaved.clone());
    current().start_new(unix_now());
    let dirs = current().dirs()?;
    cleanup_unused(&unsaved, dirs.root(), STALE_AFTER);
    Some(dirs)
}

/// Sekunden seit 1970, 0 bei einer Uhr davor.
pub fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// Der `Audio Files` Ordner des laufenden Projekts, `None` ohne Ordner.
pub fn session_audio_dir() -> Option<PathBuf> {
    current().dirs().map(|d| d.audio_files())
}

/// Der Zielordner für Audiodateien: der des Projekts, sonst `fallback` (der alte globale
/// Ordner).
pub fn audio_dir_or(fallback: Option<PathBuf>) -> Option<PathBuf> {
    session_audio_dir().or(fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("arpeo-pd-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn paths_follow_the_fixed_layout() {
        let p = ProjectDirs::new(PathBuf::from("/p/Song"));
        assert_eq!(p.audio_files(), PathBuf::from("/p/Song/Audio Files"));
        assert_eq!(p.backup(), PathBuf::from("/p/Song/Backup"));
        assert_eq!(p.bounced_files(), PathBuf::from("/p/Song/Bounced Files"));
    }

    #[test]
    fn create_makes_all_three_folders_and_is_repeatable() {
        let root = tmp("create").join("Song");
        let p = ProjectDirs::new(root);
        p.create().unwrap();
        p.create().unwrap();
        for d in [p.audio_files(), p.backup(), p.bounced_files()] {
            assert!(d.is_dir(), "{}", d.display());
        }
    }

    #[cfg(unix)]
    #[test]
    fn unsaved_root_prefers_absolute_xdg_then_home() {
        let r = unsaved_root(Some(OsStr::new("/x")), Some(OsStr::new("/h"))).unwrap();
        assert_eq!(r, PathBuf::from("/x/arpeo/unsaved"));
        let r = unsaved_root(Some(OsStr::new("rel")), Some(OsStr::new("/h"))).unwrap();
        assert_eq!(r, PathBuf::from("/h/.local/share/arpeo/unsaved"));
        assert_eq!(unsaved_root(Some(OsStr::new("")), None), None);
    }

    #[cfg(unix)]
    #[test]
    fn the_presets_lie_next_to_the_sessions() {
        let r = presets_root(Some(OsStr::new("/x")), Some(OsStr::new("/h"))).unwrap();
        assert_eq!(r, PathBuf::from("/x/arpeo/presets"));
        assert_eq!(presets_root(Some(OsStr::new("rel")), None), None);
        let chains = chains_root(Some(OsStr::new("/x")), None);
        assert_eq!(chains, Some(PathBuf::from("/x/arpeo/chains")));
    }

    #[test]
    fn timestamps_are_readable_utc() {
        assert_eq!(timestamp_name(0), "1970-01-01_00-00-00");
        assert_eq!(timestamp_name(1_766_000_000), "2025-12-17_19-33-20");
        assert_eq!(timestamp_name(951_782_400), "2000-02-29_00-00-00");
    }

    #[test]
    fn sessions_in_the_same_second_never_collide() {
        let unsaved = tmp("collide");
        let a = create_session(&unsaved, 100).unwrap();
        let b = create_session(&unsaved, 100).unwrap();
        assert_ne!(a.root(), b.root());
        assert!(b.root().ends_with("1970-01-01_00-01-40-2"));
        assert!(b.audio_files().is_dir());
    }

    #[test]
    fn cleanup_removes_only_old_sessions_without_audio_or_backup() {
        let unsaved = tmp("cleanup");
        let current = create_session(&unsaved, 1).unwrap();
        let empty = create_session(&unsaved, 2).unwrap();
        let with_audio = create_session(&unsaved, 3).unwrap();
        std::fs::write(with_audio.audio_files().join("rec-1.wav"), b"x").unwrap();
        let with_backup = create_session(&unsaved, 4).unwrap();
        std::fs::write(with_backup.backup().join("a.rustdaw"), b"x").unwrap();

        let removed = cleanup_unused(&unsaved, current.root(), Duration::ZERO);
        assert_eq!(removed, vec![empty.root().to_path_buf()]);
        assert!(current.root().is_dir(), "die laufende Sitzung bleibt");
        assert!(with_audio.root().is_dir(), "Audio bleibt");
        assert!(with_backup.root().is_dir(), "die Sicherung bleibt");
        assert!(!empty.root().exists());
    }

    #[test]
    fn cleanup_keeps_sessions_with_exports() {
        let unsaved = tmp("bounced");
        let current = create_session(&unsaved, 1).unwrap();
        let exported = create_session(&unsaved, 2).unwrap();
        std::fs::write(exported.bounced_files().join("Song.wav"), b"x").unwrap();

        assert!(cleanup_unused(&unsaved, current.root(), Duration::ZERO).is_empty());
        assert!(
            exported.root().is_dir(),
            "ein Export wird nie mit weggeräumt"
        );
    }

    #[test]
    fn cleanup_keeps_young_sessions() {
        let unsaved = tmp("young");
        let current = create_session(&unsaved, 1).unwrap();
        let other = create_session(&unsaved, 2).unwrap();
        assert!(cleanup_unused(&unsaved, current.root(), STALE_AFTER).is_empty());
        assert!(other.root().is_dir());
    }

    #[test]
    fn cleanup_without_the_folder_does_nothing() {
        let none = std::env::temp_dir().join("arpeo-pd-no-such-dir");
        assert!(cleanup_unused(&none, &none, Duration::ZERO).is_empty());
    }

    #[test]
    fn without_a_session_the_fallback_is_used() {
        // Kein Test startet eine Sitzung, der Rückfall gilt.
        assert_eq!(
            audio_dir_or(Some(PathBuf::from("/old"))),
            Some(PathBuf::from("/old"))
        );
        assert_eq!(audio_dir_or(None), None);
    }

    #[test]
    fn a_new_project_reuses_an_empty_session_and_leaves_one_with_files() {
        let unsaved = tmp("new");
        let current = CurrentProject::with_sessions(unsaved.clone());
        current.start_new(1);
        let first = current.unsaved_session().unwrap();
        assert!(first.root().starts_with(&unsaved));
        current.start_new(2);
        assert_eq!(current.unsaved_session().unwrap(), first, "leer: bleibt");
        std::fs::write(first.audio_files().join("rec-1.wav"), b"x").unwrap();
        current.start_new(3);
        let second = current.unsaved_session().unwrap();
        assert_ne!(second, first);
        assert!(
            first.audio_files().join("rec-1.wav").exists(),
            "bleibt liegen"
        );
    }

    #[test]
    fn a_saved_project_takes_over_and_a_new_one_gets_a_session_again() {
        let base = tmp("saved");
        let current = CurrentProject::with_sessions(base.join("unsaved"));
        current.start_new(1);
        let song = ProjectDirs::new(base.join("Song"));
        current.saved_at(song.clone());
        assert_eq!(current.dirs(), Some(song.clone()));
        assert_eq!(current.unsaved_session(), None);
        current.start_new(2);
        assert_ne!(current.dirs(), Some(song));
        assert!(current.unsaved_session().is_some());
    }

    #[test]
    fn without_a_sessions_root_a_new_project_has_no_folder() {
        let current = CurrentProject::default();
        current.saved_at(ProjectDirs::new(PathBuf::from("/p/Song")));
        current.start_new(1);
        assert_eq!(current.dirs(), None);
    }

    #[cfg(unix)]
    #[test]
    fn new_session_folders_are_0700_but_the_existing_parent_is_untouched() {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        let base = tmp("perms");
        std::fs::set_permissions(&base, std::fs::Permissions::from_mode(0o755)).unwrap();
        let unsaved = base.join("arpeo/unsaved");
        let s = create_session(&unsaved, 5).unwrap();
        assert_eq!(mode(&base), 0o755);
        for d in [
            unsaved.parent().unwrap().to_path_buf(),
            unsaved,
            s.root().to_path_buf(),
            s.audio_files(),
            s.backup(),
            s.bounced_files(),
        ] {
            assert_eq!(mode(&d), 0o700, "{}", d.display());
        }
    }
}
