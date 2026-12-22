//! Den Song exportieren (ADR 0054): rendert offline in einer eigenen Engine, was die laufende
//! Engine spielt, und schreibt die Dateien.
//!
//! [`render`] rechnet, [`files`] benennt und schreibt. Beides kommt ohne `ui` aus und wird auch
//! ohne das Feature `gui` getestet.

pub mod files;
pub mod render;
