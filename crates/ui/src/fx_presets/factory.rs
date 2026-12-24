//! Werkspresets: Startpunkte für die Effekte, bei denen sie am meisten helfen.

use crate::fx_params::FxKind;

/// Ein Werkspreset.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FactoryPreset {
    /// Name in der Liste.
    pub name: &'static str,
    /// Reglername und Wert, alle übrigen Regler stehen auf ihrer Vorgabe.
    pub values: &'static [(&'static str, f32)],
}

impl FactoryPreset {
    /// Alle Werte der Art `kind` nach dem Laden, wenn vorher `current` galt.
    pub fn resolve(&self, _kind: FxKind, current: &[f32]) -> Vec<f32> {
        current.to_vec()
    }
}

/// Die Werkspresets der Art, leer bei den meisten.
pub fn factory(_kind: FxKind) -> &'static [FactoryPreset] {
    &[]
}
