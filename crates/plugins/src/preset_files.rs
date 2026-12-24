//! Presets, die als Dateien neben den Plugins liegen (ADR 0065).

use std::collections::HashSet;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

/// Tiefste Ordner Ebene unter einem Suchordner.
const MAX_DEPTH: usize = 8;
/// So lange darf die ganze Suche dauern. Solange beantwortet das Plugin nichts anderes, und die DAW
/// hält es irgendwann für hängend. Der Rest fehlt in der Liste.
pub(crate) const SEARCH_TIME: Duration = Duration::from_secs(5);
/// So viele Einträge sieht eine Suche höchstens an.
const MAX_ENTRIES: usize = 50_000;

/// Alle Dateien unter `roots`, für die `wanted` gilt, nach Pfad sortiert. Ein Eintrag von `roots`
/// darf selbst eine Datei sein, die zählt immer. Links zählen, Schleifen daraus nicht. Nach `until`
/// bleibt es bei dem, was bis dahin gefunden ist, die ersten Orte kommen zuerst dran.
pub(crate) fn files(
    roots: &[PathBuf],
    until: Instant,
    wanted: impl Fn(&Path) -> bool,
) -> Vec<PathBuf> {
    let mut left = MAX_ENTRIES;
    let mut seen = HashSet::new();
    let mut open: Vec<(PathBuf, usize)> = roots.iter().rev().map(|r| (r.clone(), 0)).collect();
    let mut found = Vec::new();
    while let Some((path, depth)) = open.pop() {
        if left == 0 || Instant::now() >= until {
            break;
        }
        left -= 1;
        // Folgt Links, ein kaputter fällt hier weg.
        let Ok(meta) = std::fs::metadata(&path) else {
            continue;
        };
        if meta.is_file() {
            if depth == 0 || wanted(&path) {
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

/// Länge des Kopfs einer `.vstpreset` Datei: Kennung, Version, Plugin und Stelle der Liste.
const HEADER: usize = 48;

/// Die `.vstpreset` Dateien unter `roots` für das Plugin mit der Kennung `id`.
pub(crate) fn vst_presets(roots: &[PathBuf], id: &str) -> Vec<PathBuf> {
    files(roots, Instant::now() + SEARCH_TIME, |path| {
        let named = path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("vstpreset"));
        let mut head = [0u8; HEADER];
        let read = named && File::open(path).is_ok_and(|mut f| f.read_exact(&mut head).is_ok());
        read && is_for(&head, id)
    })
}

fn is_for(head: &[u8], id: &str) -> bool {
    let class = head.get(8..40);
    head.starts_with(b"VST3") && class.is_some_and(|c| c.eq_ignore_ascii_case(id.as_bytes()))
}

/// Der Zustand von Prozessor und Bedienung aus einer `.vstpreset` Datei. Der zweite darf fehlen.
pub(crate) fn vst_states<'a>(file: &'a [u8], id: &str) -> Result<(&'a [u8], &'a [u8]), String> {
    if !is_for(file, id) {
        return Err("Preset ist nicht für dieses Plugin".into());
    }
    let (mut sound, mut view) = (None, None);
    let mut read = || {
        let list = file.get(usize::try_from(long(file, 40)?).ok()?..)?;
        let count = list.strip_prefix(b"List")?.first_chunk::<4>()?;
        for entry in 0..usize::try_from(i32::from_le_bytes(*count)).ok()? {
            let entry = list.get(8 + entry * 20..)?.first_chunk::<20>()?;
            let slot = match &entry[..4] {
                b"Comp" => &mut sound,
                b"Cont" => &mut view,
                _ => continue,
            };
            let start = usize::try_from(long(entry, 4)?).ok()?;
            let end = start.checked_add(usize::try_from(long(entry, 12)?).ok()?)?;
            *slot = Some(file.get(start..end)?);
        }
        Some(())
    };
    let complete = read();
    let sound = complete.and(sound).ok_or("Preset ist beschädigt")?;
    Ok((sound, view.unwrap_or_default()))
}

fn long(bytes: &[u8], at: usize) -> Option<i64> {
    let bytes = bytes.get(at..)?.first_chunk::<8>()?;
    Some(i64::from_le_bytes(*bytes))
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

    fn dir(name: &str) -> PathBuf {
        let name = format!("arpeo-presets-{}-{name}", std::process::id());
        let dir = std::env::temp_dir().join(name);
        std::fs::create_dir_all(dir.join("tief")).unwrap();
        for file in ["b.x", "tief/a.x", "tief/c.y"] {
            std::fs::write(dir.join(file), "").unwrap();
        }
        dir
    }

    #[test]
    fn a_search_ends_in_time_and_takes_named_files_as_they_are() {
        let dir = dir("suche");
        let wanted = |p: &Path| p.extension().is_some_and(|e| e == "x");
        let roots = [dir.join("tief/c.y"), dir.clone(), dir.join("fehlt")];
        let late = Instant::now() + SEARCH_TIME;
        let found = files(&roots, late, wanted);
        let want = ["b.x", "tief/a.x", "tief/c.y"].map(|f| dir.join(f));
        assert_eq!(
            found, want,
            "eine genannte Datei gilt auch ohne passende Endung"
        );
        assert!(files(&roots, Instant::now(), wanted).is_empty());
        let _ = std::fs::remove_dir_all(dir);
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
