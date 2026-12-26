//! Laufender Zug in der Piano Roll: Verschieben, Länge ändern, Velocity setzen.

use rustdaw_model::{Note, Tick};

use super::super::NotesEdit;
use super::super::geometry::indices_of;
use super::super::lock::{move_notes_locked, moved_pitch};
use super::super::notes::{Grid, resize_selection, set_velocity, sort_notes};
use super::super::scale::ScaleSetting;
use super::super::tools::velocity::{RampPoint, notes_between, ramp_velocity};

/// Was gezogen wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DragKind {
    Move,
    Resize,
    Velocity,
    /// Linie in der Velocity Spur, mit Alt gezogen.
    VelocityLine,
}

impl DragKind {
    pub(super) fn label(self) -> &'static str {
        match self {
            DragKind::Move => NotesEdit::MOVE,
            DragKind::Resize => NotesEdit::RESIZE,
            DragKind::Velocity => NotesEdit::VELOCITY,
            DragKind::VelocityLine => NotesEdit::VELOCITY_LINE,
        }
    }
}

/// Zeigerstand eines Zugs in Noten Einheiten.
#[derive(Clone, Copy, Debug)]
pub(super) struct Pointer {
    /// Tick unter dem Zeiger, ungerundet.
    pub(super) tick: f64,
    /// Tonhöhe der Zeile unter dem Zeiger, am Rand geklemmt.
    pub(super) pitch: u8,
    /// Velocity zur Höhe in der Velocity Spur.
    pub(super) velocity: u8,
}

/// Ein laufender Zug. Rechnet die Vorschau aus dem Stand beim Anfassen, ohne Zustand zu ändern.
pub(super) struct Drag {
    pub(super) kind: DragKind,
    /// Noten beim Anfassen.
    pub(super) base: Vec<Note>,
    /// Gezogene Noten als Indizes in `base`, aufsteigend.
    pub(super) sel_idx: Vec<usize>,
    /// Die gezogenen Noten als Werte, um sie nach dem Sortieren wiederzufinden.
    pub(super) sel_vals: Vec<Note>,
    /// Zeiger beim Anfassen.
    pub(super) anchor: Pointer,
    /// Die angefasste Note (Index in `base`): beim Längenzug ändern sich die übrigen gewählten
    /// Noten um dieselbe Differenz wie sie, beim Verschieben ist sie zu hören.
    pub(super) focus: Option<usize>,
    /// Die Noten entstanden mit diesem Druck: Stand davor und Label, gemeldet wird beides
    /// zusammen beim Loslassen.
    pub(super) created: Option<(Vec<Note>, &'static str)>,
}

/// Die Vorschaulinie eines Alt Zugs in der Velocity Spur: Anfang und Ende als Tick und Velocity.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct VelocityLine {
    pub(super) from: (f64, u8),
    pub(super) to: (f64, u8),
}

impl Drag {
    /// Die Linie vom Anfasspunkt bis zum Zeiger `p`, nur für [`DragKind::VelocityLine`].
    pub(super) fn line(&self, p: Pointer) -> Option<VelocityLine> {
        (self.kind == DragKind::VelocityLine).then_some(VelocityLine {
            from: (self.anchor.tick, self.anchor.velocity),
            to: (p.tick, p.velocity),
        })
    }

    pub(super) fn begin(
        kind: DragKind,
        base: &[Note],
        sel_idx: Vec<usize>,
        anchor: Pointer,
    ) -> Self {
        let sel_vals = sel_idx
            .iter()
            .filter_map(|i| base.get(*i).copied())
            .collect();
        Self {
            kind,
            base: base.to_vec(),
            sel_idx,
            sel_vals,
            anchor,
            focus: None,
            created: None,
        }
    }

    /// Setzt die angefasste Note.
    pub(super) fn with_focus(mut self, index: usize) -> Self {
        self.focus = Some(index);
        self
    }

    /// Merkt den Stand `before`, in dem die gezogenen Noten noch fehlten.
    pub(super) fn creating(mut self, before: Vec<Note>, label: &'static str) -> Self {
        self.created = Some((before, label));
        self
    }

    /// Derselbe Zug neu gesetzter Noten über einem neuen Stand `notes` des Clips.
    pub(super) fn rebased(mut self, notes: &[Note]) -> Self {
        self.base = notes.to_vec();
        self.base.extend_from_slice(&self.sel_vals);
        sort_notes(&mut self.base);
        self.sel_idx = indices_of(&self.base, &self.sel_vals);
        if let Some((before, _)) = self.created.as_mut() {
            *before = notes.to_vec();
        }
        self
    }

    /// Was beim Zeigerstand `p` zu hören ist: Tonhöhen und Anschlag. Beim Verschieben die
    /// angefasste Note, bei einem neuen Akkord alle seine Töne, sonst nichts.
    pub(super) fn heard(&self, p: Pointer, lock: Option<ScaleSetting>) -> Option<(Vec<u8>, u8)> {
        if self.kind != DragKind::Move {
            return None;
        }
        let delta = i32::from(p.pitch) - i32::from(self.anchor.pitch);
        let grabbed = self.focus.and_then(|i| self.base.get(i));
        let heard: Vec<&Note> = match grabbed {
            Some(note) => vec![note],
            None => self.sel_vals.iter().collect(),
        };
        let velocity = heard.first()?.velocity;
        let pitches = heard
            .iter()
            .map(|n| moved_pitch(&self.sel_vals, n.pitch, delta, lock))
            .collect();
        Some((pitches, velocity))
    }

    /// Notenliste und Auswahl (Indizes in der neuen Liste) beim Zeigerstand `p`.
    pub(super) fn preview(
        &self,
        p: Pointer,
        grid: Grid,
        lock: Option<ScaleSetting>,
    ) -> (Vec<Note>, Vec<usize>) {
        match self.kind {
            DragKind::Move => {
                let dt = (p.tick - self.anchor.tick).round() as i64;
                let dp = i32::from(p.pitch) - i32::from(self.anchor.pitch);
                let after = move_notes_locked(&self.base, &self.sel_idx, dt, dp, grid, lock);
                // Dieselbe Verschiebung allein auf den gewählten Noten gibt ihre neuen Werte.
                let all: Vec<usize> = (0..self.sel_vals.len()).collect();
                let moved = move_notes_locked(&self.sel_vals, &all, dt, dp, grid, lock);
                let sel = indices_of(&after, &moved);
                (after, sel)
            }
            DragKind::Resize => {
                let end = Tick(p.tick.max(0.0).round() as u64);
                let after = self
                    .focus
                    .or_else(|| self.sel_idx.first().copied())
                    .map_or_else(
                        || self.base.clone(),
                        |i| resize_selection(&self.base, &self.sel_idx, i, end, grid),
                    );
                (after, self.sel_idx.clone())
            }
            DragKind::Velocity => (
                set_velocity(&self.base, &self.sel_idx, p.velocity),
                self.sel_idx.clone(),
            ),
            DragKind::VelocityLine => {
                let a = RampPoint {
                    tick: self.anchor.tick,
                    velocity: f64::from(self.anchor.velocity),
                };
                let b = RampPoint {
                    tick: p.tick,
                    velocity: f64::from(p.velocity),
                };
                let under = notes_between(&self.base, a.tick, b.tick);
                let out = ramp_velocity(&self.base, &under, &self.sel_idx, a, b);
                (out.notes, out.selected)
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::viewport::Snap;
    use rustdaw_model::TimeSig;

    fn n(start: u64, length: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity: 80,
        }
    }

    fn grid() -> Grid {
        Grid {
            snap: Snap::Div(4),
            meter: TimeSig::COMMON,
            phase: Tick::ZERO,
        }
    }

    fn at(tick: f64, pitch: u8, velocity: u8) -> Pointer {
        Pointer {
            tick,
            pitch,
            velocity,
        }
    }

    #[test]
    fn moving_follows_the_pointer_and_keeps_the_selection() {
        let base = vec![n(0, 480, 60), n(960, 480, 64)];
        let drag = Drag::begin(DragKind::Move, &base, vec![0], at(100.0, 60, 0));
        let (after, sel) = drag.preview(at(1060.0, 62, 0), grid(), None);
        assert_eq!(after, vec![n(960, 480, 62), n(960, 480, 64)]);
        assert_eq!(sel, vec![0]);
        // Nach dem Sortieren steht die gezogene Note woanders, die Auswahl folgt ihr.
        let (after, sel) = drag.preview(at(100.0 + 1920.0, 70, 0), grid(), None);
        assert_eq!(after, vec![n(960, 480, 64), n(1920, 480, 70)]);
        assert_eq!(sel, vec![1]);
    }

    #[test]
    fn moving_back_to_the_start_changes_nothing() {
        let base = vec![n(0, 480, 60), n(960, 480, 64)];
        let drag = Drag::begin(DragKind::Move, &base, vec![1], at(1000.0, 64, 0));
        let (after, sel) = drag.preview(at(1000.0, 64, 0), grid(), None);
        assert_eq!(after, base);
        assert_eq!(sel, vec![1]);
    }

    #[test]
    fn resizing_moves_the_end_to_the_pointer() {
        let base = vec![n(0, 480, 60), n(960, 480, 64)];
        let drag = Drag::begin(DragKind::Resize, &base, vec![0], at(480.0, 60, 0));
        let (after, sel) = drag.preview(at(1900.0, 60, 0), grid(), None);
        assert_eq!(after[0].length, Tick(1920));
        assert_eq!(after[1], base[1]);
        assert_eq!(sel, vec![0]);
        // Nie kürzer als ein Rasterschritt.
        let (after, _) = drag.preview(at(-50.0, 60, 0), grid(), None);
        assert_eq!(after[0].length, Tick(960));
    }

    #[test]
    fn resizing_a_selection_moves_all_ends_by_the_same_amount() {
        let base = vec![n(0, 480, 60), n(0, 960, 64), n(1920, 480, 67)];
        let drag = Drag::begin(DragKind::Resize, &base, vec![0, 1], at(480.0, 60, 0)).with_focus(0);
        let (after, sel) = drag.preview(at(1920.0, 60, 0), grid(), None);
        assert_eq!(after[0].length, Tick(1920));
        assert_eq!(after[1].length, Tick(2400));
        assert_eq!(after[2], base[2]);
        assert_eq!(sel, vec![0, 1]);
    }

    #[test]
    fn moving_with_the_scale_lock_snaps_the_dragged_notes() {
        use crate::piano_roll::scale::Scale;
        let c_major = Some(ScaleSetting {
            root: 0,
            scale: Scale::Major,
        });
        let base = vec![n(0, 480, 60), n(960, 480, 64)];
        let drag = Drag::begin(DragKind::Move, &base, vec![0], at(100.0, 60, 0));
        // Einen Halbton hoch wäre Cis, die Sperre macht daraus D.
        let (after, sel) = drag.preview(at(100.0, 61, 0), grid(), c_major);
        assert_eq!(after[0].pitch, 62);
        assert_eq!(after[1], base[1]);
        assert_eq!(sel, vec![0]);
        // Ohne Sperre bleibt es beim Halbton.
        let (free, _) = drag.preview(at(100.0, 61, 0), grid(), None);
        assert_eq!(free[0].pitch, 61);
    }

    #[test]
    fn velocity_drag_sets_all_selected_notes() {
        let base = vec![n(0, 480, 60), n(960, 480, 64), n(1920, 480, 67)];
        let drag = Drag::begin(DragKind::Velocity, &base, vec![0, 2], at(0.0, 0, 90));
        let (after, sel) = drag.preview(at(0.0, 0, 33), grid(), None);
        let vel: Vec<u8> = after.iter().map(|x| x.velocity).collect();
        assert_eq!(vel, vec![33, 80, 33]);
        assert_eq!(sel, vec![0, 2]);
    }

    #[test]
    fn velocity_line_ramps_the_notes_under_the_line() {
        let base = vec![
            n(0, 480, 60),
            n(480, 480, 60),
            n(960, 480, 60),
            n(1920, 480, 60),
        ];
        let drag = Drag::begin(DragKind::VelocityLine, &base, vec![3], at(0.0, 0, 20));
        let (after, sel) = drag.preview(at(960.0, 0, 120), grid(), None);
        let vel: Vec<u8> = after.iter().map(|x| x.velocity).collect();
        assert_eq!(vel, vec![20, 70, 120, 80]);
        assert_eq!(sel, vec![3]);
        // Nach links gezogen ist es dieselbe Linie rückwärts.
        let drag = Drag::begin(DragKind::VelocityLine, &base, vec![], at(960.0, 0, 120));
        let (after, _) = drag.preview(at(0.0, 0, 20), grid(), None);
        let vel: Vec<u8> = after.iter().map(|x| x.velocity).collect();
        assert_eq!(vel, vec![20, 70, 120, 80]);
    }

    #[test]
    fn velocity_line_with_no_note_under_it_changes_nothing() {
        let base = vec![n(0, 480, 60), n(1920, 480, 60)];
        let drag = Drag::begin(DragKind::VelocityLine, &base, vec![], at(500.0, 0, 20));
        let (after, _) = drag.preview(at(900.0, 0, 120), grid(), None);
        assert_eq!(after, base);
    }

    #[test]
    fn the_line_has_its_own_undo_label() {
        assert_eq!(DragKind::VelocityLine.label(), NotesEdit::VELOCITY_LINE);
    }

    #[test]
    fn drag_labels_match_the_edit_labels() {
        assert_eq!(DragKind::Move.label(), NotesEdit::MOVE);
        assert_eq!(DragKind::Resize.label(), NotesEdit::RESIZE);
        assert_eq!(DragKind::Velocity.label(), NotesEdit::VELOCITY);
    }

    #[test]
    fn alt_moves_by_single_ticks() {
        let base = vec![n(0, 480, 60), n(960, 480, 64)];
        let drag = Drag::begin(DragKind::Move, &base, vec![0], at(100.0, 60, 0));
        let (after, _) = drag.preview(at(1067.0, 60, 0), grid().for_drag(true), None);
        // Die gezogene Note sortiert sich hinter die Note bei 960.
        assert_eq!(after[1], n(967, 480, 60));
        // Ohne Alt rastet derselbe Zug auf 960.
        let (after, _) = drag.preview(at(1067.0, 60, 0), grid().for_drag(false), None);
        assert_eq!(after[0], n(960, 480, 60));
    }

    #[test]
    fn alt_resizes_to_the_exact_tick_with_a_one_tick_minimum() {
        let base = vec![n(0, 480, 60)];
        let drag = Drag::begin(DragKind::Resize, &base, vec![0], at(480.0, 60, 0));
        let free = grid().for_drag(true);
        let (after, _) = drag.preview(at(1900.0, 60, 0), free, None);
        assert_eq!(after[0].length, Tick(1900));
        let (after, _) = drag.preview(at(-50.0, 60, 0), free, None);
        assert_eq!(after[0].length, Tick(1));
    }

    #[test]
    fn velocity_line_runs_from_the_anchor_to_the_pointer() {
        let base = vec![n(0, 480, 60)];
        let drag = Drag::begin(DragKind::VelocityLine, &base, vec![], at(100.0, 0, 20));
        let line = drag.line(at(900.0, 5, 120)).expect("Linie");
        assert_eq!(line.from, (100.0, 20));
        assert_eq!(line.to, (900.0, 120));
    }

    #[test]
    fn only_the_velocity_line_drag_has_a_line() {
        let base = vec![n(0, 480, 60)];
        for kind in [DragKind::Move, DragKind::Resize, DragKind::Velocity] {
            let drag = Drag::begin(kind, &base, vec![0], at(0.0, 0, 20));
            assert_eq!(drag.line(at(10.0, 0, 30)), None, "{kind:?}");
        }
    }
}
