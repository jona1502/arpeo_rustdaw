//! Ein frisch eingesetzter Effekt zeigt gleich sein Fenster (ADR 0066).
//!
//! Nur das Einsetzen aus der Auswahl oder dem Browser führt hierher. Undo und Redo, Projekte,
//! Ketten, Kopieren und Verschieben gehen andere Wege und öffnen nichts.

use super::*;
use crate::fxdrop::{FxDrag, FxSource, FxTarget};
use crate::plugin_instances::PluginHealth;

/// Ein Plugin, dessen Fenster aufgeht, sobald es bereit ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct WaitingPlugin {
    key: Key,
    instance: u64,
}

impl Shell {
    /// Der Effekt im Platz `key` ist neu eingesetzt: sein Fenster geht auf, bei einem Plugin,
    /// sobald es geladen ist.
    pub(super) fn show_inserted(&mut self, key: Key, cx: &mut Context<Self>) {
        self.waiting_plugin = None;
        let Some(info) = effect_logic::info(self.song_page.read(cx).project(), key) else {
            return;
        };
        match info.instance {
            Some(instance) => self.waiting_plugin = Some(WaitingPlugin { key, instance }),
            None => self.effects.request(key),
        }
        cx.notify();
    }

    /// Öffnet das Fenster des wartenden Plugins: sein eigenes, sonst das mit den Reglern. Lädt es
    /// nicht, bleibt es bei der Meldung.
    pub(super) fn poll_waiting_plugin(&mut self, cx: &mut Context<Self>) {
        let Some(WaitingPlugin { key, instance }) = self.waiting_plugin else {
            return;
        };
        let info = effect_logic::info(self.song_page.read(cx).project(), key);
        let Some(info) = info.filter(|i| i.instance == Some(instance)) else {
            // Der Platz gehört inzwischen einem anderen, etwa nach Undo.
            self.waiting_plugin = None;
            return;
        };
        let Some(view) = self.plugin_instances.view(instance) else {
            return;
        };
        match view.health {
            PluginHealth::Loading => return,
            PluginHealth::Ready if view.has_window => {
                self.plugin_instances.open_window(instance, &info.title);
            }
            PluginHealth::Ready => self.effects.request(key),
            PluginHealth::Failed(why) => {
                self.say(format!("{} startet nicht: {why}", info.effect), cx);
            }
            PluginHealth::Dead => self.say(format!("{} ist abgestürzt", info.effect), cx),
            // Eine eingefrorene Spur lädt es erst nach dem Auftauen.
            PluginHealth::Resting => {}
        }
        self.waiting_plugin = None;
        cx.notify();
    }

    /// Setzt den Effekt `index` aus dem Browser in den ersten freien Platz der gewählten Spur.
    pub(super) fn insert_picked(&mut self, index: usize, cx: &mut Context<Self>) {
        let page = self.song_page.read(cx);
        let before = page.revision();
        let Some(track) = page.selected_track() else {
            self.say("Erst eine Spur wählen, dann den Effekt doppelklicken", cx);
            return;
        };
        let drag = FxDrag {
            source: FxSource::Kind(index),
            label: String::new(),
        };
        let event = MixerEvent::FxDrop {
            target: FxTarget::Track(track),
            drag,
            ctrl: false,
        };
        self.apply_mixer(&event, cx);
        if self.song_page.read(cx).revision() == before {
            self.say(
                "Der Effekt passt nicht auf diese Spur, oder kein Platz ist frei",
                cx,
            );
        }
    }
}

#[cfg(test)]
#[path = "insert_open_tests.rs"]
mod tests;
