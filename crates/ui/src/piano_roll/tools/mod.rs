//! Werkzeuge der Piano Roll: Quantisieren mit Stärke und Swing, Humanisieren, Velocity
//! Werkzeuge, Legato, Arpeggio, Strum und Zerteilen. Reine Logik ohne gpui, die Ansicht macht aus
//! dem Ergebnis ein [`super::NotesEdit`].
//!
//! Jede Funktion bekommt die (sortierte) Notenliste, die Indizes der zu ändernden Noten
//! (`targets`) und die Indizes der aktuellen Auswahl (`selected`) und liefert eine neue,
//! sortierte Liste samt Auswahl zurück ([`Edited`]). Ungültige Indizes werden übersprungen.

use rustdaw_model::Note;

use super::notes::valid;

pub mod arp;
pub mod dialog;
pub mod humanize;
pub mod legato;
pub mod quantize;
pub mod split;
pub mod strum;
pub mod velocity;

/// Ergebnis eines Werkzeugs: neue sortierte Notenliste und die Auswahl darin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edited {
    /// Neue Notenliste, sortiert nach Anfang, dann Tonhöhe.
    pub notes: Vec<Note>,
    /// Indizes der gewählten Noten in `notes`, aufsteigend.
    pub selected: Vec<usize>,
}

/// Ersetzt Noten und sortiert neu, die Auswahl wandert mit.
///
/// `replace` enthält Paare aus Index in `notes` und neuer Note. `selected` sind Indizes in der
/// alten Liste. Auch gleiche Noten bleiben unterscheidbar, weil die Auswahl pro Note mitgeführt
/// wird und nicht über den Wert gesucht.
pub fn rebuild(notes: &[Note], replace: &[(usize, Note)], selected: &[usize]) -> Edited {
    let mut tagged: Vec<(Note, bool)> = notes
        .iter()
        .enumerate()
        .map(|(i, n)| (*n, selected.contains(&i)))
        .collect();
    for (index, note) in replace {
        if let Some(slot) = tagged.get_mut(*index) {
            slot.0 = *note;
        }
    }
    tagged.sort_by_key(|(n, _)| (n.start, n.pitch));
    Edited {
        selected: tagged
            .iter()
            .enumerate()
            .filter(|(_, (_, chosen))| *chosen)
            .map(|(i, _)| i)
            .collect(),
        notes: tagged.into_iter().map(|(n, _)| n).collect(),
    }
}

/// Die Indizes, auf die ein Werkzeug wirkt: die gültige Auswahl, wenn `only_selected` gilt und
/// es eine gibt, sonst alle Noten.
pub fn targets(notes: &[Note], selected: &[usize], only_selected: bool) -> Vec<usize> {
    let chosen = valid(notes, selected);
    if only_selected && !chosen.is_empty() {
        chosen
    } else {
        (0..notes.len()).collect()
    }
}

/// Die Akkorde unter `targets`: Gruppen aus mindestens zwei Noten mit gleichem Anfang, nach
/// Anfang geordnet, jede Gruppe aufsteigend nach Index. Ungültige Indizes fallen weg.
pub fn chords(notes: &[Note], targets: &[usize]) -> Vec<Vec<usize>> {
    let mut chosen = valid(notes, targets);
    chosen.sort_by_key(|i| (notes.get(*i).map(|n| n.start), *i));
    let mut groups: Vec<Vec<usize>> = Vec::new();
    for i in chosen {
        let start = notes.get(i).map(|n| n.start);
        let same = groups
            .last()
            .and_then(|g| g.first())
            .is_some_and(|first| notes.get(*first).map(|n| n.start) == start);
        match groups.last_mut() {
            Some(group) if same => group.push(i),
            _ => groups.push(vec![i]),
        }
    }
    groups.retain(|g| g.len() >= 2);
    groups
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::Tick;

    fn n(start: u64, pitch: u8, velocity: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(100),
            pitch,
            velocity,
        }
    }

    #[test]
    fn rebuild_replaces_sorts_and_moves_the_selection_along() {
        let notes = vec![n(0, 60, 80), n(100, 62, 80), n(200, 64, 80)];
        let out = rebuild(&notes, &[(0, n(300, 60, 80))], &[0, 2]);
        assert_eq!(
            out.notes,
            vec![n(100, 62, 80), n(200, 64, 80), n(300, 60, 80)]
        );
        assert_eq!(out.selected, vec![1, 2]);
    }

    #[test]
    fn rebuild_keeps_equal_notes_apart() {
        let notes = vec![n(0, 60, 80), n(0, 60, 80)];
        let out = rebuild(&notes, &[(1, n(0, 60, 90))], &[1]);
        assert_eq!(out.notes.len(), 2);
        assert_eq!(out.selected.len(), 1);
        let picked = out.selected.first().and_then(|i| out.notes.get(*i));
        assert_eq!(picked.map(|x| x.velocity), Some(90));
    }

    #[test]
    fn rebuild_skips_invalid_indices() {
        let notes = vec![n(0, 60, 80)];
        let out = rebuild(&notes, &[(5, n(9, 60, 80))], &[7]);
        assert_eq!(out.notes, notes);
        assert!(out.selected.is_empty());
    }

    #[test]
    fn targets_take_the_selection_or_everything() {
        let notes = vec![n(0, 60, 80), n(100, 62, 80), n(200, 64, 80)];
        assert_eq!(targets(&notes, &[2, 0, 9], true), vec![0, 2]);
        assert_eq!(targets(&notes, &[], true), vec![0, 1, 2]);
        assert_eq!(targets(&notes, &[1], false), vec![0, 1, 2]);
    }

    #[test]
    fn chords_group_targets_with_the_same_start() {
        let notes = vec![
            n(0, 60, 80),
            n(0, 64, 80),
            n(0, 67, 80),
            n(100, 62, 80),
            n(200, 60, 80),
            n(200, 65, 80),
        ];
        assert_eq!(
            chords(&notes, &[0, 1, 2, 3, 4, 5]),
            vec![vec![0, 1, 2], vec![4, 5]]
        );
        // Nur Ziele zählen, eine allein gebliebene Note ist kein Akkord.
        assert_eq!(chords(&notes, &[2, 0, 4, 9]), vec![vec![0, 2]]);
        assert!(chords(&notes, &[]).is_empty());
        assert!(chords(&[], &[0, 1]).is_empty());
    }
}
