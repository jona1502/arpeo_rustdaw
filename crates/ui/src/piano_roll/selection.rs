//! Auswahl der Piano Roll: Gummiband, Umschalten, alle Noten einer Tonhöhe. Reine Logik ohne gpui.
//!
//! Alle Funktionen liefern aufsteigende Indizes in der (sortierten) Notenliste ohne Doppelte.

use rustdaw_model::{Note, Tick};

/// Rechteck im Notenraster: Zeitspanne und Tonhöhen, beide Grenzen eingeschlossen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NoteRect {
    /// Beginn der Zeitspanne.
    pub from: Tick,
    /// Ende der Zeitspanne.
    pub to: Tick,
    /// Tiefste Tonhöhe.
    pub low: u8,
    /// Höchste Tonhöhe.
    pub high: u8,
}

impl NoteRect {
    /// Rechteck aus zwei beliebigen Ecken, die Reihenfolge ist egal.
    pub fn from_corners(a: (Tick, u8), b: (Tick, u8)) -> Self {
        Self {
            from: a.0.min(b.0),
            to: a.0.max(b.0),
            low: a.1.min(b.1),
            high: a.1.max(b.1),
        }
    }
}

/// Alle Noten, die das Rechteck berühren: gleiche Zeile und die Notenspanne schneidet die
/// Zeitspanne des Rechtecks.
pub fn in_rect(notes: &[Note], rect: NoteRect) -> Vec<usize> {
    notes
        .iter()
        .enumerate()
        .filter(|(_, n)| {
            n.pitch >= rect.low
                && n.pitch <= rect.high
                && n.start <= rect.to
                && n.start.saturating_add(n.length) > rect.from
        })
        .map(|(i, _)| i)
        .collect()
}

/// Fügt `added` zu `selected` hinzu.
pub fn union(selected: &[usize], added: &[usize]) -> Vec<usize> {
    let mut out: Vec<usize> = selected.iter().chain(added).copied().collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// Schaltet `index` in der Auswahl um: war er drin, fällt er raus, sonst kommt er dazu.
pub fn toggle(selected: &[usize], index: usize) -> Vec<usize> {
    if selected.contains(&index) {
        selected.iter().copied().filter(|i| *i != index).collect()
    } else {
        union(selected, &[index])
    }
}

/// Alle Noten mit der Tonhöhe `pitch`, die in einem Clip der Länge `clip_len` beginnen.
pub fn of_pitch(notes: &[Note], pitch: u8, clip_len: Tick) -> Vec<usize> {
    notes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.pitch == pitch && n.start < clip_len)
        .map(|(i, _)| i)
        .collect()
}

/// Ein laufendes Gummiband: Anfasspunkt, Auswahl davor und ob es zu ihr hinzufügt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Band {
    /// Ecke, an der der Zug begann: Tick und Tonhöhe.
    pub origin: (Tick, u8),
    /// Auswahl beim Anfassen, sie bleibt bei `additive`.
    pub base: Vec<usize>,
    /// Mit Umschalt: die Treffer kommen zur bisherigen Auswahl dazu, sonst ersetzen sie sie.
    pub additive: bool,
}

impl Band {
    /// Das Rechteck bis zum Zeigerstand `to`.
    pub fn rect(&self, to: (Tick, u8)) -> NoteRect {
        NoteRect::from_corners(self.origin, to)
    }

    /// Die Auswahl, wenn der Zeiger bei `to` steht.
    pub fn selection(&self, notes: &[Note], to: (Tick, u8)) -> Vec<usize> {
        let hits = in_rect(notes, self.rect(to));
        if self.additive {
            union(&self.base, &hits)
        } else {
            hits
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(start: u64, length: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity: 90,
        }
    }

    fn rect(from: u64, to: u64, low: u8, high: u8) -> NoteRect {
        NoteRect {
            from: Tick(from),
            to: Tick(to),
            low,
            high,
        }
    }

    #[test]
    fn corners_in_any_order_give_the_same_rectangle() {
        let a = NoteRect::from_corners((Tick(10), 70), (Tick(50), 60));
        let b = NoteRect::from_corners((Tick(50), 60), (Tick(10), 70));
        assert_eq!(a, b);
        assert_eq!(a, rect(10, 50, 60, 70));
    }

    #[test]
    fn the_rubber_band_takes_notes_it_touches() {
        let notes = vec![
            n(0, 100, 60),
            n(100, 100, 62),
            n(300, 100, 64),
            n(0, 100, 80),
        ];
        // Berührt Note 0 (Ende 100 liegt vor `from`? nein: 100 ist exklusiv) und Note 1.
        assert_eq!(in_rect(&notes, rect(50, 150, 60, 62)), vec![0, 1]);
        // Nur die Zeile 64 weit rechts.
        assert_eq!(in_rect(&notes, rect(250, 350, 64, 64)), vec![2]);
        // Zeile und Zeit müssen beide passen.
        assert!(in_rect(&notes, rect(0, 50, 70, 75)).is_empty());
        assert!(in_rect(&notes, rect(500, 600, 60, 80)).is_empty());
    }

    #[test]
    fn a_note_ending_exactly_at_the_left_edge_is_not_touched() {
        let notes = vec![n(0, 100, 60)];
        assert!(in_rect(&notes, rect(100, 200, 60, 60)).is_empty());
        // Ein Rechteck genau am Anfang trifft.
        assert_eq!(in_rect(&notes, rect(0, 0, 60, 60)), vec![0]);
    }

    #[test]
    fn union_merges_sorted_without_duplicates() {
        assert_eq!(union(&[3, 1], &[2, 3, 5]), vec![1, 2, 3, 5]);
        assert_eq!(union(&[], &[]), Vec::<usize>::new());
    }

    #[test]
    fn toggle_adds_and_removes() {
        assert_eq!(toggle(&[1, 4], 2), vec![1, 2, 4]);
        assert_eq!(toggle(&[1, 2, 4], 2), vec![1, 4]);
        assert_eq!(toggle(&[], 0), vec![0]);
        assert!(toggle(&[0], 0).is_empty());
    }

    #[test]
    fn of_pitch_takes_every_note_in_that_row() {
        let notes = vec![n(0, 10, 60), n(10, 10, 62), n(20, 10, 60), n(30, 10, 61)];
        assert_eq!(of_pitch(&notes, 60, Tick(100)), vec![0, 2]);
        assert!(of_pitch(&notes, 99, Tick(100)).is_empty());
        // Hinter dem Clipende (gekürzter Clip) klingt nichts, dort wird auch nichts gewählt.
        assert_eq!(of_pitch(&notes, 60, Tick(20)), vec![0]);
    }

    #[test]
    fn a_band_replaces_the_selection_without_shift() {
        let notes = vec![n(0, 100, 60), n(0, 100, 64), n(500, 100, 60)];
        let band = Band {
            origin: (Tick(0), 59),
            base: vec![2],
            additive: false,
        };
        assert_eq!(band.selection(&notes, (Tick(50), 61)), vec![0]);
        // Zurück auf den Anfasspunkt: nichts getroffen, die alte Auswahl ist auch weg.
        assert!(band.selection(&notes, (Tick(0), 59)).is_empty());
    }

    #[test]
    fn a_band_with_shift_keeps_the_old_selection() {
        let notes = vec![n(0, 100, 60), n(0, 100, 64), n(500, 100, 60)];
        let band = Band {
            origin: (Tick(0), 63),
            base: vec![2],
            additive: true,
        };
        assert_eq!(band.selection(&notes, (Tick(50), 65)), vec![1, 2]);
        assert_eq!(band.selection(&notes, (Tick(0), 63)), vec![2]);
    }

    #[test]
    fn the_band_rectangle_works_in_every_drag_direction() {
        let band = Band {
            origin: (Tick(100), 64),
            base: Vec::new(),
            additive: false,
        };
        assert_eq!(band.rect((Tick(20), 60)), rect(20, 100, 60, 64));
    }
}
