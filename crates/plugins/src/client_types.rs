//! Die Typen von [`crate::client`], die auf jedem System gleich sind.

use std::path::PathBuf;
use std::time::Duration;

use crate::control::{CONTROL_PITCH, CONTROL_PRESSURE};
use crate::scan_types::bin_candidates;

/// Name des Host Programms.
pub const HOST_BIN: &str = "rustdaw-plugin-host";
/// Standard Frist für den Start, also Laden, Instanz anlegen und Aktivieren.
pub const DEFAULT_STARTUP_TIMEOUT: Duration = Duration::from_secs(15);
/// Standard Frist für eine Antwort auf dem Steuerkanal.
pub const DEFAULT_REPLY_TIMEOUT: Duration = Duration::from_secs(2);

/// Wie der Host gestartet wird.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostCommand {
    /// Das Programm.
    pub program: PathBuf,
}

impl HostCommand {
    /// Ein bestimmtes Programm.
    pub fn new(program: impl Into<PathBuf>) -> Self {
        Self {
            program: program.into(),
        }
    }

    /// Der Host zum laufenden Programm, gesucht wie der Scanner ([`bin_candidates`]),
    /// sonst nur der Name, dann sucht das System über `PATH`.
    pub fn locate() -> Self {
        std::env::current_exe()
            .ok()
            .and_then(|exe| {
                bin_candidates(&exe, HOST_BIN)
                    .into_iter()
                    .find(|p| p.is_file())
            })
            .map_or_else(|| Self::new(HOST_BIN), Self::new)
    }
}

/// Was der Host laden soll und wie.
#[derive(Clone, Debug, PartialEq)]
pub struct HostConfig {
    /// Plugin Datei.
    pub plugin: PathBuf,
    /// ID des Plugins in der Datei.
    pub id: String,
    /// Abtastrate.
    pub sample_rate: f64,
    /// Größter Block in Frames, höchstens `shm::MAX_FRAMES`.
    pub max_frames: u32,
    /// Frist für den Start.
    pub startup_timeout: Duration,
    /// Frist für jede Antwort auf dem Steuerkanal.
    pub reply_timeout: Duration,
    /// Rechnet für einen Export statt für die Wiedergabe. Plugins dürfen dann langsamer und
    /// genauer rechnen.
    pub offline: bool,
}

impl HostConfig {
    /// Konfiguration mit den Standard Fristen.
    pub fn new(plugin: impl Into<PathBuf>, id: &str, sample_rate: f64, max_frames: u32) -> Self {
        Self {
            plugin: plugin.into(),
            id: id.to_owned(),
            sample_rate,
            max_frames,
            startup_timeout: DEFAULT_STARTUP_TIMEOUT,
            reply_timeout: DEFAULT_REPLY_TIMEOUT,
            offline: false,
        }
    }
}

/// Fehler beim Start oder auf dem Steuerkanal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostError {
    /// Ungültige Konfiguration oder Anfrage, nichts wurde gestartet oder gesendet.
    Invalid(String),
    /// Geteilter Speicher, Socket oder Prozess ließen sich nicht anlegen.
    Spawn(String),
    /// Das Plugin passt nicht, etwa weil es kein Stereo Effekt ist.
    Unsupported(String),
    /// Der Host meldet einen Fehler, beim Start (Datei, ID, Aktivieren) oder auf eine Anfrage.
    Failed(String),
    /// Der Host Prozess ist beendet.
    Exited,
    /// Der Host hat innerhalb der Frist nicht geantwortet und wurde beendet.
    Timeout,
    /// Der Host hat etwas Unlesbares geschickt und wurde beendet.
    Protocol(String),
}

impl std::fmt::Display for HostError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(e) => write!(f, "ungültig: {e}"),
            Self::Spawn(e) => write!(f, "Plugin Prozess nicht startbar: {e}"),
            Self::Unsupported(e) => write!(f, "Plugin nicht unterstützt: {e}"),
            Self::Failed(e) => write!(f, "Plugin Prozess meldet: {e}"),
            Self::Exited => write!(f, "Plugin Prozess beendet"),
            Self::Timeout => write!(f, "Plugin Prozess antwortet nicht"),
            Self::Protocol(e) => write!(f, "Plugin Prozess unlesbar: {e}"),
        }
    }
}

impl std::error::Error for HostError {}

/// Warum ein Block trocken blieb.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DryReason {
    /// Der Host Prozess ist beendet.
    Dead,
    /// Der Host hat die Frist verpasst.
    DeadlineMissed,
    /// Der Host war noch mit einem früheren, verspäteten Block beschäftigt.
    Busy,
    /// Das Plugin meldete einen Fehler für diesen Block.
    PluginError,
    /// Eine jüngere Hälfte hat übernommen, siehe [`crate::client::PluginControl::audio`].
    Superseded,
    /// Puffer leer, ungleich lang oder größer als `max_frames`.
    BadBlock,
}

/// Ergebnis von [`crate::client::PluginAudio::process`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Processed {
    /// Der Ausgang kommt vom Plugin.
    Wet,
    /// Der Ausgang ist der Eingang.
    Dry(DryReason),
}

/// Zeiten eines verarbeiteten Blocks, gemessen mit der monotonen Uhr beider Prozesse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockTiming {
    /// Vom Wecken durch die DAW bis der Host wach war.
    pub wake: Duration,
    /// Vom Wecken bis die DAW das Ergebnis hatte.
    pub round_trip: Duration,
}

/// Eine Note für das Plugin.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Note {
    /// Frame im nächsten Block, ab dem sie gilt.
    pub offset: u32,
    /// MIDI Tonhöhe, 0 bis 127.
    pub key: u8,
    /// Anschlag 0 bis 1.
    pub velocity: f32,
    /// Beginn, sonst Ende.
    pub on: bool,
}

/// Ein Regler der Tastatur für das Plugin: Rad, Pedal oder Druck.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Control {
    /// Frame im nächsten Block, ab dem er gilt.
    pub offset: u32,
    /// MIDI Controller 0 bis 127, [`Control::PRESSURE`] oder [`Control::PITCH`].
    pub number: u8,
    /// 0 bis 127, beim Pitch Rad 0 bis 16383 mit 8192 in der Mitte.
    pub value: u16,
}

impl Control {
    /// Das Modulationsrad.
    pub const MODULATION: u8 = 1;
    /// Druck auf die ganze Tastatur.
    pub const PRESSURE: u8 = CONTROL_PRESSURE;
    /// Das Pitch Rad.
    pub const PITCH: u8 = CONTROL_PITCH;
}

/// Stand des Transports am Anfang eines Blocks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Transport {
    /// Ob die Wiedergabe läuft.
    pub playing: bool,
    /// Tempo in Schlägen je Minute, 0 wenn unbekannt.
    pub tempo: f64,
    /// Position in Schlägen (Viertel).
    pub beats: f64,
    /// Position in Sekunden.
    pub seconds: f64,
}
