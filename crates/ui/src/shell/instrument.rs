//! Fenster des eingebauten Instruments in der Shell (ADR 0077): öffnen, drehen, Presets laden.
//!
//! Der Klang steht im Projekt, jede Änderung ist ein [`InstrumentEdit`]. Zur Engine kommt er mit
//! dem Stand des Songs, wie Lautstärke und Pan.

use super::*;
use crate::instrument::{self, InstrumentEdit};

impl Shell {
    /// Öffnet das Fenster des Instruments, das die Spur spielt, auch das eines Plugins.
    pub(crate) fn open_instrument(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let project = self.song_page.read(cx).project();
        if let Some(key) = project.track(track).and_then(instrument::window_key) {
            self.effects.request(key);
            cx.notify();
        }
    }

    /// Ein Regler im Fenster des Instruments hat einen neuen Wert.
    pub(super) fn turn_instrument(
        &mut self,
        key: Key,
        kind: FxKind,
        index: usize,
        value: f32,
        cx: &mut Context<Self>,
    ) {
        if self
            .effects
            .set_param(key, kind, index, value, cx)
            .is_some()
        {
            let values = self.effects.values().values(key, kind);
            self.set_instrument(key, SoundChange::Knob(index), &values, cx);
        }
    }

    /// Gibt der Spur einen neuen Klang, ein Undo Schritt. Das Fenster zieht nach.
    pub(super) fn set_instrument(
        &mut self,
        key: Key,
        change: SoundChange,
        values: &[f32],
        cx: &mut Context<Self>,
    ) {
        let project = self.song_page.read(cx).project();
        let track = key.0.track();
        let edit = track.and_then(|track| InstrumentEdit::new(project, track, change, values));
        if let Some(edit) = edit {
            self.song_page.update(cx, |page, cx| {
                page.edit_project(cx, |p| edit.apply_project(p));
            });
            self.state.record(edit);
            cx.notify();
        }
    }

    /// Gibt den offenen Fenstern der Instrumente die Werte des Projekts.
    pub(super) fn sync_instruments(&mut self, cx: &mut Context<Self>) {
        let project = self.song_page.read(cx).project();
        let keys = self.effects.keys().iter().filter(|k| is_instrument(**k));
        let shown: Vec<_> = keys
            .filter_map(|&key| {
                let track = project.track(key.0.track()?)?;
                let kind = instrument::builtin(track)?;
                Some((key, kind, instrument::values(track, kind)))
            })
            .collect();
        for (key, kind, values) in shown {
            self.effects.show_instrument(key, kind, &values, cx);
        }
    }
}


impl Shell {
    fn instr_shot(&mut self, cx: &mut Context<Self>) {
        static N: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let var = |n: &str| std::env::var(n).unwrap_or_default();
        let what = var("SHOT");
        if what.is_empty() { return; }
        let project = self.song_page.read(cx).project();
        if n == 20 {
            self.song_page.update(cx, |page, cx| page.edit_project(cx, |p| { *p = crate::song::demo::demo_project(); }));
            return;
        }
        let Some(track) = project.tracks.iter().find(|t| t.kind == rustdaw_model::TrackKind::Midi).map(|t| t.id) else { return; };
        let key = (InsertOwner::Track(track), crate::instrument::INSTRUMENT_SLOT);
        if n == 30 { self.set_advanced_effects(var("SHOT_ADV") == "1", cx); self.open_instrument(track, cx);  }
        if n == 70 {
            if let Some((_, kind)) = self.effect_at(key, cx) {
                if let Some(p) = crate::fx_presets::factory(kind).iter().find(|p| p.name == var("SHOT_PRESET")) {
                    let from = self.effects.values().values(key, kind);
                    let to = p.resolve(kind, &from);
                    self.set_instrument(key, SoundChange::Preset(p.name.into()), &to, cx);
                }
            }
        }
    }
}
#[cfg(test)]
#[path = "instrument_tests.rs"]
mod tests;
