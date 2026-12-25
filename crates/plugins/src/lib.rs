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
//!
//! Fremde Plugins laufen bisher nur unter Linux. Auf anderen Systemen haben [`client`] und
//! [`scanner`] dieselbe Schnittstelle, starten aber nichts und melden das als Fehler (ADR 0078).

pub mod cache;
pub mod catalog;
#[cfg(target_os = "linux")]
mod clap_presets;
#[cfg(target_os = "linux")]
pub mod clap_scan;
#[cfg_attr(not(target_os = "linux"), path = "client_off.rs")]
pub mod client;
mod client_types;
pub mod control;
pub mod discover;
#[cfg(target_os = "linux")]
mod gtk;
#[cfg(target_os = "linux")]
mod gtk_thread;
#[cfg(target_os = "linux")]
pub mod harden;
#[cfg(target_os = "linux")]
pub mod host_callbacks;
pub mod info;
#[cfg(target_os = "linux")]
pub mod lv2;
#[cfg(target_os = "linux")]
mod lv2_presets;
#[cfg(target_os = "linux")]
mod lv2_ui;
#[cfg(target_os = "linux")]
pub mod plugin_host;
#[cfg(target_os = "linux")]
mod preset_files;
pub mod private_fs;
pub mod record;
mod scan_types;
#[cfg_attr(not(target_os = "linux"), path = "scanner_off.rs")]
pub mod scanner;
#[cfg(target_os = "linux")]
pub mod shm;
#[cfg(target_os = "linux")]
pub mod vst3;
#[cfg(target_os = "linux")]
mod vst3_com;
#[cfg(target_os = "linux")]
pub mod x11;
#[cfg(target_os = "linux")]
mod x11_errors;

pub use info::{AudioPortsSummary, PluginFormat, PluginInfo, PluginKind};
