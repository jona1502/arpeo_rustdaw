//! Schleifenbereich in der Zeitleiste: Ziehen im oberen Streifen des Lineals, Umschalten und
//! Abgleich mit der Uhr des Abspielkopfs. Die Regeln stehen ohne gpui in
//! [`super::super::looprange`].

use super::*;
use crate::timeline::looprange::{
    LoopDrag, LoopGrab, LoopRange, default_range, in_strip, loop_hit,
};

/// Ein laufender Zug im Streifen. Der Bereich ändert sich schon beim Ziehen, `before` stellt ihn
/// bei Escape wieder her.
pub(super) struct LoopDragState {
    drag: LoopDrag,
    before: Option<LoopRange>,
}

impl TimelineView {
    /// Der Schleifenbereich, auch bei ausgeschalteter Schleife.
    pub fn loop_range(&self) -> Option<LoopRange> {
        self.loop_range
    }

    /// Ob die Schleife eingeschaltet ist (Spiegel von `chrome.looping`).
    pub fn is_looping(&self) -> bool {
        self.looping
    }

    /// Schaltet die Schleife ein oder aus. Beim Einschalten ohne Bereich entsteht der
    /// Standardbereich: die gewählten Clips, sonst die ersten Takte.
    pub fn set_looping(&mut self, on: bool, cx: &mut Context<Self>) {
        self.looping = on;
        if on && self.loop_range.is_none() {
            self.loop_range = Some(default_range(&self.project, self.selection.ids()));
        }
        self.sync_loop_clock();
        cx.notify();
    }

    /// Schaltet Punch In und Out ein oder aus. Der Bereich ist der Schleifenbereich, beim
    /// Einschalten ohne Bereich entsteht der Standardbereich.
    pub fn set_punch(&mut self, on: bool, cx: &mut Context<Self>) {
        self.punch = on;
        if on && self.loop_range.is_none() {
            self.loop_range = Some(default_range(&self.project, self.selection.ids()));
        }
        cx.notify();
    }

    /// Gibt der Uhr den Bereich, solange die Schleife an ist.
    pub(super) fn sync_loop_clock(&mut self) {
        let range = self
            .loop_range
            .filter(|_| self.looping)
            .map(|r| (r.start, r.end));
        self.clock.set_loop(range);
    }

    /// Ob ein Mausdruck bei `y` in den Streifen für den Schleifenbereich fällt.
    pub(super) fn is_loop_strip(&self, y: f32) -> bool {
        in_strip(y)
    }

    /// Ob der Zeiger im Streifen auf einem Rand des Bereichs steht (Mauszeiger Größe ändern).
    pub(super) fn loop_edge_at(&self, x: f32, y: f32) -> bool {
        in_strip(y)
            && self
                .loop_range
                .and_then(|r| loop_hit(r, &self.viewport, x))
                .is_some_and(|g| g != LoopGrab::Body)
    }

    /// Ob gerade ein Rand des Bereichs gezogen wird.
    pub(super) fn loop_resizing(&self) -> bool {
        matches!(
            self.loop_drag.as_ref().map(|d| d.drag),
            Some(LoopDrag::Resize { .. })
        )
    }

    /// Mausdruck im Streifen: Doppelklick auf den Bereich löscht ihn, sonst beginnt ein Zug
    /// (neuer Bereich, Rand oder Mitte).
    pub(super) fn on_loop_down(&mut self, x: f32, clicks: usize, cx: &mut Context<Self>) {
        let press = self.viewport.x_to_tick(f64::from(x));
        let grab = self.loop_range.and_then(|r| loop_hit(r, &self.viewport, x));
        if clicks >= 2 && grab.is_some() {
            self.loop_drag = None;
            self.loop_range = None;
            self.sync_loop_clock();
            cx.notify();
            return;
        }
        self.loop_drag = Some(LoopDragState {
            drag: LoopDrag::begin(self.loop_range, grab, press),
            before: self.loop_range,
        });
    }

    /// Mausbewegung während des Zugs. Mit Alt ist er frei, sonst rastet er auf das Raster.
    pub(super) fn on_loop_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(state) = &self.loop_drag else { return };
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde außerhalb losgelassen, ohne dass wir es erfuhren.
            self.loop_drag = None;
            return;
        }
        let (x, _) = self.local(event.position);
        let raw = self.viewport.x_to_tick(f64::from(x));
        let snap = drag_snap(self.snap, event.modifiers.alt);
        if let Some(range) = state.drag.update(&self.project, snap, raw)
            && self.loop_range != Some(range)
        {
            self.loop_range = Some(range);
            self.sync_loop_clock();
            cx.notify();
        }
    }

    /// Bricht den Zug ab und stellt den Bereich von vorher wieder her. `true`, wenn einer lief.
    pub(super) fn cancel_loop_drag(&mut self) -> bool {
        let Some(state) = self.loop_drag.take() else {
            return false;
        };
        self.loop_range = state.before;
        self.sync_loop_clock();
        true
    }
}
