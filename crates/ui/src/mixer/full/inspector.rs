//! Platz für den Kanal Inspektor rechts im Vollbild Mixer (Entwurf: "Lead Vocal" mit Input,
//! Output, Insert Stack, Sends und EQ Kurve).
//!
//! Der Inspektor selbst kommt in einer eigenen Aufgabe. Hier steht nur die Schnittstelle:
//! [`view`] wird bei jedem Bild des Mixers aufgerufen. Liefert sie `None`, gehört die ganze
//! Breite den Kanalzügen. Liefert sie ein Element, zeichnet der Mixer es rechts neben dem
//! Master in einer Spalte der festen Breite [`INSPECTOR_W`] mit Rand links.
//!
//! Was der Inspektor lesen kann, gibt [`FullMixerView`] öffentlich her: `project()`,
//! `selected()` (die gewählte Spur, dieselbe wie in der Spurliste), `selected_track()`,
//! `theme()` und `meters()`. Ändern geht nur über [`FullMixerView::emit_mixer`] mit einem
//! [`crate::mixer::view::MixerEvent`]: die Shell macht daraus denselben Edit wie im unteren
//! Mixer (Lautstärke, Pan, Flags, Inserts samt Bypass, Sends), mit Undo. Eigener Zustand des
//! Inspektors (offener Reiter, Scrollstand) gehört in [`InspectorState`], die Ansicht hält
//! ihn im Feld `inspector`.
//!
//! Für Insert Stack und Sends gibt es fertige Bausteine in [`crate::song::slot_widgets`]
//! (Zeilen mit allen zehn Plätzen, Chips, "+"): der Mixer setzt dafür
//! [`crate::song::slot_widgets::SlotHost`] um und meldet die Klicks als `MixerEvent`.

use gpui::{AnyElement, Context};

use crate::mixer::full::view::FullMixerView;

/// Breite der Inspektor Spalte, wie im Entwurf.
pub const INSPECTOR_W: f32 = 370.0;

/// Zustand des Inspektors, den der Mixer über Bilder hinweg hält. Noch leer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct InspectorState {}

/// Der Inspektor für den Mixer `mixer`, `None` solange es keinen gibt.
///
/// TODO: Inspektor für die gewählte Spur (eigene Aufgabe, siehe Modulbeschreibung).
pub fn view(_mixer: &FullMixerView, _cx: &mut Context<FullMixerView>) -> Option<AnyElement> {
    None
}
