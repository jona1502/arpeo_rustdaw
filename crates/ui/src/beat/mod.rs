//! Bausteine der Beat Seite ohne gpui: Aufteilung der Fläche, Gruppen der Step Pads, Vorschau
//! in den Pattern Blöcken und der Zustand des unteren Editors.
//!
//! Die Beat Seite zeigt, was das Modell heute kennt: die Zeilen des Step Grids (eine Schleife
//! mit 16 Steps aus der Engine) und die Piano Roll des gewählten MIDI Clips. Was der Entwurf
//! darüber hinaus zeigt (Pattern Pool, Swing, Sample Wahl und so weiter), steht als
//! [`editor::Placeholder`] gedämpft in der Oberfläche, bis ADR 0016 entschieden ist.

pub mod editor;
pub mod layout;
pub mod pads;
pub mod preview;
