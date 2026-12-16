//! Computer Tastatur als Klavier: reine Zustandslogik ohne gpui.
//!
//! Tastennamen sind die von gpui (`Keystroke::key`): Kleinbuchstaben, Satzzeichen und
//! Umlaute als das Zeichen selbst ("y", ",", "ö"). Die Belegung folgt dem deutschen
//! QWERTZ Layout. Konvention: MIDI 60 ist C4. Noten gehen noch nicht an die Engine.

/// Tonhöhe und Anschlagstärke einer gedrückten Taste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteOn {
    /// MIDI Tonhöhe 0..=127.
    pub pitch: u8,
    /// Anschlagstärke 1..=127.
    pub velocity: u8,
}

/// Tonhöhe einer losgelassenen Taste.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteOff {
    /// MIDI Tonhöhe 0..=127, die beim Drücken galt.
    pub pitch: u8,
}

/// Untere Reihe, ab C der Basisoktave.
const LOWER: [&str; 17] = [
    "y", "s", "x", "d", "c", "v", "g", "b", "h", "n", "j", "m", ",", "l", ".", "ö", "-",
];
/// Obere Reihe, eine Oktave höher.
const UPPER: [&str; 17] = [
    "q", "2", "w", "3", "e", "r", "5", "t", "6", "z", "7", "u", "i", "9", "o", "0", "p",
];
/// Kleinste Oktave (Basis MIDI 0).
const OCTAVE_MIN: i8 = -1;
/// Größte Oktave, damit die höchste Taste (Basis + 28) noch ≤ 127 bleibt.
const OCTAVE_MAX: i8 = 7;

/// Zustand des Tastaturklaviers: Oktave, Velocity und gehaltene Tasten.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeysPiano {
    octave: i8,
    velocity: u8,
    held: Vec<(String, u8)>,
}

impl Default for KeysPiano {
    fn default() -> Self {
        Self {
            octave: 4,
            velocity: 100,
            held: Vec::new(),
        }
    }
}

impl KeysPiano {
    /// Neuer Zustand: untere Reihe beginnt bei C4 (MIDI 60), Velocity 100.
    pub fn new() -> Self {
        Self::default()
    }

    /// Aktuelle Basisoktave (C4 ist 4, MIDI 60).
    pub fn octave(&self) -> i8 {
        self.octave
    }

    /// Aktuelle Velocity 1..=127.
    pub fn velocity(&self) -> u8 {
        self.velocity
    }

    /// Eine Oktave tiefer, unten geklemmt.
    pub fn octave_down(&mut self) {
        self.octave = (self.octave - 1).max(OCTAVE_MIN);
    }

    /// Eine Oktave höher, oben geklemmt.
    pub fn octave_up(&mut self) {
        self.octave = (self.octave + 1).min(OCTAVE_MAX);
    }

    /// Velocity um 10 senken, mindestens 1.
    pub fn velocity_down(&mut self) {
        self.velocity = self.velocity.saturating_sub(10).max(1);
    }

    /// Velocity um 10 erhöhen, höchstens 127.
    pub fn velocity_up(&mut self) {
        self.velocity = self.velocity.saturating_add(10).min(127);
    }

    /// Setzt die Velocity, geklemmt auf 1..=127.
    pub fn set_velocity(&mut self, velocity: u8) {
        self.velocity = velocity.clamp(1, 127);
    }

    /// Taste gedrückt. `None` bei Wiederholung, unbekannter Taste oder Ton außerhalb 0..=127.
    pub fn key_down(&mut self, key: &str) -> Option<NoteOn> {
        if self.held.iter().any(|(k, _)| k == key) {
            return None;
        }
        let pitch = self.pitch_of(key)?;
        self.held.push((key.to_string(), pitch));
        Some(NoteOn {
            pitch,
            velocity: self.velocity,
        })
    }

    /// Taste losgelassen. Liefert die Tonhöhe vom Drücken, auch nach Oktavwechsel.
    pub fn key_up(&mut self, key: &str) -> Option<NoteOff> {
        let i = self.held.iter().position(|(k, _)| k == key)?;
        let (_, pitch) = self.held.remove(i);
        Some(NoteOff { pitch })
    }

    /// Ob noch eine Taste gehalten wird.
    pub fn any_held(&self) -> bool {
        !self.held.is_empty()
    }

    /// Ob genau diese Taste gerade gehalten wird.
    pub fn is_held(&self, key: &str) -> bool {
        self.held.iter().any(|(k, _)| k == key)
    }

    /// Tonhöhen der gehaltenen Tasten, so wie sie beim Drücken galten (für die Anzeige).
    pub fn held_pitches(&self) -> Vec<u8> {
        Vec::new()
    }

    /// Lässt alle gehaltenen Tasten los (Fokusverlust) und liefert ihre Tonhöhen.
    pub fn release_all(&mut self) -> Vec<NoteOff> {
        self.held
            .drain(..)
            .map(|(_, pitch)| NoteOff { pitch })
            .collect()
    }

    fn pitch_of(&self, key: &str) -> Option<u8> {
        let offset = match LOWER.iter().position(|k| *k == key) {
            Some(i) => i,
            None => UPPER.iter().position(|k| *k == key)? + 12,
        };
        let pitch = i32::from(self.octave + 1) * 12 + i32::try_from(offset).ok()?;
        u8::try_from(pitch).ok().filter(|p| *p <= 127)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn down(p: &mut KeysPiano, k: &str) -> Option<u8> {
        p.key_down(k).map(|n| n.pitch)
    }

    #[test]
    fn default_starts_at_c4() {
        let mut p = KeysPiano::new();
        assert_eq!(p.velocity(), 100);
        assert_eq!(down(&mut p, "y"), Some(60));
        assert_eq!(down(&mut p, "s"), Some(61));
        assert_eq!(down(&mut p, "-"), Some(76));
        assert_eq!(down(&mut p, "q"), Some(72));
        assert_eq!(down(&mut p, "p"), Some(88));
    }

    #[test]
    fn unknown_key_and_repeat_give_none() {
        let mut p = KeysPiano::new();
        assert_eq!(down(&mut p, "a"), None);
        assert!(p.key_down("y").is_some());
        assert_eq!(p.key_down("y"), None);
        assert_eq!(p.key_up("a"), None);
    }

    #[test]
    fn key_up_returns_pitch_from_press() {
        let mut p = KeysPiano::new();
        p.key_down("y");
        p.octave_up();
        assert_eq!(p.key_up("y"), Some(NoteOff { pitch: 60 }));
        assert_eq!(p.key_up("y"), None);
        assert_eq!(down(&mut p, "y"), Some(72));
    }

    #[test]
    fn octave_is_clamped_and_out_of_range_keys_ignored() {
        let mut p = KeysPiano::new();
        for _ in 0..20 {
            p.octave_up();
        }
        assert_eq!(p.octave(), 7);
        assert_eq!(down(&mut p, "p"), Some(124));
        for _ in 0..20 {
            p.octave_down();
        }
        assert_eq!(p.octave(), -1);
        assert_eq!(down(&mut p, "y"), Some(0));
    }

    #[test]
    fn velocity_steps_are_clamped() {
        let mut p = KeysPiano::new();
        for _ in 0..20 {
            p.velocity_up();
        }
        assert_eq!(p.velocity(), 127);
        for _ in 0..20 {
            p.velocity_down();
        }
        assert_eq!(p.velocity(), 1);
        p.set_velocity(0);
        assert_eq!(p.velocity(), 1);
        p.set_velocity(200);
        assert_eq!(p.velocity(), 127);
        assert_eq!(p.key_down("y").map(|n| n.velocity), Some(127));
    }

    #[test]
    fn release_all_returns_held_pitches() {
        let mut p = KeysPiano::new();
        p.key_down("y");
        p.key_down("c");
        let off = p.release_all();
        assert_eq!(off, vec![NoteOff { pitch: 60 }, NoteOff { pitch: 64 }]);
        assert!(p.release_all().is_empty());
        assert!(p.key_down("y").is_some());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn held_pitches_keep_the_pitch_from_the_press() {
        let mut p = KeysPiano::new();
        assert!(p.held_pitches().is_empty());
        p.key_down("y");
        p.key_down("c");
        p.octave_up();
        assert_eq!(p.held_pitches(), vec![60, 64]);
        p.key_up("y");
        assert_eq!(p.held_pitches(), vec![64]);
    }
}
