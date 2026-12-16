//! Anwendungsschicht: verbindet Oberfläche, Protokoll und Engine.

pub mod audio_conf;
#[cfg(feature = "gui")]
pub mod audio_probe;
pub mod bridge;
