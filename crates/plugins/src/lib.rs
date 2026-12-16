//! Hosting fuer CLAP, VST3 und LV2 und der Plugin Prozess.
//!
//! Stufe 1 aus ADR 0023: Suche nach Plugin Dateien ([`discover`]), Scan in einem eigenen Prozess
//! mit Frist ([`scanner`], Kind Seite in [`clap_scan`] und `rustdaw-plugin-scan`), Cache und
//! Sperrliste ([`cache`]) und eine Suche über alles ([`catalog`]). Nichts davon läuft im Audio
//! Thread.

pub mod cache;
pub mod catalog;
pub mod clap_scan;
pub mod discover;
pub mod info;
pub mod record;
pub mod scanner;

pub use info::{AudioPortsSummary, PluginFormat, PluginInfo, PluginKind};
