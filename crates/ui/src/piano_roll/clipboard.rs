//! Zwischenablage und Bearbeitungsschritte der Piano Roll, ohne gpui.
//!
//! Kopieren, Einfügen, Duplizieren und Verschieben der Auswahl per Tastatur. Alle Funktionen
//! nehmen die sortierte Notenliste eines Clips und liefern eine neue samt der neuen Auswahl.
//! Tickzeiten sind relativ zum Clipanfang. Die Ansicht hält nur die [`Board`] und ruft diese
//! Funktionen auf.

use rustdaw_model::{Note, Tick};

use super::geometry::indices_of;
use super::lock::move_notes_locked;
use super::notes::{FALLBACK_LENGTH, Grid, clamp_to_clip, sort_notes, valid};
use super::scale::ScaleSetting;

/// Kopierte Noten mit Anfängen relativ zur frühesten kopierten Note.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Board {
    /// Die Noten, die früheste beginnt bei 0, sortiert.
    pub notes: Vec<Note>,
    /// Länge des Blocks: von der frühesten Note bis zum spätesten Ende.
    pub span: Tick,
}

impl Board {
    /// Die Noten, wenn die früheste bei `at` beginnt.
    pub fn placed_at(&self, at: Tick) -> Vec<Note> {
        self.notes
            .iter()
            .map(|n| Note {
                start: at.saturating_add(n.start),
                ..*n
            })
            .collect()
    }
}

/// Ergebnis einer Bearbeitung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Placed {
    /// Die neue, sortierte Notenliste.
    pub after: Vec<Note>,
    /// Neue Auswahl als Indizes in `after`.
    pub selected: Vec<usize>,
    /// Wo ein weiteres Einfügen anschließt: Ende des eingefügten Blocks.
    pub next: Tick,
}

/// Alle Noten, die in einem Clip der Länge `clip_len` beginnen. Noten dahinter (der Clip wurde
/// gekürzt) sind still und gehören nicht dazu.
pub fn select_all(notes: &[Note], clip_len: Tick) -> Vec<usize> {
    notes
        .iter()
        .enumerate()
        .filter(|(_, n)| n.start < clip_len)
        .map(|(i, _)| i)
        .collect()
}

/// Kopiert die gewählten Noten, `None` ohne gültige Auswahl.
pub fn copy_selection(notes: &[Note], selected: &[usize]) -> Option<Board> {
    let idx = valid(notes, selected);
    let chosen: Vec<Note> = idx.iter().filter_map(|i| notes.get(*i).copied()).collect();
    let first = chosen.iter().map(|n| n.start.0).min()?;
    let end = chosen
        .iter()
        .map(|n| n.start.saturating_add(n.length).0)
        .max()?;
    let mut rel: Vec<Note> = chosen
        .iter()
        .map(|n| Note {
            start: Tick(n.start.0 - first),
            ..*n
        })
        .collect();
    sort_notes(&mut rel);
    Some(Board {
        notes: rel,
        span: Tick(end - first),
    })
}

/// Rundet `span` auf ein Vielfaches des Rasterschritts auf, mindestens ein Schritt. Ohne Raster
/// bleibt `span`.
pub fn round_up_to_grid(span: Tick, grid: Grid) -> Tick {
    let Some(step) = grid.step() else {
        return span;
    };
    Tick(span.0.div_ceil(step).max(1).saturating_mul(step))
}

/// Ende des Blocks der gewählten Noten: frühester Anfang plus aufgerundete Länge. Dort liegt
/// die erste Einfügeposition nach dem Kopieren. `None` ohne gültige Auswahl.
pub fn block_end(notes: &[Note], selected: &[usize], grid: Grid) -> Option<Tick> {
    let board = copy_selection(notes, selected)?;
    let first = valid(notes, selected)
        .iter()
        .filter_map(|i| notes.get(*i))
        .map(|n| n.start)
        .min()?;
    Some(first.saturating_add(round_up_to_grid(board.span, grid)))
}

/// Fügt `board` bei `at` (gerastet) ein.
///
/// `len` ist der Platz bis zum nächsten Clip: Noten dahinter fallen weg, längere werden gekürzt. Eine Note, die mit Anfang und Tonhöhe
/// schon in der Liste liegt, wird nicht verdoppelt. `None`, wenn nichts übrig bleibt.
pub fn paste(notes: &[Note], board: &Board, at: Tick, len: Tick, grid: Grid) -> Option<Placed> {
    let at = grid.snap(at);
    place(notes, board, at, len, grid)
}

/// Dupliziert die gewählten Noten direkt hinter sich: um die auf den Rasterschritt aufgerundete
/// Länge vom frühesten Anfang bis zum spätesten Ende. `None` ohne Auswahl oder wenn nichts in
/// den Platz `len` passt.
pub fn duplicate(notes: &[Note], selected: &[usize], len: Tick, grid: Grid) -> Option<Placed> {
    let board = copy_selection(notes, selected)?;
    let at = block_end(notes, selected, grid)?;
    place(notes, &board, at, len, grid)
}

/// Verschiebt die Auswahl um `steps` Rasterschritte und `semitones` Halbtöne.
///
/// Die Tonhöhen klemmen als Gruppe auf 0..=127, die Anfänge am Clipanfang. Würde eine Note
/// hinter das Clipende `len` rücken, bleibt alles gleich (`None`). `None` auch ohne Auswahl
/// oder ohne Änderung.
pub fn nudge(
    notes: &[Note],
    selected: &[usize],
    steps: i32,
    semitones: i32,
    len: Tick,
    grid: Grid,
) -> Option<Placed> {
    nudge_locked(notes, selected, steps, semitones, len, grid, None)
}

/// Wie [`nudge`], mit Skalen Sperre: die verschobenen Noten rasten auf die Skala ein, eine
/// Pfeiltaste hoch oder runter springt also zur nächsten Skalennote in dieser Richtung.
pub fn nudge_locked(
    notes: &[Note],
    selected: &[usize],
    steps: i32,
    semitones: i32,
    len: Tick,
    grid: Grid,
    lock: Option<ScaleSetting>,
) -> Option<Placed> {
    let idx = valid(notes, selected);
    let chosen: Vec<Note> = idx.iter().filter_map(|i| notes.get(*i).copied()).collect();
    if chosen.is_empty() {
        return None;
    }
    let step = i64::try_from(grid.step().unwrap_or(FALLBACK_LENGTH.0)).unwrap_or(i64::MAX);
    let dt = i64::from(steps).saturating_mul(step);
    let after = move_notes_locked(notes, &idx, dt, semitones, grid, lock);
    let all: Vec<usize> = (0..chosen.len()).collect();
    let moved = move_notes_locked(&chosen, &all, dt, semitones, grid, lock);
    if after == notes || moved.iter().any(|n| n.start >= len) {
        return None;
    }
    let selected = indices_of(&after, &moved);
    let next = moved
        .iter()
        .map(|n| n.start.saturating_add(n.length))
        .max()
        .unwrap_or(Tick::ZERO);
    Some(Placed {
        after,
        selected,
        next,
    })
}

/// Legt die Noten von `board` ab `at` in die Liste, ohne `at` zu rasten.
fn place(notes: &[Note], board: &Board, at: Tick, len: Tick, grid: Grid) -> Option<Placed> {
    let fresh: Vec<Note> = clamp_to_clip(&board.placed_at(at), len)
        .into_iter()
        .filter(|n| {
            !notes
                .iter()
                .any(|o| o.start == n.start && o.pitch == n.pitch)
        })
        .collect();
    if fresh.is_empty() {
        return None;
    }
    let mut after = notes.to_vec();
    after.extend_from_slice(&fresh);
    sort_notes(&mut after);
    let selected = indices_of(&after, &fresh);
    let next = at.saturating_add(round_up_to_grid(board.span, grid));
    Some(Placed {
        after,
        selected,
        next,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::piano_roll::notes::Grid;
    use crate::timeline::viewport::Snap;
    use rustdaw_model::{PPQ, TimeSig};

    const STEP: u64 = PPQ / 4;
    const LEN: Tick = Tick(PPQ * 4);

    fn n(start: u64, length: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity: 90,
        }
    }

    fn grid() -> Grid {
        Grid {
            snap: Snap::Div(16),
            meter: TimeSig::COMMON,
            phase: Tick::ZERO,
        }
    }

    fn off() -> Grid {
        Grid {
            snap: Snap::Off,
            meter: TimeSig::COMMON,
            phase: Tick::ZERO,
        }
    }

    fn picked(placed: &Placed) -> Vec<Note> {
        placed
            .selected
            .iter()
            .filter_map(|i| placed.after.get(*i).copied())
            .collect()
    }

    #[test]
    fn block_end_is_earliest_start_plus_rounded_span() {
        let notes = [n(STEP, STEP, 60), n(STEP * 2, STEP + 1, 64)];
        assert_eq!(block_end(&notes, &[0, 1], grid()), Some(Tick(STEP * 4)));
        assert_eq!(block_end(&notes, &[], grid()), None);
    }

    #[test]
    fn select_all_lists_every_note_that_starts_in_the_clip() {
        let notes = [n(0, STEP, 60), n(STEP, STEP, 60), n(LEN.0, STEP, 60)];
        assert_eq!(select_all(&notes, Tick(LEN.0 + 1)), vec![0, 1, 2]);
        assert_eq!(select_all(&notes, LEN), vec![0, 1], "gekürzter Clip");
        assert!(select_all(&[], LEN).is_empty());
    }

    #[test]
    fn copy_stores_starts_relative_to_the_earliest_note() {
        let notes = [n(0, 10, 50), n(STEP, STEP, 60), n(STEP * 3, STEP, 62)];
        let board = copy_selection(&notes, &[2, 1]).expect("board");
        assert_eq!(board.notes, vec![n(0, STEP, 60), n(STEP * 2, STEP, 62)]);
        assert_eq!(board.span, Tick(STEP * 3));
    }

    #[test]
    fn copy_without_valid_selection_is_none() {
        let notes = [n(0, 10, 50)];
        assert_eq!(copy_selection(&notes, &[]), None);
        assert_eq!(copy_selection(&notes, &[5]), None);
    }

    #[test]
    fn round_up_goes_to_the_next_step_and_never_below_one() {
        assert_eq!(round_up_to_grid(Tick(STEP), grid()), Tick(STEP));
        assert_eq!(round_up_to_grid(Tick(STEP + 1), grid()), Tick(STEP * 2));
        assert_eq!(round_up_to_grid(Tick(1), grid()), Tick(STEP));
        assert_eq!(round_up_to_grid(Tick(77), off()), Tick(77));
    }

    #[test]
    fn paste_snaps_selects_the_copies_and_reports_the_block_end() {
        let notes = [n(0, STEP, 60)];
        let board = copy_selection(&notes, &[0]).expect("board");
        let placed = paste(&notes, &board, Tick(STEP * 2 + 5), LEN, grid()).expect("placed");
        assert_eq!(placed.after, vec![n(0, STEP, 60), n(STEP * 2, STEP, 60)]);
        assert_eq!(placed.selected, vec![1]);
        assert_eq!(placed.next, Tick(STEP * 3));
        assert_eq!(picked(&placed), vec![n(STEP * 2, STEP, 60)]);
    }

    #[test]
    fn paste_clips_at_the_clip_end_and_drops_notes_behind_it() {
        let board = Board {
            notes: vec![n(0, STEP * 4, 60), n(STEP * 2, STEP, 62)],
            span: Tick(STEP * 3),
        };
        let at = Tick(LEN.0 - STEP * 2);
        let placed = paste(&[], &board, at, LEN, grid()).expect("placed");
        assert_eq!(placed.after, vec![n(at.0, STEP * 2, 60)]);
        assert_eq!(paste(&[], &board, LEN, LEN, grid()), None);
    }

    #[test]
    fn paste_does_not_double_a_note_with_same_start_and_pitch() {
        let notes = [n(0, STEP, 60)];
        let board = copy_selection(&notes, &[0]).expect("board");
        assert_eq!(paste(&notes, &board, Tick::ZERO, LEN, grid()), None);
    }

    #[test]
    fn repeated_paste_at_next_lays_blocks_one_after_another() {
        let mut notes = vec![n(0, STEP, 60), n(STEP, STEP, 62)];
        let board = copy_selection(&notes, &[0, 1]).expect("board");
        let mut at = round_up_to_grid(board.span, grid());
        for _ in 0..2 {
            let placed = paste(&notes, &board, at, LEN, grid()).expect("placed");
            at = placed.next;
            notes = placed.after;
        }
        let starts: Vec<u64> = notes.iter().map(|x| x.start.0).collect();
        assert_eq!(
            starts,
            vec![0, STEP, STEP * 2, STEP * 3, STEP * 4, STEP * 5]
        );
    }

    #[test]
    fn duplicate_puts_copies_after_the_rounded_up_span() {
        let notes = [
            n(STEP, STEP, 60),
            n(STEP * 2, STEP + 1, 64),
            n(STEP * 9, 5, 70),
        ];
        let placed = duplicate(&notes, &[0, 1], LEN, grid()).expect("placed");
        // Spanne STEP bis STEP*3+1 = 2*STEP+1, aufgerundet 3*STEP.
        assert_eq!(placed.after.len(), 5);
        assert_eq!(
            picked(&placed),
            vec![n(STEP * 4, STEP, 60), n(STEP * 5, STEP + 1, 64)]
        );
        assert_eq!(placed.next, Tick(STEP * 7));
    }

    #[test]
    fn duplicate_without_selection_or_room_is_none() {
        let notes = [n(0, STEP, 60)];
        assert_eq!(duplicate(&notes, &[], LEN, grid()), None);
        let late = [n(LEN.0 - STEP, STEP, 60)];
        assert_eq!(duplicate(&late, &[0], LEN, grid()), None);
    }

    #[test]
    fn nudge_moves_pitch_and_time_and_keeps_the_selection() {
        let notes = [n(0, STEP, 60), n(STEP, STEP, 64)];
        let placed = nudge(&notes, &[0, 1], 1, 12, LEN, grid()).expect("placed");
        assert_eq!(placed.after, vec![n(STEP, STEP, 72), n(STEP * 2, STEP, 76)]);
        assert_eq!(placed.selected, vec![0, 1]);
    }

    #[test]
    fn nudge_clamps_pitch_as_a_group_and_start_at_zero() {
        let notes = [n(0, STEP, 120), n(STEP, STEP, 126)];
        let up = nudge(&notes, &[0, 1], 0, 12, LEN, grid()).expect("placed");
        assert_eq!(up.after, vec![n(0, STEP, 121), n(STEP, STEP, 127)]);
        assert_eq!(nudge(&up.after, &[0, 1], 0, 1, LEN, grid()), None);
        let low = [n(0, STEP, 0)];
        assert_eq!(nudge(&low, &[0], 0, -1, LEN, grid()), None);
        assert_eq!(nudge(&low, &[0], -1, 0, LEN, grid()), None);
    }

    #[test]
    fn nudge_right_stops_at_the_clip_end_and_ignores_empty_selection() {
        let notes = [n(LEN.0 - STEP, STEP, 60)];
        assert_eq!(nudge(&notes, &[0], 1, 0, LEN, grid()), None);
        assert_eq!(nudge(&notes, &[], 0, 1, LEN, grid()), None);
    }

    #[test]
    fn nudge_reorders_and_selects_the_moved_notes_only() {
        let notes = [n(0, STEP, 60), n(0, STEP, 70)];
        let placed = nudge(&notes, &[0], 0, 20, LEN, grid()).expect("placed");
        assert_eq!(placed.after, vec![n(0, STEP, 70), n(0, STEP, 80)]);
        assert_eq!(placed.selected, vec![1]);
    }

    #[test]
    fn a_locked_nudge_jumps_to_the_next_scale_note_in_its_direction() {
        use crate::piano_roll::scale::Scale;
        let c_major = Some(ScaleSetting {
            root: 0,
            scale: Scale::Major,
        });
        // E (64) einen Halbton hoch ist F (65), in der Skala. C (60) hoch wäre Cis, es wird D.
        let e = vec![n(0, 480, 64)];
        let up = nudge_locked(&e, &[0], 0, 1, LEN, grid(), c_major).expect("placed");
        assert_eq!(up.after[0].pitch, 65);
        let c = vec![n(0, 480, 60)];
        let up = nudge_locked(&c, &[0], 0, 1, LEN, grid(), c_major).expect("placed");
        assert_eq!(up.after[0].pitch, 62);
        // D runter wäre Cis, es wird C.
        let d = vec![n(0, 480, 62)];
        let down = nudge_locked(&d, &[0], 0, -1, LEN, grid(), c_major).expect("placed");
        assert_eq!(down.after[0].pitch, 60);
        // Ohne Sperre bleibt es bei einem Halbton, und die Auswahl folgt den Noten.
        let free = nudge_locked(&c, &[0], 0, 1, LEN, grid(), None).expect("placed");
        assert_eq!(free.after[0].pitch, 61);
        assert_eq!(up.selected, vec![0]);
    }
}
