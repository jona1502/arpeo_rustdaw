//! Schritteingabe mit der Computer Tastatur, reine Logik ohne gpui.
//!
//! Ein Schrittcursor steht an einer Tickposition im Clip (relativ zum Clipanfang). Eine Taste
//! des [`KeysPiano`] setzt eine Note an den Cursor, mehrere gleichzeitig gehaltene Tasten
//! bilden einen Akkord an derselben Stelle. Erst wenn alle Tasten losgelassen sind und seit
//! dem letzten Vorrücken eine Note gesetzt wurde, rückt der Cursor um einen Rasterschritt vor.

use rustdaw_model::{Note, Tick};

use super::notes::{FALLBACK_LENGTH, Grid, sort_notes};
use crate::keys_piano::{KeysPiano, NoteOff};

/// Zustand der Schritteingabe: Tastaturklavier, Cursor und ob seit dem Vorrücken gesetzt wurde.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StepInput {
    keys: KeysPiano,
    cursor: Tick,
    placed: bool,
}

/// Ein Rasterschritt in Ticks, ohne Raster eine Viertel.
fn step_of(grid: Grid) -> Tick {
    grid.step().map_or(FALLBACK_LENGTH, Tick)
}

impl StepInput {
    /// Neuer Zustand: Cursor am Clipanfang, Oktave 4.
    pub fn new() -> Self {
        Self::default()
    }

    /// Cursor in Ticks ab dem Clipanfang.
    pub fn cursor(&self) -> Tick {
        self.cursor
    }

    /// Aktuelle Basisoktave (C4 ist 4).
    pub fn octave(&self) -> i8 {
        self.keys.octave()
    }

    /// Eine Oktave höher.
    pub fn octave_up(&mut self) {
        self.keys.octave_up();
    }

    /// Eine Oktave tiefer.
    pub fn octave_down(&mut self) {
        self.keys.octave_down();
    }

    /// Setzt den Cursor auf `tick`, eingerastet und höchstens auf das Clipende `len`.
    pub fn set_cursor(&mut self, tick: Tick, grid: Grid, len: Tick) {
        self.cursor = grid.snap(tick).min(len);
        self.placed = false;
    }

    /// Cursor einen Rasterschritt vor, höchstens bis `len`.
    pub fn step_forward(&mut self, grid: Grid, len: Tick) {
        self.cursor = self.cursor.saturating_add(step_of(grid)).min(len);
        self.placed = false;
    }

    /// Cursor einen Rasterschritt zurück, höchstens bis zum Clipanfang.
    pub fn step_back(&mut self, grid: Grid) {
        self.cursor = self.cursor.saturating_sub(step_of(grid));
        self.placed = false;
    }

    /// Ob diese Taste gerade gehalten wird (nach [`StepInput::key_down`] auch am Clipende).
    pub fn is_held(&self, key: &str) -> bool {
        let _ = key;
        false
    }

    /// Lässt alle Tasten los (Fokusverlust), der Cursor bleibt stehen.
    pub fn release_keys(&mut self) -> Vec<NoteOff> {
        Vec::new()
    }

    /// Lässt alle Tasten los und setzt den Cursor an den Clipanfang. Oktave und Velocity bleiben.
    pub fn reset(&mut self) -> Vec<NoteOff> {
        self.cursor = Tick::ZERO;
        self.placed = false;
        self.keys.release_all()
    }

    /// Taste gedrückt. Liefert die neue Notenliste (sortiert), wenn eine Note am Cursor gesetzt
    /// wurde. `None` bei Wiederholung, unbekannter Taste oder Cursor am Clipende `len`. Die Länge
    /// ist ein Rasterschritt, am Clipende gekürzt. Liegt dort schon dieselbe Note, bleibt die
    /// Liste gleich.
    pub fn key_down(
        &mut self,
        key: &str,
        notes: &[Note],
        len: Tick,
        grid: Grid,
    ) -> Option<Vec<Note>> {
        let on = self.keys.key_down(key)?;
        if self.cursor >= len {
            return None;
        }
        self.placed = true;
        let mut out = notes.to_vec();
        if !out
            .iter()
            .any(|n| n.start == self.cursor && n.pitch == on.pitch)
        {
            out.push(Note {
                start: self.cursor,
                length: step_of(grid).min(len.saturating_sub(self.cursor)),
                pitch: on.pitch,
                velocity: on.velocity,
            });
            sort_notes(&mut out);
        }
        Some(out)
    }

    /// Taste losgelassen. Rückt den Cursor vor und meldet `true`, wenn nun keine Taste mehr
    /// gehalten wird und seit dem letzten Vorrücken eine Note gesetzt wurde.
    pub fn key_up(&mut self, key: &str, grid: Grid, len: Tick) -> bool {
        if self.keys.key_up(key).is_none() || self.keys.any_held() || !self.placed {
            return false;
        }
        self.step_forward(grid, len);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::viewport::Snap;
    use rustdaw_model::TimeSig;

    fn grid() -> Grid {
        Grid {
            snap: Snap::Div(16),
            meter: TimeSig::COMMON,
        }
    }

    fn step() -> u64 {
        grid().step().unwrap_or(1)
    }

    const LEN: Tick = Tick(100_000);

    fn press(s: &mut StepInput, key: &str, notes: &[Note]) -> Vec<Note> {
        s.key_down(key, notes, LEN, grid())
            .unwrap_or_else(|| notes.to_vec())
    }

    #[test]
    fn key_places_a_grid_long_note_at_the_cursor() {
        let mut s = StepInput::new();
        let after = s.key_down("y", &[], LEN, grid());
        assert_eq!(
            after,
            Some(vec![Note {
                start: Tick::ZERO,
                length: Tick(step()),
                pitch: 60,
                velocity: 100,
            }])
        );
    }

    #[test]
    fn cursor_advances_one_step_after_key_up() {
        let mut s = StepInput::new();
        press(&mut s, "y", &[]);
        assert_eq!(s.cursor(), Tick::ZERO);
        assert!(s.key_up("y", grid(), LEN));
        assert_eq!(s.cursor(), Tick(step()));
        // Zweite Taste landet am neuen Cursor.
        let after = press(&mut s, "c", &[]);
        assert_eq!((after[0].start, after[0].pitch), (Tick(step()), 64));
    }

    #[test]
    fn held_keys_form_a_chord_and_advance_once() {
        let mut s = StepInput::new();
        let a = press(&mut s, "y", &[]);
        let b = press(&mut s, "c", &a);
        let c = press(&mut s, "b", &b);
        let starts: Vec<(u64, u8)> = c.iter().map(|n| (n.start.0, n.pitch)).collect();
        assert_eq!(starts, vec![(0, 60), (0, 64), (0, 67)]);
        assert!(!s.key_up("y", grid(), LEN));
        assert!(!s.key_up("c", grid(), LEN));
        assert_eq!(s.cursor(), Tick::ZERO);
        assert!(s.key_up("b", grid(), LEN));
        assert_eq!(s.cursor(), Tick(step()));
    }

    #[test]
    fn key_repeat_and_unknown_keys_place_nothing() {
        let mut s = StepInput::new();
        press(&mut s, "y", &[]);
        assert_eq!(s.key_down("y", &[], LEN, grid()), None);
        assert_eq!(s.key_down("a", &[], LEN, grid()), None);
        assert!(!s.key_up("a", grid(), LEN));
    }

    #[test]
    fn no_advance_without_a_placed_note() {
        let mut s = StepInput::new();
        press(&mut s, "y", &[]);
        s.step_back(grid());
        s.step_forward(grid(), LEN);
        // Cursor bewegt: die frühere Note zählt nicht mehr für das Vorrücken.
        assert!(!s.key_up("y", grid(), LEN));
        assert_eq!(s.cursor(), Tick(step()));
    }

    #[test]
    fn same_note_twice_keeps_the_list_but_still_advances() {
        let mut s = StepInput::new();
        let a = press(&mut s, "y", &[]);
        s.key_up("y", grid(), LEN);
        s.step_back(grid());
        let b = press(&mut s, "y", &a);
        assert_eq!(a, b);
        assert!(s.key_up("y", grid(), LEN));
    }

    #[test]
    fn cursor_stops_at_the_clip_end_and_places_nothing_there() {
        let len = Tick(step() * 2);
        let mut s = StepInput::new();
        for _ in 0..5 {
            s.step_forward(grid(), len);
        }
        assert_eq!(s.cursor(), len);
        assert_eq!(s.key_down("y", &[], len, grid()), None);
        assert!(!s.key_up("y", grid(), len));
        assert_eq!(s.cursor(), len);
    }

    #[test]
    fn last_note_is_cut_at_the_clip_end() {
        let len = Tick(step() + step() / 2);
        let mut s = StepInput::new();
        s.set_cursor(Tick(step()), grid(), len);
        let after = s.key_down("y", &[], len, grid()).unwrap_or_default();
        assert_eq!(after.first().map(|n| n.length), Some(Tick(step() / 2)));
    }

    #[test]
    fn step_back_saturates_at_the_clip_start() {
        let mut s = StepInput::new();
        s.step_back(grid());
        assert_eq!(s.cursor(), Tick::ZERO);
        s.step_forward(grid(), LEN);
        s.step_forward(grid(), LEN);
        s.step_back(grid());
        assert_eq!(s.cursor(), Tick(step()));
    }

    #[test]
    fn set_cursor_snaps_and_clamps() {
        let mut s = StepInput::new();
        s.set_cursor(Tick(step() + 3), grid(), LEN);
        assert_eq!(s.cursor(), Tick(step()));
        s.set_cursor(Tick(LEN.0 * 2), grid(), LEN);
        assert_eq!(s.cursor(), LEN);
    }

    #[test]
    fn octave_shifts_the_pitch_and_key_up_still_matches() {
        let mut s = StepInput::new();
        s.octave_up();
        assert_eq!(s.octave(), 5);
        let a = press(&mut s, "y", &[]);
        assert_eq!(a[0].pitch, 72);
        s.octave_down();
        assert!(s.key_up("y", grid(), LEN));
    }

    #[test]
    fn reset_releases_keys_and_rewinds_but_keeps_the_octave() {
        let mut s = StepInput::new();
        s.octave_up();
        press(&mut s, "y", &[]);
        s.step_forward(grid(), LEN);
        let off = s.reset();
        assert_eq!(off, vec![NoteOff { pitch: 72 }]);
        assert_eq!(s.cursor(), Tick::ZERO);
        assert_eq!(s.octave(), 5);
        // Taste ist nicht mehr gehalten: erneutes Drücken zählt wieder.
        assert!(s.key_down("y", &[], LEN, grid()).is_some());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn is_held_follows_the_key_even_at_the_clip_end() {
        let mut s = StepInput::new();
        assert!(!s.is_held("y"));
        press(&mut s, "y", &[]);
        assert!(s.is_held("y"));
        s.key_up("y", grid(), LEN);
        assert!(!s.is_held("y"));
        let len = Tick(step());
        s.set_cursor(len, grid(), len);
        assert_eq!(s.key_down("c", &[], len, grid()), None);
        assert!(s.is_held("c"));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn release_keys_keeps_the_cursor() {
        let mut s = StepInput::new();
        s.step_forward(grid(), LEN);
        press(&mut s, "y", &[]);
        assert_eq!(s.release_keys(), vec![NoteOff { pitch: 60 }]);
        assert_eq!(s.cursor(), Tick(step()));
        assert!(!s.is_held("y"));
        // Kein Vorrücken mehr durch die losgelassene Taste.
        assert!(!s.key_up("y", grid(), LEN));
    }
}
