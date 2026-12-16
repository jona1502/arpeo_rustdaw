//! Anwendungsschicht: verbindet Oberfläche, Protokoll und Engine.

pub mod audio_conf;
#[cfg(feature = "gui")]
pub mod audio_control;
#[cfg(feature = "gui")]
pub mod audio_probe;
pub mod bridge;
#[cfg(feature = "gui")]
pub mod decode_probe;
#[cfg(feature = "audio")]
pub mod stream_host;
pub mod ui_conf;
