//! Wiederverwendbare Bedienelemente: Regler, Auswahlfeld, Segmentwahl, Wertfeld, Pegelanzeige.
//!
//! Jedes Element trennt reine, testbare Logik (Umrechnungen, Zustände, Text) vom Zeichnen mit
//! gpui. Farben kommen aus [`crate::theme::Theme`], Maße aus [`crate::design`].

pub mod caret;
pub mod checkbox;
pub mod dropdown;
pub mod floating;
pub mod knob;
pub mod mini_meter;
pub mod segmented;
pub mod slider;
pub mod text_field;
pub mod track_label;
pub mod value_field;

use gpui::Hsla;

use crate::theme::Theme;

/// Fläche von Feldern auf einem Popup: das Panel, um 3 Prozent zur Textfarbe verschoben.
///
/// Im Entwurf liegen Auswahlfeld, Segmentwahl und Wertfelder (`1c2226` bis `20262b`) leicht
/// über der Panelfläche `181d22`. Das ist kein eigenes Theme Token, sondern abgeleitet, damit
/// es im hellen Theme mitgeht.
pub fn field_bg(theme: &Theme) -> Hsla {
    Hsla::from(theme.panel.mix(theme.text, 3))
}
