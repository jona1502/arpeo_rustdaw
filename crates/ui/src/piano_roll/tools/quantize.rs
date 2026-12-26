//! Quantisieren mit Stärke, Swing und Wahl von Anfang, Ende oder beidem.

use rustdaw_model::{Note, Tick};

use super::{Edited, rebuild};
use crate::piano_roll::notes::{Grid, valid};

/// Was quantisiert wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuantizeTarget {
    /// Nur die Anfänge, die Länge bleibt.
    Starts,
    /// Nur die Enden, der Anfang bleibt.
    Ends,
    /// Anfänge und Enden.
    Both,
}

/// Einstellungen des Quantisierens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QuantizeOptions {
    /// Raster, auf das gezogen wird.
    pub grid: Grid,
    /// Stärke in Prozent, 0 ändert nichts, 100 und mehr setzt aufs Raster.
    pub strength: u8,
    /// Swing in Prozent: verzögert jede zweite Rasterstelle um so viel Prozent des halben
    /// Rasterschritts.
    pub swing: u8,
    /// Anfang, Ende oder beides.
    pub target: QuantizeTarget,
}

/// Die Rasterstelle, auf die `tick` zieht: die nächste, jede zweite um den Swing verschoben.
/// Bei ausgeschaltetem Raster bleibt `tick`.
pub fn grid_target(tick: u64, grid: Grid, swing: u8) -> u64 {
    let Some(step) = grid.step().filter(|s| *s > 0) else {
        return tick;
    };
    let index = tick.saturating_add(grid.phase.0).saturating_add(step / 2) / step;
    let pos = index.saturating_mul(step);
    let pos = if index % 2 == 1 {
        pos.saturating_add(step.saturating_mul(u64::from(swing.min(100))) / 200)
    } else {
        pos
    };
    pos.saturating_sub(grid.phase.0)
}

/// Die Note mit Anfang `start` und Ende `end`. Die Länge fällt nie unter einen Rasterschritt,
/// außer die Note war schon kürzer, dann behält sie ihre Länge.
fn with_end(note: Note, start: u64, end: u64, grid: Grid) -> Note {
    let floor = grid.min_length().min(note.length);
    Note {
        start: Tick(start),
        length: Tick(end.saturating_sub(start)).max(floor),
        ..note
    }
}

/// Quantisiert die Noten an `targets`, `selected` bleibt die Auswahl.
pub fn quantize_with(
    notes: &[Note],
    targets: &[usize],
    selected: &[usize],
    opts: QuantizeOptions,
) -> Edited {
    if opts.strength == 0 {
        return rebuild(notes, &[], selected);
    }
    let strength = i128::from(opts.strength.min(100));
    let toward = |from: u64| {
        let to = i128::from(grid_target(from, opts.grid, opts.swing));
        let moved = i128::from(from) + (to - i128::from(from)) * strength / 100;
        u64::try_from(moved).unwrap_or(from)
    };
    let replace: Vec<(usize, Note)> = valid(notes, targets)
        .into_iter()
        .filter_map(|i| {
            let note = *notes.get(i)?;
            let end = note.start.saturating_add(note.length).0;
            let out = match opts.target {
                QuantizeTarget::Starts => Note {
                    start: Tick(toward(note.start.0)),
                    ..note
                },
                QuantizeTarget::Ends => with_end(note, note.start.0, toward(end), opts.grid),
                QuantizeTarget::Both => {
                    with_end(note, toward(note.start.0), toward(end), opts.grid)
                }
            };
            Some((i, out))
        })
        .collect();
    rebuild(notes, &replace, selected)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::viewport::Snap;
    use rustdaw_model::{PPQ, Tick, TimeSig};

    const STEP: u64 = PPQ / 4;

    fn n(start: u64, length: u64) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch: 60,
            velocity: 80,
        }
    }

    fn opts(strength: u8, swing: u8, target: QuantizeTarget) -> QuantizeOptions {
        QuantizeOptions {
            grid: Grid {
                snap: Snap::Div(16),
                meter: TimeSig::COMMON,
                phase: Tick::ZERO,
            },
            strength,
            swing,
            target,
        }
    }

    fn run(notes: &[Note], o: QuantizeOptions) -> Vec<Note> {
        let all: Vec<usize> = (0..notes.len()).collect();
        quantize_with(notes, &all, &[], o).notes
    }

    #[test]
    fn grid_target_without_swing_is_the_plain_snap() {
        let g = opts(100, 0, QuantizeTarget::Starts).grid;
        for tick in [0, 1, 119, 120, 121, 250, 479, 480, 1000] {
            assert_eq!(grid_target(tick, g, 0), g.snap(Tick(tick)).0, "{tick}");
        }
    }

    #[test]
    fn swing_delays_every_second_grid_position() {
        let g = opts(100, 0, QuantizeTarget::Starts).grid;
        assert_eq!(grid_target(0, g, 100), 0);
        assert_eq!(grid_target(250, g, 100), STEP + STEP / 2);
        assert_eq!(grid_target(250, g, 50), STEP + STEP / 4);
        assert_eq!(grid_target(2 * STEP + 3, g, 100), 2 * STEP);
        assert_eq!(grid_target(3 * STEP, g, 100), 3 * STEP + STEP / 2);
    }

    #[test]
    fn grid_target_is_unchanged_without_a_grid() {
        let g = Grid {
            snap: Snap::Off,
            meter: TimeSig::COMMON,
            phase: Tick::ZERO,
        };
        assert_eq!(grid_target(251, g, 80), 251);
    }

    #[test]
    fn starts_snap_and_keep_the_length() {
        let out = run(&[n(250, 100)], opts(100, 0, QuantizeTarget::Starts));
        assert_eq!(out, vec![n(STEP, 100)]);
    }

    #[test]
    fn strength_moves_part_of_the_way() {
        let out = run(&[n(200, 100)], opts(50, 0, QuantizeTarget::Starts));
        assert_eq!(out, vec![n(220, 100)]);
        let out = run(&[n(200, 100)], opts(0, 0, QuantizeTarget::Starts));
        assert_eq!(out, vec![n(200, 100)]);
        let out = run(&[n(200, 100)], opts(250, 0, QuantizeTarget::Starts));
        assert_eq!(out, vec![n(STEP, 100)]);
    }

    #[test]
    fn swing_pushes_the_second_position_back() {
        let out = run(&[n(250, 100)], opts(100, 100, QuantizeTarget::Starts));
        assert_eq!(out, vec![n(STEP + STEP / 2, 100)]);
    }

    #[test]
    fn ends_only_keeps_the_start_and_snaps_the_end() {
        let out = run(&[n(0, 230)], opts(100, 0, QuantizeTarget::Ends));
        assert_eq!(out, vec![n(0, STEP)]);
        let out = run(&[n(10, 700)], opts(100, 0, QuantizeTarget::Ends));
        assert_eq!(out, vec![n(10, 710)]);
    }

    #[test]
    fn ends_never_collapse_a_note() {
        // Das Ende rastet auf 0, die Note behält ihre Länge; sonst nie unter einem Rasterschritt.
        let out = run(&[n(0, 100)], opts(100, 0, QuantizeTarget::Ends));
        assert_eq!(out, vec![n(0, 100)]);
        let out = run(&[n(250, 300)], opts(100, 0, QuantizeTarget::Ends));
        assert_eq!(out, vec![n(250, STEP)]);
    }

    #[test]
    fn both_snaps_start_and_end() {
        let out = run(&[n(10, 215)], opts(100, 0, QuantizeTarget::Both));
        assert_eq!(out, vec![n(0, STEP)]);
    }

    #[test]
    fn only_the_targets_change_and_the_selection_follows() {
        let notes = vec![n(250, 100), n(500, 100), n(990, 100)];
        let out = quantize_with(&notes, &[0, 2], &[2], opts(100, 0, QuantizeTarget::Starts));
        assert_eq!(out.notes, vec![n(STEP, 100), n(500, 100), n(960, 100)]);
        assert_eq!(out.selected, vec![2]);
    }

    #[test]
    fn no_grid_changes_nothing() {
        let mut o = opts(100, 100, QuantizeTarget::Both);
        o.grid.snap = Snap::Off;
        let notes = vec![n(250, 100)];
        assert_eq!(run(&notes, o), notes);
    }
}
