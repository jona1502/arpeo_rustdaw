//! Akkord Spur (ADR 0042): Akkorde und Tonarten auf der Zeitleiste, als Zahlen.
//!
//! `model` kennt weder Namen noch Töne. Was [`ChordSym::kind`] bedeutet, legt die feste Tabelle
//! `ChordQuality::ALL` in `analysis::theory` fest.

use serde::{Deserialize, Serialize};

use crate::id::ChordId;
use crate::project::Project;
use crate::time::Tick;

/// Zahl der Tonklassen, sie laufen von 0 (C) bis 11 (H).
pub(crate) const PITCH_CLASSES: u8 = 12;

/// `pitch` um `semitones` Halbtöne verschoben, als Tonklasse.
fn shifted(pitch: u8, semitones: i32) -> u8 {
    let classes = i32::from(PITCH_CLASSES);
    let moved = (i32::from(pitch % PITCH_CLASSES) + semitones.rem_euclid(classes)) % classes;
    u8::try_from(moved).unwrap_or(0)
}

/// Ein Akkord als Zahlen.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct ChordSym {
    /// Grundton als Tonklasse.
    #[serde(default)]
    pub root: u8,
    /// Akkordart: Index in die Tabelle, nur anhängen, nie umordnen. Ein unbekannter Wert (aus
    /// einem neueren Programm) bleibt beim Speichern erhalten.
    #[serde(default)]
    pub kind: u8,
    /// Basston eines Slash Akkords als Tonklasse.
    #[serde(default)]
    pub bass: Option<u8>,
}

impl ChordSym {
    /// Der Akkord um `semitones` Halbtöne verschoben, die Art bleibt.
    #[must_use]
    pub fn transposed(self, semitones: i32) -> Self {
        Self {
            root: shifted(self.root, semitones),
            kind: self.kind,
            bass: self.bass.map(|b| shifted(b, semitones)),
        }
    }
}

/// Ein Akkord mit Dauer. Lücken zwischen Ereignissen sind erlaubt, Überlappungen nicht.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChordEvent {
    /// Kennung, im Projekt eindeutig.
    pub id: ChordId,
    /// Beginn auf der Zeitleiste.
    #[serde(default)]
    pub start: Tick,
    /// Dauer.
    #[serde(default)]
    pub length: Tick,
    /// `None` ist "kein Akkord", eine gewollte Pause.
    #[serde(default)]
    pub chord: Option<ChordSym>,
}

impl ChordEvent {
    /// Das Ende (exklusiv), sättigt.
    #[must_use]
    pub fn end(&self) -> Tick {
        self.start.saturating_add(self.length)
    }
}

/// Geschlecht einer Tonart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum KeyMode {
    /// Dur.
    #[default]
    Major,
    /// Moll.
    Minor,
}

/// Ab `at` gilt diese Tonart.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct KeyChange {
    /// Ab wann.
    #[serde(default)]
    pub at: Tick,
    /// Grundton als Tonklasse.
    #[serde(default)]
    pub tonic: u8,
    /// Dur oder Moll.
    #[serde(default)]
    pub mode: KeyMode,
}

impl KeyChange {
    /// Die Tonart um `semitones` Halbtöne verschoben, Stelle und Geschlecht bleiben.
    #[must_use]
    pub fn transposed(self, semitones: i32) -> Self {
        Self {
            tonic: shifted(self.tonic, semitones),
            ..self
        }
    }
}

/// Sortiert nach Beginn, kürzt jeden Akkord auf den Beginn des nächsten und entfernt leere.
/// Von zweien an derselben Stelle gewinnt der spätere. `true`, wenn sich etwas geändert hat.
pub(crate) fn tidy_chords(events: &mut Vec<ChordEvent>) -> bool {
    let before = events.clone();
    events.sort_by_key(|e| e.start);
    let mut next_start = None;
    for event in events.iter_mut().rev() {
        if let Some(next) = next_start
            && event.end() > next
        {
            event.length = next.saturating_sub(event.start);
        }
        next_start = Some(event.start);
    }
    events.retain(|e| e.length > Tick::ZERO);
    *events != before
}

/// Sortiert die Tonart Wechsel; von zweien an derselben Stelle bleibt der spätere. `true`, wenn
/// sich etwas geändert hat.
pub(crate) fn tidy_keys(keys: &mut Vec<KeyChange>) -> bool {
    let before = keys.clone();
    keys.sort_by_key(|k| k.at);
    keys.reverse();
    keys.dedup_by_key(|k| k.at);
    keys.reverse();
    *keys != before
}

impl Project {
    /// Setzt einen Akkord von `start` mit `length`. Was im Bereich liegt, weicht: ganz
    /// überdeckte Akkorde fallen weg, angeschnittene werden gekürzt, ein umschließender wird
    /// in zwei geteilt. `None` bei leerem Bereich.
    pub fn insert_chord(
        &mut self,
        start: Tick,
        length: Tick,
        chord: Option<ChordSym>,
    ) -> Option<ChordId> {
        let end = start.saturating_add(length);
        if end <= start {
            return None;
        }
        let mut kept = Vec::with_capacity(self.chords.len() + 2);
        for event in std::mem::take(&mut self.chords) {
            if event.end() <= start || event.start >= end {
                kept.push(event);
                continue;
            }
            let left = event.start < start;
            if left {
                kept.push(ChordEvent {
                    length: start.saturating_sub(event.start),
                    ..event
                });
            }
            if event.end() > end {
                kept.push(ChordEvent {
                    id: if left { self.next_chord_id() } else { event.id },
                    start: end,
                    length: event.end().saturating_sub(end),
                    chord: event.chord,
                });
            }
        }
        let id = self.next_chord_id();
        kept.push(ChordEvent {
            id,
            start,
            length,
            chord,
        });
        kept.sort_by_key(|e| e.start);
        self.chords = kept;
        Some(id)
    }

    /// Der Akkord an der Stelle `at`.
    #[must_use]
    pub fn chord_at(&self, at: Tick) -> Option<&ChordEvent> {
        self.chords.iter().find(|e| e.start <= at && at < e.end())
    }

    /// Setzt einen Tonart Wechsel, ein vorhandener an derselben Stelle wird ersetzt.
    pub fn set_key(&mut self, key: KeyChange) {
        self.keys.push(key);
        tidy_keys(&mut self.keys);
    }

    /// Die Tonart, die an der Stelle `at` gilt.
    #[must_use]
    pub fn key_at(&self, at: Tick) -> Option<&KeyChange> {
        self.keys.iter().filter(|k| k.at <= at).max_by_key(|k| k.at)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sym(root: u8) -> Option<ChordSym> {
        Some(ChordSym {
            root,
            kind: 0,
            bass: None,
        })
    }

    fn spans(p: &Project) -> Vec<(u64, u64, u8)> {
        p.chords
            .iter()
            .map(|e| (e.start.0, e.length.0, e.chord.map_or(99, |c| c.root)))
            .collect()
    }

    fn project(spans: &[(u64, u64, u8)]) -> Project {
        let mut p = Project::new("x");
        for &(start, length, root) in spans {
            p.insert_chord(Tick(start), Tick(length), sym(root));
        }
        p
    }

    #[test]
    fn inserting_keeps_the_events_sorted_and_allows_gaps() {
        let p = project(&[(2000, 500, 2), (0, 1000, 0)]);
        assert_eq!(spans(&p), [(0, 1000, 0), (2000, 500, 2)]);
        assert_eq!(p.chord_at(Tick(999)).map(|e| e.start), Some(Tick(0)));
        assert_eq!(p.chord_at(Tick(1000)), None);
    }

    #[test]
    fn inserting_cuts_what_it_overlaps() {
        let mut p = project(&[(0, 1000, 0), (1000, 1000, 1), (2000, 1000, 2)]);
        p.insert_chord(Tick(500), Tick(2000), sym(7));
        assert_eq!(spans(&p), [(0, 500, 0), (500, 2000, 7), (2500, 500, 2)]);
        p.insert_chord(Tick(1000), Tick(500), None);
        assert_eq!(
            spans(&p),
            [
                (0, 500, 0),
                (500, 500, 7),
                (1000, 500, 99),
                (1500, 1000, 7),
                (2500, 500, 2)
            ]
        );
        let mut ids: Vec<_> = p.chords.iter().map(|e| e.id).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), 5, "auch das abgetrennte Stück hat eine eigene");
    }

    #[test]
    fn an_empty_range_inserts_nothing() {
        let mut p = project(&[(0, 1000, 0)]);
        assert_eq!(p.insert_chord(Tick(100), Tick(0), sym(1)), None);
        assert_eq!(spans(&p), [(0, 1000, 0)]);
    }

    #[test]
    fn transposing_wraps_around_the_octave_in_both_directions() {
        let chord = ChordSym {
            root: 11,
            kind: 9,
            bass: Some(2),
        };
        let up = chord.transposed(2);
        assert_eq!((up.root, up.kind, up.bass), (1, 9, Some(4)));
        assert_eq!(up.transposed(-14), chord);
        let key = KeyChange {
            at: Tick(5),
            tonic: 0,
            mode: KeyMode::Minor,
        };
        let down = key.transposed(-1);
        assert_eq!(
            (down.at, down.tonic, down.mode),
            (Tick(5), 11, KeyMode::Minor)
        );
        assert_eq!(chord.transposed(i32::MIN).transposed(i32::MIN).kind, 9);
    }

    #[test]
    fn a_key_holds_from_its_position_until_the_next() {
        let mut p = Project::new("x");
        let key = |at, tonic| KeyChange {
            at: Tick(at),
            tonic,
            mode: KeyMode::Major,
        };
        p.set_key(key(3840, 7));
        p.set_key(key(0, 0));
        p.set_key(key(3840, 5));
        assert_eq!(p.keys.len(), 2);
        assert_eq!(p.key_at(Tick(100)).map(|k| k.tonic), Some(0));
        assert_eq!(p.key_at(Tick(3840)).map(|k| k.tonic), Some(5));
        p.keys.remove(0);
        assert_eq!(p.key_at(Tick(100)), None);
    }
}
