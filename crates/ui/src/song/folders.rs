//! Abgelegte Ordner: aus jedem werden die Audio Dateien, die direkt darin liegen, nach Namen
//! sortiert. Unterordner bleiben außen vor. Liest das Dateisystem, nur für einen Hintergrund Task.

use std::cmp::Ordering;
use std::path::{Path, PathBuf};

use crate::dnd::is_audio_path;

/// So viele Audio Dateien kommen je Ablage höchstens aus Ordnern, die ersten nach Namen.
pub const MAX_FOLDER_FILES: usize = 64;

/// Eine Ablage ohne Ordner.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Expanded {
    /// Die Dateien, an der Stelle eines Ordners seine Audio Dateien.
    pub paths: Vec<PathBuf>,
    /// Was der Nutzer über die Ordner wissen muss.
    pub note: Option<String>,
}

/// Ersetzt jeden Ordner in `paths` durch seine Audio Dateien.
pub fn expand_folders(paths: Vec<PathBuf>) -> Expanded {
    let mut out = Expanded::default();
    let mut notes = Vec::new();
    let mut left = MAX_FOLDER_FILES;
    let mut skipped = 0;
    for path in paths {
        if !path.is_dir() {
            out.paths.push(path);
            continue;
        }
        let name = file_name(&path);
        match audio_files(&path) {
            None => notes.push(format!("Ordner „{name}“ nicht lesbar")),
            Some(files) if files.is_empty() => {
                notes.push(format!("keine Audio Dateien im Ordner „{name}“"));
            }
            Some(files) => {
                let taken = files.len().min(left);
                left -= taken;
                skipped += files.len() - taken;
                out.paths.extend(files.into_iter().take(taken));
            }
        }
    }
    if skipped > 0 {
        let noun = if skipped == 1 {
            "weitere Datei"
        } else {
            "weitere Dateien"
        };
        notes.push(format!(
            "{skipped} {noun} im Ordner nicht importiert (höchstens {MAX_FOLDER_FILES} je Ablage)"
        ));
    }
    out.note = (!notes.is_empty()).then(|| notes.join(", "));
    out
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .map_or_else(|| path.to_string_lossy(), |n| n.to_string_lossy())
        .into_owned()
}

/// Die Audio Dateien direkt in `dir`, ohne versteckte, sortiert. `None`: nicht lesbar.
fn audio_files(dir: &Path) -> Option<Vec<PathBuf>> {
    let mut files: Vec<(String, PathBuf)> = std::fs::read_dir(dir)
        .ok()?
        .flatten()
        .map(|entry| {
            (
                entry.file_name().to_string_lossy().into_owned(),
                entry.path(),
            )
        })
        .filter(|(name, path)| !name.starts_with('.') && is_audio_path(path) && path.is_file())
        .collect();
    files.sort_by(|(a, _), (b, _)| natural(a, b).then_with(|| a.cmp(b)));
    Some(files.into_iter().map(|(_, path)| path).collect())
}

/// Vergleicht Namen ohne Groß und Kleinschreibung und Zahlen nach ihrem Wert: "2" vor "10".
fn natural(a: &str, b: &str) -> Ordering {
    let (a, b) = (a.to_lowercase(), b.to_lowercase());
    let (mut a, mut b) = (a.as_str(), b.as_str());
    loop {
        let (x, y) = match (a.chars().next(), b.chars().next()) {
            (Some(x), Some(y)) => (x, y),
            (x, y) => return x.is_some().cmp(&y.is_some()),
        };
        let order = if x.is_ascii_digit() && y.is_ascii_digit() {
            let (m, n) = (digits(&mut a), digits(&mut b));
            // Ohne führende Nullen ist die längere Zahl die größere.
            m.len().cmp(&n.len()).then_with(|| m.cmp(n))
        } else {
            (a, b) = (&a[x.len_utf8()..], &b[y.len_utf8()..]);
            x.cmp(&y)
        };
        if order.is_ne() {
            return order;
        }
    }
}

/// Nimmt die Zahl am Anfang von `text` weg und gibt sie ohne führende Nullen zurück.
fn digits<'a>(text: &mut &'a str) -> &'a str {
    let end = text
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(text.len());
    let (number, rest) = text.split_at(end);
    *text = rest;
    number.trim_start_matches('0')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_names_count_by_value() {
        let mut names = [
            "Spur 10", "spur 2", "Spur 02b", "a", "10", "9", "Spur", "ä1",
        ];
        names.sort_by(|a, b| natural(a, b));
        let want = [
            "9", "10", "a", "Spur", "spur 2", "Spur 02b", "Spur 10", "ä1",
        ];
        assert_eq!(names, want);
    }
}
