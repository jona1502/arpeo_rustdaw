//! Reine Logik für Sektionen und Akkorde der Zeitleiste, ohne gpui.
//!
//! Die Ansicht übersetzt Mausereignisse in die Funktionen hier und meldet das Ergebnis als
//! [`ArrangeRequest`]. Der Besitzer des Projekts macht daraus mit [`ArrangeRequest::into_edit`]
//! einen Edit (die Kennung einer neuen Sektion vergibt er dabei), wendet ihn an und zeichnet
//! ihn in die gemeinsame Historie auf. Sektionen liegen immer auf ganzen Takten, Akkorde auf
//! dem Snap Raster.
//!
//! Alle Funktionen sind panikfrei, Rechnungen sättigen.

use rustdaw_model::{ChordMark, Project, Rgb, Section, SectionId, Tick};

use super::viewport::{Snap, Viewport};
use crate::design::{CHORD_H, RULER_H, SECTION_H, SECTION_TOP, SECTION_TRI_W, SECTION_TRI_X};
use crate::history::{Commands, Edit};

/// Die Namen neuer Sektionen der Reihe nach, danach von vorn. Sie folgen dem üblichen Aufbau
/// eines Songs und decken die Beispiele im Entwurf ab.
pub const SECTION_NAMES: [&str; 5] = ["Intro", "Verse", "Chorus", "Bridge", "Outro"];
/// Länge einer neuen Sektion in Takten, wenn kein Nachbar früher beginnt.
pub const DEFAULT_SECTION_BARS: u32 = 4;
/// Höhe der eingeklappten Akkordleiste: nur ein schmaler Streifen mit dem Pfeil, damit sich
/// die Leiste wieder öffnen lässt.
pub const CHORD_H_COLLAPSED: f32 = 12.0;
/// Breite des Streifens links in der Akkordleiste, in dem der Pfeil steht.
pub const CHEVRON_STRIP_W: f32 = 24.0;
/// Breite der Randzonen einer Sektion, in denen Ziehen die Länge ändert.
pub const EDGE_PX: f32 = 6.0;
/// Geschätzte Breite eines Zeichens im Akkordnamen für den Treffertest.
pub const CHORD_CHAR_W: f32 = 7.0;
/// Zusatz links des Anfangs eines Akkordfelds, der noch als Treffer auf den Akkord zählt.
pub const CHORD_HIT_PAD: f32 = 6.0;
/// Farbe neuer Sektionen. Die Leiste zeichnet mit der Themefarbe, das Feld ist nur Datum.
pub const SECTION_COLOR: Rgb = Rgb(0x6b, 0x72, 0x80);

/// Höhe der Akkordleiste, offen [`CHORD_H`], eingeklappt [`CHORD_H_COLLAPSED`].
pub fn chord_bar_h(_open: bool) -> f32 {
    unimplemented!()
}

/// Höhe des Kopfbereichs (Lineal, Sektionen, Akkorde) über den Spurzeilen.
pub fn header_h(_open: bool) -> f32 {
    unimplemented!()
}

/// Höhe der Kopfzeile der Spurliste (TRACK, INSERTS, SENDS), damit die Zeilen beider Seiten auf
/// einer Höhe beginnen: [`header_h`] ohne das Lineal.
pub fn track_header_h(_open: bool) -> f32 {
    unimplemented!()
}

/// Name für eine neue Sektion: der Reihe nach [`SECTION_NAMES`] nach der Zahl der vorhandenen
/// Sektionen, danach von vorn.
pub fn next_section_name(_sections: &[Section]) -> &'static str {
    unimplemented!()
}

/// Beginn des Takts, in dem `tick` liegt.
pub fn bar_floor(_project: &Project, _tick: Tick) -> Tick {
    unimplemented!()
}

/// Nächster Taktanfang, in der Mitte nach oben.
pub fn nearest_bar(_project: &Project, _tick: Tick) -> Tick {
    unimplemented!()
}

/// Beginn und Länge einer neuen Sektion für einen Doppelklick bei `at`: ab dem Takt des Klicks,
/// [`DEFAULT_SECTION_BARS`] Takte lang oder bis zur nächsten Sektion. `None`, wenn der Klick in
/// einer Sektion liegt oder kein Platz bleibt.
pub fn plan_section(_project: &Project, _at: Tick) -> Option<(Tick, Tick)> {
    unimplemented!()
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
/// Alles rastet auf Taktgrenzen, die Sektion schlägt an den Nachbarn an und ist mindestens
/// einen Takt lang. `None` bei unbekannter Kennung.
pub fn drag_section(
    _project: &Project,
    _id: SectionId,
    _kind: SectionDrag,
    _pointer: Tick,
    _grab: Tick,
) -> Option<(Tick, Tick)> {
    unimplemented!()
}

/// Rastet `tick` auf das Snap Raster mit der Taktart an dieser Stelle.
pub fn snap_chord(_project: &Project, _snap: Snap, _tick: Tick) -> Tick {
    unimplemented!()
}

/// Position eines neuen Akkords bei `tick`: gerastet, `None` wenn dort schon einer liegt.
pub fn plan_chord(_project: &Project, _snap: Snap, _tick: Tick) -> Option<Tick> {
    unimplemented!()
}

/// Neue Position des Akkords bei `at`, wenn der Zeiger bei `pointer` steht (`grab` wie bei
/// [`drag_section`]). Gerastet, liegt dort schon ein anderer Akkord, bleibt es bei `at`.
/// `None` bei unbekanntem Akkord.
pub fn drag_chord(
    _project: &Project,
    _at: Tick,
    _snap: Snap,
    _pointer: Tick,
    _grab: Tick,
) -> Option<Tick> {
    unimplemented!()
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
    /// Sektion löschen.
    DeleteSection(Section),
    /// Neuer Akkord.
    AddChord(ChordMark),
    /// Akkord ändern (umbenennen, verschieben).
    SetChord {
        /// Zustand vorher.
        old: ChordMark,
        /// Zustand nachher.
        new: ChordMark,
    },
    /// Akkord löschen.
    DeleteChord(ChordMark),
}

impl ArrangeRequest {
    /// Macht aus der Absicht einen Edit. Eine neue Sektion bekommt hier ihre Kennung aus dem
    /// Projekt, sie wird nach einem Undo nicht wiederverwendet. Der Edit ist noch nicht
    /// angewendet.
    pub fn into_edit(self, _project: &mut Project) -> Box<dyn Edit> {
        unimplemented!()
    }
}

/// Löschen der Sektion `id`, `None` bei unbekannter Kennung.
pub fn delete_section_request(_project: &Project, _id: SectionId) -> Option<ArrangeRequest> {
    unimplemented!()
}

/// Löschen des Akkords bei `at`, `None` wenn dort keiner liegt.
pub fn delete_chord_request(_project: &Project, _at: Tick) -> Option<ArrangeRequest> {
    unimplemented!()
}

/// Ergebnis eines Ziehens an einer Sektion beim Loslassen, `None` wenn sich nichts ändert.
pub fn finish_section_drag(
    _project: &Project,
    _id: SectionId,
    _kind: SectionDrag,
    _pointer: Tick,
    _grab: Tick,
) -> Option<ArrangeRequest> {
    unimplemented!()
}

/// Ergebnis eines Ziehens an einem Akkord beim Loslassen, `None` wenn sich nichts ändert.
pub fn finish_chord_drag(
    _project: &Project,
    _at: Tick,
    _snap: Snap,
    _pointer: Tick,
    _grab: Tick,
) -> Option<ArrangeRequest> {
    unimplemented!()
}

/// Was die Texteingabe gerade bearbeitet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EditTarget {
    /// Name einer Sektion.
    Section(SectionId),
    /// Name des Akkords bei diesem Tick.
    Chord(Tick),
    /// Name eines Akkords, der erst mit dem Namen entsteht.
    NewChord(Tick),
}

/// Anfangstext der Eingabe: der bisherige Name, bei einem neuen Akkord leer.
pub fn initial_text(_project: &Project, _target: EditTarget) -> String {
    unimplemented!()
}

/// Wendet den eingegebenen Namen an. Leerer Name: bei einem vorhandenen Akkord löscht er ihn,
/// sonst bricht er ab (neuer Akkord, Sektion). Unveränderter Name und fehlendes Ziel: `None`.
pub fn commit_name(_project: &Project, _target: EditTarget, _text: &str) -> Option<ArrangeRequest> {
    unimplemented!()
}

/// Einzeiliges Textfeld, nimmt Zeichen an wie die Befehlspalette: Steuerzeichen fallen weg,
/// die Rücktaste löscht das letzte Zeichen.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TextField {
    text: String,
}

impl TextField {
    /// Feld mit Anfangstext.
    pub fn new(_text: impl Into<String>) -> Self {
        unimplemented!()
    }

    /// Der Text.
    pub fn text(&self) -> &str {
        unimplemented!()
    }

    /// Hängt Text an, Steuerzeichen werden ignoriert.
    pub fn push_text(&mut self, _text: &str) {
        unimplemented!()
    }

    /// Löscht das letzte Zeichen, bei leerem Feld passiert nichts.
    pub fn backspace(&mut self) {
        unimplemented!()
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

/// Was in Sektions und Akkordleiste unter dem Zeiger liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeaderHit {
    /// Der Pfeil links in der Akkordleiste.
    Chevron,
    /// Ein Sektionsblock.
    Section {
        /// Die Sektion.
        id: SectionId,
        /// Die Zone darin.
        zone: SectionZone,
    },
    /// Freie Stelle in der Sektionsleiste.
    SectionEmpty,
    /// Ein Akkord (Index in der Akkordliste): sein Name oder der Anfang seines Felds.
    Chord(usize),
    /// Freie Stelle in der Akkordleiste, auch im Feld eines Akkords abseits seines Namens.
    ChordEmpty,
    /// Nichts, etwa im Lineal oder im eingeklappten Streifen.
    None,
}

/// Findet, was bei `(x, y)` (lokal zur Zeitleiste) in den beiden Leisten liegt. `last_len` ist
/// die Länge des letzten Akkordfelds, wie die Leiste sie zeichnet.
pub fn header_hit(
    _project: &Project,
    _viewport: &Viewport,
    _chords_open: bool,
    _last_len: Tick,
    _x: f32,
    _y: f32,
) -> HeaderHit {
    unimplemented!()
}

/// Gerade Strecke eines Akkordnamens im Feld `x0..x1`: mittig, geschätzte Breite.
fn _label_span(_x0: f32, _x1: f32, _name: &str) -> (f32, f32) {
    unimplemented!()
}

/// Legt eine Sektion an. Anwenden fügt sie sortiert nach Beginn ein, Zurücknehmen entfernt
/// genau diese Kennung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddSectionEdit {
    /// Die neue Sektion mit Kennung.
    pub section: Section,
}

/// Ändert eine Sektion von `old` zu `new` (gleiche Kennung).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetSectionEdit {
    /// Zustand vorher.
    pub old: Section,
    /// Zustand nachher.
    pub new: Section,
}

/// Löscht eine Sektion. Zurücknehmen fügt sie wieder ein.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteSectionEdit {
    /// Die gelöschte Sektion.
    pub section: Section,
}

/// Legt einen Akkord an.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AddChordEdit {
    /// Der neue Akkord.
    pub mark: ChordMark,
}

/// Ändert einen Akkord von `old` zu `new`, gefunden wird er über `old.at`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetChordEdit {
    /// Zustand vorher.
    pub old: ChordMark,
    /// Zustand nachher.
    pub new: ChordMark,
}

/// Löscht einen Akkord. Zurücknehmen fügt ihn wieder ein.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeleteChordEdit {
    /// Der gelöschte Akkord.
    pub mark: ChordMark,
}

macro_rules! stub_edit {
    ($($ty:ty),*) => {$(
        impl Edit for $ty {
            fn apply(&self, _out: &mut Commands) {}
            fn revert(&self, _out: &mut Commands) {}
            fn apply_project(&self, _project: &mut Project) {
                unimplemented!()
            }
            fn revert_project(&self, _project: &mut Project) {
                unimplemented!()
            }
            fn label(&self) -> String {
                unimplemented!()
            }
        }
    )*};
}
stub_edit!(
    AddSectionEdit,
    SetSectionEdit,
    DeleteSectionEdit,
    AddChordEdit,
    SetChordEdit,
    DeleteChordEdit
);

// Platzhalter, damit die Importe der Stubs genutzt sind.
const _: (f32, f32, f32, f32, f32) = (
    RULER_H,
    SECTION_H,
    SECTION_TOP + CHORD_H,
    SECTION_TRI_W,
    SECTION_TRI_X,
);

#[cfg(test)]
mod tests {
    use super::*;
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

    fn chord(at: u64, name: &str) -> ChordMark {
        ChordMark {
            at: Tick(at),
            name: name.into(),
        }
    }

    fn project_with(sections: Vec<Section>, chords: Vec<ChordMark>) -> Project {
        let mut p = Project::new("T");
        p.sections = sections;
        p.chords = chords;
        p
    }

    /// 960 px breit, 0,025 px pro Tick: ein Takt 96 px.
    fn viewport() -> Viewport {
        Viewport::new(960.0, 0.025)
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn chord_bar_height_is_full_or_collapsed_strip() {
        assert_eq!(chord_bar_h(true), CHORD_H);
        assert_eq!(chord_bar_h(false), CHORD_H_COLLAPSED);
        assert_eq!(header_h(true), crate::design::HEADER_H);
        assert_eq!(header_h(false), SECTION_TOP + SECTION_H + CHORD_H_COLLAPSED);
        assert_eq!(track_header_h(true), crate::design::TRACK_HEADER_H);
        assert_eq!(track_header_h(false), header_h(false) - RULER_H);
        const { assert!(CHORD_H_COLLAPSED > 0.0 && CHORD_H_COLLAPSED < CHORD_H) };
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn bars_floor_and_round_to_the_nearest() {
        let p = Project::new("T");
        assert_eq!(bar_floor(&p, Tick(BAR + 5)), Tick(BAR));
        assert_eq!(bar_floor(&p, Tick(0)), Tick(0));
        assert_eq!(nearest_bar(&p, Tick(BAR + 1919)), Tick(BAR));
        assert_eq!(nearest_bar(&p, Tick(BAR + 1920)), Tick(2 * BAR));
        assert_eq!(nearest_bar(&p, Tick(0)), Tick(0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn bars_follow_the_time_signature() {
        let mut p = Project::new("T");
        p.tempo_map
            .set_time_sig(1, TimeSig::new(3, 4).expect("3/4 ist gültig"));
        assert_eq!(bar_floor(&p, Tick(2880 + 10)), Tick(2880));
        assert_eq!(nearest_bar(&p, Tick(2880 + 1500)), Tick(5760));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn new_section_starts_at_the_clicked_bar_and_is_four_bars_long() {
        let p = Project::new("T");
        assert_eq!(
            plan_section(&p, Tick(2 * BAR + 100)),
            Some((Tick(2 * BAR), Tick(4 * BAR)))
        );
        assert_eq!(plan_section(&p, Tick(0)), Some((Tick(0), Tick(4 * BAR))));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn new_section_ends_at_the_next_section() {
        let p = project_with(vec![section(1, "Verse", 6, 4)], vec![]);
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
    #[ignore = "implemented in next commit"]
    fn no_new_section_inside_an_existing_one() {
        let p = project_with(vec![section(1, "Verse", 2, 4)], vec![]);
        assert_eq!(plan_section(&p, Tick(2 * BAR)), None);
        assert_eq!(plan_section(&p, Tick(5 * BAR + 3839)), None);
        assert!(plan_section(&p, Tick(6 * BAR)).is_some());
    }

    fn three() -> Project {
        project_with(
            vec![
                section(1, "A", 0, 2),
                section(2, "B", 4, 2),
                section(3, "C", 8, 2),
            ],
            vec![],
        )
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn moving_a_section_snaps_to_bars() {
        let p = three();
        // Anfasser 100 Ticks im Block, Zeiger bei 5 Takten plus 100: Anfang bei Takt 5.
        let got = drag_section(
            &p,
            SectionId(2),
            SectionDrag::Move,
            Tick(5 * BAR + 100),
            Tick(100),
        );
        assert_eq!(got, Some((Tick(5 * BAR), Tick(2 * BAR))));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn moving_a_section_stops_at_its_neighbours() {
        let p = three();
        // Weit nach rechts: B endet an C (Takt 8), also Anfang bei Takt 6.
        let right = drag_section(&p, SectionId(2), SectionDrag::Move, Tick(20 * BAR), Tick(0));
        assert_eq!(right, Some((Tick(6 * BAR), Tick(2 * BAR))));
        // Weit nach links: B beginnt am Ende von A (Takt 2).
        let left = drag_section(&p, SectionId(2), SectionDrag::Move, Tick(0), Tick(0));
        assert_eq!(left, Some((Tick(2 * BAR), Tick(2 * BAR))));
        // Die letzte Sektion darf nach rechts frei wandern, die erste nicht vor Tick 0.
        let free = drag_section(&p, SectionId(3), SectionDrag::Move, Tick(30 * BAR), Tick(0));
        assert_eq!(free, Some((Tick(30 * BAR), Tick(2 * BAR))));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn resizing_the_right_edge_snaps_to_bars_and_keeps_one_bar() {
        let p = three();
        let longer = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeRight,
            Tick(7 * BAR + 100),
            Tick(0),
        );
        assert_eq!(longer, Some((Tick(4 * BAR), Tick(3 * BAR))));
        let tiny = drag_section(&p, SectionId(2), SectionDrag::ResizeRight, Tick(0), Tick(0));
        assert_eq!(tiny, Some((Tick(4 * BAR), Tick(BAR))));
        // An C anschlagen.
        let far = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeRight,
            Tick(40 * BAR),
            Tick(0),
        );
        assert_eq!(far, Some((Tick(4 * BAR), Tick(4 * BAR))));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn resizing_the_left_edge_keeps_the_end() {
        let p = three();
        let shorter = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeLeft,
            Tick(5 * BAR),
            Tick(0),
        );
        assert_eq!(shorter, Some((Tick(5 * BAR), Tick(BAR))));
        // Über das Ende hinaus: mindestens ein Takt.
        let over = drag_section(
            &p,
            SectionId(2),
            SectionDrag::ResizeLeft,
            Tick(9 * BAR),
            Tick(0),
        );
        assert_eq!(over, Some((Tick(5 * BAR), Tick(BAR))));
        // Nach links an A anschlagen (Ende Takt 2).
        let far = drag_section(&p, SectionId(2), SectionDrag::ResizeLeft, Tick(0), Tick(0));
        assert_eq!(far, Some((Tick(2 * BAR), Tick(4 * BAR))));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dragging_an_unknown_section_gives_nothing() {
        let p = three();
        assert_eq!(
            drag_section(&p, SectionId(99), SectionDrag::Move, Tick(0), Tick(0)),
            None
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn chords_snap_to_the_grid() {
        let p = Project::new("T");
        assert_eq!(snap_chord(&p, Snap::Div(4), Tick(1000)), Tick(960));
        assert_eq!(snap_chord(&p, Snap::Bar, Tick(2000)), Tick(3840));
        assert_eq!(snap_chord(&p, Snap::Off, Tick(1234)), Tick(1234));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_new_chord_needs_a_free_spot() {
        let p = project_with(vec![], vec![chord(960, "C")]);
        assert_eq!(plan_chord(&p, Snap::Div(4), Tick(1500)), Some(Tick(1920)));
        assert_eq!(plan_chord(&p, Snap::Div(4), Tick(1000)), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dragging_a_chord_snaps_and_refuses_an_occupied_spot() {
        let p = project_with(vec![], vec![chord(0, "C"), chord(3840, "Am")]);
        // Anfasser 100 Ticks im Feld, Zeiger bei 2000 plus 100: gerastet auf 1920.
        assert_eq!(
            drag_chord(&p, Tick(0), Snap::Div(4), Tick(2100), Tick(100)),
            Some(Tick(1920))
        );
        // Auf den Platz von Am: bleibt bei 0.
        assert_eq!(
            drag_chord(&p, Tick(0), Snap::Div(4), Tick(3900), Tick(0)),
            Some(Tick(0))
        );
        assert_eq!(
            drag_chord(&p, Tick(77), Snap::Div(4), Tick(0), Tick(0)),
            None
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn finishing_a_drag_without_change_reports_nothing() {
        let p = three();
        assert_eq!(
            finish_section_drag(&p, SectionId(2), SectionDrag::Move, Tick(4 * BAR), Tick(0)),
            None
        );
        let moved =
            finish_section_drag(&p, SectionId(2), SectionDrag::Move, Tick(5 * BAR), Tick(0));
        let mut new = section(2, "B", 5, 2);
        new.color = SECTION_COLOR;
        assert_eq!(
            moved,
            Some(ArrangeRequest::SetSection {
                old: p.sections[1].clone(),
                new
            })
        );
        let c = project_with(vec![], vec![chord(0, "C")]);
        assert_eq!(
            finish_chord_drag(&c, Tick(0), Snap::Div(4), Tick(10), Tick(0)),
            None
        );
        assert_eq!(
            finish_chord_drag(&c, Tick(0), Snap::Div(4), Tick(1000), Tick(0)),
            Some(ArrangeRequest::SetChord {
                old: chord(0, "C"),
                new: chord(960, "C")
            })
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn an_empty_chord_name_deletes_or_cancels() {
        let p = project_with(vec![], vec![chord(0, "C")]);
        assert_eq!(
            commit_name(&p, EditTarget::Chord(Tick(0)), ""),
            Some(ArrangeRequest::DeleteChord(chord(0, "C")))
        );
        assert_eq!(commit_name(&p, EditTarget::NewChord(Tick(960)), " "), None);
        assert_eq!(
            commit_name(&p, EditTarget::NewChord(Tick(960)), "Am"),
            Some(ArrangeRequest::AddChord(chord(960, "Am")))
        );
        // Belegter Platz und unveränderter Name tun nichts.
        assert_eq!(commit_name(&p, EditTarget::NewChord(Tick(0)), "Am"), None);
        assert_eq!(commit_name(&p, EditTarget::Chord(Tick(0)), "C"), None);
        assert_eq!(
            commit_name(&p, EditTarget::Chord(Tick(0)), "Cmaj"),
            Some(ArrangeRequest::SetChord {
                old: chord(0, "C"),
                new: chord(0, "Cmaj")
            })
        );
        assert_eq!(initial_text(&p, EditTarget::Chord(Tick(0))), "C");
        assert_eq!(initial_text(&p, EditTarget::NewChord(Tick(5))), "");
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn chord_edit_apply_and_revert() {
        let base = vec![chord(0, "C"), chord(3840, "Am")];
        let mut p = project_with(vec![], base.clone());
        let add = AddChordEdit {
            mark: chord(1920, "F"),
        };
        add.apply_project(&mut p);
        let ats: Vec<u64> = p.chords.iter().map(|c| c.at.0).collect();
        assert_eq!(ats, [0, 1920, 3840]);
        add.revert_project(&mut p);
        assert_eq!(p.chords, base);

        let moved = SetChordEdit {
            old: chord(0, "C"),
            new: chord(7680, "Cmaj"),
        };
        moved.apply_project(&mut p);
        assert_eq!(p.chords, vec![chord(3840, "Am"), chord(7680, "Cmaj")]);
        moved.revert_project(&mut p);
        assert_eq!(p.chords, base);

        let del = DeleteChordEdit {
            mark: chord(3840, "Am"),
        };
        del.apply_project(&mut p);
        assert_eq!(p.chords, vec![chord(0, "C")]);
        del.revert_project(&mut p);
        assert_eq!(p.chords, base);
        assert!(!add.label().is_empty() && !moved.label().is_empty() && !del.label().is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn requests_become_edits_with_fresh_ids() {
        let mut p = Project::new("T");
        let req = |name: &str| ArrangeRequest::AddSection {
            start: Tick(0),
            length: Tick(BAR),
            name: name.into(),
        };
        let first = req("Intro").into_edit(&mut p);
        first.apply_project(&mut p);
        // Nach Undo und neuem Anlegen wird die Kennung nicht wiederverwendet.
        first.revert_project(&mut p);
        let second = req("Verse").into_edit(&mut p);
        second.apply_project(&mut p);
        assert_eq!(p.sections.len(), 1);
        assert_eq!(p.sections[0].id, SectionId(1));
        assert_eq!(p.sections[0].name, "Verse");

        let del = ArrangeRequest::DeleteSection(p.sections[0].clone()).into_edit(&mut p);
        del.apply_project(&mut p);
        assert!(p.sections.is_empty());
        del.revert_project(&mut p);
        assert_eq!(p.sections.len(), 1);

        let chord_edit = ArrangeRequest::AddChord(chord(0, "C")).into_edit(&mut p);
        chord_edit.apply_project(&mut p);
        assert_eq!(p.chords.len(), 1);
        assert_eq!(
            delete_section_request(&p, SectionId(1)),
            Some(ArrangeRequest::DeleteSection(p.sections[0].clone()))
        );
        assert_eq!(delete_section_request(&p, SectionId(9)), None);
        assert_eq!(
            delete_chord_request(&p, Tick(0)),
            Some(ArrangeRequest::DeleteChord(chord(0, "C")))
        );
        assert_eq!(delete_chord_request(&p, Tick(1)), None);
    }

    fn hit(p: &Project, open: bool, x: f32, y: f32) -> HeaderHit {
        header_hit(p, &viewport(), open, Tick(BAR), x, y)
    }

    const SEC_Y: f32 = SECTION_TOP + SECTION_H / 2.0;
    const CHORD_Y: f32 = SECTION_TOP + SECTION_H + CHORD_H / 2.0;

    #[test]
    #[ignore = "implemented in next commit"]
    fn section_zones_edges_triangle_and_body() {
        // Block B: Takt 4 bis 6, also x = 384 bis 576 (Lücke 2 px: Rand ab 385).
        let p = three();
        let zone = |x: f32| match hit(&p, true, x, SEC_Y) {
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
        assert_eq!(hit(&p, true, 300.0, SEC_Y), HeaderHit::SectionEmpty);
        assert_eq!(hit(&p, true, 100.0, 5.0), HeaderHit::None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn chord_hits_name_and_start_but_not_the_rest_of_the_field() {
        let p = project_with(vec![], vec![chord(0, "Cmaj"), chord(4 * BAR, "Am")]);
        // Feld 0: x 0 bis 384, Name mittig um 192.
        assert_eq!(hit(&p, true, 192.0, CHORD_Y), HeaderHit::Chord(0));
        assert_eq!(hit(&p, true, 100.0, CHORD_Y), HeaderHit::ChordEmpty);
        // Anfang des zweiten Felds bei 384.
        assert_eq!(hit(&p, true, 386.0, CHORD_Y), HeaderHit::Chord(1));
        assert_eq!(hit(&p, true, 380.0, CHORD_Y), HeaderHit::Chord(1));
        // Hinter dem letzten Feld.
        assert_eq!(hit(&p, true, 800.0, CHORD_Y), HeaderHit::ChordEmpty);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn chevron_and_collapsed_strip() {
        let p = project_with(vec![], vec![chord(0, "C")]);
        assert_eq!(hit(&p, true, 10.0, CHORD_Y), HeaderHit::Chevron);
        let strip_y = SECTION_TOP + SECTION_H + CHORD_H_COLLAPSED / 2.0;
        assert_eq!(hit(&p, false, 10.0, strip_y), HeaderHit::Chevron);
        assert_eq!(hit(&p, false, 200.0, strip_y), HeaderHit::None);
        // Eingeklappt gibt es unterhalb des Streifens keine Akkorde mehr.
        assert_eq!(hit(&p, false, 200.0, CHORD_Y + 20.0), HeaderHit::None);
    }
}
