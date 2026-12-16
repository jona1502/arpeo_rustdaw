//! Quantisieren mit Stärke, Swing und Wahl von Anfang, Ende oder beidem.

use rustdaw_model::Note;

use super::Edited;
use crate::piano_roll::notes::Grid;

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
    let _ = (tick, grid, swing);
    todo!("implemented in next commit")
}

/// Quantisiert die Noten an `targets`, `selected` bleibt die Auswahl.
pub fn quantize_with(
    notes: &[Note],
    targets: &[usize],
    selected: &[usize],
    opts: QuantizeOptions,
) -> Edited {
    let _ = (notes, targets, selected, opts);
    todo!("implemented in next commit")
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
    #[ignore = "implemented in next commit"]
    fn grid_target_without_swing_is_the_plain_snap() {
        let g = opts(100, 0, QuantizeTarget::Starts).grid;
        for tick in [0, 1, 119, 120, 121, 250, 479, 480, 1000] {
            assert_eq!(grid_target(tick, g, 0), g.snap(Tick(tick)).0, "{tick}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn swing_delays_every_second_grid_position() {
        let g = opts(100, 0, QuantizeTarget::Starts).grid;
        assert_eq!(grid_target(0, g, 100), 0);
        assert_eq!(grid_target(250, g, 100), STEP + STEP / 2);
        assert_eq!(grid_target(250, g, 50), STEP + STEP / 4);
        assert_eq!(grid_target(2 * STEP + 3, g, 100), 2 * STEP);
        assert_eq!(grid_target(3 * STEP, g, 100), 3 * STEP + STEP / 2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn grid_target_is_unchanged_without_a_grid() {
        let g = Grid {
            snap: Snap::Off,
            meter: TimeSig::COMMON,
        };
        assert_eq!(grid_target(251, g, 80), 251);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn starts_snap_and_keep_the_length() {
        let out = run(&[n(250, 100)], opts(100, 0, QuantizeTarget::Starts));
        assert_eq!(out, vec![n(STEP, 100)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn strength_moves_part_of_the_way() {
        let out = run(&[n(200, 100)], opts(50, 0, QuantizeTarget::Starts));
        assert_eq!(out, vec![n(220, 100)]);
        let out = run(&[n(200, 100)], opts(0, 0, QuantizeTarget::Starts));
        assert_eq!(out, vec![n(200, 100)]);
        let out = run(&[n(200, 100)], opts(250, 0, QuantizeTarget::Starts));
        assert_eq!(out, vec![n(STEP, 100)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn swing_pushes_the_second_position_back() {
        let out = run(&[n(250, 100)], opts(100, 100, QuantizeTarget::Starts));
        assert_eq!(out, vec![n(STEP + STEP / 2, 100)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn ends_only_keeps_the_start_and_snaps_the_end() {
        let out = run(&[n(0, 230)], opts(100, 0, QuantizeTarget::Ends));
        assert_eq!(out, vec![n(0, STEP)]);
        let out = run(&[n(10, 700)], opts(100, 0, QuantizeTarget::Ends));
        assert_eq!(out, vec![n(10, 710)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn ends_never_collapse_a_note() {
        // Das Ende rastet auf 0, die Note behält ihre Länge.
        let out = run(&[n(0, 100)], opts(100, 0, QuantizeTarget::Ends));
        assert_eq!(out, vec![n(0, 100)]);
        let out = run(&[n(250, 300)], opts(100, 0, QuantizeTarget::Ends));
        assert_eq!(out, vec![n(250, 230)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn both_snaps_start_and_end() {
        let out = run(&[n(10, 215)], opts(100, 0, QuantizeTarget::Both));
        assert_eq!(out, vec![n(0, STEP)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn only_the_targets_change_and_the_selection_follows() {
        let notes = vec![n(250, 100), n(500, 100), n(990, 100)];
        let out = quantize_with(&notes, &[0, 2], &[2], opts(100, 0, QuantizeTarget::Starts));
        assert_eq!(out.notes, vec![n(STEP, 100), n(500, 100), n(960, 100)]);
        assert_eq!(out.selected, vec![2]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn no_grid_changes_nothing() {
        let mut o = opts(100, 100, QuantizeTarget::Both);
        o.grid.snap = Snap::Off;
        let notes = vec![n(250, 100)];
        assert_eq!(run(&notes, o), notes);
    }
}
