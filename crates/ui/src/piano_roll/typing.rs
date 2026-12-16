//! Computer Tastatur als Klavier mit Aufnahme, reine Logik ohne gpui.
//!
//! Die Belegung (QWERTZ, zwei Reihen, Oktave, Velocity) kommt von [`KeysPiano`]. Dieses Modul
//! ergänzt die Steuertasten ([`TypingControl`]), die Umrechnung der Songposition in Ticks im Clip
//! ([`clip_local`], [`clip_clamped`]) und die [`RecordSession`]: Sie paart Tastendruck und
//! Loslassen zu Noten (Beginn und Länge in Clip Ticks) für einen Aufnahmedurchlauf, der als ein
//! Undo Schritt endet. Es klingt noch nichts, die Engine spielt noch keine Noten.

use rustdaw_model::{Note, Tick};

use super::notes::{Grid, sort_notes};
use crate::keys_piano::KeysPiano;

/// Steuertaste des Tastaturklaviers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TypingControl {
    /// Eine Oktave höher.
    OctaveUp,
    /// Eine Oktave tiefer.
    OctaveDown,
    /// Velocity erhöhen.
    VelocityUp,
    /// Velocity senken.
    VelocityDown,
}

/// Steuertaste zu einem gpui Tastennamen. Klaviertasten sind es nie.
pub fn control_of(key: &str) -> Option<TypingControl> {
    match key {
        "up" => Some(TypingControl::OctaveUp),
        "down" => Some(TypingControl::OctaveDown),
        "pageup" => Some(TypingControl::VelocityUp),
        "pagedown" => Some(TypingControl::VelocityDown),
        _ => None,
    }
}

/// Wendet eine Steuertaste auf das Tastaturklavier an.
pub fn apply_control(keys: &mut KeysPiano, control: TypingControl) {
    match control {
        TypingControl::OctaveUp => keys.octave_up(),
        TypingControl::OctaveDown => keys.octave_down(),
        TypingControl::VelocityUp => keys.velocity_up(),
        TypingControl::VelocityDown => keys.velocity_down(),
    }
}

/// Ob Tastendrücke aufgenommen werden: Tastaturklavier an, Wiedergabe läuft, Aufnahme scharf
/// und ein MIDI Clip offen.
pub fn is_recording(typing: bool, playing: bool, armed: bool, clip_open: bool) -> bool {
    typing && playing && armed && clip_open
}

/// Hinweistext der Kopfleiste bei eingeschaltetem Tastaturklavier.
pub fn hint_text(playing: bool, armed: bool, recording: bool, ignored: bool) -> String {
    let mut parts = vec!["Ton folgt, sobald die Engine Noten spielt"];
    if recording {
        parts.push("Aufnahme läuft");
    } else if playing && !armed {
        parts.push("Aufnahmeknopf scharf schalten, um aufzunehmen");
    }
    if ignored {
        parts.push("Note außerhalb des Clips ignoriert");
    }
    parts.join(" · ")
}

/// Position im Clip in Ticks, `None` vor dem Clipanfang oder ab dem Clipende.
pub fn clip_local(playhead: Tick, clip_start: Tick, clip_len: Tick) -> Option<Tick> {
    let local = playhead.0.checked_sub(clip_start.0)?;
    (local < clip_len.0).then_some(Tick(local))
}

/// Position im Clip in Ticks, auf `0..=clip_len` begrenzt (für das Loslassen).
pub fn clip_clamped(playhead: Tick, clip_start: Tick, clip_len: Tick) -> Tick {
    playhead.saturating_sub(clip_start).min(clip_len)
}

/// Eine gehaltene Taste der Aufnahme.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Held {
    pitch: u8,
    velocity: u8,
    start: Tick,
}

/// Ein Aufnahmedurchlauf: von Wiedergabestart bis Stop oder bis die Tastatur aus ist.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordSession {
    before: Vec<Note>,
    done: Vec<Note>,
    held: Vec<Held>,
    last: Tick,
    ignored: bool,
}

/// Länge einer fertigen Note: von `start` bis `at`, mindestens ein Rasterschritt, wenn das
/// Quantisieren den Beginn hinter das Ende geschoben hat, und nie über das Clipende hinaus.
fn note_length(start: Tick, at: Tick, clip_len: Tick, grid: Grid) -> Tick {
    let raw = if at > start {
        at.saturating_sub(start)
    } else {
        grid.min_length()
    };
    raw.min(clip_len.saturating_sub(start)).max(Tick(1))
}

impl RecordSession {
    /// Neuer Durchlauf über den Noten `before`, wie sie beim Start im Clip standen.
    pub fn new(before: Vec<Note>) -> Self {
        Self {
            before,
            done: Vec::new(),
            held: Vec::new(),
            last: Tick::ZERO,
            ignored: false,
        }
    }

    /// Ob eine Note außerhalb des Clips verworfen wurde (für einen Hinweis).
    pub fn ignored(&self) -> bool {
        self.ignored
    }

    /// Ob noch eine Taste gehalten wird.
    pub fn any_held(&self) -> bool {
        !self.held.is_empty()
    }

    /// Taste gedrückt bei `at` (Clip Ticks, `None` außerhalb des Clips). `false`, wenn die Note
    /// verworfen wurde. `quantize` rastet nur den Beginn aufs Raster.
    pub fn note_on(
        &mut self,
        pitch: u8,
        velocity: u8,
        at: Option<Tick>,
        clip_len: Tick,
        grid: Grid,
        quantize: bool,
    ) -> bool {
        let start = at.map(|t| if quantize { grid.snap(t) } else { t });
        let Some(start) = start.filter(|s| *s < clip_len) else {
            self.ignored = true;
            return false;
        };
        // Dieselbe Tonhöhe noch gehalten (zwei Tasten, Oktavwechsel): die alte Note endet jetzt.
        self.close(pitch, start, clip_len, grid);
        self.last = self.last.max(at.unwrap_or(start));
        self.held.push(Held {
            pitch,
            velocity,
            start,
        });
        true
    }

    /// Taste losgelassen bei `at` (Clip Ticks, auf das Clipende begrenzt).
    pub fn note_off(&mut self, pitch: u8, at: Tick, clip_len: Tick, grid: Grid) {
        self.close(pitch, at.min(clip_len), clip_len, grid);
    }

    /// Meldet die aktuelle Position. Springt sie zurück (Schleife, Seek), enden die gehaltenen
    /// Noten an der letzten Position.
    pub fn advance(&mut self, at: Tick, clip_len: Tick, grid: Grid) {
        if at < self.last {
            self.release_all(self.last, clip_len, grid);
        }
        self.last = at;
    }

    /// Beendet alle gehaltenen Noten bei `at`.
    pub fn release_all(&mut self, at: Tick, clip_len: Tick, grid: Grid) {
        let at = at.min(clip_len);
        for held in std::mem::take(&mut self.held) {
            self.done.push(Note {
                start: held.start,
                length: note_length(held.start, at, clip_len, grid),
                pitch: held.pitch,
                velocity: held.velocity,
            });
        }
    }

    /// Beendet die gehaltene Note dieser Tonhöhe, falls es sie gibt.
    fn close(&mut self, pitch: u8, at: Tick, clip_len: Tick, grid: Grid) {
        let Some(i) = self.held.iter().position(|h| h.pitch == pitch) else {
            return;
        };
        let held = self.held.remove(i);
        self.done.push(Note {
            start: held.start,
            length: note_length(held.start, at, clip_len, grid),
            pitch,
            velocity: held.velocity,
        });
    }

    /// Noten für die Anzeige: Ausgangsnoten, fertige und noch gehaltene Noten (bis `at`).
    pub fn preview(&self, at: Tick) -> Vec<Note> {
        let mut out = self.before.clone();
        out.extend_from_slice(&self.done);
        out.extend(self.held.iter().map(|h| Note {
            start: h.start,
            length: at.saturating_sub(h.start).max(Tick(1)),
            pitch: h.pitch,
            velocity: h.velocity,
        }));
        sort_notes(&mut out);
        out
    }

    /// Schließt den Durchlauf bei `at` ab. `Some((vorher, nachher))`, wenn Noten entstanden sind.
    pub fn finish(
        mut self,
        at: Tick,
        clip_len: Tick,
        grid: Grid,
    ) -> Option<(Vec<Note>, Vec<Note>)> {
        self.release_all(at, clip_len, grid);
        if self.done.is_empty() {
            return None;
        }
        let mut after = self.before.clone();
        after.extend_from_slice(&self.done);
        sort_notes(&mut after);
        Some((self.before, after))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::viewport::Snap;
    use rustdaw_model::TimeSig;

    const LEN: Tick = Tick(7680);

    fn grid() -> Grid {
        Grid {
            snap: Snap::Div(16),
            meter: TimeSig::COMMON,
        }
    }

    fn step() -> u64 {
        grid().step().unwrap_or(1)
    }

    fn note(start: u64, length: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity: 100,
        }
    }

    fn session() -> RecordSession {
        RecordSession::new(Vec::new())
    }

    fn on(s: &mut RecordSession, pitch: u8, at: u64, quantize: bool) -> bool {
        s.note_on(pitch, 100, Some(Tick(at)), LEN, grid(), quantize)
    }

    fn off(s: &mut RecordSession, pitch: u8, at: u64) {
        s.note_off(pitch, Tick(at), LEN, grid());
    }

    fn done(s: RecordSession, at: u64) -> Vec<Note> {
        s.finish(Tick(at), LEN, grid())
            .map(|(_, a)| a)
            .unwrap_or_default()
    }

    #[test]
    fn recording_needs_all_four_conditions() {
        assert!(is_recording(true, true, true, true));
        assert!(!is_recording(false, true, true, true));
        assert!(!is_recording(true, false, true, true));
        assert!(!is_recording(true, true, false, true));
        assert!(!is_recording(true, true, true, false));
    }

    #[test]
    fn hint_says_no_sound_and_names_the_recording_state() {
        let idle = hint_text(false, false, false, false);
        assert!(idle.contains("Ton folgt, sobald die Engine Noten spielt"));
        assert!(!idle.contains("Aufnahme"));
        assert!(hint_text(true, true, true, false).contains("Aufnahme läuft"));
        assert!(hint_text(true, false, false, false).contains("scharf"));
        // Scharf, aber Wiedergabe steht: kein Hinweis auf eine laufende Aufnahme.
        assert!(!hint_text(false, true, false, false).contains("läuft"));
        assert!(hint_text(true, true, true, true).contains("außerhalb des Clips ignoriert"));
    }

    #[test]
    fn control_keys_map_to_octave_and_velocity() {
        assert_eq!(control_of("up"), Some(TypingControl::OctaveUp));
        assert_eq!(control_of("down"), Some(TypingControl::OctaveDown));
        assert_eq!(control_of("pageup"), Some(TypingControl::VelocityUp));
        assert_eq!(control_of("pagedown"), Some(TypingControl::VelocityDown));
        // Klaviertasten (auch Y und Z des QWERTZ Layouts) sind keine Steuertasten.
        for key in ["y", "z", "c", "v", "x", "s", "q"] {
            assert_eq!(control_of(key), None, "{key}");
        }
    }

    #[test]
    fn controls_change_octave_and_velocity_within_limits() {
        let mut keys = KeysPiano::new();
        apply_control(&mut keys, TypingControl::OctaveUp);
        assert_eq!(keys.octave(), 5);
        apply_control(&mut keys, TypingControl::OctaveDown);
        apply_control(&mut keys, TypingControl::OctaveDown);
        assert_eq!(keys.octave(), 3);
        apply_control(&mut keys, TypingControl::VelocityDown);
        assert_eq!(keys.velocity(), 90);
        apply_control(&mut keys, TypingControl::VelocityUp);
        apply_control(&mut keys, TypingControl::VelocityUp);
        assert_eq!(keys.velocity(), 110);
        for _ in 0..30 {
            apply_control(&mut keys, TypingControl::VelocityUp);
        }
        assert_eq!(keys.velocity(), 127);
    }

    #[test]
    fn qwertz_keys_play_the_expected_pitches() {
        let mut keys = KeysPiano::new();
        // Y ist das tiefste C (QWERTZ), Z liegt in der oberen Reihe (H der Oktave darüber).
        assert_eq!(keys.key_down("y").map(|n| n.pitch), Some(60));
        assert_eq!(keys.key_down("z").map(|n| n.pitch), Some(81));
        apply_control(&mut keys, TypingControl::OctaveUp);
        assert_eq!(keys.key_down("c").map(|n| n.pitch), Some(76));
    }

    #[test]
    fn clip_local_is_relative_and_strict() {
        let (start, len) = (Tick(1000), Tick(500));
        assert_eq!(clip_local(Tick(999), start, len), None);
        assert_eq!(clip_local(Tick(1000), start, len), Some(Tick(0)));
        assert_eq!(clip_local(Tick(1499), start, len), Some(Tick(499)));
        assert_eq!(clip_local(Tick(1500), start, len), None);
    }

    #[test]
    fn clip_clamped_stays_inside_the_clip() {
        let (start, len) = (Tick(1000), Tick(500));
        assert_eq!(clip_clamped(Tick(10), start, len), Tick(0));
        assert_eq!(clip_clamped(Tick(1200), start, len), Tick(200));
        assert_eq!(clip_clamped(Tick(9000), start, len), Tick(500));
    }

    #[test]
    fn on_and_off_become_start_and_length() {
        let mut s = session();
        assert!(on(&mut s, 60, 100, false));
        off(&mut s, 60, 340);
        assert_eq!(done(s, 400), vec![note(100, 240, 60)]);
    }

    #[test]
    fn chords_and_overlaps_are_paired_per_pitch_and_sorted() {
        let mut s = session();
        on(&mut s, 64, 10, false);
        on(&mut s, 60, 20, false);
        off(&mut s, 64, 100);
        off(&mut s, 60, 200);
        assert_eq!(done(s, 300), vec![note(10, 90, 64), note(20, 180, 60)]);
    }

    #[test]
    fn quantize_snaps_only_the_start() {
        let mut s = session();
        let raw = step() + step() / 2 + 1;
        assert!(on(&mut s, 60, raw, true));
        off(&mut s, 60, raw + 100);
        let notes = done(s, raw + 200);
        assert_eq!(notes[0].start, Tick(step() * 2));
        // Das Ende bleibt, wo die Taste losgelassen wurde, aber nie eine Länge unter einem Schritt.
        assert!(notes[0].length.0 >= 1);
        let mut s = session();
        on(&mut s, 60, raw, false);
        off(&mut s, 60, raw + 100);
        let notes = done(s, raw + 200);
        assert_eq!((notes[0].start, notes[0].length), (Tick(raw), Tick(100)));
    }

    #[test]
    fn quantized_start_after_the_release_gets_one_grid_step() {
        let mut s = session();
        let raw = step() + step() / 2 + 1;
        on(&mut s, 60, raw, true);
        off(&mut s, 60, raw + 1);
        assert_eq!(done(s, raw + 50), vec![note(step() * 2, step(), 60)]);
    }

    #[test]
    fn notes_outside_the_clip_are_ignored_and_flagged() {
        let mut s = session();
        assert!(!s.note_on(60, 100, None, LEN, grid(), false));
        assert!(s.ignored());
        // Das Loslassen einer verworfenen Note erzeugt nichts.
        off(&mut s, 60, 50);
        assert_eq!(s.finish(Tick(100), LEN, grid()), None);
    }

    #[test]
    fn quantizing_past_the_clip_end_is_ignored() {
        let mut s = session();
        assert!(!on(&mut s, 60, LEN.0 - 1, true));
        assert!(s.ignored());
    }

    #[test]
    fn a_repeated_pitch_closes_the_earlier_note() {
        let mut s = session();
        on(&mut s, 60, 0, false);
        on(&mut s, 60, 100, false);
        off(&mut s, 60, 150);
        assert_eq!(done(s, 200), vec![note(0, 100, 60), note(100, 50, 60)]);
    }

    #[test]
    fn finish_closes_held_notes_at_the_end_position() {
        let mut s = session();
        on(&mut s, 60, 100, false);
        assert!(s.any_held());
        assert_eq!(done(s, 400), vec![note(100, 300, 60)]);
    }

    #[test]
    fn release_is_clamped_at_the_clip_end() {
        let mut s = session();
        on(&mut s, 60, LEN.0 - 100, false);
        off(&mut s, 60, LEN.0 + 5000);
        assert_eq!(done(s, LEN.0), vec![note(LEN.0 - 100, 100, 60)]);
    }

    #[test]
    fn a_backward_jump_ends_held_notes_at_the_last_position() {
        let mut s = session();
        on(&mut s, 60, 100, false);
        s.advance(Tick(500), LEN, grid());
        s.advance(Tick(20), LEN, grid());
        assert!(!s.any_held());
        assert_eq!(done(s, 20), vec![note(100, 400, 60)]);
    }

    #[test]
    fn nothing_recorded_gives_no_edit() {
        assert_eq!(session().finish(Tick(100), LEN, grid()), None);
    }

    #[test]
    fn finish_returns_before_and_after_with_existing_notes_kept() {
        let existing = vec![note(0, 50, 72)];
        let mut s = RecordSession::new(existing.clone());
        on(&mut s, 60, 100, false);
        off(&mut s, 60, 200);
        let (before, after) = s.finish(Tick(300), LEN, grid()).expect("edit");
        assert_eq!(before, existing);
        assert_eq!(after, vec![note(0, 50, 72), note(100, 100, 60)]);
    }

    #[test]
    fn preview_shows_held_notes_up_to_the_position() {
        let mut s = RecordSession::new(vec![note(0, 50, 72)]);
        on(&mut s, 60, 100, false);
        assert_eq!(
            s.preview(Tick(160)),
            vec![note(0, 50, 72), note(100, 60, 60)]
        );
        // Direkt nach dem Druck ist die Note mindestens einen Tick lang.
        assert_eq!(s.preview(Tick(100))[1].length, Tick(1));
    }
}
