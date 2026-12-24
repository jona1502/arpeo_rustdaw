//! Abschnitte der Arranger Spur bearbeiten (ADR 0039, Schritt 2), ohne gpui: Ziel eines Zugs,
//! Vorschau, neue Abschnitte aus Schleife oder Auswahl, die Einträge der Kontextmenüs und der
//! Edit, der den Inhalt eines Abschnitts verschiebt, kopiert oder löscht.
//!
//! **Ziehen.** Der Abschnitt wandert mit seinem Inhalt. Ohne Taste gilt [`MoveMode::Insert`]
//! (nichts geht verloren, alles rückt), mit Umschalt [`MoveMode::Overwrite`] (der Inhalt am Ziel
//! wird ersetzt). Alt oder Strg kopiert. Ziele sind Taktanfänge. Im Modus Insert gilt über
//! einem anderen Abschnitt dessen Anfang oder Ende, je nach Hälfte unter dem Zeiger, damit kein
//! Abschnitt zerschnitten wird.

use std::collections::BTreeSet;

use rustdaw_model::{
    AssetId, ClipContent, ClipId, MoveMode, Project, Rgb, Section, SectionId, SectionMove, Tick,
    Timeline,
};

use super::arrange::{
    ArrangeRequest, SECTION_COLOR, bar_floor, nearest_bar, next_section_name, plan_section,
};
use crate::history::{Commands, Edit};
use crate::history_size;
use crate::theme::{Color, Theme};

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

    fn apply_project(&self, project: &mut Project) {
        self.change.apply(project);
    }

    fn revert_project(&self, project: &mut Project) {
        self.change.revert(project);
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        for timeline in [&self.change.before, &self.change.after] {
            timeline_assets(timeline, out);
        }
    }

    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
            + self.label.len()
            + history_size::timeline_heap(&self.change.before)
            + history_size::timeline_heap(&self.change.after)
    }

    fn label(&self) -> String {
        self.label.clone()
    }
}

/// Die Audio Dateien der Clips und Takes eines Stands.
fn timeline_assets(timeline: &Timeline, out: &mut BTreeSet<AssetId>) {
    for track in &timeline.tracks {
        for clip in &track.clips {
            if let ClipContent::Audio { asset, .. } = clip.content {
                out.insert(asset);
            }
        }
        for group in &track.take_groups {
            out.extend(group.takes.iter().map(|take| take.asset));
        }
    }
}

/// Farbe eines Blocks in der Arranger Spur: ohne eigene Farbe die des Themas, sonst die
/// Farbe des Abschnitts in sie gemischt, damit die Schrift lesbar bleibt.
pub fn section_fill(theme: &Theme, color: Rgb) -> Color {
    if color == SECTION_COLOR {
        return theme.section_bg;
    }
    let own = Color {
        r: color.0,
        g: color.1,
        b: color.2,
    };
    theme.section_bg.mix(own, 55)
}

/// Modus eines Zugs: mit Umschalt überschreiben, sonst einfügen.
pub fn move_mode(shift: bool) -> MoveMode {
    if shift {
        MoveMode::Overwrite
    } else {
        MoveMode::Insert
    }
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
    let section = project.sections.iter().find(|s| s.id == id)?;
    let want = nearest_bar(project, pointer.saturating_sub(grab));
    // Ein Klick ohne Bewegung darf auch mit gedrückter Taste nichts kopieren.
    if want == section.start {
        return None;
    }
    let to = match mode {
        MoveMode::Overwrite => want,
        MoveMode::Insert => insert_target(project, section, pointer, want),
    };
    // Im Modus Insert liegt jedes Ziel im Abschnitt selbst auf der Stelle, die er schon hat.
    let noop = !copy
        && match mode {
            MoveMode::Overwrite => to == section.start,
            MoveMode::Insert => section.start <= to && to <= section.end(),
        };
    (!noop).then_some(to)
}

/// Ziel im Modus Insert: ein Ziel, das keinen Abschnitt zerschneidet.
fn insert_target(project: &Project, dragged: &Section, pointer: Tick, want: Tick) -> Tick {
    let others = || project.sections.iter().filter(|s| s.id != dragged.id);
    if let Some(over) = others().find(|s| s.start <= pointer && pointer < s.end()) {
        let first_half = pointer.saturating_sub(over.start).0 < over.length.0 / 2;
        return if first_half { over.start } else { over.end() };
    }
    let inside = |s: &&Section| s.start < want && want < s.end();
    match project.sections.iter().find(inside) {
        // `want` liegt hinter dem Anfang des gezogenen: dahinter.
        Some(s) if s.id == dragged.id => s.end(),
        Some(s) if want.saturating_sub(s.start) < s.end().saturating_sub(want) => s.start,
        Some(s) => s.end(),
        None => want,
    }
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
    let to = drop_target(project, id, copy, mode, pointer, grab)?;
    Some(if copy {
        ArrangeRequest::DuplicateSection { id, to, mode }
    } else {
        ArrangeRequest::MoveSection { id, to, mode }
    })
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
    let mut sketch = Project::new("");
    sketch.sections.clone_from(&project.sections);
    // Kennungen der Kopie dürfen nicht mit vorhandenen zusammenfallen.
    for _ in 0..=project.sections.iter().map(|s| s.id.0).max().unwrap_or(0) {
        sketch.next_section_id();
    }
    if copy {
        sketch.duplicate_section(id, to, mode);
    } else {
        sketch.move_section(id, to, mode);
    }
    sketch.sections
}

/// Beginn und Länge eines neuen Abschnitts über `range`, auf ganze Takte erweitert. `None`,
/// wenn der Bereich leer ist oder einen Abschnitt überschneidet.
pub fn section_from_range(project: &Project, range: (Tick, Tick)) -> Option<(Tick, Tick)> {
    let (from, to) = range;
    if to <= from {
        return None;
    }
    let start = bar_floor(project, from);
    let last = bar_floor(project, to);
    let end = if last == to {
        to
    } else {
        let map = &project.tempo_map;
        map.bar_start_tick(map.tick_to_barbeat(to).bar.saturating_add(1))
    };
    if project
        .sections
        .iter()
        .any(|s| s.start < end && start < s.end())
    {
        return None;
    }
    Some((start, end.saturating_sub(start)))
}

/// Der Bereich vom ersten Anfang bis zum letzten Ende der Clips `ids`, `None` ohne Clips.
pub fn selection_range(project: &Project, ids: &[ClipId]) -> Option<(Tick, Tick)> {
    project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter(|c| ids.contains(&c.id))
        .map(|c| (c.start, c.end()))
        .reduce(|a, b| (a.0.min(b.0), a.1.max(b.1)))
}

/// Neue Farbe für den Abschnitt `id`, `None` wenn er sie schon hat.
pub fn recolor_request(project: &Project, id: SectionId, color: Rgb) -> Option<ArrangeRequest> {
    let old = project.sections.iter().find(|s| s.id == id)?;
    if old.color == color {
        return None;
    }
    let mut new = old.clone();
    new.color = color;
    Some(ArrangeRequest::SetSection {
        old: old.clone(),
        new,
    })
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
    pub fn request(self, project: &Project, id: SectionId) -> Option<ArrangeRequest> {
        let section = project.sections.iter().find(|s| s.id == id)?;
        match self {
            Self::Rename => None,
            Self::Duplicate => Some(ArrangeRequest::DuplicateSection {
                id,
                to: section.end(),
                mode: MoveMode::Insert,
            }),
            Self::Delete => Some(ArrangeRequest::DeleteContent {
                id,
                close_gap: false,
            }),
            Self::DeleteCloseGap => Some(ArrangeRequest::DeleteContent {
                id,
                close_gap: true,
            }),
            Self::RemoveMarker => Some(ArrangeRequest::DeleteSection(section.clone())),
        }
    }
}

/// Die Einträge des Kontextmenüs auf freier Fläche der Arranger Spur bei `at`: nur was geht.
pub fn lane_menu(
    project: &Project,
    at: Tick,
    loop_range: Option<(Tick, Tick)>,
    selected: &[ClipId],
) -> Vec<(&'static str, ArrangeRequest)> {
    let name = next_section_name(&project.sections);
    let add = |(start, length): (Tick, Tick)| ArrangeRequest::AddSection {
        start,
        length,
        name: name.to_string(),
    };
    [
        ("Abschnitt anlegen", plan_section(project, at)),
        (
            "Abschnitt aus Schleife",
            loop_range.and_then(|r| section_from_range(project, r)),
        ),
        (
            "Abschnitt aus Auswahl",
            selection_range(project, selected).and_then(|r| section_from_range(project, r)),
        ),
    ]
    .into_iter()
    .filter_map(|(label, span)| span.map(|s| (label, add(s))))
    .collect()
}

#[cfg(test)]
mod tests;
