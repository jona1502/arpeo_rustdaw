//! Humanisieren: zufälliger Zeit, Velocity und Längen Versatz mit festem Startwert.
//!
//! Der Zufall kommt aus einem kleinen eigenen Zahlengenerator (SplitMix64), damit dieselben
//! Einstellungen mit demselben Startwert immer dieselben Noten ergeben und keine Abhängigkeit
//! nötig ist.

use rustdaw_model::{Note, Tick};

use super::{Edited, rebuild};
use crate::piano_roll::notes::valid;

/// Einstellungen des Humanisierens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HumanizeOptions {
    /// Größter Zeitversatz in Ticks, nach vorn und hinten.
    pub timing: u32,
    /// Größter Velocity Versatz, nach oben und unten.
    pub velocity: u8,
    /// Größte Längenänderung in Prozent der Länge, längere und kürzere Noten.
    pub length_percent: u8,
    /// Startwert des Zahlengenerators.
    pub seed: u64,
}

/// Kleiner deterministischer Zahlengenerator (SplitMix64).
#[derive(Clone, Debug)]
pub struct Rng(u64);

impl Rng {
    /// Neuer Generator, derselbe Startwert gibt dieselbe Folge.
    pub fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Nächste 64 Bit.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Ganze Zahl in `-max..=max`, bei `max == 0` immer 0, und zieht immer genau eine Zahl.
    pub fn offset(&mut self, max: u32) -> i64 {
        // Die Zahl wird auch bei `max == 0` gezogen, damit die Folge nicht davon abhängt,
        // welche Einstellung null ist.
        let raw = self.next_u64();
        if max == 0 {
            return 0;
        }
        let span = u64::from(max) * 2 + 1;
        i64::try_from(raw % span).unwrap_or(0) - i64::from(max)
    }
}

/// Die Länge um `percent` Prozent (auch negativ) geändert, mindestens ein Tick.
fn scaled_length(length: Tick, percent: i64) -> Tick {
    let scaled = i128::from(length.0) * i128::from(100 + percent) / 100;
    Tick(u64::try_from(scaled.max(1)).unwrap_or(length.0))
}

/// Humanisiert die Noten an `targets`, `selected` bleibt die Auswahl.
///
/// Der Anfang bleibt in `0..clip_len` (die letzte Stelle ist `clip_len - 1`), die Velocity bleibt
/// in 1 bis 127, die Länge ändert sich um höchstens `length_percent` Prozent und bleibt
/// mindestens ein Tick. Pro Note werden immer drei Zahlen gezogen, damit der Versatz einer Note
/// nicht davon abhängt, welche Einstellung null ist.
pub fn humanize(
    notes: &[Note],
    targets: &[usize],
    selected: &[usize],
    opts: HumanizeOptions,
    clip_len: Tick,
) -> Edited {
    if opts.timing == 0 && opts.velocity == 0 && opts.length_percent == 0 {
        return rebuild(notes, &[], selected);
    }
    let last_start = i128::from(clip_len.0.saturating_sub(1));
    let mut rng = Rng::new(opts.seed);
    let replace: Vec<(usize, Note)> = valid(notes, targets)
        .into_iter()
        .filter_map(|i| {
            let note = *notes.get(i)?;
            let dt = rng.offset(opts.timing);
            let dv = rng.offset(u32::from(opts.velocity));
            let dl = rng.offset(u32::from(opts.length_percent));
            let start = (i128::from(note.start.0) + i128::from(dt)).clamp(0, last_start);
            let velocity = (i64::from(note.velocity) + dv).clamp(1, 127);
            let out = Note {
                start: Tick(u64::try_from(start).unwrap_or(0)),
                velocity: u8::try_from(velocity).unwrap_or(note.velocity),
                length: scaled_length(note.length, dl),
                ..note
            };
            Some((i, out))
        })
        .collect();
    rebuild(notes, &replace, selected)
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEN: Tick = Tick(4000);

    fn n(start: u64, velocity: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(100),
            pitch: 60,
            velocity,
        }
    }

    fn opts(timing: u32, velocity: u8, seed: u64) -> HumanizeOptions {
        HumanizeOptions {
            timing,
            velocity,
            length_percent: 0,
            seed,
        }
    }

    fn with_length(percent: u8, seed: u64) -> HumanizeOptions {
        HumanizeOptions {
            length_percent: percent,
            ..opts(0, 0, seed)
        }
    }

    fn many() -> Vec<Note> {
        (0..40).map(|i| n(1000 + i * 40, 64)).collect()
    }

    fn all(notes: &[Note]) -> Vec<usize> {
        (0..notes.len()).collect()
    }

    #[test]
    fn the_generator_is_deterministic_per_seed() {
        let mut a = Rng::new(7);
        let mut b = Rng::new(7);
        let mut c = Rng::new(8);
        let xs: Vec<u64> = (0..5).map(|_| a.next_u64()).collect();
        let ys: Vec<u64> = (0..5).map(|_| b.next_u64()).collect();
        let zs: Vec<u64> = (0..5).map(|_| c.next_u64()).collect();
        assert_eq!(xs, ys);
        assert_ne!(xs, zs);
    }

    #[test]
    fn offsets_stay_within_the_bound_and_use_both_signs() {
        let mut rng = Rng::new(1);
        let values: Vec<i64> = (0..500).map(|_| rng.offset(10)).collect();
        assert!(values.iter().all(|v| (-10..=10).contains(v)));
        assert!(values.iter().any(|v| *v < 0));
        assert!(values.iter().any(|v| *v > 0));
        assert_eq!(Rng::new(1).offset(0), 0);
    }

    #[test]
    fn the_same_seed_gives_the_same_result_and_another_seed_another() {
        let notes = many();
        let a = humanize(&notes, &all(&notes), &[], opts(20, 15, 42), LEN);
        let b = humanize(&notes, &all(&notes), &[], opts(20, 15, 42), LEN);
        let c = humanize(&notes, &all(&notes), &[], opts(20, 15, 43), LEN);
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn offsets_respect_the_bounds_and_the_length_stays() {
        let notes = many();
        let out = humanize(&notes, &all(&notes), &[], opts(20, 15, 5), LEN);
        assert_eq!(out.notes.len(), notes.len());
        let mut moved = false;
        let mut louder_or_softer = false;
        let sum_before: u64 = notes.iter().map(|x| x.start.0).sum();
        let sum_after: u64 = out.notes.iter().map(|x| x.start.0).sum();
        assert!(sum_before.abs_diff(sum_after) <= 20 * 40);
        for note in &out.notes {
            assert_eq!(note.length, Tick(100));
            assert!((1..=127).contains(&note.velocity));
            assert!((64 - 15..=64 + 15).contains(&note.velocity));
            moved |= note.start.0 % 40 != 0;
            louder_or_softer |= note.velocity != 64;
        }
        assert!(moved && louder_or_softer);
    }

    #[test]
    fn start_and_velocity_are_clamped_to_the_clip_and_midi_range() {
        let notes = vec![n(0, 1), n(1, 127), n(3999, 1), n(3999, 127)];
        for seed in 0..50 {
            let out = humanize(&notes, &all(&notes), &[], opts(500, 100, seed), LEN);
            for note in &out.notes {
                assert!(note.start < LEN, "{note:?}");
                assert!((1..=127).contains(&note.velocity), "{note:?}");
            }
        }
        // Ein leerer Clip hält alle Anfänge bei 0.
        let out = humanize(&notes, &all(&notes), &[], opts(500, 0, 3), Tick(0));
        assert!(out.notes.iter().all(|x| x.start == Tick(0)));
    }

    #[test]
    fn zero_amounts_change_nothing() {
        let notes = many();
        let out = humanize(&notes, &all(&notes), &[], opts(0, 0, 9), LEN);
        assert_eq!(out.notes, notes);
    }

    #[test]
    fn only_the_targets_change_and_the_selection_is_kept() {
        let notes = vec![n(1000, 64), n(2000, 64), n(3000, 64)];
        let out = humanize(&notes, &[1], &[0, 1], opts(30, 20, 11), LEN);
        assert!(out.notes.contains(&notes[0]));
        assert!(out.notes.contains(&notes[2]));
        assert_ne!(out.notes[1], notes[1]);
        assert_eq!(out.selected, vec![0, 1]);
    }

    #[test]
    fn length_changes_stay_within_the_percentage_and_never_reach_zero() {
        let notes = many();
        let out = humanize(&notes, &all(&notes), &[], with_length(30, 3), LEN);
        let lengths: Vec<u64> = out.notes.iter().map(|x| x.length.0).collect();
        assert!(
            lengths.iter().all(|l| (70..=130).contains(l)),
            "{lengths:?}"
        );
        assert!(lengths.iter().any(|l| *l < 100) && lengths.iter().any(|l| *l > 100));
        // Anfang und Velocity bleiben, wenn nur die Länge gewürfelt wird.
        assert!(
            out.notes
                .iter()
                .zip(&notes)
                .all(|(a, b)| a.start == b.start)
        );
        assert!(out.notes.iter().all(|x| x.velocity == 64));
        // 100 Prozent können die Länge bis auf einen Tick drücken, nie auf null.
        let short = vec![Note {
            length: Tick(3),
            ..n(1000, 64)
        }];
        for seed in 0..80 {
            let out = humanize(&short, &[0], &[], with_length(100, seed), LEN);
            assert!(out.notes.iter().all(|x| x.length.0 >= 1));
        }
    }

    #[test]
    fn the_length_draw_does_not_disturb_timing_and_velocity() {
        let notes = many();
        let plain = humanize(&notes, &all(&notes), &[], opts(20, 15, 5), LEN);
        let long = HumanizeOptions {
            length_percent: 40,
            ..opts(20, 15, 5)
        };
        let both = humanize(&notes, &all(&notes), &[], long, LEN);
        let strip =
            |v: &[Note]| -> Vec<(u64, u8)> { v.iter().map(|x| (x.start.0, x.velocity)).collect() };
        assert_eq!(strip(&plain.notes), strip(&both.notes));
    }
}
