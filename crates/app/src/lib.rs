//! Anwendungsschicht: verbindet Oberfläche, Protokoll und Engine.

pub mod audio_conf;
#[cfg(feature = "gui")]
pub mod audio_control;
#[cfg(feature = "gui")]
pub mod audio_probe;
pub mod bridge;
#[cfg(feature = "gui")]
pub mod cached_probe;
pub mod clip_loader;
pub mod clip_sync;
#[cfg(feature = "gui")]
pub mod decode_probe;
pub mod json;
pub mod offline;
#[cfg(feature = "gui")]
pub mod peak_detail;
pub mod plan_build;
pub mod plan_link;
#[cfg(feature = "gui")]
pub mod song_port;
#[cfg(feature = "audio")]
pub mod stream_host;
pub mod system_audio;
#[cfg(feature = "gui")]
pub mod tempo_decode;
pub mod ui_conf;
