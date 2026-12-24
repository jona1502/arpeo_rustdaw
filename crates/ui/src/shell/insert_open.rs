//! Ein frisch eingesetzter Effekt zeigt gleich sein Fenster (ADR 0066).
//!
//! Nur das Einsetzen aus der Auswahl oder dem Browser führt hierher. Undo und Redo, Projekte,
//! Ketten, Kopieren und Verschieben gehen andere Wege und öffnen nichts.

use super::*;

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
        // Noch ohne Wirkung.
        let _ = (key, cx);
        self.waiting_plugin = None;
    }

    /// Öffnet das Fenster des wartenden Plugins: sein eigenes, sonst das mit den Reglern. Lädt es
    /// nicht, bleibt es bei der Meldung.
    pub(super) fn poll_waiting_plugin(&mut self, cx: &mut Context<Self>) {
        if let Some(WaitingPlugin { key, instance }) = self.waiting_plugin {
            let _ = (key, instance, cx);
        }
    }

    /// Setzt den Effekt `index` aus dem Browser in den ersten freien Platz der gewählten Spur.
    pub(super) fn insert_picked(&mut self, index: usize, cx: &mut Context<Self>) {
        let _ = (index, cx);
    }
}

#[cfg(test)]
#[path = "insert_open_tests.rs"]
mod tests;
