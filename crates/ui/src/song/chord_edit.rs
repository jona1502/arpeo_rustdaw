//! Änderungen an Akkord Spur und Tonarten (ADR 0042), ohne gpui: die Edits für die Historie und
//! die Rechnung auf der Ereignis Liste.
//!
//! Ein [`ChordEdit`] und ein [`KeyEdit`] halten die ganze Liste davor und danach: die Listen
//! sind klein, und so ist jede Änderung (auch eine, die Nachbarn zuschneidet) genau ein Schritt.
//! Akkorde klingen nicht, keine der Änderungen schickt Befehle an die Engine.

use rustdaw_model::{ChordEvent, ChordId, ChordSym, KeyChange, Project, Tick};

use crate::history::{Commands, Edit};

/// So oft wird höchstens eine Kennung verbraucht, um an fremden vorbeizukommen.
const MAX_RESERVE: u32 = 100_000;

/// Änderung an den Akkorden, beim Import samt Tonarten in demselben Schritt.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordEdit {
    /// Beschreibung für Statusleiste und Verlauf.
    pub label: &'static str,
    /// Die Akkorde davor.
    pub before: Vec<ChordEvent>,
    /// Die Akkorde danach.
    pub after: Vec<ChordEvent>,
    /// Die Tonarten, falls derselbe Schritt sie ändert.
    pub keys: Option<KeyEdit>,
}

impl ChordEdit {
    /// Der Edit von den Akkorden des Projekts zu `after`, `None`, wenn sich nichts ändert.
    pub fn new(label: &'static str, project: &Project, after: Vec<ChordEvent>) -> Option<Self> {
        todo!()
    }
}

/// Hält den Zähler des Projekts an den Kennungen vorbei, die eine Kopie vergeben hat.
fn reserve(project: &mut Project, events: &[ChordEvent]) {
        todo!()
    }

impl Edit for ChordEdit {
    fn approx_bytes(&self) -> usize {
        todo!()
    }

    fn apply(&self, _out: &mut Commands) {
        todo!()
    }

    fn revert(&self, _out: &mut Commands) {
        todo!()
    }

    fn apply_project(&self, project: &mut Project) {
        todo!()
    }

    fn revert_project(&self, project: &mut Project) {
        todo!()
    }

    fn label(&self) -> String {
        todo!()
    }
}

/// Änderung an den Tonart Wechseln.
#[derive(Clone, Debug, PartialEq)]
pub struct KeyEdit {
    /// Beschreibung für Statusleiste und Verlauf.
    pub label: &'static str,
    /// Die Tonarten davor.
    pub before: Vec<KeyChange>,
    /// Die Tonarten danach.
    pub after: Vec<KeyChange>,
}

impl KeyEdit {
    /// Der Edit von den Tonarten des Projekts zu `after`, `None`, wenn sich nichts ändert.
    pub fn new(label: &'static str, project: &Project, after: Vec<KeyChange>) -> Option<Self> {
        todo!()
    }

    fn heap(&self) -> usize {
        todo!()
    }
}

impl Edit for KeyEdit {
    fn approx_bytes(&self) -> usize {
        todo!()
    }

    fn apply(&self, _out: &mut Commands) {
        todo!()
    }

    fn revert(&self, _out: &mut Commands) {
        todo!()
    }

    fn apply_project(&self, project: &mut Project) {
        todo!()
    }

    fn revert_project(&self, project: &mut Project) {
        todo!()
    }

    fn label(&self) -> String {
        todo!()
    }
}

/// Setzt `event` in die Liste. Was in seinem Bereich liegt, weicht wie bei
/// `Project::insert_chord`: überdeckte fallen weg, angeschnittene werden gekürzt, ein
/// umschließender wird geteilt (das rechte Stück bekommt eine Kennung aus `fresh`). Ein Ereignis
/// ohne Länge ändert nichts.
pub fn place(events: &mut Vec<ChordEvent>, event: ChordEvent, fresh: &mut dyn FnMut() -> ChordId) {
        todo!()
    }

/// Wo ein neuer Akkord bei `at` endet: nach `preferred` Ticks, spätestens am nächsten Akkord.
pub fn free_length(events: &[ChordEvent], at: Tick, preferred: Tick) -> Tick {
        todo!()
    }

/// Die Liste mit dem Akkord `chord` im Ereignis `id`.
pub fn with_chord(events: &[ChordEvent], id: ChordId, chord: Option<ChordSym>) -> Vec<ChordEvent> {
        todo!()
    }

/// Die Liste ohne die Ereignisse `ids`.
pub fn without(events: &[ChordEvent], ids: &[ChordId]) -> Vec<ChordEvent> {
        todo!()
    }

/// Die Liste, um `semitones` Halbtöne transponiert: die Ereignisse `ids`, bei `None` alle.
pub fn transposed(
    events: &[ChordEvent],
    ids: Option<&[ChordId]>,
    semitones: i32,
) -> Vec<ChordEvent> {
        todo!()
    }

/// Die Tonarten mit `key`, ein Wechsel an derselben Stelle wird ersetzt.
pub fn with_key(keys: &[KeyChange], key: KeyChange) -> Vec<KeyChange> {
        todo!()
    }

/// Die Tonarten ohne den Wechsel bei `at`.
pub fn without_key(keys: &[KeyChange], at: Tick) -> Vec<KeyChange> {
        todo!()
    }

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::KeyMode;

    fn sym(root: u8) -> Option<ChordSym> {
        Some(ChordSym {
            root,
            kind: 0,
            bass: None,
        })
    }

    fn ev(id: u32, start: u64, length: u64, root: u8) -> ChordEvent {
        ChordEvent {
            id: ChordId(id),
            start: Tick(start),
            length: Tick(length),
            chord: sym(root),
        }
    }

    fn spans(events: &[ChordEvent]) -> Vec<(u32, u64, u64)> {
        events
            .iter()
            .map(|e| (e.id.0, e.start.0, e.length.0))
            .collect()
    }

    fn project(events: &[ChordEvent]) -> Project {
        let mut p = Project::new("t");
        p.chords = events.to_vec();
        p
    }

    #[test]
    fn placing_cuts_splits_and_replaces() {
        let mut list = vec![ev(1, 0, 1000, 0), ev(2, 1000, 1000, 1)];
        let mut next = 10;
        let mut fresh = || {
            next += 1;
            ChordId(next)
        };
        place(&mut list, ev(3, 200, 100, 2), &mut fresh);
        assert_eq!(
            spans(&list),
            [(1, 0, 200), (3, 200, 100), (11, 300, 700), (2, 1000, 1000)]
        );
        place(&mut list, ev(4, 0, 1500, 3), &mut fresh);
        assert_eq!(spans(&list), [(4, 0, 1500), (2, 1500, 500)]);
        place(&mut list, ev(5, 100, 0, 3), &mut fresh);
        assert_eq!(list.len(), 2);
    }

    #[test]
    fn a_new_chord_ends_at_the_next_one() {
        let list = [ev(1, 1000, 500, 0)];
        assert_eq!(free_length(&list, Tick(0), Tick(3840)), Tick(1000));
        assert_eq!(free_length(&list, Tick(0), Tick(500)), Tick(500));
        assert_eq!(free_length(&list, Tick(2000), Tick(500)), Tick(500));
    }

    #[test]
    fn delete_change_and_transpose_touch_only_the_chosen_events() {
        let list = [ev(1, 0, 10, 0), ev(2, 10, 10, 11)];
        assert_eq!(spans(&without(&list, &[ChordId(1)])), [(2, 10, 10)]);
        assert_eq!(with_chord(&list, ChordId(2), None)[1].chord, None);
        let one = transposed(&list, Some(&[ChordId(2)]), 1);
        assert_eq!((one[0].chord, one[1].chord), (sym(0), sym(0)));
        let all = transposed(&list, None, -1);
        assert_eq!((all[0].chord, all[1].chord), (sym(11), sym(10)));
    }

    #[test]
    fn a_chord_edit_is_one_step_there_and_back() {
        let mut p = project(&[ev(0, 0, 100, 0)]);
        let before = p.chords.clone();
        assert!(ChordEdit::new("x", &p, before.clone()).is_none());
        let edit = ChordEdit::new("x", &p, vec![ev(5, 0, 50, 2)]).expect("Edit");
        edit.apply_project(&mut p);
        assert_eq!(spans(&p.chords), [(5, 0, 50)]);
        assert!(p.next_chord_id() > ChordId(5), "fremde Kennung reserviert");
        edit.revert_project(&mut p);
        assert_eq!(p.chords, before);
        assert!(edit.approx_bytes() >= 2 * size_of::<ChordEvent>());
    }

    #[test]
    fn chords_and_keys_can_share_one_step() {
        let mut p = project(&[]);
        let key = KeyChange {
            at: Tick(0),
            tonic: 7,
            mode: KeyMode::Major,
        };
        let mut edit = ChordEdit::new("x", &p, vec![ev(1, 0, 50, 2)]).expect("Edit");
        edit.keys = KeyEdit::new("x", &p, with_key(&p.keys, key));
        edit.apply_project(&mut p);
        assert_eq!((p.chords.len(), p.keys.len()), (1, 1));
        edit.revert_project(&mut p);
        assert!(p.chords.is_empty() && p.keys.is_empty());
    }

    #[test]
    fn keys_are_set_replaced_and_removed() {
        let key = |at, tonic| KeyChange {
            at: Tick(at),
            tonic,
            mode: KeyMode::Minor,
        };
        let keys = with_key(&with_key(&[], key(100, 1)), key(0, 2));
        let keys = with_key(&keys, key(100, 3));
        assert_eq!(keys, [key(0, 2), key(100, 3)]);
        assert_eq!(without_key(&keys, Tick(0)), [key(100, 3)]);
        let mut p = project(&[]);
        let edit = KeyEdit::new("x", &p, keys.clone()).expect("Edit");
        edit.apply_project(&mut p);
        assert_eq!(p.keys, keys);
        edit.revert_project(&mut p);
        assert!(p.keys.is_empty());
    }
}
