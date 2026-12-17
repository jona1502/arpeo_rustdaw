//! Arpeggio: macht aus Akkorden (Noten mit gleichem Anfang) eine Folge einzelner Noten über die
//! Länge des Akkords.
//!
//! Die Tonhöhen des Akkords bilden aufsteigend eine Leiter, über `octaves` Oktaven wiederholt
//! (Tonhöhen über 127 fallen weg). Das Muster läuft diese Leiter im Takt der Rate ab, bis die
//! längste Note des Akkords endet. Jede neue Note bekommt die Velocity ihrer Ausgangsnote. Der
//! Zufall kommt aus dem Generator des Humanisierens, damit dasselbe Muster mit demselben
//! Startwert dieselben Noten ergibt.

use rustdaw_model::{Note, PPQ, Tick};

use super::humanize::Rng;
use super::{Edited, chords};

/// Kleinstes Gate in Prozent.
pub const MIN_GATE: u8 = 5;
/// Größtes Gate in Prozent.
pub const MAX_GATE: u8 = 100;
/// Größte Zahl Oktaven.
pub const MAX_OCTAVES: u8 = 3;

/// Reihenfolge, in der das Arpeggio die Leiter abläuft.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArpPattern {
    /// Von unten nach oben, dann wieder von unten.
    Up,
    /// Von oben nach unten, dann wieder von oben.
    Down,
    /// Hoch und wieder runter, ohne die Enden doppelt zu spielen.
    UpDown,
    /// Zufällig aus der Leiter, mit festem Startwert.
    Random,
}

impl ArpPattern {
    /// Alle Muster in der Reihenfolge des Dialogs.
    pub const ALL: [ArpPattern; 4] = [
        ArpPattern::Up,
        ArpPattern::Down,
        ArpPattern::UpDown,
        ArpPattern::Random,
    ];

    /// Deutscher Name für den Dialog.
    pub fn label(self) -> &'static str {
        match self {
            ArpPattern::Up => "Aufwärts",
            ArpPattern::Down => "Abwärts",
            ArpPattern::UpDown => "Auf und ab",
            ArpPattern::Random => "Zufall",
        }
    }
}

/// Abstand der Arpeggio Noten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArpRate {
    /// Achtel.
    Eighth,
    /// Sechzehntel.
    Sixteenth,
    /// Zweiunddreißigstel.
    ThirtySecond,
    /// Achteltriolen.
    EighthTriplet,
    /// Sechzehnteltriolen.
    SixteenthTriplet,
}

impl ArpRate {
    /// Alle Raten in der Reihenfolge des Dialogs.
    pub const ALL: [ArpRate; 5] = [
        ArpRate::Eighth,
        ArpRate::Sixteenth,
        ArpRate::ThirtySecond,
        ArpRate::EighthTriplet,
        ArpRate::SixteenthTriplet,
    ];

    /// Abstand in Ticks.
    pub fn ticks(self) -> u64 {
        match self {
            ArpRate::Eighth => PPQ / 2,
            ArpRate::Sixteenth => PPQ / 4,
            ArpRate::ThirtySecond => PPQ / 8,
            ArpRate::EighthTriplet => PPQ / 3,
            ArpRate::SixteenthTriplet => PPQ / 6,
        }
    }

    /// Name für den Dialog.
    pub fn label(self) -> &'static str {
        match self {
            ArpRate::Eighth => "1/8",
            ArpRate::Sixteenth => "1/16",
            ArpRate::ThirtySecond => "1/32",
            ArpRate::EighthTriplet => "1/8 T",
            ArpRate::SixteenthTriplet => "1/16 T",
        }
    }
}

/// Einstellungen des Arpeggios.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ArpOptions {
    /// Reihenfolge.
    pub pattern: ArpPattern,
    /// Abstand der Noten.
    pub rate: ArpRate,
    /// Länge jeder Note in Prozent der Rate, [`MIN_GATE`] bis [`MAX_GATE`].
    pub gate: u8,
    /// Oktaven der Leiter, 1 bis [`MAX_OCTAVES`].
    pub octaves: u8,
    /// Startwert für [`ArpPattern::Random`].
    pub seed: u64,
}

/// Die Leiter eines Akkords: Tonhöhe und Velocity, aufsteigend, über `octaves` Oktaven.
pub fn ladder(_chord: &[Note], _octaves: u8) -> Vec<(u8, u8)> {
    Vec::new()
}

/// Die ersten `steps` Stufen des Musters als Positionen in einer Leiter der Länge `len`.
pub fn pattern_indices(_pattern: ArpPattern, _len: usize, _steps: usize, _seed: u64) -> Vec<usize> {
    Vec::new()
}

/// Macht aus jedem Akkord unter `targets` ein Arpeggio, `selected` ist die Auswahl.
///
/// Einzelne Noten bleiben, wie sie sind. Die neuen Noten eines Akkords sind gewählt, wenn eine
/// seiner Noten gewählt war, die übrige Auswahl bleibt.
pub fn arpeggiate(
    notes: &[Note],
    _targets: &[usize],
    selected: &[usize],
    _opts: ArpOptions,
) -> Edited {
    let _ = (chords, Rng::new(0), Tick::ZERO);
    super::rebuild(notes, &[], selected)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(start: u64, length: u64, pitch: u8, velocity: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity,
        }
    }

    fn opts(pattern: ArpPattern, rate: ArpRate) -> ArpOptions {
        ArpOptions {
            pattern,
            rate,
            gate: 100,
            octaves: 1,
            seed: 1,
        }
    }

    /// C Dur über eine Viertel ab Tick 0, Velocity je Ton verschieden.
    fn triad() -> Vec<Note> {
        vec![n(0, 960, 60, 90), n(0, 960, 64, 80), n(0, 960, 67, 70)]
    }

    fn all(notes: &[Note]) -> Vec<usize> {
        (0..notes.len()).collect()
    }

    fn pitches(notes: &[Note]) -> Vec<u8> {
        notes.iter().map(|x| x.pitch).collect()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn rates_have_their_tick_lengths() {
        let ticks: Vec<u64> = ArpRate::ALL.iter().map(|r| r.ticks()).collect();
        assert_eq!(ticks, vec![480, 240, 120, 320, 160]);
        assert_eq!(ArpRate::EighthTriplet.label(), "1/8 T");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_ladder_is_sorted_and_spans_the_octaves_up_to_127() {
        let chord = vec![n(0, 10, 67, 70), n(0, 10, 60, 90), n(0, 10, 64, 80)];
        assert_eq!(ladder(&chord, 1), vec![(60, 90), (64, 80), (67, 70)]);
        assert_eq!(
            ladder(&chord, 2),
            vec![(60, 90), (64, 80), (67, 70), (72, 90), (76, 80), (79, 70)]
        );
        let high = vec![n(0, 10, 120, 50), n(0, 10, 124, 60)];
        assert_eq!(ladder(&high, 3), vec![(120, 50), (124, 60)]);
        // Null Oktaven zählt als eine.
        assert_eq!(ladder(&chord, 0).len(), 3);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn patterns_walk_the_ladder() {
        assert_eq!(
            pattern_indices(ArpPattern::Up, 3, 7, 0),
            vec![0, 1, 2, 0, 1, 2, 0]
        );
        assert_eq!(
            pattern_indices(ArpPattern::Down, 3, 7, 0),
            vec![2, 1, 0, 2, 1, 0, 2]
        );
        assert_eq!(
            pattern_indices(ArpPattern::UpDown, 3, 9, 0),
            vec![0, 1, 2, 1, 0, 1, 2, 1, 0]
        );
        assert_eq!(
            pattern_indices(ArpPattern::UpDown, 2, 4, 0),
            vec![0, 1, 0, 1]
        );
        assert_eq!(pattern_indices(ArpPattern::UpDown, 1, 3, 0), vec![0, 0, 0]);
        assert!(pattern_indices(ArpPattern::Up, 0, 4, 0).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn random_is_seeded_in_range_and_deterministic() {
        let a = pattern_indices(ArpPattern::Random, 5, 64, 42);
        let b = pattern_indices(ArpPattern::Random, 5, 64, 42);
        let c = pattern_indices(ArpPattern::Random, 5, 64, 43);
        assert_eq!(a.len(), 64);
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert!(a.iter().all(|i| *i < 5));
        // Jede Stufe kommt bei 64 Zügen vor.
        assert!((0..5).all(|i| a.contains(&i)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_triad_becomes_sixteenths_up_over_its_length() {
        let notes = triad();
        let out = arpeggiate(
            &notes,
            &all(&notes),
            &[],
            opts(ArpPattern::Up, ArpRate::Sixteenth),
        );
        assert_eq!(
            out.notes,
            vec![
                n(0, 240, 60, 90),
                n(240, 240, 64, 80),
                n(480, 240, 67, 70),
                n(720, 240, 60, 90),
            ]
        );
        assert!(out.selected.is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn gate_shortens_and_the_last_step_ends_with_the_chord() {
        // Die Akkordlänge 1000 ist kein Vielfaches der Rate: die letzte Note endet bei 1000.
        let notes = vec![n(0, 1000, 60, 90), n(0, 700, 64, 80)];
        let o = ArpOptions {
            gate: 50,
            ..opts(ArpPattern::Up, ArpRate::Eighth)
        };
        let out = arpeggiate(&notes, &all(&notes), &[], o);
        assert_eq!(
            out.notes,
            vec![n(0, 240, 60, 90), n(480, 240, 64, 80), n(960, 40, 60, 90)]
        );
        // Ein winziges Gate gibt nie eine Länge 0.
        let o = ArpOptions {
            gate: 0,
            ..opts(ArpPattern::Up, ArpRate::ThirtySecond)
        };
        let out = arpeggiate(&notes, &all(&notes), &[], o);
        assert!(out.notes.iter().all(|x| x.length.0 >= 1));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn octaves_down_and_triplets_combine() {
        let notes = vec![n(960, 960, 60, 100), n(960, 960, 67, 100)];
        let o = ArpOptions {
            octaves: 2,
            ..opts(ArpPattern::Down, ArpRate::EighthTriplet)
        };
        let out = arpeggiate(&notes, &all(&notes), &[], o);
        let starts: Vec<u64> = out.notes.iter().map(|x| x.start.0).collect();
        assert_eq!(starts, vec![960, 1280, 1600]);
        assert_eq!(pitches(&out.notes), vec![79, 72, 67]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn single_notes_and_non_targets_stay() {
        let mut notes = triad();
        notes.push(n(960, 480, 72, 100));
        notes.push(n(1920, 480, 60, 100));
        notes.push(n(1920, 480, 64, 100));
        // Nur der erste Akkord und die Einzelnote sind Ziel.
        let out = arpeggiate(
            &notes,
            &[0, 1, 2, 3],
            &[],
            opts(ArpPattern::Up, ArpRate::Eighth),
        );
        assert!(out.notes.contains(&n(960, 480, 72, 100)));
        assert!(out.notes.contains(&n(1920, 480, 60, 100)));
        assert!(out.notes.contains(&n(1920, 480, 64, 100)));
        assert_eq!(out.notes.len(), 2 + 3);
        // Ohne Akkord ändert sich nichts.
        let lone = vec![n(0, 960, 60, 90)];
        let out = arpeggiate(&lone, &[0], &[0], opts(ArpPattern::Up, ArpRate::Eighth));
        assert_eq!(out.notes, lone);
        assert_eq!(out.selected, vec![0]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_new_notes_inherit_the_selection_of_their_chord() {
        let mut notes = triad();
        notes.push(n(2000, 100, 50, 100));
        let out = arpeggiate(
            &notes,
            &all(&notes),
            &[1, 3],
            opts(ArpPattern::Up, ArpRate::Eighth),
        );
        // Zwei Achtel aus dem Akkord und die Einzelnote, alle gewählt.
        assert_eq!(out.notes.len(), 3);
        assert_eq!(out.selected, vec![0, 1, 2]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn random_arps_are_deterministic_per_seed() {
        let notes = vec![
            n(0, 3840, 60, 90),
            n(0, 3840, 64, 80),
            n(0, 3840, 67, 70),
            n(0, 3840, 71, 60),
        ];
        let o = |seed| ArpOptions {
            seed,
            ..opts(ArpPattern::Random, ArpRate::Sixteenth)
        };
        let a = arpeggiate(&notes, &all(&notes), &[], o(5));
        let b = arpeggiate(&notes, &all(&notes), &[], o(5));
        let c = arpeggiate(&notes, &all(&notes), &[], o(6));
        assert_eq!(a, b);
        assert_ne!(a, c);
        assert_eq!(a.notes.len(), 16);
    }
}
