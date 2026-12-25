//! Audiodateien eines Projekts in einen anderen Projekt Ordner bringen (ADR 0051), ohne je eine
//! vorhandene Datei zu überschreiben und ohne eine Quelle zu verlieren.
//!
//! Der Ablauf hat zwei Schritte. [`Transfer::place`] legt jede Datei am Ziel ab, die Quelle bleibt
//! liegen: auf demselben Dateisystem als zweiter Name derselben Datei (harter Link, eine laufende
//! Aufnahme oder ein offener Strom arbeiten unbeeinflusst weiter), sonst als geprüfte Kopie.
//! Erst wenn die Projektdatei geschrieben ist, entfernt [`release`] die Quellen, und auch dann
//! nur die, deren Ziel denselben Inhalt hat. Bricht etwas vorher ab, nimmt [`Transfer::undo`]
//! die neu angelegten Ziele wieder weg und alles ist wie vorher. Läuft nie im Audio Thread.

use std::ffi::{OsStr, OsString};
use std::fs::File;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use rustdaw_plugins::private_fs::{create_private_dir_all, create_private_file};

/// Eine Datei, die von `from` nach `to` gebracht wurde.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moved {
    /// Alter Ort.
    pub from: PathBuf,
    /// Neuer Ort.
    pub to: PathBuf,
}

/// Wie eine Datei an den neuen Ort kommt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    /// Zweiter Name derselben Datei, sonst Kopie. Für das Verschieben, die Quelle fällt danach
    /// weg.
    Link,
    /// Immer eine eigene Kopie. Für "Speichern unter": das alte Projekt behält seine Datei.
    Copy,
}

/// Die in einem Durchgang abgelegten Dateien, bis der Durchgang gilt oder zurückgenommen wird.
#[derive(Debug, Default)]
pub struct Transfer {
    moved: Vec<Moved>,
    /// Ziele, die dieser Durchgang neu angelegt hat, nur sie nimmt [`Transfer::undo`] weg.
    created: Vec<PathBuf>,
}

impl Transfer {
    /// Legt `from` in den Ordner `dir` und gibt den neuen Pfad zurück. Heißt dort schon eine
    /// andere Datei so, kommt `-2`, `-3` an den Namen. Eine Datei mit gleichem Inhalt wird
    /// weiterbenutzt (Rest eines früheren Versuchs).
    pub fn place(&mut self, from: &Path, dir: &Path, mode: Mode) -> io::Result<PathBuf> {
        if !std::fs::symlink_metadata(from)?.is_file() {
            return Err(io::Error::other(format!(
                "{} ist keine Datei",
                from.display()
            )));
        }
        let name = from
            .file_name()
            .ok_or_else(|| io::Error::other("Datei ohne Namen"))?;
        create_private_dir_all(dir)?;
        for n in 1u32..10_000 {
            let to = dir.join(numbered(name, n));
            match std::fs::symlink_metadata(&to) {
                Ok(_) if same_content(from, &to)? => {
                    self.done(from, &to);
                    return Ok(to);
                }
                Ok(_) => continue,
                Err(e) if e.kind() == io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            match create(from, &to, mode) {
                Ok(()) => {
                    self.created.push(to.clone());
                    self.done(from, &to);
                    File::open(dir)?.sync_all()?;
                    return Ok(to);
                }
                // Inzwischen angelegt: beim nächsten Namen weiter.
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::other(format!(
            "kein freier Name für {} in {}",
            name.to_string_lossy(),
            dir.display()
        )))
    }

    fn done(&mut self, from: &Path, to: &Path) {
        self.moved.push(Moved {
            from: from.to_path_buf(),
            to: to.to_path_buf(),
        });
    }

    /// Alle abgelegten Dateien.
    pub fn moved(&self) -> &[Moved] {
        &self.moved
    }

    /// Die neu angelegten Ziele bleiben, auch nach [`Transfer::undo`].
    pub fn keep(&mut self) {
        self.created.clear();
    }

    /// Nimmt die neu angelegten Ziele wieder weg, die Quellen waren nie weg.
    pub fn undo(self) {
        for path in self.created {
            let _ = std::fs::remove_file(path);
        }
    }
}

/// `name` für `n` 1, sonst `<Stamm>-<n>.<Endung>`.
fn numbered(name: &OsStr, n: u32) -> OsString {
    if n == 1 {
        return name.to_os_string();
    }
    let path = Path::new(name);
    let mut out = path.file_stem().unwrap_or(name).to_os_string();
    out.push(format!("-{n}"));
    if let Some(ext) = path.extension() {
        out.push(".");
        out.push(ext);
    }
    out
}

/// Legt `to` neu an, überschreibt nie.
fn create(from: &Path, to: &Path, mode: Mode) -> io::Result<()> {
    if mode == Mode::Link {
        match std::fs::hard_link(from, to) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => return Err(e),
            // Anderes Dateisystem oder eines ohne harte Links: kopieren.
            Err(_) => {}
        }
    }
    copy_verified(from, to)
}

/// Kopiert in eine Zwischendatei, sichert und vergleicht sie und gibt ihr erst dann den Namen.
fn copy_verified(from: &Path, to: &Path) -> io::Result<()> {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let mut part = to.as_os_str().to_owned();
    part.push(format!(
        ".{}-{}.part",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let part = PathBuf::from(part);
    let result = (|| {
        let mut source = File::open(from)?;
        let mut out = create_private_file(&part)?;
        io::copy(&mut source, &mut out)?;
        out.sync_all()?;
        if !same_content(from, &part)? {
            return Err(io::Error::other(format!(
                "Kopie von {} weicht ab",
                from.display()
            )));
        }
        // `hard_link` überschreibt nie, `rename` täte es.
        match std::fs::hard_link(&part, to) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Err(e),
            Err(_) if to.symlink_metadata().is_ok() => {
                Err(io::Error::from(io::ErrorKind::AlreadyExists))
            }
            Err(_) => std::fs::rename(&part, to),
        }
    })();
    let _ = std::fs::remove_file(&part);
    result
}

/// Entfernt die Quellen der verschobenen Dateien, aber nur, wenn das Ziel denselben Inhalt hat.
/// Danach leere Ordner unter `root` und `root` selbst. Gibt die Quellen zurück, die bleiben
/// mussten.
pub fn release(moved: &[Moved], root: Option<&Path>) -> Vec<PathBuf> {
    let mut kept = Vec::new();
    for Moved { from, to } in moved {
        // Derselbe Eintrag, auch über einen Link: hier gibt es nichts zu entfernen.
        let same_entry = from == to
            || std::fs::canonicalize(from)
                .and_then(|f| Ok(f == std::fs::canonicalize(to)?))
                .unwrap_or(false);
        if same_entry || from.symlink_metadata().is_err() {
            continue;
        }
        let complete = same_content(from, to).unwrap_or(false);
        if !complete || std::fs::remove_file(from).is_err() {
            kept.push(from.clone());
        }
    }
    if let Some(root) = root {
        remove_empty_dirs(root);
    }
    kept
}

/// Entfernt leere Ordner von unten nach oben. `remove_dir` lässt volle stehen.
fn remove_empty_dirs(dir: &Path) {
    if let Ok(entries) = std::fs::read_dir(dir) {
        for entry in entries.flatten() {
            if entry.file_type().is_ok_and(|t| t.is_dir()) {
                remove_empty_dirs(&entry.path());
            }
        }
    }
    let _ = std::fs::remove_dir(dir);
}

/// Ob beide Pfade gewöhnliche Dateien mit demselben Inhalt sind.
pub fn same_content(a: &Path, b: &Path) -> io::Result<bool> {
    let (ma, mb) = (std::fs::metadata(a)?, std::fs::metadata(b)?);
    if !ma.is_file() || !mb.is_file() || ma.len() != mb.len() {
        return Ok(false);
    }
    // Nur eine Abkürzung für zwei Namen derselben Datei, ohne sie entscheidet der Inhalt.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if (ma.dev(), ma.ino()) == (mb.dev(), mb.ino()) {
            return Ok(true);
        }
    }
    let (mut fa, mut fb) = (File::open(a)?, File::open(b)?);
    let (mut xa, mut xb) = (vec![0u8; 64 * 1024], vec![0u8; 64 * 1024]);
    loop {
        let n = fa.read(&mut xa)?;
        if n == 0 {
            return Ok(fb.read(&mut xb)? == 0);
        }
        match fb.read_exact(&mut xb[..n]) {
            Ok(()) if xa[..n] == xb[..n] => {}
            Ok(()) => return Ok(false),
            Err(e) if e.kind() == io::ErrorKind::UnexpectedEof => return Ok(false),
            Err(e) => return Err(e),
        }
    }
}

/// Alle gewöhnlichen Dateien unter `dir`, auch in Unterordnern, sortiert. Links werden weder
/// verfolgt noch mitgenommen. Fehlt `dir`, ist die Liste leer.
pub fn files_below(dir: &Path) -> io::Result<Vec<PathBuf>> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(e),
    };
    let mut out = Vec::new();
    for entry in entries {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_dir() {
            out.extend(files_below(&entry.path())?);
        } else if kind.is_file() {
            out.push(entry.path());
        }
    }
    out.sort();
    Ok(out)
}

#[cfg(test)]
mod tests;
