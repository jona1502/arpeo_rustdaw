//! Strum: fächert Akkorde (Noten mit gleichem Anfang) zeitlich auf wie ein Anschlag auf der
//! Gitarre.
//!
//! Die `k`-te Note des Akkords (aufwärts: von der tiefsten, abwärts: von der höchsten an
//! gezählt) beginnt um `k` Schritte später. Ein Schritt ist eine feste Zahl Ticks oder eine
//! Zeit in Millisekunden. Millisekunden rechnet die Tempo Karte an der Stelle des Akkords im Song
//! um, so bleibt der Anschlag auch über einen Tempowechsel hinweg gleich lang. Das Ende jeder
//! Note bleibt stehen, die Note wird also kürzer, aber nie kürzer als ein Tick. Kein Anfang
//! rutscht hinter das Clipende. Auf Wunsch ändert sich die Velocity pro Schritt um
//! `velocity_slope`.

use rustdaw_model::{Note, TempoMap, Tick};

use super::{Edited, chords};

/// Größter Versatz pro Schritt in Millisekunden.
pub const MAX_MILLIS: u32 = 200;
/// Größter Versatz pro Schritt in Ticks.
pub const MAX_TICKS: u32 = 480;
/// Größte Velocity Änderung pro Schritt, nach oben und unten.
pub const MAX_SLOPE: i8 = 30;

/// In welcher Reihenfolge die Noten angeschlagen werden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrumDirection {
    /// Von der tiefsten Note an.
    Up,
    /// Von der höchsten Note an.
    Down,
}

/// Einheit des Versatzes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StrumUnit {
    /// Millisekunden, über die Tempo Karte umgerechnet.
    Millis,
    /// Ticks.
    Ticks,
}

/// Einstellungen des Strum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StrumOptions {
    /// Reihenfolge.
    pub direction: StrumDirection,
    /// Einheit von `amount`.
    pub unit: StrumUnit,
    /// Versatz pro Schritt in `unit`.
    pub amount: u32,
    /// Velocity Änderung pro Schritt, negativ wird leiser.
    pub velocity_slope: i8,
}

/// Wo der Clip im Song liegt und welches Tempo gilt, für die Umrechnung der Millisekunden.
#[derive(Clone, Copy, Debug)]
pub struct SongTime<'a> {
    /// Beginn des Clips im Song, Noten liegen relativ dazu.
    pub clip_start: Tick,
    /// Tempo Karte des Projekts.
    pub tempo: &'a TempoMap,
}

/// Versatz der `k`-ten Note eines Akkords, der bei `chord_start` im Song liegt, in Ticks.
pub fn offset_ticks(_k: u32, _opts: StrumOptions, _chord_start: Tick, _tempo: &TempoMap) -> u64 {
    0
}

/// Fächert jeden Akkord unter `targets` auf, `selected` bleibt die Auswahl.
pub fn strum(
    notes: &[Note],
    _targets: &[usize],
    selected: &[usize],
    _opts: StrumOptions,
    _time: SongTime<'_>,
    _clip_len: Tick,
) -> Edited {
    let _ = chords;
    super::rebuild(notes, &[], selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{PPQ, TimeSig};

    const LEN: Tick = Tick(PPQ * 16);

    fn n(start: u64, length: u64, pitch: u8, velocity: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity,
        }
    }

    fn ticks(direction: StrumDirection, amount: u32, slope: i8) -> StrumOptions {
        StrumOptions {
            direction,
            unit: StrumUnit::Ticks,
            amount,
            velocity_slope: slope,
        }
    }

    fn millis(amount: u32) -> StrumOptions {
        StrumOptions {
            direction: StrumDirection::Up,
            unit: StrumUnit::Millis,
            amount,
            velocity_slope: 0,
        }
    }

    fn at_120() -> TempoMap {
        TempoMap::new(120.0, TimeSig::COMMON)
    }

    fn time(map: &TempoMap) -> SongTime<'_> {
        SongTime {
            clip_start: Tick::ZERO,
            tempo: map,
        }
    }

    fn triad(start: u64) -> Vec<Note> {
        vec![
            n(start, 960, 60, 100),
            n(start, 960, 64, 100),
            n(start, 960, 67, 100),
        ]
    }

    fn all(notes: &[Note]) -> Vec<usize> {
        (0..notes.len()).collect()
    }

    /// Anfang der Note mit Tonhöhe `pitch`.
    fn start_of(notes: &[Note], pitch: u8) -> Option<u64> {
        notes.iter().find(|x| x.pitch == pitch).map(|x| x.start.0)
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn ticks_offset_each_step_by_the_amount() {
        let map = at_120();
        let o = ticks(StrumDirection::Up, 30, 0);
        let got: Vec<u64> = (0..4)
            .map(|k| offset_ticks(k, o, Tick(5000), &map))
            .collect();
        assert_eq!(got, vec![0, 30, 60, 90]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn millis_follow_the_tempo_at_the_chord() {
        // 120 BPM: 25 ms sind 48 Ticks. Ab Takt 3 gilt 60 BPM: 25 ms sind 24 Ticks.
        let mut map = at_120();
        map.set_tempo(Tick(PPQ * 8), 60.0);
        assert_eq!(offset_ticks(1, millis(25), Tick(0), &map), 48);
        assert_eq!(offset_ticks(2, millis(25), Tick(0), &map), 96);
        assert_eq!(offset_ticks(1, millis(25), Tick(PPQ * 8), &map), 24);
        // Über den Wechsel hinweg: 12,5 ms bei 120 BPM (24 Ticks), der Rest bei 60 BPM (12).
        assert_eq!(offset_ticks(1, millis(25), Tick(PPQ * 8 - 24), &map), 36);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn millis_use_the_song_position_of_the_clip() {
        let mut map = at_120();
        map.set_tempo(Tick(PPQ * 8), 60.0);
        let notes = triad(0);
        let in_song = SongTime {
            clip_start: Tick(PPQ * 8),
            tempo: &map,
        };
        let out = strum(&notes, &all(&notes), &[], millis(25), in_song, LEN);
        assert_eq!(start_of(&out.notes, 64), Some(24));
        assert_eq!(start_of(&out.notes, 67), Some(48));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn up_starts_low_down_starts_high_and_ends_stay() {
        let map = at_120();
        let notes = triad(960);
        let up = strum(
            &notes,
            &all(&notes),
            &[],
            ticks(StrumDirection::Up, 20, 0),
            time(&map),
            LEN,
        );
        assert_eq!(start_of(&up.notes, 60), Some(960));
        assert_eq!(start_of(&up.notes, 64), Some(980));
        assert_eq!(start_of(&up.notes, 67), Some(1000));
        assert!(up.notes.iter().all(|x| x.start.0 + x.length.0 == 1920));
        let down = strum(
            &notes,
            &all(&notes),
            &[],
            ticks(StrumDirection::Down, 20, 0),
            time(&map),
            LEN,
        );
        assert_eq!(start_of(&down.notes, 67), Some(960));
        assert_eq!(start_of(&down.notes, 64), Some(980));
        assert_eq!(start_of(&down.notes, 60), Some(1000));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_velocity_slope_changes_per_step_within_midi_range() {
        let map = at_120();
        let notes = vec![n(0, 960, 60, 120), n(0, 960, 64, 120), n(0, 960, 67, 120)];
        let out = strum(
            &notes,
            &all(&notes),
            &[],
            ticks(StrumDirection::Up, 10, 5),
            time(&map),
            LEN,
        );
        let v: Vec<u8> = out.notes.iter().map(|x| x.velocity).collect();
        assert_eq!(v, vec![120, 125, 127]);
        let out = strum(
            &notes,
            &all(&notes),
            &[],
            ticks(StrumDirection::Down, 10, -30),
            time(&map),
            LEN,
        );
        // Abwärts: die höchste Note zuerst und am lautesten.
        let by_pitch = |p| out.notes.iter().find(|x| x.pitch == p).map(|x| x.velocity);
        assert_eq!(by_pitch(67), Some(120));
        assert_eq!(by_pitch(64), Some(90));
        assert_eq!(by_pitch(60), Some(60));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn lengths_never_drop_to_zero_and_starts_stay_in_the_clip() {
        let map = at_120();
        let notes = vec![
            n(3800, 50, 60, 100),
            n(3800, 50, 64, 100),
            n(3800, 50, 67, 100),
        ];
        let out = strum(
            &notes,
            &all(&notes),
            &[],
            ticks(StrumDirection::Up, 100, 0),
            time(&map),
            Tick(3900),
        );
        for note in &out.notes {
            assert!(note.length.0 >= 1, "{note:?}");
            assert!(note.start < Tick(3900), "{note:?}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn single_notes_and_non_targets_stay_and_the_selection_is_kept() {
        let map = at_120();
        let mut notes = triad(0);
        notes.push(n(960, 480, 72, 100));
        notes.extend(triad(1920));
        let out = strum(
            &notes,
            &[0, 1, 2, 3],
            &[0, 3],
            ticks(StrumDirection::Up, 20, 0),
            time(&map),
            LEN,
        );
        assert!(out.notes.contains(&n(960, 480, 72, 100)));
        for note in triad(1920) {
            assert!(out.notes.contains(&note));
        }
        assert_eq!(out.selected.len(), 2);
        let chosen: Vec<u8> = out
            .selected
            .iter()
            .filter_map(|i| out.notes.get(*i))
            .map(|x| x.pitch)
            .collect();
        assert_eq!(chosen, vec![60, 72]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn zero_amount_and_zero_slope_change_nothing() {
        let map = at_120();
        let notes = triad(0);
        let out = strum(
            &notes,
            &all(&notes),
            &[],
            ticks(StrumDirection::Up, 0, 0),
            time(&map),
            LEN,
        );
        assert_eq!(out.notes, notes);
    }
}
