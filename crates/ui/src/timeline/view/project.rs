//! Wechsel des Projekts (neu, öffnen, Demo): was zum alten gehört, geht.

use super::*;
use crate::timeline::looprange::LoopRange;

impl TimelineView {
    /// Vergisst, was an Kennungen des alten Projekts hängt: Zwischenablage (ihre Dateien gehören
    /// zum alten), Auswahl und Wellenformen. Setzt den Schleifenbereich und den Kopf auf Anfang.
    pub fn reset_for_project(&mut self, loop_range: Option<(Tick, Tick)>, cx: &mut Context<Self>) {
        self.clipboard = Clipboard::default();
        self.selection = Selection::default();
        self.loop_drag = None;
        self.chord_sel.clear();
        self.chord_drag = None;
        self.chord_picker = None;
        self.loop_range = loop_range.and_then(|(a, b)| LoopRange::new(a, b));
        self.peaks.borrow_mut().retain_clips(|_| false);
        self.clear_live(cx);
        self.scroll_y = 0.0;
        self.sync_loop_clock();
        self.set_playhead(Tick::ZERO, cx);
        cx.notify();
    }

    /// Ob die Zwischenablage Clips enthält.
    pub fn has_clipboard(&self) -> bool {
        !self.clipboard.is_empty()
    }
}
