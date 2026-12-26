//! Abspielkopf der Piano Roll: Stand des Transports, Klick ins Lineal und Mitlaufen. Die Regeln
//! des Mitlaufens stehen in [`crate::timeline::follow`], die Takte in [`super::super::ruler`].

use gpui::Context;
use rustdaw_model::Tick;

use super::super::ruler::clip_position;
use super::{PianoRollEvent, PianoRollView, TransportInfo};

impl PianoRollView {
    /// Übernimmt den Stand des Transports. Zeichnet neu, wenn sich am Kopf im Clip etwas ändert,
    /// und lässt den Ausschnitt mitlaufen.
    pub(super) fn move_playhead(&mut self, next: TransportInfo, cx: &mut Context<Self>) {
        let old = self.playhead_in_clip();
        self.transport = next;
        let now = self.playhead_in_clip();
        if old != now {
            cx.notify();
        }
        // Außerhalb des Clips gibt es nichts zu verfolgen, ein Zug behält seinen Ausschnitt.
        let inside = now.filter(|tick| self.open.as_ref().is_some_and(|o| *tick < o.length));
        let busy = self.drag.is_some() || self.band.is_some() || self.clip_drag.is_some();
        let head = inside.filter(|_| !busy);
        let running = next.playing && head.is_some();
        self.sync();
        let step = self
            .follow
            .step(&self.viewport, head.unwrap_or(Tick::ZERO), running);
        if let Some(scroll) = step {
            self.viewport.set_scroll_ticks(scroll);
            cx.notify();
        }
    }

    /// Stelle des Abspielkopfs ab dem Clipanfang, `None` davor oder ohne Clip.
    pub(crate) fn playhead_in_clip(&self) -> Option<Tick> {
        clip_position(self.transport.playhead, self.open.as_ref()?.start)
    }

    /// Klick ins Lineal bei `x` ab dem linken Rand des Rasters, mit `free` ohne Raster.
    pub(super) fn ruler_down(&mut self, x: f32, free: bool, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let tick = self.viewport.x_to_tick(f64::from(x));
        let local = self.grid.for_drag(free).snap(tick);
        cx.emit(PianoRollEvent::Seek(open.start.saturating_add(local)));
    }

    /// Ob der Ausschnitt mitläuft, der Schalter gehört der Zeitleiste.
    pub fn set_follow(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.follow.enabled() != on {
            self.follow.set_enabled(on);
            cx.notify();
        }
    }

    /// Knopf "Mitlaufen", der Besitzer schaltet für Zeitleiste und Piano Roll um.
    pub(crate) fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        cx.emit(PianoRollEvent::ToggleFollow);
    }

    /// Linker Rand des Ausschnitts.
    #[cfg(test)]
    pub(crate) fn left_tick(&self) -> Tick {
        self.viewport.visible_range().start
    }

    /// Mitte des Lineals im Fenster.
    #[cfg(test)]
    pub(crate) fn ruler_y(&self) -> gpui::Pixels {
        self.bounds.get().origin.y - gpui::px(super::RULER_H / 2.0)
    }
}
