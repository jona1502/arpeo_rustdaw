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

/// Die Leiter eines Akkords: Tonhöhe und Velocity, aufsteigend, über `octaves` Oktaven
/// (0 zählt als 1, höchstens [`MAX_OCTAVES`]). Tonhöhen über 127 fallen weg.
pub fn ladder(chord: &[Note], octaves: u8) -> Vec<(u8, u8)> {
    let mut base: Vec<(u8, u8)> = chord.iter().map(|n| (n.pitch, n.velocity)).collect();
    base.sort_unstable();
    let mut out = Vec::with_capacity(base.len() * usize::from(MAX_OCTAVES));
    for octave in 0..octaves.clamp(1, MAX_OCTAVES) {
        for (pitch, velocity) in &base {
            let up = u16::from(*pitch) + u16::from(octave) * 12;
            if let Ok(p) = u8::try_from(up)
                && p <= 127
            {
                out.push((p, *velocity));
            }
        }
    }
    out
}

/// Die ersten `steps` Stufen des Musters als Positionen in einer Leiter der Länge `len`, leer
/// bei `len == 0`.
pub fn pattern_indices(pattern: ArpPattern, len: usize, steps: usize, seed: u64) -> Vec<usize> {
    if len == 0 {
        return Vec::new();
    }
    let mut rng = Rng::new(seed);
    // Auf und ab: 0 1 2 1, dann von vorn. Die Enden kommen nur einmal pro Runde.
    let cycle = if len > 1 { 2 * len - 2 } else { 1 };
    (0..steps)
        .map(|k| match pattern {
            ArpPattern::Up => k % len,
            ArpPattern::Down => len - 1 - k % len,
            ArpPattern::UpDown => {
                let at = k % cycle;
                if at < len { at } else { cycle - at }
            }
            ArpPattern::Random => {
                let len64 = u64::try_from(len).unwrap_or(u64::MAX);
                usize::try_from(rng.next_u64() % len64).unwrap_or(0)
            }
        })
        .collect()
}

/// Die Noten des Arpeggios für einen Akkord.
fn arp_notes(chord: &[Note], opts: ArpOptions) -> Vec<Note> {
    let Some(start) = chord.first().map(|n| n.start) else {
        return Vec::new();
    };
    let span = chord.iter().map(|n| n.length.0).max().unwrap_or(0);
    let rate = opts.rate.ticks().max(1);
    let gate = u64::from(opts.gate.clamp(MIN_GATE, MAX_GATE));
    let on = (rate * gate / 100).max(1);
    let steps = usize::try_from(span.div_ceil(rate)).unwrap_or(0);
    let rungs = ladder(chord, opts.octaves);
    pattern_indices(opts.pattern, rungs.len(), steps, opts.seed)
        .into_iter()
        .zip(0u64..)
        .filter_map(|(index, k)| {
            let (pitch, velocity) = *rungs.get(index)?;
            let at = k * rate;
            Some(Note {
                start: start.saturating_add(Tick(at)),
                length: Tick(on.min(span - at).max(1)),
                pitch,
                velocity,
            })
        })
        .collect()
}

/// Macht aus jedem Akkord unter `targets` ein Arpeggio, `selected` ist die Auswahl.
///
/// Einzelne Noten bleiben, wie sie sind. Die neuen Noten eines Akkords sind gewählt, wenn eine
/// seiner Noten gewählt war, die übrige Auswahl bleibt.
pub fn arpeggiate(
    notes: &[Note],
    targets: &[usize],
    selected: &[usize],
    opts: ArpOptions,
) -> Edited {
    let groups = chords(notes, targets);
    let mut removed = vec![false; notes.len()];
    let mut added: Vec<(Note, bool)> = Vec::new();
    for (round, group) in (0u64..).zip(&groups) {
        let chord: Vec<Note> = group
            .iter()
            .filter_map(|i| notes.get(*i).copied())
            .collect();
        let chosen = group.iter().any(|i| selected.contains(i));
        // Jeder Akkord würfelt mit einem eigenen Startwert, sonst klängen alle gleich.
        let opts = ArpOptions {
            seed: opts.seed.wrapping_add(round.wrapping_mul(0x9E37_79B9)),
            ..opts
        };
        added.extend(arp_notes(&chord, opts).into_iter().map(|n| (n, chosen)));
        for i in group {
            if let Some(slot) = removed.get_mut(*i) {
                *slot = true;
            }
        }
    }
    let mut tagged: Vec<(Note, bool)> = notes
        .iter()
        .enumerate()
        .filter(|(i, _)| !removed.get(*i).copied().unwrap_or(false))
        .map(|(i, n)| (*n, selected.contains(&i)))
        .chain(added)
        .collect();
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
    fn rates_have_their_tick_lengths() {
        let ticks: Vec<u64> = ArpRate::ALL.iter().map(|r| r.ticks()).collect();
        assert_eq!(ticks, vec![480, 240, 120, 320, 160]);
        assert_eq!(ArpRate::EighthTriplet.label(), "1/8 T");
    }

    #[test]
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
