//! Gemeinsame Regeln der Preset und Ketten Dateien (ADR 0068, ADR 0073).
//!
//! Ein Ordner je Liste, eine Datei je Eintrag, der Dateiname ist der Name. Geschrieben wird atomar
//! und nur für den Nutzer lesbar. Was nicht passt, überspringt die Liste und sagt warum.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::io::{ErrorKind, Read as _};
use std::path::{Path, PathBuf};

use rustdaw_plugins::private_fs::write_atomic;
use rustdaw_ui::fx_presets::{PresetList, SaveError, clean_name};

use crate::json::{self, Json};

/// Version des Aufbaus. Neuere Dateien liest diese Fassung nicht.
pub(crate) const VERSION: f64 = 1.0;
/// Größer ist kein Preset. Schützt vor versehentlich abgelegten großen Dateien.
pub(crate) const MAX_BYTES: u64 = 64 * 1024;
/// So viele Dateien liest die Liste je Ordner.
const MAX_FILES: usize = 2000;

/// Nur ein schon gesäuberter Name wird Teil eines Pfads.
pub(crate) fn safe(name: &str) -> Result<&str, String> {
    if clean_name(name).as_deref() == Some(name) {
        Ok(name)
    } else {
        Err(format!("\u{201e}{name}\u{201c} taugt nicht als Dateiname"))
    }
}

fn file(dir: &Path, name: &str) -> Result<PathBuf, String> {
    Ok(dir.join(format!("{}.json", safe(name)?)))
}

/// Alle Einträge in `dir`, nach Name sortiert. `decode` bekommt Name und Inhalt.
pub(crate) fn list<T>(
    dir: &Path,
    decode: impl Fn(&str, &str) -> Result<T, String>,
) -> Result<PresetList<T>, String> {
    let entries = match std::fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(PresetList::default()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut paths: Vec<PathBuf> = entries
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension() == Some(OsStr::new("json")))
        .collect();
    paths.sort();
    let mut skipped = Vec::new();
    if paths.len() > MAX_FILES {
        let rest = paths.len() - MAX_FILES;
        skipped.push(format!("{rest} Dateien zu viel"));
        paths.truncate(MAX_FILES);
    }
    let mut found: Vec<(String, T)> = Vec::new();
    for path in paths {
        let entry = read(&path).and_then(|(name, text)| Ok((decode(&name, &text)?, name)));
        match entry {
            Ok((entry, name)) => found.push((name, entry)),
            Err(why) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                skipped.push(format!("{name}: {why}"));
            }
        }
    }
    found.sort_by_cached_key(|(name, _)| (name.to_lowercase(), name.clone()));
    Ok(PresetList {
        presets: found.into_iter().map(|(_, entry)| entry).collect(),
        skipped,
    })
}

/// Schreibt `text` als Eintrag `name`. Einen vorhandenen ersetzt nur `overwrite`.
pub(crate) fn save(dir: &Path, name: &str, text: &str, overwrite: bool) -> Result<(), SaveError> {
    let path = file(dir, name).map_err(SaveError::Failed)?;
    // Auch ein kaputter Verweis gleichen Namens zählt als vorhanden.
    if !overwrite && path.symlink_metadata().is_ok() {
        return Err(SaveError::Exists);
    }
    write_atomic(&path, text.as_bytes()).map_err(|e| SaveError::Failed(e.to_string()))
}

/// Löscht den Eintrag `name`, ein fehlender ist kein Fehler.
pub(crate) fn delete(dir: &Path, name: &str) -> Result<(), String> {
    match std::fs::remove_file(file(dir, name)?) {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

/// Name und Inhalt einer Datei. Der Fehler sagt in wenigen Worten, warum sie nicht taugt.
fn read(path: &Path) -> Result<(String, String), String> {
    let name = path
        .file_stem()
        .and_then(OsStr::to_str)
        .and_then(|n| safe(n).ok())
        .ok_or("Name nicht erlaubt")?;
    // Erst fragen, dann öffnen: eine Pipe hielte das Öffnen für immer auf.
    let meta = std::fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() {
        return Err("keine Datei".into());
    }
    let mut text = String::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_BYTES + 1).read_to_string(&mut text))
        .map_err(|e| match e.kind() {
            ErrorKind::InvalidData => "kein Text".to_owned(),
            _ => e.to_string(),
        })?;
    if text.len() as u64 > MAX_BYTES {
        return Err("zu groß".into());
    }
    Ok((name.to_owned(), text))
}

/// Liest den Inhalt und prüft Kennung und Version. `what` nennt, was erwartet wird.
pub(crate) fn document(text: &str, format: &str, what: &str) -> Result<Json, String> {
    let doc = json::parse(text).map_err(|e| format!("beschädigt ({e})"))?;
    if doc.get("format").and_then(Json::as_str) != Some(format) {
        return Err(format!("nicht als {what} gespeichert"));
    }
    match doc.get("version") {
        Some(Json::Number(v)) if *v == VERSION => Ok(doc),
        Some(Json::Number(v)) if *v > VERSION => Err("aus einem neueren Arpeo".into()),
        _ => Err("Version fehlt".into()),
    }
}

/// Die Reglerwerte im Feld `werte`.
pub(crate) fn values(doc: &Json) -> Result<Vec<(String, f32)>, String> {
    let Some(Json::Object(fields)) = doc.get("werte") else {
        return Err("Werte fehlen".into());
    };
    fields
        .iter()
        .map(|(name, value)| match value {
            Json::Number(v) if (*v as f32).is_finite() => Ok((name.clone(), *v as f32)),
            _ => Err(format!("{name} ist keine Zahl")),
        })
        .collect()
}

/// Hängt das Feld `werte` an, ein Regler je Zeile. `indent` steht vor der schließenden Klammer.
pub(crate) fn write_values(out: &mut String, values: &[(String, f32)], indent: &str) {
    out.push_str("\"werte\": {");
    let mut separator = "";
    for (name, value) in values.iter().filter(|(_, v)| v.is_finite()) {
        let _ = write!(out, "{separator}\n{indent}  {}: {value}", json::quote(name));
        separator = ",";
    }
    let _ = write!(out, "\n{indent}}}");
}
