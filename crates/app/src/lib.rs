//! Anwendungsschicht: verbindet Oberfläche, Protokoll und Engine.

pub mod audio_conf;
#[cfg(feature = "gui")]
pub mod audio_control;
#[cfg(feature = "gui")]
pub mod audio_probe;
pub mod bridge;
#[cfg(feature = "gui")]
pub mod cached_probe;
#[cfg(feature = "gui")]
pub mod decode_probe;
pub mod offline;
#[cfg(feature = "gui")]
pub mod peak_detail;
#[cfg(feature = "audio")]
pub mod stream_host;
#[cfg(feature = "gui")]
pub mod tempo_decode;
pub mod ui_conf;
