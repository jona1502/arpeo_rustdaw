//! Audio Einstellungen: Geräteliste, Auswahl, Latenz und das Fenster dazu.
//!
//! Die Logik (Auswahl, Rückfall auf Standardwerte, Latenz) steht ohne gpui in [`logic`] und ist
//! testbar. [`devices`] beschreibt die Schnittstelle zur app, [`mock`] liefert feste Beispiele.
//! `ui` kennt das Audio System nie: die app setzt [`AudioDevices`] mit cpal um und reicht sie
//! über [`crate::run_with_devices`] herein.

pub mod devices;
pub mod host;
pub mod logic;
pub mod mock;
pub mod model;
pub mod view;

pub use devices::{
    AudioDevices, AudioEvent, AudioSelection, DeviceCaps, DeviceList, NoDevices, StreamTiming,
};
pub use host::{AudioHost, HostUpdate};
pub use view::{AudioSettings, AudioSettingsEvent};
