//! Bearbeiten der Akkord Spur ohne gpui (ADR 0042): Treffer, Züge mit Vorschau, neue Akkorde und
//! der Entwurf der Akkord und Tonart Wahl.
//!
//! Die Spur hat oben einen Streifen für die Tonart Wechsel ([`KEY_STRIP_H`]), darunter die
//! Akkorde. Während eines Zugs bleibt das Projekt unberührt, [`ChordDrag::preview`] zeigt das
//! Ergebnis, beim Loslassen entsteht genau ein Edit.

use rustdaw_model::{ChordEvent, ChordId, ChordSym, KeyChange, KeyMode, PPQ, Project, Tick};

use super::looprange::snap_tick;
use super::viewport::{Snap, Viewport, drag_snap};
use crate::song::chord_edit::{ChordEdit, KeyEdit, free_length, place, with_chord, with_key};

/// Höhe des Streifens der Tonarten am oberen Rand der Spur.
pub const KEY_STRIP_H: f32 = 14.0;
/// Fangbreite der Ränder eines Akkords in Pixel.
pub const EDGE_PX: f32 = 5.0;
/// Breite eines Tonart Fähnchens in Pixel.
pub const KEY_FLAG_W: f32 = 56.0;
/// Weg in Pixel, bis aus einem Klick ein Zug wird.
const SLOP_PX: f32 = 3.0;

/// Wo ein Akkord angefasst wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    /// Linker Rand.
    Left,
    /// Mitte.
    Body,
    /// Rechter Rand.
    Right,
}

/// Was unter dem Zeiger liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hit {
    /// Das Fähnchen des Tonart Wechsels an dieser Stelle.
    Key(Tick),
    /// Der Streifen der Tonarten daneben.
    KeyStrip,
    /// Ein Akkord.
    Chord(ChordId, Part),
    /// Die leere Akkord Zeile.
    Empty,
}

/// Was bei `x` und der Höhe `y` (ab Oberkante der Spur) liegt.
pub fn hit(project: &Project, viewport: &Viewport, x: f32, y: f32) -> Hit {
        todo!()
    }

/// Kleinste Länge eines Akkords beim Ziehen: eine Rasterweite, ohne Raster eine 32tel.
fn min_length(project: &Project, snap: Snap, at: Tick) -> Tick {
        todo!()
    }

/// `tick` um `delta` verschoben, nie unter 0.
fn shifted(tick: Tick, delta: i64) -> Tick {
        todo!()
    }

/// Ein laufender Zug an Akkorden.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordDrag {
    part: Part,
    /// Der angefasste Akkord.
    primary: ChordEvent,
    /// Alle mitbewegten Kennungen, beim Kürzen nur der angefasste.
    ids: Vec<ChordId>,
    base: Vec<ChordEvent>,
    anchor_x: f32,
    /// Neuer Beginn und neues Ende des angefassten Akkords, `None` solange nur geklickt ist.
    to: Option<(Tick, Tick)>,
}

impl ChordDrag {
    /// Beginnt den Zug am Akkord `id`. Liegt er in `selected`, wandert die ganze Auswahl mit.
    pub fn begin(
        project: &Project,
        id: ChordId,
        part: Part,
        selected: &[ChordId],
        x: f32,
    ) -> Option<Self> {
        todo!()
    }

    /// Führt den Zug auf `x` nach, gerastet auf `snap`, mit `alt` frei.
    pub fn update(
        &mut self,
        project: &Project,
        snap: Snap,
        viewport: &Viewport,
        x: f32,
        alt: bool,
    ) {
        todo!()
    }

    /// Ob sich gegenüber dem Anfang etwas verschoben hat.
    fn changed(&self) -> Option<(Tick, Tick)> {
        todo!()
    }

    /// Die Akkorde nach dem Zug, `None`, wenn sich nichts geändert hat.
    pub fn result(&self, fresh: &mut dyn FnMut() -> ChordId) -> Option<Vec<ChordEvent>> {
        todo!()
    }

    /// Die Vorschau: wie das Ergebnis, ohne Kennungen des Projekts zu verbrauchen.
    pub fn preview(&self) -> Vec<ChordEvent> {
        todo!()
    }

    /// Der Edit beim Loslassen.
    pub fn finish(
        &self,
        project: &Project,
        fresh: &mut dyn FnMut() -> ChordId,
    ) -> Option<ChordEdit> {
        todo!()
    }
}

/// Beginn und Länge eines neuen Akkords für einen Doppelklick bei `raw`: aufs Raster, ohne in
/// den vorigen Akkord zu ragen, höchstens einen Takt lang und nicht über den nächsten.
pub fn new_range(project: &Project, snap: Snap, raw: Tick) -> (Tick, Tick) {
        todo!()
    }

/// Was die Wahl ändert.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PickTarget {
    /// Ein neuer Akkord an dieser Stelle.
    NewChord {
        /// Beginn.
        start: Tick,
        /// Länge.
        length: Tick,
    },
    /// Ein vorhandener Akkord.
    Chord(ChordId),
    /// Die Tonart ab dieser Stelle.
    Key(Tick),
}

/// Der Entwurf der Wahl, erst "Übernehmen" macht daraus einen Edit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Draft {
    /// Was geändert wird.
    pub target: PickTarget,
    /// Der Akkord, `None` ist "kein Akkord".
    pub chord: Option<ChordSym>,
    /// Die Tonart.
    pub key: (u8, KeyMode),
}

/// Der Akkord, mit dem ein neuer beginnt: der Dreiklang auf dem Grundton der Tonart.
pub fn default_chord(project: &Project, at: Tick) -> ChordSym {
        todo!()
    }

impl Draft {
    /// Entwurf für `target`, mit den jetzigen Werten. `suggestion` gilt für neue Akkorde.
    pub fn new(project: &Project, target: PickTarget, suggestion: Option<ChordSym>) -> Self {
        todo!()
    }

    /// Der Edit an den Akkorden, `None` bei einer Tonart Wahl oder ohne Änderung.
    pub fn chord_edit(
        &self,
        project: &Project,
        fresh: &mut dyn FnMut() -> ChordId,
    ) -> Option<ChordEdit> {
        todo!()
    }

    /// Der Edit an den Tonarten, `None` bei einer Akkord Wahl oder ohne Änderung.
    pub fn key_edit(&self, project: &Project) -> Option<KeyEdit> {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BAR: u64 = 3840;

    fn vp() -> Viewport {
        // Ein Takt sind 96 Pixel.
        Viewport::new(1200.0, 0.025)
    }

    fn x_of(tick: u64) -> f32 {
        vp().tick_to_x(Tick(tick)) as f32
    }

    fn project(spans: &[(u64, u64)]) -> Project {
        let mut p = Project::new("t");
        for &(start, length) in spans {
            p.insert_chord(Tick(start), Tick(length), None);
        }
        p
    }

    fn spans(events: &[ChordEvent]) -> Vec<(u64, u64)> {
        events.iter().map(|e| (e.start.0, e.length.0)).collect()
    }

    fn fresh() -> impl FnMut() -> ChordId {
        let mut n = 100;
        move || {
            n += 1;
            ChordId(n)
        }
    }

    #[test]
    fn hits_tell_edges_body_keys_and_empty_space_apart() {
        let mut p = project(&[(0, BAR)]);
        p.set_key(KeyChange {
            at: Tick(BAR),
            tonic: 0,
            mode: KeyMode::Major,
        });
        let id = p.chords[0].id;
        let y = KEY_STRIP_H + 5.0;
        assert_eq!(hit(&p, &vp(), 1.0, y), Hit::Chord(id, Part::Left));
        assert_eq!(hit(&p, &vp(), 48.0, y), Hit::Chord(id, Part::Body));
        assert_eq!(hit(&p, &vp(), 94.0, y), Hit::Chord(id, Part::Right));
        assert_eq!(hit(&p, &vp(), 200.0, y), Hit::Empty);
        assert_eq!(hit(&p, &vp(), x_of(BAR) + 2.0, 3.0), Hit::Key(Tick(BAR)));
        assert_eq!(hit(&p, &vp(), 3.0, 3.0), Hit::KeyStrip);
    }

    #[test]
    fn a_click_without_movement_changes_nothing() {
        let p = project(&[(0, BAR)]);
        let id = p.chords[0].id;
        let mut d = ChordDrag::begin(&p, id, Part::Body, &[], 10.0).expect("Zug");
        d.update(&p, Snap::Bar, &vp(), 11.0, false);
        assert!(d.finish(&p, &mut fresh()).is_none());
    }

    #[test]
    fn moving_snaps_and_takes_the_selection_along() {
        let p = project(&[(0, BAR), (BAR, BAR), (4 * BAR, BAR)]);
        let ids: Vec<ChordId> = p.chords.iter().take(2).map(|e| e.id).collect();
        let mut d = ChordDrag::begin(&p, ids[1], Part::Body, &ids, 100.0).expect("Zug");
        d.update(&p, Snap::Bar, &vp(), 100.0 + 2.1 * 96.0, false);
        let edit = d.finish(&p, &mut fresh()).expect("Edit");
        assert_eq!(
            spans(&edit.after),
            [(2 * BAR, BAR), (3 * BAR, BAR), (4 * BAR, BAR)]
        );
        assert_eq!(p.chords.len(), 3, "das Projekt bleibt beim Ziehen gleich");
        // Nach links endet die Auswahl am Songanfang.
        d.update(&p, Snap::Bar, &vp(), -900.0, false);
        assert!(d.finish(&p, &mut fresh()).is_none());
        assert_eq!(spans(&d.preview()), spans(&p.chords));
    }

    #[test]
    fn a_moved_chord_cuts_what_it_covers() {
        let p = project(&[(0, BAR), (BAR, 2 * BAR)]);
        let id = p.chords[0].id;
        let mut d = ChordDrag::begin(&p, id, Part::Body, &[], 10.0).expect("Zug");
        d.update(&p, Snap::Bar, &vp(), 106.0, false);
        assert_eq!(spans(&d.preview()), [(BAR, BAR), (2 * BAR, BAR)]);
    }

    #[test]
    fn edges_resize_but_never_to_nothing() {
        let p = project(&[(BAR, BAR)]);
        let id = p.chords[0].id;
        let mut left = ChordDrag::begin(&p, id, Part::Left, &[], 96.0).expect("Zug");
        left.update(&p, Snap::Beat, &vp(), 96.0 - 24.0, false);
        assert_eq!(spans(&left.preview()), [(BAR - 960, BAR + 960)]);
        left.update(&p, Snap::Beat, &vp(), 900.0, false);
        assert_eq!(spans(&left.preview()), [(2 * BAR - 960, 960)]);
        let mut right = ChordDrag::begin(&p, id, Part::Right, &[], 192.0).expect("Zug");
        right.update(&p, Snap::Beat, &vp(), 0.0, false);
        assert_eq!(spans(&right.preview()), [(BAR, 960)]);
        right.update(&p, Snap::Beat, &vp(), 240.0, false);
        let edit = right.finish(&p, &mut fresh()).expect("Edit");
        assert_eq!(edit.label, "Akkord Länge ändern");
        assert_eq!(spans(&edit.after), [(BAR, BAR + 2 * 960)]);
    }

    #[test]
    fn a_new_chord_fills_the_gap_up_to_one_bar() {
        let p = project(&[(0, 1000), (3 * BAR, BAR)]);
        assert_eq!(
            new_range(&p, Snap::Bar, Tick(1200)),
            (Tick(1000), Tick(BAR))
        );
        assert_eq!(
            new_range(&p, Snap::Bar, Tick(2 * BAR + 100)),
            (Tick(2 * BAR), Tick(BAR))
        );
        // Das Raster läge auf dem nächsten Akkord: dann gilt die Klickstelle.
        assert_eq!(
            new_range(&p, Snap::Bar, Tick(3 * BAR - 100)),
            (Tick(3 * BAR - 100), Tick(100))
        );
    }

    #[test]
    fn a_draft_becomes_one_edit() {
        let mut p = project(&[]);
        p.set_key(KeyChange {
            at: Tick(0),
            tonic: 9,
            mode: KeyMode::Minor,
        });
        let target = PickTarget::NewChord {
            start: Tick(0),
            length: Tick(BAR),
        };
        let draft = Draft::new(&p, target, None);
        assert_eq!(
            draft.chord,
            Some(ChordSym {
                root: 9,
                kind: 1,
                bass: None
            })
        );
        let edit = draft.chord_edit(&p, &mut fresh()).expect("Edit");
        assert_eq!(edit.after.len(), 1);
        assert!(draft.key_edit(&p).is_none());

        p.chords = edit.after.clone();
        let mut change = Draft::new(&p, PickTarget::Chord(p.chords[0].id), None);
        assert!(change.chord_edit(&p, &mut fresh()).is_none(), "unverändert");
        change.chord = None;
        let edit = change.chord_edit(&p, &mut fresh()).expect("Edit");
        assert_eq!(edit.after[0].chord, None);

        let mut key = Draft::new(&p, PickTarget::Key(Tick(BAR)), None);
        assert_eq!(key.key, (9, KeyMode::Minor));
        key.key = (0, KeyMode::Major);
        assert_eq!(key.key_edit(&p).expect("Edit").after.len(), 2);
    }
}
