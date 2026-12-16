//! Tastatur der Piano Roll: Löschen, Quantisieren, Escape und die Schritteingabe.

use gpui::{Context, KeyDownEvent, KeyUpEvent};
use rustdaw_model::Note;

use super::super::geometry::indices_of;
use super::super::notes::{delete_notes, quantize};
use super::{NotesEdit, PianoRollView};

/// Stärke in Prozent beim Quantisieren mit `q`.
const QUANTIZE_PERCENT: u8 = 100;

impl PianoRollView {
    /// Schaltet die Schritteingabe um. Aus: Tasten loslassen und den Cursor zurücksetzen.
    pub(super) fn toggle_step_mode(&mut self) {
        self.step_mode = !self.step_mode;
        self.step.reset();
    }

    /// Taste der Schritteingabe. `true`, wenn sie verbraucht wurde.
    fn step_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.open.as_ref() else {
            return false;
        };
        let len = open.length;
        match key {
            "up" => self.step.octave_up(),
            "down" => self.step.octave_down(),
            "right" => self.step.step_forward(self.grid, len),
            "left" | "backspace" => self.step.step_back(self.grid),
            _ => {
                let before = open.notes.clone();
                let placed = self.step.key_down(key, &before, len, self.grid);
                // Gehaltene Taste: auch Wiederholungen und ein Cursor am Clipende verbrauchen sie.
                let Some(after) = placed else {
                    return self.step.is_held(key);
                };
                let sel = after
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| !before.contains(n))
                    .map(|(i, _)| i)
                    .collect();
                self.commit(before, after, sel, NotesEdit::STEP_INPUT, cx);
                return true;
            }
        }
        cx.notify();
        true
    }

    pub(super) fn on_key_up(&mut self, event: &KeyUpEvent, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref().filter(|_| self.step_mode) else {
            return;
        };
        if self
            .step
            .key_up(event.keystroke.key.as_str(), self.grid, open.length)
        {
            cx.notify();
        }
    }

    pub(super) fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let m = &event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            if self.cancel_drag(cx) {
                cx.stop_propagation();
            }
            return;
        }
        if m.control || m.alt || m.platform || self.drag.is_some() {
            return;
        }
        if self.step_mode && self.step_key(key, cx) {
            cx.stop_propagation();
            return;
        }
        if m.shift {
            return;
        }
        let Some(open) = self.open.as_ref().filter(|_| !self.selected.is_empty()) else {
            return;
        };
        let before = open.notes.clone();
        match key {
            "delete" | "backspace" => {
                let after = delete_notes(&before, &self.selected);
                self.commit(before, after, Vec::new(), NotesEdit::DELETE, cx);
            }
            "q" => {
                let after = quantize(&before, &self.selected, self.grid, QUANTIZE_PERCENT);
                let chosen: Vec<Note> = self
                    .selected
                    .iter()
                    .filter_map(|i| before.get(*i).copied())
                    .collect();
                let all: Vec<usize> = (0..chosen.len()).collect();
                let moved = quantize(&chosen, &all, self.grid, QUANTIZE_PERCENT);
                let sel = indices_of(&after, &moved);
                self.commit(before, after, sel, NotesEdit::QUANTIZE, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}
