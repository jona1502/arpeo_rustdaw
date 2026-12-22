//! Den Song exportieren (ADR 0054): rendert offline in einer eigenen Engine, was die laufende
//! Engine spielt, und schreibt die Dateien.
//!
//! [`render`] rechnet, [`files`] benennt und schreibt. Beides kommt ohne `ui` aus und wird auch
//! ohne das Feature `gui` getestet.

pub mod files;
#[cfg(feature = "gui")]
mod port;
pub mod render;

#[cfg(feature = "gui")]
pub use port::FileExporter;
