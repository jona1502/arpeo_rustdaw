//! Transienten in der Zeitleiste: Anzeige ein und aus, Empfindlichkeit, Teilen an den Einsätzen,
//! Quantisieren der Teile und das Einrasten. Die Regeln stehen ohne gpui in
//! [`super::super::transients`], die Einsätze rechnet die Song Seite aus dem Cache.

use super::*;
use crate::timeline::transients::{
    Magnets, TransientMap, magnet_radius, quantize_edit, split_selected_edit, split_ticks,
};
use crate::transients::{SENSITIVITY_STEPS, sensitivity_of};

impl TimelineView {
    /// Ob die Transienten gezeigt werden.
    pub fn transients_on(&self) -> bool {
        self.transient_on
    }

    /// Stufe der Empfindlichkeit, siehe [`crate::transients::step_of`].
    pub fn transient_step(&self) -> u8 {
        self.transient_step
    }

    /// Stärke des Quantisierens in Prozent.
    pub fn quantize_percent(&self) -> u8 {
        self.quantize_pct
    }

    /// Schaltet die Anzeige ein oder aus und meldet [`TimelineEvent::TransientsChanged`].
    pub fn set_transients_on(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.transient_on != on {
            self.transient_on = on;
            self.emit_transients_changed(cx);
            cx.notify();
        }
    }

    /// Schaltet die Anzeige um (Befehl "Transienten anzeigen").
    pub fn toggle_transients(&mut self, cx: &mut Context<Self>) {
        self.set_transients_on(!self.transient_on, cx);
    }

    /// Setzt die Stufe der Empfindlichkeit (0 bis [`SENSITIVITY_STEPS`]) und meldet es.
    pub fn set_transient_step(&mut self, step: u8, cx: &mut Context<Self>) {
        let step = step.min(SENSITIVITY_STEPS);
        if self.transient_step != step {
            self.transient_step = step;
            self.emit_transients_changed(cx);
            cx.notify();
        }
    }

    /// Setzt die Stärke des Quantisierens (auf 0 bis 100 Prozent begrenzt).
    pub fn set_quantize_percent(&mut self, percent: u8, cx: &mut Context<Self>) {
        self.quantize_pct = percent.min(100);
        cx.notify();
    }

    /// Übernimmt die Einsätze auf der Zeitleiste, die die Song Seite aus dem Cache rechnet.
    pub fn set_transient_map(&mut self, map: Arc<TransientMap>, cx: &mut Context<Self>) {
        if self.transient_map != map {
            self.transient_map = map;
            cx.notify();
        }
    }

    fn emit_transients_changed(&self, cx: &mut Context<Self>) {
        cx.emit(TimelineEvent::TransientsChanged {
            on: self.transient_on,
            sensitivity: sensitivity_of(self.transient_step),
        });
    }

    /// Die Magnete für Zug und Abspielkopf: die Einsätze bei eingeschalteter Anzeige, mit Alt
    /// (`free`) keine.
    pub(super) fn magnets_for(&self, free: bool) -> Magnets<'_> {
        if self.transient_on && !free {
            self.transient_map
                .magnets(magnet_radius(self.viewport.px_per_tick()))
        } else {
            Magnets::NONE
        }
    }

    /// Die Clips, auf die ein Befehl wirkt: die ganze Auswahl, oder `clip` allein, wenn er nicht
    /// dazu gehört.
    pub(super) fn targets_of(&self, clip: ClipId) -> Vec<ClipId> {
        if self.selection.contains(clip) {
            self.selection.ids().to_vec()
        } else {
            vec![clip]
        }
    }

    /// Ob unter `clips` ein Audio Clip einen Einsatz im Inneren hat, also teilbar ist.
    pub(super) fn can_split_at_transients(&self, clips: &[ClipId]) -> bool {
        self.transient_on
            && clips.iter().any(|id| {
                placement_of(&self.project, *id)
                    .is_some_and(|p| !split_ticks(&p.clip, self.transient_map.clip(*id)).is_empty())
            })
    }

    /// Ob Quantisieren `clips` verändern würde.
    pub(super) fn can_quantize(&self, clips: &[ClipId]) -> bool {
        self.transient_on
            && quantize_edit(&self.project, clips, self.snap, self.quantize_pct).is_some()
    }

    /// Teilt die gewählten Audio Clips an ihren Einsätzen, ein Undo Schritt. Danach sind die
    /// Teile gewählt, so geht Quantisieren gleich weiter.
    pub fn split_selection_at_transients(&mut self, cx: &mut Context<Self>) {
        let clips = self.selection.ids().to_vec();
        self.split_at_transients_of(&clips, cx);
    }

    pub(super) fn split_at_transients_of(&mut self, clips: &[ClipId], cx: &mut Context<Self>) {
        if self.drag.is_dragging() || !self.transient_on {
            return;
        }
        // Die Kennungen kommen vom Zähler der eigenen Kopie, gelesen wird der Stand davor.
        let snapshot = self.project.clone();
        let map = &self.transient_map;
        let project = &mut self.project;
        let Some(edit) = split_selected_edit(&snapshot, clips, map, || {
            Arc::make_mut(project).next_clip_id()
        }) else {
            return;
        };
        // Alle Teile (die linken behalten ihre Kennung) sind danach gewählt.
        let mut ids: Vec<ClipId> = Vec::new();
        for e in &edit.edits {
            for placement in [&e.after, &e.also].into_iter().flatten() {
                if !ids.contains(&placement.clip.id) {
                    ids.push(placement.clip.id);
                }
            }
        }
        self.emit_group_edit(edit, cx);
        self.selection.apply_hits(&ids, false);
        self.emit_primary(cx);
        cx.notify();
    }

    /// Quantisiert die gewählten Audio Clips auf das Raster, ein Undo Schritt.
    pub fn quantize_selection(&mut self, cx: &mut Context<Self>) {
        let clips = self.selection.ids().to_vec();
        self.quantize_clips(&clips, cx);
    }

    pub(super) fn quantize_clips(&mut self, clips: &[ClipId], cx: &mut Context<Self>) {
        if self.drag.is_dragging() {
            return;
        }
        let Some(edit) = quantize_edit(&self.project, clips, self.snap, self.quantize_pct) else {
            return;
        };
        self.emit_group_edit(edit, cx);
        cx.notify();
    }

    /// Der Tick eines Klicks ins Lineal bei `x`: ein Einsatz in Reichweite, sonst wie
    /// [`seek_tick`] auf das Raster.
    pub(super) fn ruler_tick(&self, x: f32, free: bool) -> Tick {
        let raw = self.viewport.x_to_tick(f64::from(x));
        self.magnets_for(free)
            .nearest(raw)
            .unwrap_or_else(|| seek_tick(&self.project, &self.viewport, self.snap, x))
    }
}
