//! Den Song exportieren (ADR 0054): rendert offline in einer eigenen Engine, was die laufende
//! Engine spielt, und schreibt die Dateien.
//!
//! [`render`] rechnet, [`files`] benennt und schreibt, [`mp3`] lässt ein Programm packen. Das kommt ohne `ui` aus und wird auch
//! ohne das Feature `gui` getestet.

pub mod files;
pub mod mp3;
#[cfg(feature = "gui")]
mod port;
pub mod render;

#[cfg(feature = "gui")]
pub use port::FileExporter;
