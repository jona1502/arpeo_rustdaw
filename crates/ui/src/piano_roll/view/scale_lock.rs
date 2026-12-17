//! Skalen Sperre in der Ansicht: Schalter, "An Skala anpassen" und die Markierung der Noten
//! außerhalb der Skala. Die Logik steht in [`super::super::lock`].

use gpui::Context;
use rustdaw_analysis::theory::SnapMode;
use rustdaw_model::Note;

use super::super::geometry::indices_of;
use super::super::lock::{active, out_of_scale, snap_notes};
use super::{NotesEdit, PianoRollView};

impl PianoRollView {
    /// Schaltet die Skalen Sperre um (Knopf "Sperre", Befehl "Skalen Sperre ein oder aus").
    pub fn toggle_scale_lock(&mut self, cx: &mut Context<Self>) {
        self.scale_lock = !self.scale_lock;
        cx.notify();
    }

    /// Knopf der Kopfleiste, schaltet wie [`PianoRollView::toggle_scale_lock`].
    pub(super) fn toggle_scale_lock_button(&mut self, cx: &mut Context<Self>) {
        self.toggle_scale_lock(cx);
    }

    /// "An Skala anpassen": rastet die gewählten Noten (ohne Auswahl alle) auf die nächste
    /// Skalennote ein, ein Undo Schritt. Bei chromatischer Skala oder ohne Änderung passiert
    /// nichts.
    pub fn snap_to_scale(&mut self, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref().filter(|_| self.scale.highlights()) else {
            return;
        };
        let before = open.notes.clone();
        let everything = self.selected.is_empty();
        let targets: Vec<usize> = if everything {
            (0..before.len()).collect()
        } else {
            self.selected.clone()
        };
        let after = snap_notes(&before, &targets, self.scale, SnapMode::Nearest);
        if after == before {
            return;
        }
        let chosen: Vec<Note> = self
            .selected
            .iter()
            .filter_map(|i| before.get(*i).copied())
            .collect();
        let all: Vec<usize> = (0..chosen.len()).collect();
        let moved = snap_notes(&chosen, &all, self.scale, SnapMode::Nearest);
        let sel = indices_of(&after, &moved);
        self.commit(before, after, sel, NotesEdit::SCALE_SNAP, cx);
    }

    /// Die Noten, die die Markierung "außerhalb der Skala" tragen: nur bei eingeschalteter
    /// Sperre und einer Skala, die etwas ausschließt.
    pub(super) fn marked_out_of_scale(&self) -> Vec<usize> {
        let (Some(open), Some(setting)) = (self.open.as_ref(), active(self.scale_lock, self.scale))
        else {
            return Vec::new();
        };
        out_of_scale(&open.notes, setting)
    }
}
