//! Auswahl, Rahmen, Schere und Gruppenzug der Zeitleiste, der Teil von [`TimelineView`], der
//! mehrere Clips betrifft. Die Regeln selbst stehen ohne gpui in [`super::super::selection`],
//! [`super::super::group`] und [`super::super::scissors`].

use super::*;
use crate::timeline::edit::Preview;
use crate::timeline::eraser::{Eraser, erase_edit};
use crate::timeline::geometry::Rect;
use crate::timeline::group::{
    group_duplicate_edit, group_move_edit, group_previews, group_resize_edit, group_resize_previews,
};
use crate::timeline::selection::rect_hits;
use crate::timeline::shuffle::{shuffle_edit, shuffle_move_previews, shuffle_resize_previews};

impl TimelineView {
    /// Mausdruck auf einen Clip mit dem Auswahlwerkzeug: wählt ihn nach den Regeln von
    /// [`Selection::click`]. Was Umschalt oder Strg abwählen würde, geschieht erst beim
    /// Loslassen ohne Zug ([`Self::finish_drag`]), und ein Klick in eine Gruppe lässt sie
    /// bis dahin stehen, damit sich die Gruppe ziehen lässt.
    pub(super) fn select_down(&mut self, clip: ClipId, extend: bool, cx: &mut Context<Self>) {
        self.click_on_up = None;
        let selected = self.selection.contains(clip);
        if extend && selected {
            self.click_on_up = Some((clip, true));
        } else {
            if !extend && selected && self.selection.len() > 1 {
                self.click_on_up = Some((clip, false));
            }
            self.selection.click(clip, extend);
        }
        self.emit_primary(cx);
    }

    /// Strg+A: wählt alle Clips.
    pub(super) fn select_all(&mut self, cx: &mut Context<Self>) {
        if self.drag.is_dragging() || self.marquee.is_some() {
            return;
        }
        self.chord_sel.clear();
        self.selection.select_all(&self.project);
        self.emit_primary(cx);
        cx.notify();
    }

    /// Escape: bricht Menü, Zug oder Rahmen ab, sonst hebt es die Auswahl auf.
    pub(super) fn cancel_or_deselect(&mut self, cx: &mut Context<Self>) {
        let cancelled = self.menu.take().is_some()
            || self.cancel_chord_gesture()
            || self.cancel_tempo_drag()
            || self.cancel_lane_gesture()
            || self.cancel_marker_drag()
            || self.cancel_loop_drag()
            || self.drag.cancel()
            || self.content_slip.take().is_some()
            || self.marquee.take().is_some()
            || self.eraser.take().is_some()
            || self.gain_drag.take().is_some()
            || self.fade_drag.take().is_some();
        if cancelled {
            self.click_on_up = None;
            cx.notify();
        } else if !self.chord_sel.is_empty() {
            self.chord_sel.clear();
            cx.notify();
        } else if !self.selection.is_empty() {
            self.selection.clear();
            cx.emit(TimelineEvent::Select(None));
            cx.notify();
        } else {
            cx.propagate();
        }
    }

    /// Ob gerade die ganze Auswahl gezogen wird: ein Zug am Inneren eines Clips der Auswahl,
    /// die mehr als einen Clip hat.
    fn group_active(&self) -> bool {
        self.drag.zone() == Some(GrabZone::Body)
            && self.selection.len() > 1
            && self
                .drag
                .preview()
                .is_some_and(|pv| self.selection.contains(pv.clip))
    }

    /// Der gegriffene Rand, wenn gerade die ganze Auswahl am Rand gezogen wird: ein Zug am
    /// Rand eines Clips der Auswahl, die mehr als einen Clip hat.
    fn group_resize_zone(&self) -> Option<GrabZone> {
        let zone = self
            .drag
            .zone()
            .filter(|z| matches!(z, GrabZone::LeftEdge | GrabZone::RightEdge))?;
        let in_group = self.selection.len() > 1
            && self
                .drag
                .preview()
                .is_some_and(|pv| self.selection.contains(pv.clip));
        in_group.then_some(zone)
    }

    /// Die Vorschauen aller gezogenen Clips für das Zeichnen.
    pub(super) fn drag_previews(&self) -> Vec<Preview> {
        if let Some(slip) = &self.content_slip {
            return slip.preview().into_iter().collect();
        }
        let Some(pv) = self.drag.preview() else {
            return Vec::new();
        };
        if self.group_active() {
            group_previews(&self.project, self.selection.ids(), pv)
        } else if let Some(zone) = self.group_resize_zone() {
            group_resize_previews(
                &self.project,
                self.selection.ids(),
                pv,
                zone,
                self.drag_snap,
            )
        } else if self.edit_mode.ripples() {
            self.shuffle_previews(pv)
        } else {
            vec![pv]
        }
    }

    /// Die Vorschauen eines einzelnen Zugs im Modus Shuffle: der Clip und die nachrückenden.
    fn shuffle_previews(&self, pv: Preview) -> Vec<Preview> {
        match self.drag.zone() {
            Some(GrabZone::Body) => shuffle_move_previews(&self.project, pv),
            Some(zone) => shuffle_resize_previews(&self.project, pv, zone),
            None => vec![pv],
        }
    }

    /// Beendet einen einzelnen Zug im Modus Shuffle als einen Gruppen Edit. Bei einer Kopie ist
    /// danach die Kopie gewählt.
    fn finish_shuffle_drag(&mut self, copy: bool, cx: &mut Context<Self>) {
        let Some(mut preview) = self.drag.preview() else {
            self.drag.cancel();
            return;
        };
        let copy = copy && self.drag.zone() == Some(GrabZone::Body);
        preview.copy = copy;
        let previews = self.shuffle_previews(preview);
        self.drag.cancel();
        // Die Kennung kommt von einer Kopie des Zählers, `emit_group_edit` zieht ihn nach.
        let mut counter = (*self.project).clone();
        let Some(edit) = shuffle_edit(&self.project, &previews, copy, || counter.next_clip_id())
        else {
            return;
        };
        let copies = edit.new_clip_ids();
        let target = previews.first().map(|p| p.track);
        self.emit_group_edit(edit, cx);
        if let (Some(&clip), Some(track)) = (copies.first(), target) {
            self.select_and_emit(track, clip, cx);
        }
    }

    /// Beendet den Zug und meldet den Edit, falls sich etwas geändert hat. Strg beim Loslassen
    /// macht aus dem Verschieben eine Kopie. Ohne echten Zug gilt der Klick: er schaltet den
    /// Clip um oder lässt nur ihn gewählt.
    pub(super) fn finish_drag(&mut self, copy: bool, cx: &mut Context<Self>) {
        let pending = self.click_on_up.take();
        let spot = self.spot_on_up.take();
        if !self.drag.is_dragging() {
            return;
        }
        let moved = self.drag.preview().is_some();
        if self.group_active() {
            let preview = self.drag.preview();
            self.drag.cancel();
            if let Some(preview) = preview {
                self.finish_group_drag(preview, copy, cx);
            }
        } else if let Some(zone) = self.group_resize_zone() {
            let preview = self.drag.preview();
            self.drag.cancel();
            if let Some(preview) = preview {
                let previews = group_resize_previews(
                    &self.project,
                    self.selection.ids(),
                    preview,
                    zone,
                    self.drag_snap,
                );
                if let Some(edit) = group_resize_edit(&self.project, &previews) {
                    self.emit_group_edit(edit, cx);
                }
            }
        } else if self.edit_mode.ripples() {
            self.finish_shuffle_drag(copy, cx);
        } else {
            let project = &mut self.project;
            let edit = self
                .drag
                .finish(copy, || Arc::make_mut(project).next_clip_id());
            if let Some(edit) = edit {
                let target = edit.after.as_ref().map(|a| (a.track, a.clip.id));
                let is_new = edit.new_clip_id().is_some();
                self.emit_edit(edit, cx);
                if let Some((track, clip)) = target.filter(|_| is_new) {
                    self.select_and_emit(track, clip, cx);
                }
            }
        }
        if let Some((clip, extend)) = pending.filter(|_| !moved) {
            if extend {
                self.selection.click(clip, true);
            } else {
                self.selection.set_single(Some(clip));
            }
            self.emit_primary(cx);
        }
        // Edit Modus Spot: ein Klick ohne Zug fragt nach der Startposition.
        if let Some(clip) = spot.filter(|_| !moved) {
            self.begin_spot(clip, cx);
        }
        cx.notify();
    }

    /// Meldet den Gruppenzug als einen Edit. Bei einer Kopie sind danach die Kopien gewählt.
    fn finish_group_drag(&mut self, primary: Preview, copy: bool, cx: &mut Context<Self>) {
        let previews = group_previews(&self.project, self.selection.ids(), primary);
        // Die Kennungen kommen von einer Kopie des Zählers, `emit_group_edit` zieht ihn nach.
        let mut counter = (*self.project).clone();
        let Some(edit) = group_move_edit(&self.project, &previews, copy, || counter.next_clip_id())
        else {
            return;
        };
        let copies = edit.new_clip_ids();
        self.emit_group_edit(edit, cx);
        if !copies.is_empty() {
            self.selection.apply_hits(&copies, false);
            self.emit_primary(cx);
        }
    }

    /// Dupliziert die ganze Auswahl als einen Schritt und wählt die Kopien.
    pub(super) fn duplicate_group(&mut self, cx: &mut Context<Self>) {
        if self.drag.is_dragging() {
            return;
        }
        // Die Kennungen kommen von einer Kopie des Zählers, `emit_group_edit` zieht ihn nach.
        let mut counter = (*self.project).clone();
        let Some(edit) = group_duplicate_edit(&self.project, self.selection.ids(), || {
            counter.next_clip_id()
        }) else {
            return;
        };
        let copies = edit.new_clip_ids();
        self.emit_group_edit(edit, cx);
        self.selection.apply_hits(&copies, false);
        self.emit_primary(cx);
        cx.notify();
    }

    /// Beginnt einen Rahmen bei `(x, y)`. Umschalt oder Strg ergänzen die Auswahl.
    pub(super) fn begin_marquee(
        &mut self,
        at: (f32, f32),
        modifiers: gpui::Modifiers,
        clicked: Option<ClipId>,
    ) {
        self.marquee = Some(Marquee::begin(
            &self.viewport,
            self.header_h(),
            self.scroll_y,
            at,
            modifiers.shift || modifiers.control,
            clicked,
        ));
    }

    /// Der Rahmen in Zeitleisten Koordinaten, sobald er aufgespannt ist.
    pub(super) fn marquee_rect(&self) -> Option<Rect> {
        self.marquee
            .and_then(|m| m.rect(&self.viewport, self.header_h(), self.scroll_y))
    }

    /// Mausbewegung bei laufendem Rahmen. Ist die Taste schon los, endet er hier.
    pub(super) fn on_marquee_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_marquee(cx);
            return;
        }
        let at = self.local(event.position);
        if let Some(marquee) = self.marquee.as_mut() {
            marquee.update(at);
        }
        cx.notify();
    }

    /// Beendet den Rahmen. Aufgespannt wählt er alle berührten Clips, sonst war es ein Klick.
    pub(super) fn finish_marquee(&mut self, cx: &mut Context<Self>) {
        let Some(marquee) = self.marquee.take() else {
            return;
        };
        if let Some(rect) = marquee.rect(&self.viewport, self.header_h(), self.scroll_y) {
            let hits = rect_hits(
                &self.project,
                &self.viewport,
                self.header_h(),
                &*self.rows,
                self.scroll_y,
                rect,
            );
            self.selection.apply_hits(&hits, marquee.extend);
        } else if let Some(clip) = marquee.clicked {
            self.selection.click(clip, marquee.extend);
        } else if !marquee.extend {
            self.selection.clear();
        }
        self.emit_primary(cx);
        cx.notify();
    }

    /// Schnitt der Schere unter dem Zeiger, nur mit dem Scherenwerkzeug.
    fn cut_at(&self, x: f32, y: f32, alt: bool) -> Option<Cut> {
        if self.tool != Tool::Scissors || self.drag.is_dragging() {
            return None;
        }
        scissors_cut(
            &self.project,
            &self.viewport,
            self.snap,
            alt,
            self.header_h(),
            &*self.rows,
            self.scroll_y,
            x,
            y,
        )
    }

    /// Führt die Schnittlinie unter dem Zeiger nach.
    pub(super) fn update_cut(&mut self, x: f32, y: f32, alt: bool, cx: &mut Context<Self>) {
        let cut = self.cut_at(x, y, alt);
        if cut != self.cut {
            self.cut = cut;
            cx.notify();
        }
    }

    /// Klick mit der Schere: teilt den Clip am Schnitt.
    pub(super) fn scissors_down(&mut self, x: f32, y: f32, alt: bool, cx: &mut Context<Self>) {
        if let Some(cut) = self.cut_at(x, y, alt) {
            self.cut = None;
            self.split_clip(cut.clip, cut.tick, cx);
        }
    }

    /// Mausdruck mit dem Radierer: beginnt den Zug und berührt den Clip darunter.
    pub(super) fn eraser_down(&mut self, x: f32, y: f32) {
        self.eraser = Some(Eraser::begin(
            &self.project,
            &self.viewport,
            self.header_h(),
            &*self.rows,
            self.scroll_y,
            x,
            y,
        ));
    }

    /// Die Clips, die der laufende Radierzug bisher berührt hat, für die Hervorhebung.
    pub(super) fn erasing(&self) -> Vec<ClipId> {
        self.eraser
            .as_ref()
            .map_or_else(Vec::new, |e| e.touched().to_vec())
    }

    /// Mausbewegung bei laufendem Radierzug. Ist die Taste schon los, endet er hier.
    pub(super) fn on_eraser_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_eraser(cx);
            return;
        }
        let (x, y) = self.local(event.position);
        let header_h = self.header_h();
        if let Some(eraser) = self.eraser.as_mut() {
            eraser.move_to(
                &self.project,
                &self.viewport,
                header_h,
                &*self.rows,
                self.scroll_y,
                x,
                y,
            );
        }
        cx.notify();
    }

    /// Loslassen: löscht alle berührten Clips als ein Undo Schritt. Ein einzelner Clip geht den
    /// Weg des normalen Löschens, mit dem Label des Clips.
    pub(super) fn finish_eraser(&mut self, cx: &mut Context<Self>) {
        let Some(eraser) = self.eraser.take() else {
            return;
        };
        match eraser.touched() {
            [] => {}
            [one] => self.delete_clip(*one, cx),
            many => {
                if let Some(edit) = erase_edit(&self.project, many, self.edit_mode.ripples()) {
                    self.emit_group_edit(edit, cx);
                    self.selection.retain_existing(&self.project);
                    self.emit_primary(cx);
                }
            }
        }
        cx.notify();
    }
}
