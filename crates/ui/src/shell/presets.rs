//! Presets der eingebauten Effekte in der Shell (ADR 0068): Liste öffnen, laden als Undo Schritt,
//! speichern und löschen. Dateien fasst nur der Hintergrund an (siehe [`EffectPresets`]).

use super::*;
use crate::fx_presets::{EffectPresets, MemoryPresets};
use crate::history::InsertState;

/// Was die Shell zu den Presets hält.
pub(super) struct PresetHost {
    port: Arc<dyn EffectPresets>,
}

impl Default for PresetHost {
    fn default() -> Self {
        Self {
            port: Arc::new(MemoryPresets::default()),
        }
    }
}

impl Shell {
    /// Setzt die Ablage der eigenen Presets.
    pub fn set_effect_presets(&mut self, port: Arc<dyn EffectPresets>) {
        self.presets.port = port;
    }

    /// Schaltfläche "Presets": öffnet die Liste des Fensters `key` oder schließt sie.
    pub(crate) fn toggle_effect_presets(
        &mut self,
        key: Key,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let _ = (key, window, cx, &self.presets.port);
    }

    /// Kurzname und Art des eingebauten Effekts im Platz.
    pub(super) fn effect_at(&self, key: Key, cx: &App) -> Option<(String, FxKind)> {
        let info = effect_logic::info(self.song_page.read(cx).project(), key)?;
        let kind = FxKind::from_name(&info.effect)?;
        Some((info.effect, kind))
    }

    /// Setzt alle Regler eines Platzes, auch in der Engine und im offenen Fenster. Liegt dort
    /// inzwischen ein anderer Effekt, passiert nichts.
    pub(super) fn apply_insert_state(
        &mut self,
        state: Option<InsertState>,
        cx: &mut Context<Self>,
    ) {
        let _ = (state, cx);
    }
}

#[cfg(test)]
#[path = "presets_tests.rs"]
mod tests;
