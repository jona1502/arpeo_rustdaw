//! Die Plugins des laufenden Projekts aus Sicht der Oberfläche: der Port [`PluginInstances`] zur
//! app, die je Instanz einen Host Prozess führt (ADR 0057).
//!
//! `ui` startet nichts selbst. Welche Instanzen laufen, folgt aus dem Projekt, das die app über
//! [`crate::song::publish::SongSink`] bekommt. Hier stehen nur Ansicht, Regler, Fenster und der
//! Zustand für die Projektdatei. Alle Methoden antworten sofort.

use std::sync::Arc;

use rustdaw_model::{PluginRef, PluginState, Project};

/// Wie es einer Instanz geht.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PluginHealth {
    /// Sie startet noch.
    Loading,
    /// Sie spielt.
    Ready,
    /// Sie läuft gerade nicht, weil das Projekt sie nicht braucht (eingefrorene Spur).
    Resting,
    /// Sie ließ sich nicht starten.
    Failed(String),
    /// Sie ist abgestürzt oder hing. Der Platz lässt den Klang durch.
    Dead,
}

/// Ein Parameter mit seinem Wert.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginParam {
    /// Kennung im Plugin.
    pub id: u32,
    /// Name.
    pub name: String,
    /// Kleinster Wert.
    pub min: f64,
    /// Größter Wert.
    pub max: f64,
    /// Standardwert.
    pub default: f64,
    /// Aktueller Wert.
    pub value: f64,
    /// Nur ganze Werte.
    pub stepped: bool,
    /// Darf von einer Automation geführt werden.
    pub automatable: bool,
    /// Der Wert, wie das Plugin ihn schreibt.
    pub text: String,
}

/// Was die Oberfläche von einer Instanz zeigt.
#[derive(Clone, Debug, PartialEq)]
pub struct PluginView {
    /// Zustand.
    pub health: PluginHealth,
    /// Ob das Plugin ein eigenes Fenster hat.
    pub has_window: bool,
    /// Ob dieses Fenster offen ist.
    pub window_open: bool,
    /// Die Parameter.
    pub params: Vec<PluginParam>,
    /// Namen der Presets, die das Plugin mitbringt.
    pub presets: Arc<[String]>,
    /// Welches davon zuletzt geladen wurde.
    pub preset: Option<usize>,
    /// Ob es einen Eingang für den Sidechain hat.
    pub sidechain: bool,
    /// Stereo Ausgänge neben dem Haupt Ausgang.
    pub outputs: usize,
    /// Latenz in Frames.
    pub latency: u32,
    /// So oft war es im Betrieb zu langsam.
    pub misses: u64,
    /// Ein Hinweis, etwa warum das Fenster nicht aufging.
    pub note: Option<String>,
}

/// Die laufenden Plugins, umgesetzt von der app.
pub trait PluginInstances {
    /// Zählt jede Änderung, nach der neu zu zeichnen ist.
    fn revision(&self) -> u64;
    /// Zählt neue Zustände, nach denen das Projekt ungespeichert sein kann.
    fn state_revision(&self) -> u64;
    /// Die Ansicht der Instanz, `None` wenn die app sie (noch) nicht kennt.
    fn view(&self, instance: u64) -> Option<PluginView>;
    /// Setzt einen Parameter.
    fn set_param(&self, instance: u64, id: u32, value: f64);
    /// Lädt das Preset an der Stelle `index` aus [`PluginView::presets`].
    fn load_preset(&self, instance: u64, index: usize);
    /// Öffnet das Fenster des Plugins.
    fn open_window(&self, instance: u64, title: &str);
    /// Schließt das Fenster des Plugins.
    fn close_window(&self, instance: u64);
    /// Startet das Plugin neu, mit seinem letzten Zustand.
    fn reload(&self, instance: u64);
    /// Die Zustände aller Instanzen, die die Sitzung kennt.
    fn states(&self) -> Vec<PluginState>;
    /// Holt vor dem Speichern die neuesten Zustände. Der Aufruf des Ergebnisses blockiert kurz
    /// und gehört in einen Hintergrund Task.
    fn refresher(&self) -> Box<dyn FnOnce() + Send>;
    /// Ein anderes Projekt mit den Zuständen aus seiner Datei, bevor sein erster Stand kommt.
    fn replace(&self, project: &Project, states: &[PluginState]);
    /// Die neue Instanz `to` beginnt mit dem Zustand von `from`.
    fn copy_state(&self, from: u64, to: &PluginRef);
}

/// Ohne Anbindung: keine Instanz läuft.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoInstances;

impl PluginInstances for NoInstances {
    fn revision(&self) -> u64 {
        0
    }
    fn state_revision(&self) -> u64 {
        0
    }
    fn view(&self, _instance: u64) -> Option<PluginView> {
        None
    }
    fn set_param(&self, _instance: u64, _id: u32, _value: f64) {}
    fn load_preset(&self, _instance: u64, _index: usize) {}
    fn open_window(&self, _instance: u64, _title: &str) {}
    fn close_window(&self, _instance: u64) {}
    fn reload(&self, _instance: u64) {}
    fn states(&self) -> Vec<PluginState> {
        Vec::new()
    }
    fn refresher(&self) -> Box<dyn FnOnce() + Send> {
        Box::new(|| {})
    }
    fn replace(&self, _project: &Project, _states: &[PluginState]) {}
    fn copy_state(&self, _from: u64, _to: &PluginRef) {}
}
