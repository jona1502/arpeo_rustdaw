//! Die Blendengriffe der Clips in der Ansicht: Zug, Doppelklick und Mauszeiger. Die Regeln
//! selbst stehen ohne gpui in [`crate::timeline::fade`].

use super::*;
use crate::timeline::fade::{FadeDrag, FadeEdge, crossfade_edit, fades_edit, hit_handle};
use rustdaw_model::Fades;

impl TimelineView {
    /// Rechteck und Blenden des Audio Clips `clip`, `None` bei MIDI.
    fn fade_rect(&self, clip: ClipId) -> Option<(Rect, Fades)> {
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
        let fades = found.fades()?;
        let top = self.header_h() + row_top(index, &*self.rows, self.scroll_y);
        Some((
            clip_rect(found, &self.viewport, top, self.rows.height(index)),
            fades,
        ))
    }

    /// Der Griff von `clip` bei `(x, y)`. Nur ein gewählter oder überfahrener Clip zeigt seine
    /// Griffe und lässt sich an ihnen greifen, sonst bliebe der obere Rand nicht mehr zum
    /// Kürzen der Ränder frei.
    pub(super) fn fade_hit(&self, clip: ClipId, x: f32, y: f32) -> Option<FadeEdge> {
        if !self.selection.contains(clip) && self.hover_clip != Some(clip) {
            return None;
        }
        let (rect, fades) = self.fade_rect(clip)?;
        hit_handle(rect, fades, self.viewport.px_per_tick(), x, y)
    }

    /// Die Blenden des laufenden Zugs für das Zeichnen.
    pub(super) fn fade_preview(&self) -> Option<(ClipId, Fades)> {
        let d = self.fade_drag.as_ref()?;
        d.moved().then(|| (d.clip, d.fades()))
    }

    /// Mausdruck auf einem Griff: Doppelklick entfernt die Blende, sonst beginnt der Zug.
    pub(super) fn fade_down(
        &mut self,
        track: TrackId,
        clip: ClipId,
        edge: FadeEdge,
        click_count: usize,
        cx: &mut Context<Self>,
    ) {
        self.click_on_up = None;
        if !self.selection.contains(clip) {
            self.select_and_emit(track, clip, cx);
        }
        let Some(found) = self
            .project
            .track(track)
            .and_then(|t| t.clips.iter().find(|c| c.id == clip))
        else {
            return;
        };
        let Some(fades) = found.fades() else {
            return;
        };
        if click_count >= 2 {
            self.fade_drag = None;
            let cleared = match edge {
                FadeEdge::In => Fades {
                    fade_in: Tick::ZERO,
                    ..fades
                },
                FadeEdge::Out => Fades {
                    fade_out: Tick::ZERO,
                    ..fades
                },
            };
            if let Some(edit) = fades_edit(&self.project, clip, cleared) {
                self.emit_edit(edit, cx);
            }
            return;
        }
        self.fade_drag = Some(FadeDrag::new(found, fades, edge));
        cx.notify();
    }

    /// Bewegung während des Zugs, das Raster wie beim Ziehen von Clips (Alt frei).
    pub(super) fn fade_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde ausserhalb losgelassen, ohne dass wir es erfuhren.
            self.fade_drag = None;
        } else {
            let tick = self.pointer(event.position, false).tick;
            let snap = self.edit_mode.clip_snap(self.snap, event.modifiers.alt);
            if let Some(d) = &mut self.fade_drag {
                d.update(&self.project, snap, tick);
            }
        }
        cx.notify();
    }

    /// Loslassen: genau ein Edit, wenn sich die Blenden geändert haben.
    pub(super) fn finish_fade_drag(&mut self, cx: &mut Context<Self>) {
        let Some(d) = self.fade_drag.take() else {
            return;
        };
        if d.moved()
            && let Some(edit) = fades_edit(&self.project, d.clip, d.fades())
        {
            self.emit_edit(edit, cx);
        }
        cx.notify();
    }

    /// Ob der Zeiger auf einem Blendengriff steht (für den Mauszeiger).
    pub(super) fn update_fade_hover(&mut self, x: f32, y: f32) -> bool {
        let on = self.tool == Tool::Select
            && self
                .hover_clip
                .is_some_and(|c| self.fade_hit(c, x, y).is_some());
        std::mem::replace(&mut self.hover_fade, on) != on
    }

    /// Menüeintrag "Crossfade": überblendet `clip` mit seinem überlappenden Nachbarn.
    pub(super) fn crossfade_clip(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        if let Some(edit) = crossfade_edit(&self.project, clip) {
            self.emit_group_edit(edit, cx);
        }
    }
}
