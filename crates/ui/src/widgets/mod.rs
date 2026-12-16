//! Wiederverwendbare Bedienelemente: Regler, Auswahlfeld, Segmentwahl, Wertfeld, Pegelanzeige.
//!
//! Jedes Element trennt reine, testbare Logik (Umrechnungen, Zustände, Text) vom Zeichnen mit
//! gpui. Farben kommen aus [`crate::theme::Theme`], Maße aus [`crate::design`].

pub mod dropdown;
pub mod mini_meter;
pub mod segmented;
pub mod slider;
pub mod value_field;
