//! Noten in gleiche Teile schneiden, etwa für Hi Hat Rolls.

use rustdaw_model::{Note, Tick};

use super::Edited;
use crate::piano_roll::notes::valid;

/// In so viele Teile lässt sich eine Note schneiden.
pub const PARTS: [u8; 5] = [2, 3, 4, 6, 8];

/// Zahl der Teile zur Zifferntaste, die mit Alt zerteilt.
pub fn parts_of(key: &str) -> Option<u8> {
    key.parse().ok().filter(|n| PARTS.contains(n))
}

/// Schneidet jede Note an `targets` in `parts` gleiche Teile mit derselben Tonhöhe und
/// Velocity. Geht die Länge nicht auf, unterscheiden sich die Teile um höchstens einen Tick,
/// ohne Lücke. Noten mit weniger Ticks als Teilen bleiben ganz. Gewählt sind danach alle Teile.
pub fn split(notes: &[Note], targets: &[usize], parts: u8) -> Edited {
    let idx = valid(notes, targets);
    let parts = u64::from(parts.max(1));
    let mut tagged: Vec<(Note, bool)> = Vec::with_capacity(notes.len());
    for (i, note) in notes.iter().enumerate() {
        let chosen = idx.binary_search(&i).is_ok();
        if !chosen || note.length.0 < parts {
            tagged.push((*note, chosen));
            continue;
        }
        let edge = |k: u64| {
            let at = u128::from(note.length.0) * u128::from(k) / u128::from(parts);
            u64::try_from(at).unwrap_or(note.length.0)
        };
        tagged.extend((0..parts).map(|k| {
            let piece = Note {
                start: note.start.saturating_add(Tick(edge(k))),
                length: Tick(edge(k + 1) - edge(k)),
                ..*note
            };
            (piece, true)
        }));
    }
    tagged.sort_by_key(|(n, _)| (n.start, n.pitch));
    Edited {
        selected: tagged
            .iter()
            .enumerate()
            .filter_map(|(i, (_, chosen))| chosen.then_some(i))
            .collect(),
        notes: tagged.into_iter().map(|(n, _)| n).collect(),
    }
}

#[cfg(test)]
mod tests;
