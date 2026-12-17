//! Geräteliste und die Schnittstelle zur app, ohne gpui.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::time::Duration;

use crate::chrome::AudioInfo;

/// Ein Audio Gerät mit dem, was es kann.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceCaps {
    /// Schlüssel der Auswahl, wie die app ihn versteht (etwa ein ALSA Name oder ein PipeWire
    /// Knoten). Die Oberfläche zeigt ihn nur, wenn [`DeviceCaps::label`] leer ist.
    pub name: String,
    /// Name für Menschen, etwa "Volt 1 Analoges Stereo" oder "Systemstandard (Volt 1 …)".
    /// Leer heißt: [`DeviceCaps::name`] zeigen.
    pub label: String,
    /// Das Gerät, auf dem dieser Eintrag wirklich spielt oder aufnimmt, falls bekannt. Beim
    /// Systemstandard ist das das Gerät, auf das er gerade zeigt.
    pub hardware: Option<String>,
    /// Ob es das Standardgerät des Hosts ist.
    pub is_default: bool,
    /// Ob es ein technisches Gerät für Fachleute ist (ALSA Namen wie `hw:` oder `dmix`). Das
    /// Fenster blendet solche nur unter "Erweitert" ein.
    pub advanced: bool,
    /// Unterstützte Kanalzahlen, aufsteigend.
    pub channels: Vec<u16>,
    /// Unterstützte Sample Raten in Hz, aufsteigend.
    pub sample_rates: Vec<u32>,
    /// Rate, die das Gerät von sich aus nimmt, falls bekannt.
    pub default_rate: Option<u32>,
    /// Bereich der festen Puffergrößen in Samples (kleinste, größte). `None`, wenn der Host
    /// ihn nicht nennt: dann gibt es nur die Voreinstellung des Treibers.
    pub buffer: Option<(u32, u32)>,
}

impl DeviceCaps {
    /// Was die Liste zeigt: [`DeviceCaps::label`], ohne Label der Name.
    pub fn shown_name(&self) -> &str {
        if self.label.is_empty() {
            &self.name
        } else {
            &self.label
        }
    }

    /// Das Gerät, auf dem der Eintrag spielt: [`DeviceCaps::hardware`], sonst der gezeigte Name.
    pub fn hardware_name(&self) -> &str {
        self.hardware
            .as_deref()
            .unwrap_or_else(|| self.shown_name())
    }
}

/// Die Geräte eines Hosts.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct DeviceList {
    /// Name des Hosts, etwa "ALSA".
    pub host: String,
    /// Ausgabegeräte.
    pub outputs: Vec<DeviceCaps>,
    /// Eingabegeräte.
    pub inputs: Vec<DeviceCaps>,
    /// Namen der MIDI Eingänge (ohne Adresse), siehe ADR 0045.
    pub midi_inputs: Vec<String>,
    /// Ein Hinweis zur Liste, etwa dass PipeWire nicht erreichbar war und nur ALSA Geräte da
    /// sind.
    pub notice: Option<String>,
}

impl DeviceList {
    /// Das Ausgabegerät mit diesem Namen.
    pub fn output(&self, name: &str) -> Option<&DeviceCaps> {
        self.outputs.iter().find(|d| d.name == name)
    }

    /// Das Eingabegerät mit diesem Namen.
    pub fn input(&self, name: &str) -> Option<&DeviceCaps> {
        self.inputs.iter().find(|d| d.name == name)
    }

    /// Das Standard Ausgabegerät, sonst das erste.
    pub fn default_output(&self) -> Option<&DeviceCaps> {
        self.outputs
            .iter()
            .find(|d| d.is_default)
            .or(self.outputs.first())
    }

    /// Das Standard Eingabegerät, sonst das erste.
    pub fn default_input(&self) -> Option<&DeviceCaps> {
        self.inputs
            .iter()
            .find(|d| d.is_default)
            .or(self.inputs.first())
    }
}

/// Was der Nutzer gewählt hat. `None` heißt "Standard": Standardgerät, Rate des Geräts,
/// Puffer des Treibers.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AudioSelection {
    /// Ausgabegerät.
    pub output: Option<String>,
    /// Eingabegerät für Aufnahme und Mithören.
    pub input: Option<String>,
    /// Sample Rate in Hz.
    pub sample_rate: Option<u32>,
    /// Feste Puffergröße in Samples.
    pub buffer: Option<u32>,
    /// Gewählte Eingangskanäle als Schlüssel (`mono1`, `mono2`, `stereo1`, …, eins basiert),
    /// `None` für die Voreinstellung (Mono 1 bei einem Kanal, sonst Stereo 1+2). Das Format
    /// gehört der app (`audio.conf`), das Fenster reicht den Schlüssel nur durch.
    pub input_channels: Option<String>,
    /// Gewählter MIDI Eingang (Name des Ports ohne Adresse), `None` ist aus (ADR 0045).
    pub midi_input: Option<String>,
}

/// Was der laufende Stream misst. Beides kann fehlen, solange noch kein Block lief oder der
/// Treiber nichts meldet.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct StreamTiming {
    /// Frames je Aufruf des Audio Callbacks, wie der Treiber sie liefert. Sie können von der
    /// angeforderten Puffergröße abweichen, etwa wenn PipeWire mit einer anderen Rate läuft.
    pub block: Option<u32>,
    /// Zeit vom Aufruf des Callbacks bis zur Wiedergabe seines ersten Samples, wie der Treiber
    /// sie meldet: die Ausgabe Latenz ohne Wandler und Gerät.
    pub output_delay: Option<Duration>,
}

/// Antwort der app auf eine Anfrage, oder eine Meldung von sich aus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioEvent {
    /// Die Geräteliste, oder der Grund, warum es keine gibt.
    Devices(Result<DeviceList, String>),
    /// Die Ausgabe läuft jetzt so: die Auswahl und die Angaben für die Titelleiste.
    Applied {
        /// Was tatsächlich läuft.
        selection: AudioSelection,
        /// Host, Rate und Puffer für die Titelleiste.
        info: AudioInfo,
    },
    /// Anwenden ist gescheitert, der alte Zustand läuft weiter.
    Failed(String),
    /// Eine Meldung für die Statusleiste, etwa "Gerät fehlt, Standardgerät genommen".
    Notice(String),
}

/// Die Verbindung der Oberfläche zum Audio System, von der app umgesetzt (cpal).
///
/// Alle Methoden laufen im Oberflächen Thread und dürfen nicht blockieren. Was dauert
/// (Geräte abfragen, Stream öffnen), läuft in der app im Hintergrund, die Antwort kommt später
/// über [`AudioDevices::poll`]. Die Methoden nehmen `&self`, damit die Shell das Objekt mit
/// dem Fenster teilen kann, die Umsetzung hält ihren Zustand hinter `RefCell`.
pub trait AudioDevices {
    /// Fragt die Geräteliste an. Die Antwort ist ein [`AudioEvent::Devices`].
    fn request_devices(&self);

    /// Startet die Ausgabe mit dieser Auswahl neu. Die Antwort ist [`AudioEvent::Applied`] oder
    /// [`AudioEvent::Failed`]. Bei einem Fehler läuft die alte Ausgabe unverändert weiter.
    fn apply(&self, selection: &AudioSelection);

    /// Übergibt alle Ereignisse seit dem letzten Aufruf der Reihe nach an `sink`.
    fn poll(&self, sink: &mut dyn FnMut(AudioEvent));

    /// Was gerade läuft, so wie [`AudioEvent::Applied`] es melden würde.
    fn current(&self) -> AudioSelection;

    /// Zähler der Aussetzer seit dem Start der Ausgabe. `None`, wenn nicht gezählt wird.
    fn dropouts(&self) -> Option<u32>;

    /// Was der laufende Stream misst. `None`, wenn nicht gemessen wird.
    fn timing(&self) -> Option<StreamTiming> {
        None
    }
}

/// Ohne Audio System: keine Geräte, Anwenden scheitert. Vorgabe von [`crate::run`].
#[derive(Debug, Default)]
pub struct NoDevices {
    queue: RefCell<VecDeque<AudioEvent>>,
}

impl NoDevices {
    /// Neues Objekt ohne Geräte.
    pub fn new() -> Self {
        Self::default()
    }

    const REASON: &'static str = "kein Audio System angebunden";
}

impl AudioDevices for NoDevices {
    fn request_devices(&self) {
        self.queue
            .borrow_mut()
            .push_back(AudioEvent::Devices(Err(Self::REASON.to_owned())));
    }

    fn apply(&self, _selection: &AudioSelection) {
        self.queue
            .borrow_mut()
            .push_back(AudioEvent::Failed(Self::REASON.to_owned()));
    }

    fn poll(&self, sink: &mut dyn FnMut(AudioEvent)) {
        let events: Vec<AudioEvent> = self.queue.borrow_mut().drain(..).collect();
        for event in events {
            sink(event);
        }
    }

    fn current(&self) -> AudioSelection {
        AudioSelection::default()
    }

    fn dropouts(&self) -> Option<u32> {
        None
    }
}
