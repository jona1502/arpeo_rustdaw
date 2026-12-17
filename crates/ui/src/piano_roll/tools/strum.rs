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

/// Verlauf der Anschlagzeiten über den Akkord.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum StrumCurve {
    /// Gleicher Abstand zwischen allen Noten.
    #[default]
    Linear,
    /// Die ersten Noten liegen eng beieinander, die letzten weit auseinander.
    EaseIn,
    /// Die ersten Noten liegen weit auseinander, die letzten eng beieinander.
    EaseOut,
}

impl StrumCurve {
    /// Alle Verläufe in der Reihenfolge des Weiterschaltens.
    pub const ALL: [StrumCurve; 3] = [StrumCurve::Linear, StrumCurve::EaseIn, StrumCurve::EaseOut];

    /// Deutscher Name für den Dialog.
    pub fn label(self) -> &'static str {
        match self {
            StrumCurve::Linear => "Gleichmäßig",
            StrumCurve::EaseIn => "Anfang eng",
            StrumCurve::EaseOut => "Ende eng",
        }
    }

    /// Anteil `0..=1` des Gesamtversatzes für den Anteil `f` der Notenfolge.
    fn shape(self, f: f64) -> f64 {
        match self {
            StrumCurve::Linear => f,
            StrumCurve::EaseIn => f * f,
            StrumCurve::EaseOut => 1.0 - (1.0 - f) * (1.0 - f),
        }
    }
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
    /// Verlauf der Anschlagzeiten, der Gesamtversatz bleibt `amount` mal Notenzahl minus eins.
    pub curve: StrumCurve,
}

/// Wo der Clip im Song liegt und welches Tempo gilt, für die Umrechnung der Millisekunden.
#[derive(Clone, Copy, Debug)]
pub struct SongTime<'a> {
    /// Beginn des Clips im Song, Noten liegen relativ dazu.
    pub clip_start: Tick,
    /// Tempo Karte des Projekts.
    pub tempo: &'a TempoMap,
}

/// Versatz der `k`-ten von `count` Noten eines Akkords, der bei `chord_start` im Song liegt, in Ticks.
///
/// Millisekunden laufen über die Tempo Karte ab dem Akkord, ein Tempowechsel während des
/// Anschlags zählt also mit.
pub fn offset_ticks(
    k: u32,
    count: u32,
    opts: StrumOptions,
    chord_start: Tick,
    tempo: &TempoMap,
) -> u64 {
    let steps = if opts.curve == StrumCurve::Linear {
        f64::from(k) * f64::from(opts.amount)
    } else {
        let last = f64::from(count.saturating_sub(1).max(1));
        let total = last * f64::from(opts.amount);
        total * opts.curve.shape((f64::from(k) / last).min(1.0))
    };
    match opts.unit {
        StrumUnit::Ticks => steps.round() as u64,
        StrumUnit::Millis => {
            let from = tempo.tick_to_seconds(chord_start);
            let to = tempo.seconds_to_tick(from + steps / 1000.0);
            to.saturating_sub(chord_start).0
        }
    }
}

/// Fächert jeden Akkord unter `targets` auf, `selected` bleibt die Auswahl.
pub fn strum(
    notes: &[Note],
    targets: &[usize],
    selected: &[usize],
    opts: StrumOptions,
    time: SongTime<'_>,
    clip_len: Tick,
) -> Edited {
    let last_start = clip_len.0.saturating_sub(1);
    let mut replace: Vec<(usize, Note)> = Vec::new();
    for mut group in chords(notes, targets) {
        group.sort_by_key(|i| notes.get(*i).map(|n| n.pitch));
        if opts.direction == StrumDirection::Down {
            group.reverse();
        }
        let count = u32::try_from(group.len()).unwrap_or(u32::MAX);
        for (k, index) in (0u32..).zip(group) {
            let Some(note) = notes.get(index).copied() else {
                continue;
            };
            let chord_at = time.clip_start.saturating_add(note.start);
            let shift = offset_ticks(k, count, opts, chord_at, time.tempo);
            let end = note.start.0.saturating_add(note.length.0);
            let start = note
                .start
                .0
                .saturating_add(shift)
                .min(last_start.max(note.start.0));
            let dv = i64::from(k) * i64::from(opts.velocity_slope);
            let velocity = (i64::from(note.velocity) + dv).clamp(1, 127);
            replace.push((
                index,
                Note {
                    start: Tick(start),
                    length: Tick(end.saturating_sub(start).max(1)),
                    velocity: u8::try_from(velocity).unwrap_or(note.velocity),
                    ..note
                },
            ));
        }
    }
    super::rebuild(notes, &replace, selected)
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
            curve: StrumCurve::Linear,
        }
    }

    fn millis(amount: u32) -> StrumOptions {
        StrumOptions {
            direction: StrumDirection::Up,
            unit: StrumUnit::Millis,
            amount,
            velocity_slope: 0,
            curve: StrumCurve::Linear,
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
    fn ticks_offset_each_step_by_the_amount() {
        let map = at_120();
        let o = ticks(StrumDirection::Up, 30, 0);
        let got: Vec<u64> = (0..4)
            .map(|k| offset_ticks(k, 4, o, Tick(5000), &map))
            .collect();
        assert_eq!(got, vec![0, 30, 60, 90]);
    }

    #[test]
    fn millis_follow_the_tempo_at_the_chord() {
        // 120 BPM: 25 ms sind 48 Ticks. Ab Takt 3 gilt 60 BPM: 25 ms sind 24 Ticks.
        let mut map = at_120();
        map.set_tempo(Tick(PPQ * 8), 60.0);
        assert_eq!(offset_ticks(1, 3, millis(25), Tick(0), &map), 48);
        assert_eq!(offset_ticks(2, 3, millis(25), Tick(0), &map), 96);
        assert_eq!(offset_ticks(1, 3, millis(25), Tick(PPQ * 8), &map), 24);
        // Über den Wechsel hinweg: 12,5 ms bei 120 BPM (24 Ticks), der Rest bei 60 BPM (12).
        assert_eq!(offset_ticks(1, 3, millis(25), Tick(PPQ * 8 - 24), &map), 36);
    }

    #[test]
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

    fn curved(curve: StrumCurve, amount: u32) -> StrumOptions {
        StrumOptions {
            curve,
            ..ticks(StrumDirection::Up, amount, 0)
        }
    }

    #[test]
    fn a_curve_keeps_the_first_and_the_last_offset() {
        let map = at_120();
        for curve in StrumCurve::ALL {
            let o = curved(curve, 30);
            // Vier Noten, dreimal 30 Ticks Gesamtversatz 90.
            assert_eq!(offset_ticks(0, 4, o, Tick(0), &map), 0, "{curve:?}");
            assert_eq!(offset_ticks(3, 4, o, Tick(0), &map), 90, "{curve:?}");
        }
    }

    #[test]
    fn ease_in_bunches_the_start_and_ease_out_bunches_the_end() {
        let map = at_120();
        let offs = |curve| -> Vec<u64> {
            (0..4)
                .map(|k| offset_ticks(k, 4, curved(curve, 30), Tick(0), &map))
                .collect()
        };
        assert_eq!(offs(StrumCurve::Linear), vec![0, 30, 60, 90]);
        assert_eq!(offs(StrumCurve::EaseIn), vec![0, 10, 40, 90]);
        assert_eq!(offs(StrumCurve::EaseOut), vec![0, 50, 80, 90]);
    }

    #[test]
    fn a_curve_shapes_the_notes_of_a_chord_and_labels_differ() {
        let map = at_120();
        let notes = vec![
            n(0, 960, 60, 100),
            n(0, 960, 64, 100),
            n(0, 960, 67, 100),
            n(0, 960, 71, 100),
        ];
        let out = strum(
            &notes,
            &all(&notes),
            &[],
            curved(StrumCurve::EaseIn, 30),
            time(&map),
            LEN,
        );
        let starts: Vec<u64> = [60, 64, 67, 71]
            .iter()
            .filter_map(|p| start_of(&out.notes, *p))
            .collect();
        assert_eq!(starts, vec![0, 10, 40, 90]);
        assert!(out.notes.iter().all(|x| x.start.0 + x.length.0 == 960));
        let labels: Vec<&str> = StrumCurve::ALL.iter().map(|c| c.label()).collect();
        assert_eq!(labels.len(), 3);
        assert!(labels.iter().all(|l| !l.is_empty()));
        assert_ne!(labels[1], labels[2]);
    }

    #[test]
    fn a_curve_on_two_notes_equals_linear() {
        let map = at_120();
        for curve in StrumCurve::ALL {
            assert_eq!(offset_ticks(1, 2, curved(curve, 30), Tick(0), &map), 30);
        }
    }
}
