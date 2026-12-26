//! Maus der Piano Roll: Klicken, Ziehen, Mausrad und Zeiger Hover.

use gpui::{Context, MouseButton, MouseDownEvent, MouseMoveEvent, ScrollEvent, Window, px};
use rustdaw_analysis::theory::SnapMode;
use rustdaw_model::Tick;

use super::super::cliplen::{handle_hit, room_hint, snap_clip_length};
use super::super::geometry::{
    KEYS_W, clamp_scroll_y, edge_zone_ticks, indices_of, velocity_hit, y_to_pitch,
    y_to_pitch_clamped, y_to_velocity, zoom_rows,
};
use super::super::ghosts::ghost_at;
use super::super::lock::{active, snap_pitch};
use super::super::notes::{DEFAULT_VELOCITY, NotePart, hit_test, place_chord, place_note};
use super::super::ruler::RULER_H;
use super::super::selection::{Band, of_pitch, toggle, union};
use super::drag::{Drag, DragKind, Pointer};
use super::{BandDrag, Layout, NotesEdit, PianoRollEvent, PianoRollView};
use crate::timeline::input::{WHEEL_LINE_PX, Wheel, ZOOM_PER_NOTCH, wheel_action};

impl PianoRollView {
    pub(super) fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        self.sync();
        let Some(layout) = self.layout() else {
            return;
        };
        let delta = event.delta.pixel_delta(px(WHEEL_LINE_PX));
        let (x, y) = self.local(event.position);
        let m = &event.modifiers;
        // Senkrechter Zoom: Alt oder Strg+Umschalt, am Zeiger verankert.
        if m.alt || (m.control && m.shift) {
            let primary = if delta.y.as_f32() != 0.0 {
                delta.y.as_f32()
            } else {
                delta.x.as_f32()
            };
            let factor = ZOOM_PER_NOTCH.powf(f64::from(primary / WHEEL_LINE_PX)) as f32;
            (self.row_h, self.scroll_y) =
                zoom_rows(self.row_h, factor, y, self.scroll_y, layout.grid_h);
            cx.notify();
            return;
        }
        let action = wheel_action(Wheel {
            dx: delta.x.as_f32(),
            dy: delta.y.as_f32(),
            ctrl: event.modifiers.control,
            shift: event.modifiers.shift,
            x: x - KEYS_W,
        });
        if let Some((factor, anchor)) = action.zoom {
            self.viewport.zoom_at(factor, f64::from(anchor));
        }
        if action.scroll_x != 0.0 {
            self.viewport.scroll_by_px(f64::from(action.scroll_x));
            // Scrollen von Hand pausiert das Mitlaufen, wie in der Zeitleiste.
            if let Some(head) = self.playhead_in_clip() {
                self.follow
                    .manual_scroll(&self.viewport, head, self.transport.playing);
            }
        }
        self.scroll_y = clamp_scroll_y(self.scroll_y + action.scroll_y, self.row_h, layout.grid_h);
        cx.notify();
    }

    pub(super) fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = self.focus_handle(window, cx);
        window.focus(&focus, cx);
        self.close_menus();
        self.sync();
        let Some(layout) = self.layout() else {
            return;
        };
        let (x, y) = self.local(event.position);
        if x < KEYS_W && (0.0..layout.grid_h).contains(&y) {
            if let Some(pitch) = y_to_pitch(y, self.row_h, self.scroll_y) {
                self.press_key(pitch, cx);
            }
            if event.click_count >= 2 {
                self.select_pitch_row(y, event.modifiers.shift, cx);
            }
            return;
        }
        if x >= KEYS_W && (-RULER_H..0.0).contains(&y) {
            self.ruler_down(x - KEYS_W, event.modifiers.alt, cx);
            return;
        }
        if x < KEYS_W || y < 0.0 || self.open.is_none() {
            return;
        }
        if let Some(open) = self.open.as_ref()
            && handle_hit(&self.viewport, open.length, x - KEYS_W, y)
        {
            self.clip_drag = Some(open.length);
            cx.notify();
            return;
        }
        if y < layout.grid_h {
            self.grid_down(event, x - KEYS_W, y, cx);
        } else if y >= layout.lane_top {
            self.lane_down(event, x - KEYS_W, y - layout.lane_top, layout, cx);
        }
    }

    /// Klick im Notenraster. `x` ab dem linken Rand des Rasters, `y` ab dem oberen.
    fn grid_down(&mut self, event: &MouseDownEvent, x: f32, y: f32, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let tick = Tick(self.viewport.x_to_tick_f64(f64::from(x)).max(0.0) as u64);
        let pitch = y_to_pitch(y, self.row_h, self.scroll_y);
        let edge = edge_zone_ticks(&self.viewport);
        let hit = pitch.and_then(|p| hit_test(&open.notes, tick, p, edge));
        let shift = event.modifiers.shift;
        let Some((hit, pitch)) = hit.zip(pitch) else {
            // Strg+Klick auf eine Ghost Note öffnet ihren Clip, die eigenen Noten liegen davor.
            let ghosts = self.visible_ghosts();
            let ghost = pitch.and_then(|p| ghost_at(&ghosts, tick, p));
            if let Some(ghost) = ghost.filter(|_| event.modifiers.control) {
                cx.emit(PianoRollEvent::OpenClip {
                    track: ghost.track,
                    clip: ghost.clip,
                });
                return;
            }
            if self.step_mode {
                self.step.set_cursor(tick, self.grid, open.length);
            }
            if event.click_count >= 2 {
                self.place(self.viewport.x_to_tick_f64(f64::from(x)), pitch, cx);
            } else {
                // Ziehen im Leeren spannt ein Gummiband, mit Umschalt kommen die Treffer dazu.
                let at = (tick, y_to_pitch_clamped(y, self.row_h, self.scroll_y));
                let previous = self.selected.clone();
                if !shift {
                    self.selected.clear();
                }
                self.band = Some(BandDrag {
                    band: Band {
                        origin: at,
                        base: self.selected.clone(),
                        additive: shift,
                    },
                    at,
                    previous,
                });
            }
            cx.notify();
            return;
        };
        if shift && self.selected.contains(&hit.index) {
            // Umschalt auf eine gewählte Note nimmt sie aus der Auswahl.
            self.selected = toggle(&self.selected, hit.index);
            cx.notify();
            return;
        }
        if !self.selected.contains(&hit.index) {
            if !shift {
                self.selected.clear();
            }
            self.selected.push(hit.index);
            self.selected.sort_unstable();
        }
        let anchor = Pointer {
            tick: self.viewport.x_to_tick_f64(f64::from(x)),
            pitch,
            velocity: 0,
        };
        let kind = match hit.part {
            NotePart::Body => DragKind::Move,
            NotePart::RightEdge => DragKind::Resize,
        };
        let drag =
            Drag::begin(kind, &open.notes, self.selected.clone(), anchor).with_focus(hit.index);
        self.start_drag(drag, anchor, cx);
    }

    /// Doppelklick auf eine Taste der Klaviatur: wählt alle Noten dieser Tonhöhe, mit Umschalt
    /// zusätzlich zur Auswahl. `y` ab dem oberen Rand der Ansicht.
    fn select_pitch_row(&mut self, y: f32, additive: bool, cx: &mut Context<Self>) {
        let (Some(open), Some(pitch)) =
            (self.open.as_ref(), y_to_pitch(y, self.row_h, self.scroll_y))
        else {
            return;
        };
        let row = of_pitch(&open.notes, pitch, open.length);
        self.selected = if additive {
            union(&self.selected, &row)
        } else {
            row
        };
        cx.notify();
    }

    /// Setzt eine Note an der Stelle des Doppelklicks und fasst sie an, gemeldet wird beim
    /// Loslassen. Im nächsten Clip der Spur ist kein Platz.
    fn place(&mut self, at: f64, pitch: Option<u8>, cx: &mut Context<Self>) {
        let tick = Tick(at.max(0.0) as u64);
        let (Some(open), Some(pitch)) = (self.open.as_ref(), pitch) else {
            return;
        };
        if self.grid.snap(tick) >= open.room() {
            cx.emit(PianoRollEvent::Hint(room_hint(1)));
            return;
        }
        let before = open.notes.clone();
        // Die Skalen Sperre rastet den angeklickten Ton ein, der Akkord baut auf ihm auf.
        let lock = active(self.scale_lock, self.scale);
        let pitch = snap_pitch(lock, pitch, SnapMode::Nearest);
        let intervals = self.stamp.intervals(pitch, self.scale);
        let (after, label) = if intervals.is_empty() {
            let after = place_note(&before, tick, pitch, self.grid, self.last_length);
            (after, NotesEdit::PLACE)
        } else {
            let after = place_chord(
                &before,
                tick,
                pitch,
                &intervals,
                self.grid,
                self.last_length,
            );
            (after, NotesEdit::PLACE_CHORD)
        };
        // Die neuen Noten sind die Auswahl.
        let sel: Vec<usize> = after
            .iter()
            .enumerate()
            .filter(|(_, n)| !before.contains(n))
            .map(|(i, _)| i)
            .collect();
        if sel.is_empty() {
            return;
        }
        let anchor = Pointer {
            tick: at,
            pitch,
            velocity: 0,
        };
        let drag = Drag::begin(DragKind::Move, &after, sel.clone(), anchor).creating(before, label);
        self.selected = sel;
        if let Some(open) = self.open.as_mut() {
            open.notes = after;
        }
        self.start_drag(drag, anchor, cx);
    }

    /// Klick in der Velocity Spur. `x` ab dem linken Rand des Rasters, `y` ab der Spur.
    fn lane_down(
        &mut self,
        event: &MouseDownEvent,
        x: f32,
        y: f32,
        layout: Layout,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        if event.modifiers.alt {
            // Alt: eine Linie ziehen, die Noten unter ihr bekommen die Velocity der Linie.
            let anchor = Pointer {
                tick: self.viewport.x_to_tick_f64(f64::from(x)),
                pitch: 0,
                velocity: y_to_velocity(y, layout.lane_h),
            };
            let drag = Drag::begin(
                DragKind::VelocityLine,
                &open.notes,
                self.selected.clone(),
                anchor,
            );
            self.drag = Some(drag);
            self.drag_to(anchor, false, cx);
            return;
        }
        let Some(index) = velocity_hit(&open.notes, &self.viewport, x, y, layout.lane_h) else {
            if !event.modifiers.shift {
                self.selected.clear();
            }
            cx.notify();
            return;
        };
        if !self.selected.contains(&index) {
            self.selected = vec![index];
        }
        let anchor = Pointer {
            tick: 0.0,
            pitch: 0,
            velocity: y_to_velocity(y, layout.lane_h),
        };
        let drag = Drag::begin(
            DragKind::Velocity,
            &open.notes,
            self.selected.clone(),
            anchor,
        );
        self.drag = Some(drag);
        self.drag_to(anchor, false, cx);
    }

    /// Beginnt einen Zug, die angefasste Note ist zu hören.
    fn start_drag(&mut self, drag: Drag, at: Pointer, cx: &mut Context<Self>) {
        let lock = active(self.scale_lock, self.scale);
        let heard = drag.heard(at, lock);
        self.drag = Some(drag);
        self.drag_pointer = Some(at);
        if let Some((pitches, velocity)) = heard {
            self.audition_press(&pitches, velocity, cx);
        }
        cx.notify();
    }

    /// Führt die Vorschau des laufenden Zugs auf `pointer` nach. Mit `alt` ist das Raster aus.
    fn drag_to(&mut self, pointer: Pointer, alt: bool, cx: &mut Context<Self>) {
        let (Some(drag), Some(open)) = (self.drag.as_ref(), self.open.as_mut()) else {
            return;
        };
        let lock = active(self.scale_lock, self.scale);
        let (after, sel) = drag.preview(pointer, self.grid.for_drag(alt), lock);
        let heard = drag.heard(pointer, lock);
        self.drag_pointer = Some(pointer);
        open.notes = after;
        self.selected = sel;
        if let Some((pitches, velocity)) = heard {
            self.audition_glide(&pitches, velocity, cx);
        }
        cx.notify();
    }

    pub(super) fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        self.sync();
        let Some(layout) = self.layout() else {
            return;
        };
        if self.key_drag {
            if event.pressed_button == Some(MouseButton::Left) {
                let pitch = self.pointer(event.position, layout).pitch;
                self.audition_glide(&[pitch], DEFAULT_VELOCITY, cx);
            } else {
                self.finish_drag(cx);
            }
            return;
        }
        if self.band.is_some() {
            if event.pressed_button == Some(MouseButton::Left) {
                let pointer = self.pointer(event.position, layout);
                self.band_to((Tick(pointer.tick.max(0.0) as u64), pointer.pitch), cx);
            } else {
                self.finish_drag(cx);
            }
            return;
        }
        if self.drag.is_some() || self.clip_drag.is_some() {
            if event.pressed_button == Some(MouseButton::Left) {
                let pointer = self.pointer(event.position, layout);
                // Alt wird bei jeder Bewegung neu gelesen: mit Alt ist der Zug frei.
                let alt = event.modifiers.alt;
                if self.clip_drag.is_some() {
                    self.clip_length_to(pointer.tick, alt, cx);
                } else {
                    self.drag_to(pointer, alt, cx);
                }
            } else {
                // Die Taste wurde außerhalb losgelassen, ohne dass wir es erfuhren.
                self.finish_drag(cx);
            }
            return;
        }
        let (x, y) = self.local(event.position);
        let on_handle = self.open.as_ref().is_some_and(|open| {
            x >= KEYS_W && handle_hit(&self.viewport, open.length, x - KEYS_W, y)
        });
        let hit = self.open.as_ref().and_then(|open| {
            let tick = Tick(self.viewport.x_to_tick_f64(f64::from(x - KEYS_W)).max(0.0) as u64);
            if x < KEYS_W || y >= layout.grid_h {
                return None;
            }
            y_to_pitch(y, self.row_h, self.scroll_y)
                .and_then(|p| hit_test(&open.notes, tick, p, edge_zone_ticks(&self.viewport)))
        });
        let edge = on_handle || hit.is_some_and(|h| h.part == NotePart::RightEdge);
        let hovered = hit.map(|h| h.index);
        if hovered != self.hover_note {
            self.hover_note = hovered;
            cx.notify();
        }
        if edge != self.hover_edge {
            self.hover_edge = edge;
            cx.notify();
        }
    }

    /// Führt das Gummiband auf den Zeigerstand `to` nach und wählt die Noten darin.
    fn band_to(&mut self, to: (Tick, u8), cx: &mut Context<Self>) {
        let (Some(drag), Some(open)) = (self.band.as_mut(), self.open.as_ref()) else {
            return;
        };
        drag.at = to;
        self.selected = drag.band.selection(&open.notes, to);
        cx.notify();
    }

    /// Setzt die Vorschau der Clip Länge auf den Zeigerstand `tick` (relativ zum Clipanfang).
    /// Mit `alt` ist das Raster aus.
    fn clip_length_to(&mut self, tick: f64, alt: bool, cx: &mut Context<Self>) {
        let (Some(start), Some(open)) = (self.clip_drag, self.open.as_mut()) else {
            return;
        };
        open.length = snap_clip_length(tick, start, self.grid.for_drag(alt));
        cx.notify();
    }

    /// Beendet den Zug und meldet die Änderung, falls es eine gibt.
    pub(super) fn finish_drag(&mut self, cx: &mut Context<Self>) {
        self.audition_release(cx);
        if self.band.take().is_some() {
            cx.notify();
            return;
        }
        if let Some(start) = self.clip_drag.take() {
            if let Some(open) = self.open.as_ref()
                && open.length != start
            {
                cx.emit(PianoRollEvent::ClipLength {
                    track: open.track,
                    clip: open.clip,
                    length: open.length,
                });
            }
            cx.notify();
            return;
        }
        let Some(drag) = self.drag.take() else {
            return;
        };
        let Some(open) = self.open.as_ref() else {
            return;
        };
        if drag.kind == DragKind::Resize
            && let Some(note) = drag
                .focus
                .or_else(|| drag.sel_idx.first().copied())
                .and_then(|i| open.notes.get(i))
        {
            self.last_length = Some(note.length);
        }
        let (after, sel) = (open.notes.clone(), self.selected.clone());
        let label = drag.kind.label();
        let (before, label) = drag.created.unwrap_or((drag.base, label));
        match drag.kind {
            DragKind::Move | DragKind::Resize => self.commit_growing(before, after, sel, label, cx),
            DragKind::Velocity | DragKind::VelocityLine => {
                self.commit(before, after, sel, label, cx);
            }
        }
    }

    /// Bricht den Zug ab und stellt die Noten vom Anfassen wieder her.
    pub(super) fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        self.stop_audition(cx);
        if let Some(band) = self.band.take() {
            self.selected = band.previous;
            cx.notify();
            return true;
        }
        if let Some(start) = self.clip_drag.take() {
            if let Some(open) = self.open.as_mut() {
                open.length = start;
            }
            cx.notify();
            return true;
        }
        let (Some(drag), Some(open)) = (self.drag.take(), self.open.as_mut()) else {
            return false;
        };
        let before = drag.created.map_or(drag.base, |(before, _)| before);
        self.selected = indices_of(&before, &drag.sel_vals);
        open.notes = before;
        cx.notify();
        true
    }
}
