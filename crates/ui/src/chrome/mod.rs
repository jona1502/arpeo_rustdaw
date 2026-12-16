//! Kopf der Oberfläche nach dem Entwurf: Titelleiste und Transportleiste.
//!
//! Die Logik (Zeitformat, Menüeinträge, Audio Anzeige) steht ohne gpui in eigenen Modulen
//! und ist testbar, die Ansichten folgen in `titlebar` und `transport_bar`.

pub mod audio_info;
pub mod dropdown;
pub mod frame;
pub mod menu;
pub mod parts;
pub mod popup;
pub mod popup_view;
pub mod state;
pub mod time_display;
pub mod titlebar;
pub mod transport_bar;
pub mod volume;
pub mod volume_slider;

pub use audio_info::AudioInfo;
pub use state::ChromeState;
