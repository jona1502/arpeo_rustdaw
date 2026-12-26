//! Tastatur der Piano Roll: Löschen, Quantisieren, Escape, Zwischenablage, Pfeile, die
//! Schritteingabe und das Tastaturklavier (Strg+K, siehe `typing`).

use gpui::{Context, KeyDownEvent, KeyUpEvent, Modifiers};
use rustdaw_model::Note;

use super::super::clipboard::{
    block_end, copy_selection, duplicate, nudge_locked, paste, select_all,
};
use super::super::geometry::indices_of;
use super::super::lock::active;
use super::super::notes::{delete_notes, quantize};
use super::super::tools::dialog::ToolKind;
use super::super::tools::split::parts_of;
use super::{NotesEdit, PianoRollView};

/// Stärke in Prozent beim Quantisieren mit `q`.
const QUANTIZE_PERCENT: u8 = 100;

impl PianoRollView {
    /// Schaltet die Schritteingabe um. Aus: Tasten loslassen und den Cursor zurücksetzen.
    pub(super) fn toggle_step_mode(&mut self, cx: &mut Context<Self>) {
        self.step_mode = !self.step_mode;
        self.step.reset();
        if self.step_mode {
            // Beide Betriebsarten belegen dieselben Tasten.
            self.set_typing_mode(false, cx);
        }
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
                    .collect::<Vec<usize>>();
                self.audition_tap(&after, &sel, cx);
                self.commit(before, after, sel, NotesEdit::STEP_INPUT, cx);
                return true;
            }
        }
        cx.notify();
        true
    }

    /// Strg+A, C, X, V, D und K. `true`, wenn die Taste verbraucht wurde, andere Strg Kombinationen
    /// (Undo, Redo) bleiben unberührt und laufen weiter zu den globalen Kürzeln.
    fn ctrl_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.open.as_ref() else {
            return false;
        };
        if !matches!(key, "a" | "c" | "x" | "v" | "d" | "k" | "q" | "l") {
            return false;
        }
        match key {
            "k" => {
                self.toggle_typing_mode(cx);
                return true;
            }
            "q" => {
                self.open_tool(ToolKind::Quantize, cx);
                return true;
            }
            "l" => {
                self.open_tool(ToolKind::Legato, cx);
                return true;
            }
            _ => {}
        }
        let (before, len, room) = (open.notes.clone(), open.length, open.room());
        let selected = self.selected.clone();
        match key {
            "a" => {
                self.selected = select_all(&before, len);
                cx.notify();
            }
            "c" | "x" => {
                let Some(board) = copy_selection(&before, &selected) else {
                    return true;
                };
                self.board = Some(board);
                self.paste_at = block_end(&before, &selected, self.grid).unwrap_or(self.paste_at);
                if key == "x" {
                    let after = delete_notes(&before, &selected);
                    self.commit(before, after, Vec::new(), NotesEdit::CUT, cx);
                }
            }
            "v" => {
                let Some(board) = self.board.clone() else {
                    return true;
                };
                let at = if self.step_mode {
                    self.step.cursor()
                } else {
                    self.paste_at
                };
                self.hint_over_limit(&board.placed_at(self.grid.snap(at)), cx);
                if let Some(placed) = paste(&before, &board, at, room, self.grid) {
                    self.paste_at = placed.next;
                    self.commit_growing(
                        before,
                        placed.after,
                        placed.selected,
                        NotesEdit::PASTE,
                        cx,
                    );
                    if let Some(open) = self.open.as_ref().filter(|_| self.step_mode) {
                        self.step.set_cursor(placed.next, self.grid, open.length);
                    }
                }
            }
            _ => {
                let copied = copy_selection(&before, &selected);
                if let Some((board, at)) = copied.zip(block_end(&before, &selected, self.grid)) {
                    self.hint_over_limit(&board.placed_at(at), cx);
                }
                if let Some(placed) = duplicate(&before, &selected, room, self.grid) {
                    self.paste_at = placed.next;
                    self.commit_growing(
                        before,
                        placed.after,
                        placed.selected,
                        NotesEdit::DUPLICATE,
                        cx,
                    );
                }
            }
        }
        true
    }

    /// Pfeiltasten ohne Schritteingabe: verschiebt die Auswahl. `true`, wenn verbraucht.
    fn arrow_key(&mut self, key: &str, m: &Modifiers, cx: &mut Context<Self>) -> bool {
        let (steps, semitones) = match (key, m.shift) {
            ("up", false) => (0, 1),
            ("down", false) => (0, -1),
            ("up", true) => (0, 12),
            ("down", true) => (0, -12),
            ("left", false) => (-1, 0),
            ("right", false) => (1, 0),
            _ => return false,
        };
        let Some(open) = self.open.as_ref().filter(|_| !self.selected.is_empty()) else {
            return false;
        };
        let before = open.notes.clone();
        let lock = active(self.scale_lock, self.scale);
        if let Some(placed) = nudge_locked(
            &before,
            &self.selected,
            steps,
            semitones,
            open.room(),
            self.grid,
            lock,
        ) {
            if semitones != 0 {
                self.audition_tap(&placed.after, &placed.selected, cx);
            }
            self.commit_growing(before, placed.after, placed.selected, NotesEdit::MOVE, cx);
        }
        true
    }

    pub(super) fn on_key_up(&mut self, event: &KeyUpEvent, cx: &mut Context<Self>) {
        if self.typing_mode && self.typing_key_up(event.keystroke.key.as_str(), cx) {
            return;
        }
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
        if self.tool_open.is_some() || self.menu_open() {
            // Ein offener Dialog oder ein Menü nimmt Escape und Enter, sonst nichts.
            match key {
                "escape" => {
                    self.close_tool(cx);
                }
                "enter" if self.tool_open.is_some() => self.apply_tool(cx),
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        if key == "escape" {
            if self.cancel_drag(cx) {
                cx.stop_propagation();
            }
            return;
        }
        if m.alt
            && !(m.control || m.shift || m.platform)
            && let Some(parts) = parts_of(key)
        {
            self.split_selected(parts, cx);
            cx.stop_propagation();
            return;
        }
        if m.alt
            || m.platform
            || self.drag.is_some()
            || self.band.is_some()
            || self.clip_drag.is_some()
        {
            return;
        }
        if m.control {
            if !m.shift && self.ctrl_key(key, cx) {
                cx.stop_propagation();
            }
            return;
        }
        if self.typing_mode && self.typing_key(key, cx) {
            cx.stop_propagation();
            return;
        }
        if self.step_mode && self.step_key(key, cx) {
            cx.stop_propagation();
            return;
        }
        if !self.step_mode && self.arrow_key(key, m, cx) {
            cx.stop_propagation();
            return;
        }
        if !self.step_mode && !m.shift && key == "f" && self.open.is_some() {
            self.fit_to_notes();
            cx.notify();
            cx.stop_propagation();
            return;
        }
        if m.shift {
            // Umschalt+Q öffnet den Quantisier Dialog, außer die Tasten spielen Noten.
            if key.eq_ignore_ascii_case("q") && !self.step_mode && !self.typing_mode {
                self.open_tool(ToolKind::Quantize, cx);
                cx.stop_propagation();
            }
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
