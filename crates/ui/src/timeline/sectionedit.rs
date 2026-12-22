//! Abschnitte der Arranger Spur bearbeiten (ADR 0039, Schritt 2), ohne gpui: Ziel eines Zugs,
//! Vorschau, neue Abschnitte aus Schleife oder Auswahl, die Einträge der Kontextmenüs und der
//! Edit, der den Inhalt eines Abschnitts verschiebt, kopiert oder löscht.
//!
//! **Ziehen.** Der Abschnitt wandert mit seinem Inhalt. Ohne Taste gilt [`MoveMode::Insert`]
//! (nichts geht verloren, alles rückt), mit Umschalt [`MoveMode::Overwrite`] (der Inhalt am Ziel
//! wird ersetzt). Alt oder Strg kopiert. Ziele sind Taktanfänge. Im Modus Insert gilt über
//! einem anderen Abschnitt dessen Anfang oder Ende, je nach Hälfte unter dem Zeiger, damit kein
//! Abschnitt zerschnitten wird.

use rustdaw_model::{ClipId, MoveMode, Project, Rgb, Section, SectionId, SectionMove, Tick};

use super::arrange::ArrangeRequest;
use crate::history::{Commands, Edit};

/// Eine Bearbeitung des Inhalts von Abschnitten als ein Undo Schritt.
#[derive(Clone, Debug, PartialEq)]
pub struct SectionEdit {
    change: SectionMove,
    label: String,
}

impl SectionEdit {
    /// Edit zu einer Änderung, die das Modell geliefert hat.
    pub fn new(change: SectionMove, label: impl Into<String>) -> Self {
        Self {
            change,
            label: label.into(),
        }
    }
}

impl Edit for SectionEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// Modus eines Zugs: mit Umschalt überschreiben, sonst einfügen.
pub fn move_mode(shift: bool) -> MoveMode {
    MoveMode::Insert
}

/// Ziel eines Zugs am Abschnitt `id`: der Zeiger steht bei `pointer`, `grab` ist sein Abstand
/// zum Abschnittsanfang beim Anfassen. Die Stelle gilt vor der Bearbeitung. `None`, wenn nichts
/// zu tun ist.
pub fn drop_target(
    project: &Project,
    id: SectionId,
    copy: bool,
    mode: MoveMode,
    pointer: Tick,
    grab: Tick,
) -> Option<Tick> {
    None
}

/// Die Absicht hinter einem losgelassenen Zug, `None` wenn nichts zu tun ist.
pub fn drag_request(
    project: &Project,
    id: SectionId,
    copy: bool,
    mode: MoveMode,
    pointer: Tick,
    grab: Tick,
) -> Option<ArrangeRequest> {
    None
}

/// Die Abschnitte, wie sie nach dem Zug liegen. Rechnet nur mit den Abschnitten, damit die
/// Vorschau nicht bei jeder Mausbewegung das ganze Projekt kopiert.
pub fn preview_sections(
    project: &Project,
    id: SectionId,
    copy: bool,
    mode: MoveMode,
    to: Tick,
) -> Vec<Section> {
    Vec::new()
}

/// Beginn und Länge eines neuen Abschnitts über `range`, auf ganze Takte erweitert. `None`,
/// wenn der Bereich leer ist oder einen Abschnitt überschneidet.
pub fn section_from_range(project: &Project, range: (Tick, Tick)) -> Option<(Tick, Tick)> {
    None
}

/// Der Bereich vom ersten Anfang bis zum letzten Ende der Clips `ids`, `None` ohne Clips.
pub fn selection_range(project: &Project, ids: &[ClipId]) -> Option<(Tick, Tick)> {
    None
}

/// Neue Farbe für den Abschnitt `id`, `None` wenn er sie schon hat.
pub fn recolor_request(project: &Project, id: SectionId, color: Rgb) -> Option<ArrangeRequest> {
    None
}

/// Ein Eintrag im Kontextmenü eines Abschnitts, ohne Farbzeile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionMenuItem {
    /// Name ändern, die Ansicht öffnet die Eingabe.
    Rename,
    /// Samt Inhalt direkt dahinter einfügen.
    Duplicate,
    /// Samt Inhalt löschen, die Stelle bleibt leer.
    Delete,
    /// Samt Inhalt löschen, alles dahinter rückt auf.
    DeleteCloseGap,
    /// Nur den Abschnitt entfernen, der Inhalt bleibt.
    RemoveMarker,
}

/// Die Einträge in Menü Reihenfolge.
pub const SECTION_MENU: [SectionMenuItem; 5] = [
    SectionMenuItem::Rename,
    SectionMenuItem::Duplicate,
    SectionMenuItem::Delete,
    SectionMenuItem::DeleteCloseGap,
    SectionMenuItem::RemoveMarker,
];

impl SectionMenuItem {
    /// Beschriftung.
    pub fn label(self) -> &'static str {
        match self {
            Self::Rename => "Umbenennen",
            Self::Duplicate => "Duplizieren",
            Self::Delete => "Löschen",
            Self::DeleteCloseGap => "Löschen, Lücke schließen",
            Self::RemoveMarker => "Nur Abschnitt entfernen",
        }
    }

    /// Die Absicht zum Eintrag, `None` bei [`SectionMenuItem::Rename`] und unbekannter Kennung.
    pub fn request(self, _project: &Project, _id: SectionId) -> Option<ArrangeRequest> {
        None
    }
}

/// Die Einträge des Kontextmenüs auf freier Fläche der Arranger Spur bei `at`: nur was geht.
pub fn lane_menu(
    project: &Project,
    at: Tick,
    loop_range: Option<(Tick, Tick)>,
    selected: &[ClipId],
) -> Vec<(&'static str, ArrangeRequest)> {
    Vec::new()
}

#[cfg(test)]
mod tests;
