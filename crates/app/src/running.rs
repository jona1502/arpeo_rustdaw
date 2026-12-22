//! Merker, welches Projekt ein laufender Prozess offen hat, um nach einem Absturz seine neueste
//! Sicherung anzubieten (ADR 0051).
//!
//! Je Prozess eine Datei `<dir>/<Prozess Nummer>`: erste Zeile die Wurzel des Projekts, zweite
//! die Projektdatei, leer solange nie gespeichert. Ein ordentliches Ende löscht sie. Bleibt eine
//! liegen und gibt es den Prozess nicht mehr, ist er abgestürzt.

use std::path::{Path, PathBuf};

/// Ein liegen gebliebener Merker.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    /// Die Datei des Merkers.
    pub path: PathBuf,
    /// Wurzel des Projekt oder Sitzungs Ordners.
    pub root: PathBuf,
    /// Die Projektdatei, `None` bei einer nie gespeicherten Sitzung.
    pub file: Option<PathBuf>,
}

/// Schreibt den Merker des Prozesses `pid`. Pfade, die sich nicht in eine Zeile legen lassen,
/// ergeben keinen Merker.
pub fn set(dir: &Path, pid: u32, root: &Path, file: Option<&Path>) {
    let line = |p: &Path| p.to_str().filter(|s| !s.contains('\n')).map(str::to_owned);
    let Some(root) = line(root) else {
        return clear(dir, pid);
    };
    let file = file.and_then(line).unwrap_or_default();
    let text = format!("{root}\n{file}\n");
    if let Err(e) =
        rustdaw_plugins::private_fs::write_atomic(&dir.join(pid.to_string()), text.as_bytes())
    {
        eprintln!("arpeo: Merker für die Wiederherstellung nicht geschrieben: {e}");
    }
}

/// Löscht den Merker des Prozesses `pid`.
pub fn clear(dir: &Path, pid: u32) {
    let _ = std::fs::remove_file(dir.join(pid.to_string()));
}

/// Die Merker der Prozesse, die es laut `alive` nicht mehr gibt, die neuesten zuerst.
pub fn stale(dir: &Path, alive: impl Fn(u32) -> bool) -> Vec<Marker> {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut found: Vec<_> = entries
        .flatten()
        .filter_map(|e| {
            let pid: u32 = e.file_name().to_str()?.parse().ok()?;
            if alive(pid) {
                return None;
            }
            let text = std::fs::read_to_string(e.path()).ok()?;
            let mut lines = text.lines();
            let root = PathBuf::from(lines.next().filter(|l| !l.is_empty())?);
            let file = lines.next().filter(|l| !l.is_empty()).map(PathBuf::from);
            let at = e.metadata().and_then(|m| m.modified()).ok()?;
            Some((
                at,
                Marker {
                    path: e.path(),
                    root,
                    file,
                },
            ))
        })
        .collect();
    found.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    found.into_iter().map(|(_, m)| m).collect()
}

/// Ordner der Merker: `$XDG_DATA_HOME/arpeo/running`, sonst `~/.local/share/arpeo/running`.
pub fn default_dir() -> Option<PathBuf> {
    let unsaved = crate::project_dirs::unsaved_root(
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    )?;
    unsaved.parent().map(|p| p.join("running"))
}

/// Ob es den Prozess `pid` noch gibt.
pub fn process_alive(pid: u32) -> bool {
    Path::new("/proc").join(pid.to_string()).exists()
}
