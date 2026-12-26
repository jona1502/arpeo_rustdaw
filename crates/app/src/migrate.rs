//! Einmalige Umstellung der Ordner von `rustdaw` auf `arpeo` (Produktname Arpeo).
//!
//! Läuft am Anfang von `main`, bevor etwas Konfiguration, Aufnahmen oder Caches liest. Regeln je
//! Basisordner (`config`, `data`, `cache`):
//!
//! * nur der alte Ordner `<basis>/rustdaw` ist da: er wird in `<basis>/arpeo` umbenannt. Geht das
//!   Umbenennen nicht (anderes Dateisystem), wird rekursiv kopiert und der alte Ordner bleibt
//!   stehen.
//! * der neue Ordner ist schon da: nichts geschieht, beide bleiben unberührt.
//! * der alte Ordner fehlt: nichts geschieht.
//!
//! Nutzerdaten werden nie gelöscht.

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

/// Was mit einem Ordner geschah.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// Nichts zu tun (alter Ordner fehlt oder neuer ist schon da).
    Untouched,
    /// Der alte Ordner wurde umbenannt.
    Moved,
    /// Der alte Ordner wurde kopiert und bleibt stehen.
    Copied,
}

/// Wendet die Regeln auf ein Paar `old` und `new` an.
pub fn migrate_dir(old: &Path, new: &Path) -> std::io::Result<Outcome> {
    if new.exists() || !old.is_dir() {
        return Ok(Outcome::Untouched);
    }
    if let Some(parent) = new.parent() {
        std::fs::create_dir_all(parent)?;
    }
    if std::fs::rename(old, new).is_ok() {
        return Ok(Outcome::Moved);
    }
    if let Err(err) = copy_dir(old, new) {
        // Halb kopiertes Ziel würde beim nächsten Start als fertig gelten, also wegräumen. Es
        // ist nur die eigene Kopie, der alte Ordner bleibt.
        let _ = std::fs::remove_dir_all(new);
        return Err(err);
    }
    Ok(Outcome::Copied)
}

fn copy_dir(from: &Path, to: &Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_dir(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), &target)?;
        }
    }
    Ok(())
}

/// Die Basisordner `(config, data, cache)` nach den XDG Regeln: ein relativer oder leerer Wert
/// gilt nicht, dann `home` mit `.config`, `.local/share`, `.cache`.
pub fn bases(
    config: Option<&OsStr>,
    data: Option<&OsStr>,
    cache: Option<&OsStr>,
    home: Option<&OsStr>,
) -> Vec<PathBuf> {
    let pick = |xdg: Option<&OsStr>, rest: &str| -> Option<PathBuf> {
        match xdg.map(Path::new).filter(|p| p.is_absolute()) {
            Some(dir) => Some(dir.to_path_buf()),
            None => Some(Path::new(home.filter(|h| !h.is_empty())?).join(rest)),
        }
    };
    [
        pick(config, ".config"),
        pick(data, ".local/share"),
        pick(cache, ".cache"),
    ]
    .into_iter()
    .flatten()
    .collect()
}

/// Stellt alle Basisordner um und meldet jede Umstellung mit einer Zeile auf stderr.
pub fn run(bases: &[PathBuf]) {
    for base in bases {
        let (old, new) = (base.join("rustdaw"), base.join("arpeo"));
        match migrate_dir(&old, &new) {
            Ok(Outcome::Untouched) => {}
            Ok(Outcome::Moved) => {
                eprintln!("arpeo: {} nach {} verschoben", old.display(), new.display());
            }
            Ok(Outcome::Copied) => eprintln!(
                "arpeo: {} nach {} kopiert, der alte Ordner bleibt",
                old.display(),
                new.display()
            ),
            Err(err) => eprintln!("arpeo: {} nicht übernommen: {err}", old.display()),
        }
    }
}

/// [`run`] mit den Basisordnern aus der Umgebung des Prozesses.
pub fn run_from_env() {
    let var = |name| std::env::var_os(name);
    run(&bases(
        var("XDG_CONFIG_HOME").as_deref(),
        var("XDG_DATA_HOME").as_deref(),
        var("XDG_CACHE_HOME").as_deref(),
        var("HOME").as_deref(),
    ));
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Tmp(PathBuf);
    impl Tmp {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("arpeo-migrate-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Tmp(dir)
        }
    }
    impl Drop for Tmp {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn old_only_is_moved() {
        let t = Tmp::new("old");
        std::fs::create_dir_all(t.0.join("rustdaw/sub")).unwrap();
        std::fs::write(t.0.join("rustdaw/sub/a.conf"), b"x").unwrap();
        let r = migrate_dir(&t.0.join("rustdaw"), &t.0.join("arpeo")).unwrap();
        assert_eq!(r, Outcome::Moved);
        assert_eq!(std::fs::read(t.0.join("arpeo/sub/a.conf")).unwrap(), b"x");
        assert!(!t.0.join("rustdaw").exists());
    }

    #[test]
    fn both_exist_untouched() {
        let t = Tmp::new("both");
        std::fs::create_dir_all(t.0.join("rustdaw")).unwrap();
        std::fs::create_dir_all(t.0.join("arpeo")).unwrap();
        std::fs::write(t.0.join("rustdaw/a"), b"old").unwrap();
        let r = migrate_dir(&t.0.join("rustdaw"), &t.0.join("arpeo")).unwrap();
        assert_eq!(r, Outcome::Untouched);
        assert!(t.0.join("rustdaw/a").exists());
        assert!(!t.0.join("arpeo/a").exists());
    }

    #[test]
    fn none_does_nothing() {
        let t = Tmp::new("none");
        let r = migrate_dir(&t.0.join("rustdaw"), &t.0.join("arpeo")).unwrap();
        assert_eq!(r, Outcome::Untouched);
        assert!(!t.0.join("arpeo").exists());
    }

    #[test]
    fn copy_keeps_old() {
        let t = Tmp::new("copy");
        std::fs::create_dir_all(t.0.join("rustdaw/d")).unwrap();
        std::fs::write(t.0.join("rustdaw/d/f"), b"y").unwrap();
        copy_dir(&t.0.join("rustdaw"), &t.0.join("arpeo")).unwrap();
        assert_eq!(std::fs::read(t.0.join("arpeo/d/f")).unwrap(), b"y");
        assert!(t.0.join("rustdaw/d/f").exists());
    }

    #[cfg(unix)]
    #[test]
    fn bases_follow_xdg() {
        let b = bases(
            Some(OsStr::new("/c")),
            Some(OsStr::new("rel")),
            None,
            Some(OsStr::new("/h")),
        );
        assert_eq!(
            b,
            [
                PathBuf::from("/c"),
                PathBuf::from("/h/.local/share"),
                PathBuf::from("/h/.cache")
            ]
        );
        assert!(bases(None, None, None, None).is_empty());
    }
}
