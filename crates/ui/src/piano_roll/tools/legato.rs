//! Legato und feste Notenlängen.

use rustdaw_model::{Note, Tick};

use super::{Edited, rebuild};
use crate::piano_roll::notes::{Grid, valid};

/// Verlängert jede Note an `targets` bis zum Anfang der nächsten Note.
///
/// Die nächste Note ist die erste Note der ganzen Liste mit späterem Anfang, mit `same_pitch`
/// nur eine auf derselben Tonhöhe. Es wird nur verlängert, nie gekürzt, und die letzte Note
/// ohne Nachfolger bleibt wie sie ist.
pub fn legato(notes: &[Note], targets: &[usize], selected: &[usize], same_pitch: bool) -> Edited {
    let replace: Vec<(usize, Note)> = valid(notes, targets)
        .into_iter()
        .filter_map(|i| {
            let note = *notes.get(i)?;
            let next = notes
                .iter()
                .filter(|o| o.start > note.start && (!same_pitch || o.pitch == note.pitch))
                .map(|o| o.start)
                .min()?;
            let length = next.saturating_sub(note.start);
            (length > note.length).then_some((i, Note { length, ..note }))
        })
        .collect();
    rebuild(notes, &replace, selected)
}

/// Setzt die Länge der Noten an `targets` auf einen Rasterschritt. Bei ausgeschaltetem Raster
/// bleibt alles gleich.
pub fn set_lengths(notes: &[Note], targets: &[usize], selected: &[usize], grid: Grid) -> Edited {
    let Some(step) = grid.step().filter(|s| *s > 0) else {
        return rebuild(notes, &[], selected);
    };
    let replace: Vec<(usize, Note)> = valid(notes, targets)
        .into_iter()
        .filter_map(|i| {
            let note = *notes.get(i)?;
            Some((
                i,
                Note {
                    length: Tick(step),
                    ..note
                },
            ))
        })
        .collect();
    rebuild(notes, &replace, selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::viewport::Snap;
    use rustdaw_model::{PPQ, Tick, TimeSig};

    fn n(start: u64, length: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity: 80,
        }
    }

    fn lengths(e: &Edited) -> Vec<u64> {
        e.notes.iter().map(|x| x.length.0).collect()
    }

    #[test]
    fn any_pitch_reaches_the_next_start() {
        let notes = vec![n(0, 100, 60), n(500, 100, 64), n(900, 100, 60)];
        let out = legato(&notes, &[0, 1], &[0, 1], false);
        assert_eq!(lengths(&out), vec![500, 400, 100]);
        assert_eq!(out.selected, vec![0, 1]);
    }

    #[test]
    fn same_pitch_skips_other_pitches() {
        let notes = vec![n(0, 100, 60), n(500, 100, 64), n(900, 100, 60)];
        let out = legato(&notes, &[0, 1], &[], true);
        assert_eq!(lengths(&out), vec![900, 100, 100]);
    }

    #[test]
    fn a_chord_does_not_count_as_its_own_next_note() {
        let notes = vec![n(0, 100, 60), n(0, 100, 64), n(480, 100, 60)];
        let out = legato(&notes, &[0, 1], &[], false);
        assert_eq!(lengths(&out), vec![480, 480, 100]);
    }

    #[test]
    fn legato_never_shortens_and_leaves_the_last_note() {
        let notes = vec![n(0, 800, 60), n(500, 100, 60)];
        let out = legato(&notes, &[0, 1], &[], false);
        assert_eq!(lengths(&out), vec![800, 100]);
    }

    #[test]
    fn the_next_note_may_be_outside_the_targets() {
        let notes = vec![n(0, 100, 60), n(300, 100, 60)];
        let out = legato(&notes, &[0], &[], true);
        assert_eq!(lengths(&out), vec![300, 100]);
    }

    #[test]
    fn set_lengths_uses_one_grid_step() {
        let g = Grid {
            snap: Snap::Div(8),
            meter: TimeSig::COMMON,
            phase: Tick::ZERO,
        };
        let notes = vec![n(0, 100, 60), n(500, 2000, 64), n(900, 7, 60)];
        let out = set_lengths(&notes, &[0, 1], &[1], g);
        assert_eq!(lengths(&out), vec![PPQ / 2, PPQ / 2, 7]);
        assert_eq!(out.selected, vec![1]);
    }

    #[test]
    fn set_lengths_without_a_grid_changes_nothing() {
        let g = Grid {
            snap: Snap::Off,
            meter: TimeSig::COMMON,
            phase: Tick::ZERO,
        };
        let notes = vec![n(0, 100, 60)];
        assert_eq!(set_lengths(&notes, &[0], &[], g).notes, notes);
    }
}
