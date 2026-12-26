//! Bausteine der Beat Seite ohne gpui: Maße, Gruppen der Step Pads und der Zustand des
//! unteren Editors.
//!
//! Oben zeigt die Beat Seite die Zeitleiste des Songs. Der Editor darunter zeigt, was das Modell
//! heute kennt: die Zeilen des Step Grids (eine Schleife mit 16 Steps aus der Engine) und die
//! Piano Roll des gewählten MIDI Clips. Was der Entwurf darüber hinaus zeigt (Pattern Pool,
//! Swing, Sample Wahl und so weiter), steht als [`editor::Placeholder`] gedämpft in der
//! Oberfläche, bis ADR 0016 entschieden ist.

pub mod editor;
pub mod layout;
pub mod pads;
