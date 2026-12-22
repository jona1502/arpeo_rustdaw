//! Reine Logik für die Sektionen der Zeitleiste, ohne gpui.
//!
//! Die Ansicht übersetzt Mausereignisse in die Funktionen hier und meldet das Ergebnis als
//! [`ArrangeRequest`]. Der Besitzer des Projekts macht daraus mit [`ArrangeRequest::into_edit`]
//! einen Edit (die Kennung einer neuen Sektion vergibt er dabei), wendet ihn an und zeichnet
//! ihn in die gemeinsame Historie auf. Sektionen liegen immer auf ganzen Takten.
//!
//! Alle Funktionen sind panikfrei, Rechnungen sättigen.

use rustdaw_model::{MoveMode, Project, Rgb, Section, SectionId, Tick};

use super::sectionedit::SectionEdit;
use super::viewport::{Snap, Viewport};
use crate::design::{HEADER_H, SECTION_TOP, SECTION_TRI_W, SECTION_TRI_X};
use crate::history::{Commands, Edit};

/// Die Namen neuer Sektionen der Reihe nach, danach von vorn. Sie folgen dem üblichen Aufbau
/// eines Songs und decken die Beispiele im Entwurf ab.
pub const SECTION_NAMES: [&str; 5] = ["Intro", "Verse", "Chorus", "Bridge", "Outro"];
/// Länge einer neuen Sektion in Takten, wenn kein Nachbar früher beginnt.
pub const DEFAULT_SECTION_BARS: u32 = 4;
/// Breite der Randzonen einer Sektion, in denen Ziehen die Länge ändert.
pub const EDGE_PX: f32 = 6.0;
/// Farbe neuer Sektionen. Die Leiste zeichnet mit der Themefarbe, das Feld ist nur Datum.
pub const SECTION_COLOR: Rgb = Rgb(0x6b, 0x72, 0x80);

/// Beschriftung der Sektionsleiste in der Spurliste links daneben.
pub const SECTION_LANE_LABEL: &str = "Abschnitte";

/// Hinweis zur Sektionsleiste, als Tooltip der Beschriftung in der Spurliste. In der Leiste selbst
/// steht kein Text.
pub const SECTION_HINT: &str = "Doppelklick in der Zeile legt einen Abschnitt an";

/// Name für eine neue Sektion: der Reihe nach [`SECTION_NAMES`] nach der Zahl der vorhandenen
/// Sektionen, danach von vorn.
pub fn next_section_name(sections: &[Section]) -> &'static str {
    SECTION_NAMES[sections.len() % SECTION_NAMES.len()]
}

/// Beginn des Takts, in dem `tick` liegt.
pub fn bar_floor(project: &Project, tick: Tick) -> Tick {
    let map = &project.tempo_map;
    map.bar_start_tick(map.tick_to_barbeat(tick).bar)
}

/// Nächster Taktanfang, in der Mitte nach oben.
pub fn nearest_bar(project: &Project, tick: Tick) -> Tick {
    let map = &project.tempo_map;
    let bar = map.tick_to_barbeat(tick).bar;
    let lo = map.bar_start_tick(bar);
    let hi = map.bar_start_tick(bar.saturating_add(1));
    if tick.0.saturating_sub(lo.0) >= hi.0.saturating_sub(tick.0) {
        hi
    } else {
        lo
    }
}

/// Beginn des Takts nach dem, in dem `tick` liegt.
fn next_bar(project: &Project, tick: Tick) -> Tick {
    let map = &project.tempo_map;
    map.bar_start_tick(map.tick_to_barbeat(tick).bar.saturating_add(1))
}

/// Beginn und Länge einer neuen Sektion für einen Doppelklick bei `at`: ab dem Takt des Klicks,
/// [`DEFAULT_SECTION_BARS`] Takte lang oder bis zur nächsten Sektion. `None`, wenn der Klick in
/// einer Sektion liegt oder kein Platz bleibt.
pub fn plan_section(project: &Project, at: Tick) -> Option<(Tick, Tick)> {
    let start = bar_floor(project, at);
    let map = &project.tempo_map;
    if project
        .sections
        .iter()
        .any(|s| (s.start <= at && at < s.end()) || (s.start <= start && start < s.end()))
    {
        return None;
    }
    let bar = map.tick_to_barbeat(start).bar;
    let mut end = map.bar_start_tick(bar.saturating_add(DEFAULT_SECTION_BARS));
    if let Some(next) = project
        .sections
        .iter()
        .map(|s| s.start)
        .filter(|s| *s > start)
        .min()
    {
        end = end.min(next);
    }
    let length = end.saturating_sub(start);
    (length > Tick::ZERO).then_some((start, length))
}

/// Wie eine Sektion gezogen wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionDrag {
    /// Ganze Sektion verschieben.
    Move,
    /// Linken Rand ziehen, das Ende bleibt.
    ResizeLeft,
    /// Rechten Rand ziehen, der Anfang bleibt.
    ResizeRight,
}

/// Neuer Beginn und neue Länge der Sektion `id`, wenn der Zeiger bei `pointer` steht. `grab` ist
/// der Abstand des Zeigers zum Sektionsanfang beim Anfassen (nur für [`SectionDrag::Move`]).
/// Alles rastet auf Taktgrenzen (ohne Alt), die Sektion schlägt an den Nachbarn an und ist mindestens
/// einen Takt (frei: einen Tick) lang. `None` bei unbekannter Kennung.
///
/// `snap` ist das Raster des Zugs: [`Snap::Bar`] rastet auf Takte, [`Snap::Off`] (Alt gedrückt,
/// siehe `drag_snap`) macht den Zug Tick genau mit einem Tick als Mindestlänge.
pub fn drag_section(
    project: &Project,
    id: SectionId,
    kind: SectionDrag,
    pointer: Tick,
    grab: Tick,
    snap: Snap,
) -> Option<(Tick, Tick)> {
    // Frei (Alt): der Zeigerstand gilt Tick genau, sonst der nächste Taktanfang.
    let free = snap == Snap::Off;
    let round = |tick: Tick| {
        if free {
            tick
        } else {
            nearest_bar(project, tick)
        }
    };
    let orig = project.sections.iter().find(|s| s.id == id)?;
    let others = || project.sections.iter().filter(move |s| s.id != id);
    // Ende des Vorgängers und Anfang des Nachfolgers, die Grenzen der Bewegung.
    let lower = others()
        .filter(|s| s.end() <= orig.start)
        .map(Section::end)
        .max()
        .unwrap_or(Tick::ZERO);
    let upper = others()
        .filter(|s| s.start >= orig.end())
        .map(|s| s.start)
        .min();
    let clamp = |v: Tick, lo: Tick, hi: Tick| Tick(v.0.max(lo.0).min(hi.0.max(lo.0)));
    match kind {
        SectionDrag::Move => {
            let want = round(pointer.saturating_sub(grab));
            let hi = upper.map_or(Tick(u64::MAX), |u| u.saturating_sub(orig.length));
            Some((clamp(want, lower, hi), orig.length))
        }
        SectionDrag::ResizeRight => {
            let want = round(pointer);
            let shortest = if free {
                orig.start.saturating_add(Tick(1))
            } else {
                next_bar(project, orig.start)
            };
            let end = clamp(want, shortest, upper.unwrap_or(Tick(u64::MAX)));
            Some((orig.start, end.saturating_sub(orig.start)))
        }
        SectionDrag::ResizeLeft => {
            let want = round(pointer);
            let latest = if free {
                orig.end().saturating_sub(Tick(1))
            } else {
                bar_floor(project, orig.end().saturating_sub(Tick(1)))
            };
            let start = clamp(want, lower, latest);
            Some((start, orig.end().saturating_sub(start)))
        }
    }
}

/// Was die Ansicht dem Besitzer des Projekts meldet. Es ist die Absicht des Nutzers, ein Edit
/// entsteht erst beim Besitzer ([`ArrangeRequest::into_edit`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ArrangeRequest {
    /// Neue Sektion, die Kennung vergibt der Besitzer.
    AddSection {
        /// Beginn.
        start: Tick,
        /// Länge.
        length: Tick,
        /// Name.
        name: String,
    },
    /// Sektion ändern (umbenennen, verschieben, Länge).
    SetSection {
        /// Zustand vorher.
        old: Section,
        /// Zustand nachher.
        new: Section,
    },
    /// Nur den Abschnitt entfernen, der Inhalt bleibt.
    DeleteSection(Section),
    /// Abschnitt samt Inhalt nach `to` verschieben.
    MoveSection {
        /// Der Abschnitt.
        id: SectionId,
        /// Ziel, Stelle vor der Bearbeitung.
        to: Tick,
        /// Einfügen oder überschreiben.
        mode: MoveMode,
    },
    /// Abschnitt samt Inhalt nach `to` kopieren.
    DuplicateSection {
        /// Der Abschnitt.
        id: SectionId,
        /// Ziel, Stelle vor der Bearbeitung.
        to: Tick,
        /// Einfügen oder überschreiben.
        mode: MoveMode,
    },
    /// Abschnitt samt Inhalt löschen.
    DeleteContent {
        /// Der Abschnitt.
        id: SectionId,
        /// Ob alles dahinter aufrückt.
        close_gap: bool,
    },
}

impl ArrangeRequest {
    /// Macht aus der Absicht einen Edit. Eine neue Sektion bekommt hier ihre Kennung aus dem
    /// Projekt, sie wird nach einem Undo nicht wiederverwendet. Änderungen am Inhalt führt das
    /// Modell dabei gleich aus, [`Edit::apply_project`] danach ändert nichts mehr. `None`,
    /// wenn sich nichts ändern würde.
    pub fn into_edit(self, project: &mut Project) -> Option<ArrangeEdit> {
        Some(match self {
            Self::AddSection {
                start,
                length,
                name,
            } => ArrangeEdit::AddSection(AddSectionEdit {
                section: Section {
                    id: project.next_section_id(),
                    name,
                    start,
                    length,
                    color: SECTION_COLOR,
                },
            }),
            Self::SetSection { old, new } => ArrangeEdit::SetSection(SetSectionEdit { old, new }),
            Self::DeleteSection(section) => {
                ArrangeEdit::DeleteSection(DeleteSectionEdit { section })
            }
            Self::MoveSection { .. }
            | Self::DuplicateSection { .. }
            | Self::DeleteContent { .. } => return None,
        })
    }
}

/// Einer der Edits, als ein klonbarer Typ für Ereignisse an die Shell.
#[derive(Clone, Debug, PartialEq)]
pub enum ArrangeEdit {
    /// Sektion anlegen.
    AddSection(AddSectionEdit),
    /// Sektion ändern.
    SetSection(SetSectionEdit),
    /// Sektion löschen.
    DeleteSection(DeleteSectionEdit),
    /// Inhalt verschieben, kopieren oder löschen.
    Section(Box<SectionEdit>),
}

impl ArrangeEdit {
    /// Der Edit hinter der Hülle.
    fn inner(&self) -> &dyn Edit {
        match self {
            Self::AddSection(e) => e,
            Self::SetSection(e) => e,
            Self::DeleteSection(e) => e,
            Self::Section(e) => e.as_ref(),
        }
    }
}

impl Edit for ArrangeEdit {
    fn apply(&self, out: &mut Commands) {
        self.inner().apply(out);
    }

    fn revert(&self, out: &mut Commands) {
        self.inner().revert(out);
    }

    fn apply_project(&self, project: &mut Project) {
        self.inner().apply_project(project);
    }

    fn revert_project(&self, project: &mut Project) {
        self.inner().revert_project(project);
    }

    fn assets(&self, out: &mut std::collections::BTreeSet<rustdaw_model::AssetId>) {
        self.inner().assets(out);
    }

    fn approx_bytes(&self) -> usize {
        self.inner().approx_bytes()
    }

    fn label(&self) -> String {
        self.inner().label()
    }
}

/// Löschen der Sektion `id`, `None` bei unbekannter Kennung.
pub fn delete_section_request(project: &Project, id: SectionId) -> Option<ArrangeRequest> {
    let section = project.sections.iter().find(|s| s.id == id)?;
    Some(ArrangeRequest::DeleteSection(section.clone()))
}

/// Ergebnis eines Ziehens an einer Sektion beim Loslassen, `None` wenn sich nichts ändert.
pub fn finish_section_drag(
    project: &Project,
    id: SectionId,
    kind: SectionDrag,
    pointer: Tick,
    grab: Tick,
    snap: Snap,
) -> Option<ArrangeRequest> {
    let (start, length) = drag_section(project, id, kind, pointer, grab, snap)?;
    let old = project.sections.iter().find(|s| s.id == id)?;
    if old.start == start && old.length == length {
        return None;
    }
    let mut new = old.clone();
    new.start = start;
    new.length = length;
    Some(ArrangeRequest::SetSection {
        old: old.clone(),
        new,
    })
}

/// Was die Texteingabe gerade bearbeitet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditTarget {
    /// Name einer Sektion.
    Section(SectionId),
}

/// Anfangstext der Eingabe: der bisherige Name.
pub fn initial_text(project: &Project, target: EditTarget) -> String {
    match target {
        EditTarget::Section(id) => project
            .sections
            .iter()
            .find(|s| s.id == id)
            .map(|s| s.name.clone()),
    }
    .unwrap_or_default()
}

/// Wendet den eingegebenen Namen an. Leerer oder unveränderter Name und fehlendes
/// Ziel: `None`.
pub fn commit_name(project: &Project, target: EditTarget, text: &str) -> Option<ArrangeRequest> {
    let name = text.trim();
    match target {
        EditTarget::Section(id) => {
            let old = project.sections.iter().find(|s| s.id == id)?;
            if name.is_empty() || name == old.name {
                return None;
            }
            let mut new = old.clone();
            new.name = name.to_string();
            Some(ArrangeRequest::SetSection {
                old: old.clone(),
                new,
            })
        }
    }
}

/// Einzeiliges Textfeld, nimmt Zeichen an wie die Befehlspalette: Steuerzeichen fallen weg,
/// die Rücktaste löscht das letzte Zeichen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextField {
    text: String,
}

impl TextField {
    /// Feld mit Anfangstext.
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }

    /// Der Text.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Hängt Text an, Steuerzeichen werden ignoriert.
    pub fn push_text(&mut self, text: &str) {
        self.text.extend(text.chars().filter(|c| !c.is_control()));
    }

    /// Löscht das letzte Zeichen, bei leerem Feld passiert nichts.
    pub fn backspace(&mut self) {
        self.text.pop();
    }
}

/// Trefferzone in einem Sektionsblock.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SectionZone {
    /// Linker Rand, zieht die Länge.
    Left,
    /// Rechter Rand, zieht die Länge.
    Right,
    /// Das Dreieck vor dem Namen, ein Klick springt zum Sektionsanfang.
    Triangle,
    /// Der Rest, zieht die ganze Sektion.
    Body,
}

/// Was in der Sektionsleiste unter dem Zeiger liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderHit {
    /// Ein Sektionsblock.
    Section {
        /// Die Sektion.
        id: SectionId,
        /// Die Zone darin.
        zone: SectionZone,
    },
    /// Freie Stelle in der Sektionsleiste.
    SectionEmpty,
    /// Nichts, etwa im Lineal.
    None,
}

/// Findet, was bei `(x, y)` (lokal zur Zeitleiste) in der Sektionsleiste liegt.
pub fn header_hit(project: &Project, viewport: &Viewport, x: f32, y: f32) -> HeaderHit {
    if !(x.is_finite() && y.is_finite()) {
        return HeaderHit::None;
    }
    if (SECTION_TOP..HEADER_H).contains(&y) {
        return section_hit(project, viewport, x, y);
    }
    HeaderHit::None
}

/// Der Block unter dem Zeiger in der Sektionsleiste.
fn section_hit(project: &Project, viewport: &Viewport, x: f32, y: f32) -> HeaderHit {
    for (section, rect) in super::geometry::visible_sections(&project.sections, viewport) {
        if !rect.contains(x, y) {
            continue;
        }
        let edge = EDGE_PX.min(rect.w / 3.0);
        let zone = if x < rect.x + edge {
            SectionZone::Left
        } else if x >= rect.right() - edge {
            SectionZone::Right
        } else if (rect.x + SECTION_TRI_X - 2.0..rect.x + SECTION_TRI_X + SECTION_TRI_W + 2.0)
            .contains(&x)
        {
            SectionZone::Triangle
        } else {
            SectionZone::Body
        };
        return HeaderHit::Section {
            id: section.id,
            zone,
        };
    }
    HeaderHit::SectionEmpty
}

/// Sektionen, wie sie während des Ziehens aussehen sollen. Die Zeichnung nimmt sie statt der
/// Liste des Projekts, das Projekt selbst ändert sich erst mit dem Edit.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ArrangePreview {
    /// Die Sektionen mit dem gezogenen an der neuen Stelle.
    pub sections: Vec<Section>,
}

impl ArrangePreview {
    /// Vorschau mit der Sektion `id` an Beginn und Länge `to`.
    pub fn section(project: &Project, id: SectionId, to: (Tick, Tick)) -> Self {
        let mut sections = project.sections.clone();
        if let Some(s) = sections.iter_mut().find(|s| s.id == id) {
            s.start = to.0;
            s.length = to.1;
        }
        Self { sections }
    }
}

/// Fügt `section` nach Beginn sortiert ein.
fn insert_section(sections: &mut Vec<Section>, section: Section) {
    let at = sections.partition_point(|s| s.start <= section.start);
    sections.insert(at, section);
}

/// Ersetzt die Sektion mit der Kennung von `with` und hält die Liste sortiert.
fn replace_section(project: &mut Project, with: &Section) {
    if let Some(ix) = project.sections.iter().position(|s| s.id == with.id) {
        project.sections.remove(ix);
        insert_section(&mut project.sections, with.clone());
    }
}

/// Legt eine Sektion an. Anwenden fügt sie sortiert nach Beginn ein, Zurücknehmen entfernt
/// genau diese Kennung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddSectionEdit {
    /// Die neue Sektion mit Kennung.
    pub section: Section,
}

impl Edit for AddSectionEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        if project.sections.iter().all(|s| s.id != self.section.id) {
            insert_section(&mut project.sections, self.section.clone());
        }
    }

    fn revert_project(&self, project: &mut Project) {
        project.sections.retain(|s| s.id != self.section.id);
    }

    fn label(&self) -> String {
        format!("Sektion {} anlegen", self.section.name)
    }
}

/// Ändert eine Sektion von `old` zu `new` (gleiche Kennung).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetSectionEdit {
    /// Zustand vorher.
    pub old: Section,
    /// Zustand nachher.
    pub new: Section,
}

impl Edit for SetSectionEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        replace_section(project, &self.new);
    }

    fn revert_project(&self, project: &mut Project) {
        replace_section(project, &self.old);
    }

    fn label(&self) -> String {
        let (old, new) = (&self.old, &self.new);
        if old.name != new.name {
            format!("Sektion {} in {} umbenennen", old.name, new.name)
        } else if old.length != new.length {
            format!("Länge von Sektion {} ändern", new.name)
        } else {
            format!("Sektion {} verschieben", new.name)
        }
    }
}

/// Löscht eine Sektion. Zurücknehmen fügt sie wieder ein.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteSectionEdit {
    /// Die gelöschte Sektion.
    pub section: Section,
}

impl Edit for DeleteSectionEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        project.sections.retain(|s| s.id != self.section.id);
    }

    fn revert_project(&self, project: &mut Project) {
        if project.sections.iter().all(|s| s.id != self.section.id) {
            insert_section(&mut project.sections, self.section.clone());
        }
    }

    fn label(&self) -> String {
        format!("Sektion {} löschen", self.section.name)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::viewport::drag_snap;
    use rustdaw_model::TimeSig;

    const BAR: u64 = 3840;

    fn section(id: u32, name: &str, start_bar: u64, bars: u64) -> Section {
        Section {
            id: SectionId(id),
            name: name.into(),
            start: Tick(start_bar * BAR),
            length: Tick(bars * BAR),
            color: SECTION_COLOR,
        }
    }

    fn project_with(sections: Vec<Section>) -> Project {
        let mut p = Project::new("T");
        p.sections = sections;
        p
    }

    /// 960 px breit, 0,025 px pro Tick: ein Takt 96 px.
    fn viewport() -> Viewport {
        Viewport::new(960.0, 0.025)
    }

    #[test]
    fn section_lane_label_is_short_and_hint_names_the_double_click() {
        assert_eq!(SECTION_LANE_LABEL, "Abschnitte");
        assert!(SECTION_HINT.starts_with("Doppelklick in der Zeile"));
    }

    #[test]
    fn section_names_follow_the_sequence_and_wrap() {
        let mut list = Vec::new();
        let mut names = Vec::new();
        for i in 0..7u32 {
            let name = next_section_name(&list);
            names.push(name);
            list.push(section(i, name, u64::from(i) * 4, 4));
        }
        assert_eq!(
            names,
            [
                "Intro", "Verse", "Chorus", "Bridge", "Outro", "Intro", "Verse"
            ]
        );
    }

    #[test]
    fn bars_floor_and_round_to_the_nearest() {
        let p = Project::new("T");
        assert_eq!(bar_floor(&p, Tick(BAR + 5)), Tick(BAR));
        assert_eq!(bar_floor(&p, Tick(0)), Tick(0));
        assert_eq!(nearest_bar(&p, Tick(BAR + 1919)), Tick(BAR));
        assert_eq!(nearest_bar(&p, Tick(BAR + 1920)), Tick(2 * BAR));
        assert_eq!(nearest_bar(&p, Tick(0)), Tick(0));
    }

    #[test]
    fn bars_follow_the_time_signature() {
        let mut p = Project::new("T");
        p.tempo_map
            .set_time_sig(1, TimeSig::new(3, 4).expect("3/4 ist gültig"));
        assert_eq!(bar_floor(&p, Tick(2880 + 10)), Tick(2880));
        assert_eq!(nearest_bar(&p, Tick(2880 + 1500)), Tick(5760));
    }

    #[test]
    fn new_section_starts_at_the_clicked_bar_and_is_four_bars_long() {
        let p = Project::new("T");
        assert_eq!(
            plan_section(&p, Tick(2 * BAR + 100)),
            Some((Tick(2 * BAR), Tick(4 * BAR)))
        );
        assert_eq!(plan_section(&p, Tick(0)), Some((Tick(0), Tick(4 * BAR))));
    }

    #[test]
    fn new_section_ends_at_the_next_section() {
        let p = project_with(vec![section(1, "Verse", 6, 4)]);
        assert_eq!(
            plan_section(&p, Tick(4 * BAR)),
            Some((Tick(4 * BAR), Tick(2 * BAR)))
        );
        // Direkt vor der nächsten: genau ein Takt.
        assert_eq!(
            plan_section(&p, Tick(5 * BAR + 10)),
            Some((Tick(5 * BAR), Tick(BAR)))
        );
    }

    #[test]
    fn no_new_section_inside_an_existing_one() {
        let p = project_with(vec![section(1, "Verse", 2, 4)]);
        assert_eq!(plan_section(&p, Tick(2 * BAR)), None);
        assert_eq!(plan_section(&p, Tick(5 * BAR + 3839)), None);
        assert!(plan_section(&p, Tick(6 * BAR)).is_some());
    }

    fn three() -> Project {
        project_with(vec![
            section(1, "A", 0, 2),
            section(2, "B", 4, 2),
            section(3, "C", 8, 2),
        ])
    }

    #[test]
    fn moving_a_section_snaps_to_bars() {
        let p = three();
        // Anfasser 100 Ticks im Block, Zeiger bei 5 Takten plus 100: Anfang bei Takt 5.
        let got = drag_section(
            &p,
            SectionId(2),
            SectionDrag::Move,
            Tick(5 * BAR + 100),
            Tick(100),
            Snap::Bar,
        );
        assert_eq!(got, Some((Tick(5 * BAR), Tick(2 * BAR))));
    }

    #[test]
    fn moving_a_section_stops_at_its_neighbours() {
        let p = three();
        // Weit nach rechts: B endet an C (Takt 8), also Anfang bei Takt 6.
        let right = drag_section(
            &p,
            SectionId(2),
            SectionDrag::Move,
            Tick(20 * BAR),
            Tick(0),
            Snap::Bar,
        );
        assert_eq!(right, Some((Tick(6 * BAR), Tick(2 * BAR))));
        // Weit nach links: B beginnt am Ende von A (Takt 2).
        let left = drag_section(
            &p,
            SectionId(2),
            SectionDrag::Move,
            Tick(0),
            Tick(0),
            Snap::Bar,
        );
        assert_eq!(left, Some((Tick(2 * BAR), Tick(2 * BAR))));
        // Die letzte Sektion darf nach rechts frei wandern, die erste nicht vor Tick 0.
        let free = drag_section(
            &p,
            SectionId(3),
            SectionDrag::Move,
            Tick(30 * BAR),
            Tick(0),
            Snap::Bar,
        );
        assert_eq!(free, Some((Tick(30 * BAR), Tick(2 * BAR))));
    }

    #[test]
    fn resizing_the_right_edge_snaps_to_bars_and_keeps_one_bar() {
        let p = three();
        let longer = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeRight,
            Tick(7 * BAR + 100),
            Tick(0),
            Snap::Bar,
        );
        assert_eq!(longer, Some((Tick(4 * BAR), Tick(3 * BAR))));
        let tiny = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeRight,
            Tick(0),
            Tick(0),
            Snap::Bar,
        );
        assert_eq!(tiny, Some((Tick(4 * BAR), Tick(BAR))));
        // An C anschlagen.
        let far = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeRight,
            Tick(40 * BAR),
            Tick(0),
            Snap::Bar,
        );
        assert_eq!(far, Some((Tick(4 * BAR), Tick(4 * BAR))));
    }

    #[test]
    fn resizing_the_left_edge_keeps_the_end() {
        let p = three();
        let shorter = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeLeft,
            Tick(5 * BAR),
            Tick(0),
            Snap::Bar,
        );
        assert_eq!(shorter, Some((Tick(5 * BAR), Tick(BAR))));
        // Über das Ende hinaus: mindestens ein Takt.
        let over = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeLeft,
            Tick(9 * BAR),
            Tick(0),
            Snap::Bar,
        );
        assert_eq!(over, Some((Tick(5 * BAR), Tick(BAR))));
        // Nach links an A anschlagen (Ende Takt 2).
        let far = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeLeft,
            Tick(0),
            Tick(0),
            Snap::Bar,
        );
        assert_eq!(far, Some((Tick(2 * BAR), Tick(4 * BAR))));
    }

    #[test]
    fn dragging_an_unknown_section_gives_nothing() {
        let p = three();
        assert_eq!(
            drag_section(
                &p,
                SectionId(99),
                SectionDrag::Move,
                Tick(0),
                Tick(0),
                Snap::Bar
            ),
            None
        );
    }

    #[test]
    fn finishing_a_drag_without_change_reports_nothing() {
        let p = three();
        assert_eq!(
            finish_section_drag(
                &p,
                SectionId(2),
                SectionDrag::Move,
                Tick(4 * BAR),
                Tick(0),
                Snap::Bar
            ),
            None
        );
        let moved = finish_section_drag(
            &p,
            SectionId(2),
            SectionDrag::Move,
            Tick(5 * BAR),
            Tick(0),
            Snap::Bar,
        );
        let mut new = section(2, "B", 5, 2);
        new.color = SECTION_COLOR;
        assert_eq!(
            moved,
            Some(ArrangeRequest::SetSection {
                old: p.sections[1].clone(),
                new
            })
        );
    }

    #[test]
    fn rename_commits_the_trimmed_name() {
        let p = three();
        let got = commit_name(&p, EditTarget::Section(SectionId(2)), "  Hook ");
        let mut new = p.sections[1].clone();
        new.name = "Hook".into();
        assert_eq!(
            got,
            Some(ArrangeRequest::SetSection {
                old: p.sections[1].clone(),
                new
            })
        );
        assert_eq!(
            commit_name(&p, EditTarget::Section(SectionId(2)), "B"),
            None
        );
        assert_eq!(
            commit_name(&p, EditTarget::Section(SectionId(2)), "  "),
            None
        );
        assert_eq!(
            commit_name(&p, EditTarget::Section(SectionId(9)), "X"),
            None
        );
    }

    #[test]
    fn text_field_filters_control_characters() {
        let mut f = TextField::new("Am");
        f.push_text("7\n\t");
        assert_eq!(f.text(), "Am7");
        f.backspace();
        f.backspace();
        f.backspace();
        f.backspace();
        assert_eq!(f.text(), "");
    }

    #[test]
    fn section_edit_apply_and_revert() {
        let mut p = three();
        let add = AddSectionEdit {
            section: section(7, "New", 2, 2),
        };
        add.apply_project(&mut p);
        let order: Vec<u32> = p.sections.iter().map(|s| s.id.0).collect();
        assert_eq!(order, [1, 7, 2, 3]);
        // Doppeltes Anwenden legt nichts doppelt an.
        add.apply_project(&mut p);
        assert_eq!(p.sections.len(), 4);
        add.revert_project(&mut p);
        assert_eq!(p.sections, three().sections);

        let moved = SetSectionEdit {
            old: p.sections[0].clone(),
            new: section(1, "A2", 20, 3),
        };
        moved.apply_project(&mut p);
        assert_eq!(p.sections.last().map(|s| s.id.0), Some(1));
        assert_eq!(p.sections[2].name, "A2");
        moved.revert_project(&mut p);
        assert_eq!(p.sections, three().sections);

        let del = DeleteSectionEdit {
            section: p.sections[1].clone(),
        };
        del.apply_project(&mut p);
        assert_eq!(p.sections.len(), 2);
        del.revert_project(&mut p);
        assert_eq!(p.sections, three().sections);
        assert!(!add.label().is_empty() && !moved.label().is_empty() && !del.label().is_empty());
    }

    #[test]
    fn preview_moves_one_item_and_keeps_the_rest() {
        let p = three();
        let v = ArrangePreview::section(&p, SectionId(2), (Tick(5 * BAR), Tick(3 * BAR)));
        assert_eq!(v.sections[1].start, Tick(5 * BAR));
        assert_eq!(v.sections[1].length, Tick(3 * BAR));
        assert_eq!(v.sections[1].name, "B");
        assert_eq!(v.sections.len(), 3);
    }

    #[test]
    fn requests_become_edits_with_fresh_ids() {
        let mut p = Project::new("T");
        let req = |name: &str| ArrangeRequest::AddSection {
            start: Tick(0),
            length: Tick(BAR),
            name: name.into(),
        };
        let first = req("Intro").into_edit(&mut p).expect("Edit");
        first.apply_project(&mut p);
        // Nach Undo und neuem Anlegen wird die Kennung nicht wiederverwendet.
        first.revert_project(&mut p);
        let second = req("Verse").into_edit(&mut p).expect("Edit");
        second.apply_project(&mut p);
        assert_eq!(p.sections.len(), 1);
        assert_eq!(p.sections[0].id, SectionId(1));
        assert_eq!(p.sections[0].name, "Verse");

        let del = ArrangeRequest::DeleteSection(p.sections[0].clone())
            .into_edit(&mut p)
            .expect("Edit");
        del.apply_project(&mut p);
        assert!(p.sections.is_empty());
        del.revert_project(&mut p);
        assert_eq!(p.sections.len(), 1);

        assert_eq!(
            delete_section_request(&p, SectionId(1)),
            Some(ArrangeRequest::DeleteSection(p.sections[0].clone()))
        );
        assert_eq!(delete_section_request(&p, SectionId(9)), None);
    }

    fn hit(p: &Project, x: f32, y: f32) -> HeaderHit {
        header_hit(p, &viewport(), x, y)
    }

    const SEC_Y: f32 = (SECTION_TOP + HEADER_H) / 2.0;

    #[test]
    fn section_zones_edges_triangle_and_body() {
        // Block B: Takt 4 bis 6, also x = 384 bis 576 (Lücke 2 px: Rand ab 385).
        let p = three();
        let zone = |x: f32| match hit(&p, x, SEC_Y) {
            HeaderHit::Section { id, zone } => (id.0, zone),
            other => panic!("kein Sektionstreffer: {other:?}"),
        };
        assert_eq!(zone(387.0), (2, SectionZone::Left));
        assert_eq!(zone(573.0), (2, SectionZone::Right));
        assert_eq!(
            zone(385.0 + SECTION_TRI_X + 2.0),
            (2, SectionZone::Triangle)
        );
        assert_eq!(zone(480.0), (2, SectionZone::Body));
        // Lücke und freie Fläche.
        assert_eq!(hit(&p, 300.0, SEC_Y), HeaderHit::SectionEmpty);
        assert_eq!(hit(&p, 100.0, 5.0), HeaderHit::None);
    }

    #[test]
    fn alt_moves_a_section_by_single_ticks() {
        let p = three();
        let free = drag_snap(Snap::Bar, true);
        let got = drag_section(
            &p,
            SectionId(2),
            SectionDrag::Move,
            Tick(5 * BAR + 100),
            Tick(0),
            free,
        );
        assert_eq!(got, Some((Tick(5 * BAR + 100), Tick(2 * BAR))));
        // Die Nachbarn halten auch den freien Zug auf: B endet spätestens an C.
        let stop = drag_section(
            &p,
            SectionId(2),
            SectionDrag::Move,
            Tick(40 * BAR),
            Tick(0),
            free,
        );
        assert_eq!(stop, Some((Tick(6 * BAR), Tick(2 * BAR))));
    }

    #[test]
    fn alt_resizes_a_section_by_single_ticks_and_keeps_one_tick() {
        let p = three();
        let free = drag_snap(Snap::Bar, true);
        let right = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeRight,
            Tick(7 * BAR + 100),
            Tick(0),
            free,
        );
        assert_eq!(right, Some((Tick(4 * BAR), Tick(3 * BAR + 100))));
        let tiny = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeRight,
            Tick(0),
            Tick(0),
            free,
        );
        assert_eq!(tiny, Some((Tick(4 * BAR), Tick(1))));
        let left = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeLeft,
            Tick(5 * BAR + 100),
            Tick(0),
            free,
        );
        assert_eq!(left, Some((Tick(5 * BAR + 100), Tick(BAR - 100))));
    }

    #[test]
    fn alt_drag_finishes_with_the_free_position() {
        let p = three();
        let free = drag_snap(Snap::Bar, true);
        let got = finish_section_drag(
            &p,
            SectionId(2),
            SectionDrag::Move,
            Tick(4 * BAR + 7),
            Tick(0),
            free,
        );
        let mut new = section(2, "B", 4, 2);
        new.start = Tick(4 * BAR + 7);
        new.color = SECTION_COLOR;
        assert_eq!(
            got,
            Some(ArrangeRequest::SetSection {
                old: p.sections[1].clone(),
                new
            })
        );
    }
}
