//! Der Gain Griff der Clips in der Ansicht: Zug, Doppelklick und Zurücksetzen. Die Regeln
//! selbst stehen ohne gpui in [`crate::timeline::gain`].

use super::*;
use crate::timeline::gain::{
    GainDrag, GainEdit, clip_gain_db, gain_edits, gain_travel, group_gain_targets, hit_handle,
    reset_targets,
};

/// Ein laufender Zug am Griff mit den Clips, die er mitnimmt (die Auswahl beim Mausdruck).
pub(super) struct GainDragState {
    pub(super) drag: GainDrag,
    ids: Vec<ClipId>,
}

impl TimelineView {
    /// Rechteck und Gain des Audio Clips `clip` in der Zeitleiste, `None` bei MIDI.
    fn gain_rect(&self, clip: ClipId) -> Option<(Rect, f32)> {
        let index = self
            .project
            .tracks
            .iter()
            .position(|t| t.clips.iter().any(|c| c.id == clip))?;
        let found = self
            .project
            .tracks
            .get(index)?
            .clips
            .iter()
            .find(|c| c.id == clip)?;
        let db = clip_gain_db(found)?;
        let top = self.header_h() + row_top(index, &*self.rows, self.scroll_y);
        Some((
            clip_rect(found, &self.viewport, top, self.rows.height(index)),
            db,
        ))
    }

    /// Ob `(x, y)` auf dem Gain Griff von `clip` liegt.
    pub(super) fn on_gain_handle(&self, clip: ClipId, x: f32, y: f32) -> bool {
        self.gain_rect(clip)
            .is_some_and(|(rect, db)| hit_handle(rect, db, x, y))
    }

    /// Die Werte des laufenden Zugs für das Zeichnen, leer ohne Zug.
    pub(super) fn gain_preview(&self) -> Vec<(ClipId, f32)> {
        match &self.gain_drag {
            Some(g) if g.drag.moved() => {
                group_gain_targets(&self.project, &g.ids, g.drag.clip, g.drag.db())
            }
            _ => Vec::new(),
        }
    }

    /// Die Clips, auf die eine Gain Änderung an `clip` wirkt: die ganze Auswahl, wenn `clip`
    /// zu einer größeren Auswahl gehört, sonst nur er.
    fn gain_group(&self, clip: ClipId) -> Vec<ClipId> {
        if self.selection.len() > 1 && self.selection.contains(clip) {
            self.selection.ids().to_vec()
        } else {
            vec![clip]
        }
    }

    /// Mausdruck auf dem Griff: Doppelklick setzt zurück, sonst beginnt der Zug.
    pub(super) fn gain_down(
        &mut self,
        track: TrackId,
        clip: ClipId,
        click_count: usize,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        self.click_on_up = None;
        if !self.selection.contains(clip) {
            self.select_and_emit(track, clip, cx);
        }
        let ids = self.gain_group(clip);
        if click_count >= 2 {
            self.gain_drag = None;
            self.reset_gain(&ids, cx);
            return;
        }
        let Some((rect, db)) = self.gain_rect(clip) else {
            return;
        };
        self.gain_drag = Some(GainDragState {
            drag: GainDrag::new(clip, db, y, gain_travel(rect)),
            ids,
        });
    }

    /// Bewegung während des Zugs, Umschalt macht ihn fein.
    pub(super) fn gain_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde ausserhalb losgelassen, ohne dass wir es erfuhren.
            self.gain_drag = None;
        } else {
            let (_, y) = self.local(event.position);
            if let Some(g) = &mut self.gain_drag {
                g.drag.update(y, event.modifiers.shift);
            }
        }
        cx.notify();
    }

    /// Loslassen: genau ein Edit, wenn sich der Wert geändert hat.
    pub(super) fn finish_gain_drag(&mut self, cx: &mut Context<Self>) {
        let Some(g) = self.gain_drag.take() else {
            return;
        };
        if g.drag.moved() {
            let targets = group_gain_targets(&self.project, &g.ids, g.drag.clip, g.drag.db());
            self.emit_gain_edit(&targets, cx);
        }
        cx.notify();
    }

    /// Setzt den Gain aller Audio Clips aus `ids` auf 0 dB zurück, in einem Schritt.
    pub(super) fn reset_gain(&mut self, ids: &[ClipId], cx: &mut Context<Self>) {
        let targets = reset_targets(&self.project, ids);
        self.emit_gain_edit(&targets, cx);
    }

    /// Menüeintrag "Clip Gain zurücksetzen": die Auswahl, wenn `clip` zu ihr gehört.
    pub(super) fn reset_gain_of(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        let ids = self.gain_group(clip);
        self.reset_gain(&ids, cx);
    }

    fn emit_gain_edit(&mut self, targets: &[(ClipId, f32)], cx: &mut Context<Self>) {
        match gain_edits(&self.project, targets) {
            Some(GainEdit::Single(edit)) => self.emit_edit(*edit, cx),
            Some(GainEdit::Group(edit)) => self.emit_group_edit(edit, cx),
            None => {}
        }
    }

    /// Hält fest, welcher Clip und welcher Griff unter dem Zeiger liegen. Gibt `true`, wenn
    /// sich etwas geändert hat.
    pub(super) fn update_gain_hover(&mut self, x: f32, y: f32) -> bool {
        let clip = match hit_test_in(
            &self.project,
            &self.viewport,
            self.header_h(),
            &*self.rows,
            self.scroll_y,
            x,
            y,
        ) {
            Hit::Clip { clip, .. } => Some(clip),
            _ => None,
        };
        let handle =
            self.tool == Tool::Select && clip.is_some_and(|c| self.on_gain_handle(c, x, y));
        let changed = clip != self.hover_clip || handle != self.hover_handle;
        self.hover_clip = clip;
        self.hover_handle = handle;
        changed
    }
}
