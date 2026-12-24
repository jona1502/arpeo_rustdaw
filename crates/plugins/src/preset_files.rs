//! Presets, die als Dateien neben den Plugins liegen (ADR 0065).

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Tiefste Ordner Ebene unter einem Suchordner.
const MAX_DEPTH: usize = 8;
/// So viele Einträge sieht eine Suche höchstens an.
const MAX_ENTRIES: usize = 50_000;

/// Alle Dateien unter `roots`, für die `wanted` gilt, nach Pfad sortiert. Ein Eintrag von `roots`
/// darf selbst eine Datei sein. Links zählen, Schleifen daraus nicht.
pub(crate) fn files(roots: &[PathBuf], wanted: impl Fn(&Path) -> bool) -> Vec<PathBuf> {
    let mut left = MAX_ENTRIES;
    let mut seen = HashSet::new();
    let mut open: Vec<(PathBuf, usize)> = roots.iter().map(|r| (r.clone(), 0)).collect();
    let mut found = Vec::new();
    while let Some((path, depth)) = open.pop() {
        if left == 0 {
            break;
        }
        left -= 1;
        // Folgt Links, ein kaputter fällt hier weg.
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.is_file() {
            if wanted(&path) {
                found.push(path);
            }
        } else if meta.is_dir() && depth <= MAX_DEPTH {
            let fresh = path.canonicalize().is_ok_and(|real| seen.insert(real));
            let entries = fresh.then(|| std::fs::read_dir(&path).ok()).flatten();
            let entries = entries.into_iter().flatten().flatten();
            open.extend(entries.map(|e| (e.path(), depth + 1)));
        }
    }
    found.sort();
    found.dedup();
    found
}

/// Der Name einer Datei ohne Endung.
pub(crate) fn stem(path: &Path) -> String {
    let stem = path.file_stem().unwrap_or(path.as_os_str());
    stem.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn preset(id: &str, chunks: &[(&[u8; 4], i64, i64)], data: &[u8]) -> Vec<u8> {
        let mut out = b"VST3\x01\0\0\0".to_vec();
        out.extend(id.as_bytes());
        out.extend((48 + data.len() as i64).to_le_bytes());
        out.extend(data);
        out.extend(b"List");
        out.extend((chunks.len() as i32).to_le_bytes());
        for (id, offset, size) in chunks {
            out.extend(*id);
            out.extend(offset.to_le_bytes());
            out.extend(size.to_le_bytes());
        }
        out
    }

    const ID: &str = "0123456789ABCDEF0123456789ABCDEF";

    #[test]
    fn both_states_are_found_in_a_vst_preset() {
        let chunks: [(&[u8; 4], i64, i64); 3] =
            [(b"Comp", 48, 3), (b"Cont", 51, 2), (b"Info", 0, 9)];
        let file = preset(&ID.to_lowercase(), &chunks, b"abcde");
        assert_eq!(vst_states(&file, ID), Ok((&b"abc"[..], &b"de"[..])));
        assert!(vst_states(&file, "00").is_err(), "fremdes Plugin");
        let only = preset(ID, &chunks[..1], b"abcde");
        assert_eq!(vst_states(&only, ID), Ok((&b"abc"[..], &b""[..])));
    }

    #[test]
    fn a_broken_vst_preset_is_refused() {
        let good = preset(ID, &[(b"Comp", 48, 5)], b"abcde");
        for end in 0..good.len() {
            assert!(vst_states(&good[..end], ID).is_err(), "bis {end}");
        }
        for (offset, size) in [(48, -1), (-1, 5), (48, i64::MAX), (i64::MAX, 5), (9999, 1)] {
            let file = preset(ID, &[(b"Comp", offset, size)], b"abcde");
            assert!(vst_states(&file, ID).is_err(), "{offset} {size}");
        }
        assert!(vst_states(&preset(ID, &[(b"Cont", 48, 5)], b"abcde"), ID).is_err());
        let mut many = good;
        let count = many.len() - 24;
        many[count..count + 4].copy_from_slice(&i32::MAX.to_le_bytes());
        assert!(vst_states(&many, ID).is_err());
    }
}
