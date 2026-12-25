//! Hosting fuer CLAP, VST3 und LV2 und der Plugin Prozess.
//!
//! Stufe 1 aus ADR 0023: Suche nach Plugin Dateien ([`discover`]), Scan in einem eigenen Prozess
//! mit Frist ([`scanner`], Kind Seite in [`clap_scan`], [`lv2`], [`vst3`] und `rustdaw-plugin-scan`), Cache und
//! Sperrliste ([`cache`]) und eine Suche über alles ([`catalog`]). Nichts davon läuft im Audio
//! Thread.
//!
//! Stufe 2: ein Host Prozess je Plugin Instanz (`rustdaw-plugin-host`, Kind Seite in
//! [`plugin_host`]) mit geteiltem Speicher für Audio ([`shm`]) und einem Steuerkanal
//! ([`control`]). Die DAW Seite ist [`client`], dessen [`client::PluginAudio::process`] im Audio
//! Thread laufen darf.

pub mod cache;
pub mod catalog;
mod clap_presets;
pub mod clap_scan;
pub mod client;
mod client_types;
pub mod control;
pub mod discover;
mod gtk;
mod gtk_thread;
pub mod harden;
pub mod host_callbacks;
pub mod info;
pub mod lv2;
mod lv2_presets;
mod lv2_ui;
pub mod plugin_host;
mod preset_files;
pub mod private_fs;
pub mod record;
mod scan_types;
pub mod scanner;
pub mod shm;
pub mod vst3;
mod vst3_com;
pub mod x11;
mod x11_errors;

pub use info::{AudioPortsSummary, PluginFormat, PluginInfo, PluginKind};
