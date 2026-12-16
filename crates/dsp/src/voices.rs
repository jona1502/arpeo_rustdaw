//! Stimmen Verwaltung mit fester Groesse, ohne Allokation nach `new`.
//!
//! Der Pool kennt nur Zustaende, keine Klangerzeugung. Der Aufrufer bekommt
//! gesagt, welche Stimme er fuer eine Note benutzen soll und wie.

/// Regel, welche Stimme bei Ueberlauf geklaut wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StealPolicy {
    /// Die aelteste Stimme, ausklingende zuerst.
    Oldest,
    /// Die leiseste ausklingende Stimme, sonst die aelteste.
    QuietestReleased,
}

/// Wie Noten auf Stimmen verteilt werden.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VoiceMode {
    /// Jede Note bekommt eine eigene Stimme.
    Poly,
    /// Nur eine Stimme, jede neue Note startet die Huellkurven neu.
    Mono,
    /// Nur eine Stimme, gebundene Noten aendern nur die Tonhoehe.
    Legato,
}

/// Was der Aufrufer mit der zugewiesenen Stimme tun soll.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AssignKind {
    /// Freie Stimme, normal starten.
    Fresh,
    /// Stimme war belegt und wurde geklaut, schnell ausblenden und neu starten.
    Stolen,
    /// Dieselbe Note klingt schon, Huellkurven neu anstossen.
    Retrigger,
    /// Gebundene Note, nur Tonhoehe aendern, Huellkurven weiterlaufen lassen.
    Legato,
}

/// Ergebnis von [`VoicePool::note_on`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Assign {
    pub voice: usize,
    pub kind: AssignKind,
}

/// Ergebnis von [`VoicePool::note_off`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoteOff {
    /// Keine passende Stimme.
    Ignored,
    /// Stimme ausklingen lassen.
    Release(usize),
    /// Das Sustain Pedal haelt die Stimme noch.
    Held(usize),
    /// Mono: eine frueher gehaltene Note klingt weiter.
    Retarget { voice: usize, note: u8 },
}

/// Zustand einer Stimme im Pool.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlotState {
    Free,
    /// Taste gedrueckt.
    Held,
    /// Taste losgelassen, Pedal haelt noch.
    Pedal,
    /// Klingt aus.
    Released,
}

/// Groesse des Notenstapels fuer Mono und Legato.
const STACK: usize = 16;

#[derive(Clone, Copy, Debug)]
struct Slot {
    state: SlotState,
    note: u8,
    /// Laufende Nummer des Starts, kleiner heisst aelter.
    age: u64,
    level: f32,
}

const EMPTY: Slot = Slot {
    state: SlotState::Free,
    note: 0,
    age: 0,
    level: 0.0,
};

/// Fester Pool mit `N` Stimmen (1 bis 64).
#[derive(Clone, Debug)]
pub struct VoicePool<const N: usize> {
    slots: [Slot; N],
    mode: VoiceMode,
    policy: StealPolicy,
    counter: u64,
    pedal: bool,
    /// Gehaltene Tasten in Spielreihenfolge fuer Mono und Legato.
    stack: [u8; STACK],
    stack_len: usize,
}

impl<const N: usize> VoicePool<N> {
    /// Neuer Pool, alle Stimmen frei.
    pub fn new(mode: VoiceMode, policy: StealPolicy) -> Self {
        const { assert!(N >= 1 && N <= 64, "VoicePool braucht 1 bis 64 Stimmen") };
        Self {
            slots: [EMPTY; N],
            mode,
            policy,
            counter: 0,
            pedal: false,
            stack: [0; STACK],
            stack_len: 0,
        }
    }

    /// Aendert die Verteilungsregel.
    pub fn set_mode(&mut self, mode: VoiceMode) {
        self.mode = mode;
        self.stack_len = 0;
    }

    /// Aendert die Klauregel.
    pub fn set_policy(&mut self, policy: StealPolicy) {
        self.policy = policy;
    }

    fn next_age(&mut self) -> u64 {
        self.counter = self.counter.wrapping_add(1);
        self.counter
    }

    /// Belegt eine Stimme.
    fn take(&mut self, voice: usize, note: u8) {
        let age = self.next_age();
        if let Some(s) = self.slots.get_mut(voice) {
            *s = Slot {
                state: SlotState::Held,
                note,
                age,
                level: 0.0,
            };
        }
    }

    /// Waehlt die Stimme, die bei Ueberlauf geklaut wird.
    fn steal_candidate(&self) -> usize {
        let fading = |s: &Slot| matches!(s.state, SlotState::Released | SlotState::Pedal);
        let mut best: Option<usize> = None;
        for (i, s) in self.slots.iter().enumerate() {
            if !fading(s) {
                continue;
            }
            best = match best {
                None => Some(i),
                Some(b) => {
                    let o = &self.slots[b];
                    let better = match self.policy {
                        StealPolicy::Oldest => s.age < o.age,
                        StealPolicy::QuietestReleased => {
                            s.level < o.level || (s.level == o.level && s.age < o.age)
                        }
                    };
                    if better { Some(i) } else { Some(b) }
                }
            };
        }
        if let Some(b) = best {
            return b;
        }
        // Alles gehalten, dann die aelteste Stimme.
        let mut oldest = 0;
        for (i, s) in self.slots.iter().enumerate() {
            if s.age < self.slots[oldest].age {
                oldest = i;
            }
        }
        oldest
    }

    /// Note an, liefert die zu nutzende Stimme.
    pub fn note_on(&mut self, note: u8) -> Assign {
        match self.mode {
            VoiceMode::Poly => self.note_on_poly(note),
            VoiceMode::Mono | VoiceMode::Legato => self.note_on_mono(note),
        }
    }

    fn note_on_poly(&mut self, note: u8) -> Assign {
        let same = self
            .slots
            .iter()
            .position(|s| s.state != SlotState::Free && s.note == note);
        if let Some(voice) = same {
            self.take(voice, note);
            return Assign {
                voice,
                kind: AssignKind::Retrigger,
            };
        }
        if let Some(voice) = self.slots.iter().position(|s| s.state == SlotState::Free) {
            self.take(voice, note);
            return Assign {
                voice,
                kind: AssignKind::Fresh,
            };
        }
        let voice = self.steal_candidate();
        self.take(voice, note);
        Assign {
            voice,
            kind: AssignKind::Stolen,
        }
    }

    fn stack_remove(&mut self, note: u8) {
        if let Some(pos) = self.stack[..self.stack_len].iter().position(|n| *n == note) {
            self.stack.copy_within(pos + 1..self.stack_len, pos);
            self.stack_len -= 1;
        }
    }

    fn note_on_mono(&mut self, note: u8) -> Assign {
        self.stack_remove(note);
        if self.stack_len == STACK {
            self.stack.copy_within(1..STACK, 0);
            self.stack_len -= 1;
        }
        self.stack[self.stack_len] = note;
        self.stack_len += 1;

        let prev = self.slots[0].state;
        let kind = match prev {
            SlotState::Free => AssignKind::Fresh,
            SlotState::Held if self.mode == VoiceMode::Legato => AssignKind::Legato,
            _ => AssignKind::Retrigger,
        };
        if kind == AssignKind::Legato {
            self.slots[0].note = note;
        } else {
            let level = self.slots[0].level;
            self.take(0, note);
            self.slots[0].level = level;
        }
        Assign { voice: 0, kind }
    }

    /// Note aus.
    pub fn note_off(&mut self, note: u8) -> NoteOff {
        match self.mode {
            VoiceMode::Poly => {
                let found = self
                    .slots
                    .iter()
                    .position(|s| s.state == SlotState::Held && s.note == note);
                match found {
                    Some(voice) => self.release_voice(voice),
                    None => NoteOff::Ignored,
                }
            }
            VoiceMode::Mono | VoiceMode::Legato => {
                self.stack_remove(note);
                let s = self.slots[0];
                if s.state != SlotState::Held || s.note != note {
                    return NoteOff::Ignored;
                }
                if self.stack_len > 0 {
                    let prev = self.stack[self.stack_len - 1];
                    self.slots[0].note = prev;
                    NoteOff::Retarget {
                        voice: 0,
                        note: prev,
                    }
                } else {
                    self.release_voice(0)
                }
            }
        }
    }

    /// Taste einer Stimme loslassen, je nach Pedal halten oder ausklingen.
    fn release_voice(&mut self, voice: usize) -> NoteOff {
        if self.pedal {
            self.slots[voice].state = SlotState::Pedal;
            NoteOff::Held(voice)
        } else {
            self.slots[voice].state = SlotState::Released;
            NoteOff::Release(voice)
        }
    }

    /// Sustain Pedal, liefert die Maske der Stimmen, die jetzt ausklingen sollen.
    pub fn sustain_pedal(&mut self, down: bool) -> u64 {
        self.pedal = down;
        let mut mask = 0u64;
        if !down {
            for (i, s) in self.slots.iter_mut().enumerate() {
                if s.state == SlotState::Pedal {
                    s.state = SlotState::Released;
                    mask |= 1 << i;
                }
            }
        }
        mask
    }

    /// Alle gehaltenen Noten loslassen, liefert die Maske der betroffenen Stimmen.
    pub fn all_notes_off(&mut self) -> u64 {
        self.stack_len = 0;
        let mut mask = 0u64;
        for (i, s) in self.slots.iter_mut().enumerate() {
            if matches!(s.state, SlotState::Held | SlotState::Pedal) {
                s.state = SlotState::Released;
                mask |= 1 << i;
            }
        }
        mask
    }

    /// Meldet eine Stimme als frei, etwa nach dem Ende der Huellkurve.
    pub fn mark_free(&mut self, voice: usize) {
        if let Some(s) = self.slots.get_mut(voice) {
            s.state = SlotState::Free;
            s.level = 0.0;
        }
    }

    /// Meldet den aktuellen Pegel einer Stimme fuer die Klauregel.
    pub fn set_level(&mut self, voice: usize, level: f32) {
        if let Some(s) = self.slots.get_mut(voice) {
            s.level = if level.is_finite() { level } else { 0.0 };
        }
    }

    /// Note einer belegten Stimme.
    pub fn note(&self, voice: usize) -> Option<u8> {
        self.slots
            .get(voice)
            .filter(|s| s.state != SlotState::Free)
            .map(|s| s.note)
    }

    /// Zustand einer Stimme, ausserhalb des Bereichs `Free`.
    pub fn state(&self, voice: usize) -> SlotState {
        self.slots.get(voice).map_or(SlotState::Free, |s| s.state)
    }

    /// `true`, wenn die Stimme frei ist.
    pub fn is_free(&self, voice: usize) -> bool {
        self.state(voice) == SlotState::Free
    }

    /// Anzahl belegter Stimmen.
    pub fn active_count(&self) -> usize {
        self.slots
            .iter()
            .filter(|s| s.state != SlotState::Free)
            .count()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(mode: VoiceMode) -> VoicePool<4> {
        VoicePool::new(mode, StealPolicy::Oldest)
    }

    #[test]
    fn fills_free_voices_first() {
        let mut p = pool(VoiceMode::Poly);
        let mut used = [false; 4];
        for n in 60..64 {
            let a = p.note_on(n);
            assert_eq!(a.kind, AssignKind::Fresh);
            assert!(!used[a.voice]);
            used[a.voice] = true;
        }
        assert_eq!(p.active_count(), 4);
    }

    #[test]
    fn steals_oldest_when_more_notes_than_voices() {
        let mut p = pool(VoiceMode::Poly);
        let first = p.note_on(60).voice;
        for n in 61..64 {
            p.note_on(n);
        }
        let a = p.note_on(70);
        assert_eq!(a.kind, AssignKind::Stolen);
        assert_eq!(a.voice, first);
        assert_eq!(p.note(first), Some(70));
        // Viele weitere Noten bleiben im Bereich.
        for n in 0..100u8 {
            let a = p.note_on(n);
            assert!(a.voice < 4);
        }
        assert_eq!(p.active_count(), 4);
    }

    #[test]
    fn steal_prefers_released_voices() {
        let mut p = pool(VoiceMode::Poly);
        for n in 60..64 {
            p.note_on(n);
        }
        // Die juengste Stimme loslassen, sie wird trotzdem zuerst geklaut.
        let released = match p.note_off(63) {
            NoteOff::Release(v) => v,
            other => panic!("{other:?}"),
        };
        let a = p.note_on(80);
        assert_eq!(a.voice, released);
        assert_eq!(a.kind, AssignKind::Stolen);
    }

    #[test]
    fn quietest_released_policy_picks_quietest() {
        let mut p: VoicePool<4> = VoicePool::new(VoiceMode::Poly, StealPolicy::QuietestReleased);
        let v: Vec<usize> = (60..64).map(|n| p.note_on(n).voice).collect();
        for n in 60..64 {
            p.note_off(n);
        }
        p.set_level(v[0], 0.5);
        p.set_level(v[1], 0.01);
        p.set_level(v[2], 0.3);
        p.set_level(v[3], 0.2);
        assert_eq!(p.note_on(90).voice, v[1]);
    }

    #[test]
    fn note_off_releases_the_right_voice() {
        let mut p = pool(VoiceMode::Poly);
        let a = p.note_on(60).voice;
        let b = p.note_on(64).voice;
        let c = p.note_on(67).voice;
        assert_eq!(p.note_off(64), NoteOff::Release(b));
        assert_eq!(p.state(b), SlotState::Released);
        assert_eq!(p.state(a), SlotState::Held);
        assert_eq!(p.state(c), SlotState::Held);
        assert_eq!(p.note_off(64), NoteOff::Ignored);
        assert_eq!(p.note_off(100), NoteOff::Ignored);
    }

    #[test]
    fn same_note_retriggers_same_voice() {
        let mut p = pool(VoiceMode::Poly);
        let a = p.note_on(60);
        p.note_on(64);
        let again = p.note_on(60);
        assert_eq!(again.voice, a.voice);
        assert_eq!(again.kind, AssignKind::Retrigger);
        assert_eq!(p.active_count(), 2);
    }

    #[test]
    fn mark_free_makes_voice_available() {
        let mut p = pool(VoiceMode::Poly);
        let a = p.note_on(60).voice;
        p.note_off(60);
        p.mark_free(a);
        assert!(p.is_free(a));
        assert_eq!(p.active_count(), 0);
        assert_eq!(p.note_on(61).kind, AssignKind::Fresh);
    }

    #[test]
    fn sustain_pedal_defers_release() {
        let mut p = pool(VoiceMode::Poly);
        let a = p.note_on(60).voice;
        let b = p.note_on(64).voice;
        assert_eq!(p.sustain_pedal(true), 0);
        assert_eq!(p.note_off(60), NoteOff::Held(a));
        assert_eq!(p.state(a), SlotState::Pedal);
        let mask = p.sustain_pedal(false);
        assert_eq!(mask, 1 << a);
        assert_eq!(p.state(a), SlotState::Released);
        assert_eq!(p.state(b), SlotState::Held);
    }

    #[test]
    fn retriggering_pedal_held_note_makes_it_held_again() {
        let mut p = pool(VoiceMode::Poly);
        p.sustain_pedal(true);
        let a = p.note_on(60).voice;
        p.note_off(60);
        let again = p.note_on(60);
        assert_eq!(again.voice, a);
        assert_eq!(p.sustain_pedal(false), 0);
        assert_eq!(p.state(a), SlotState::Held);
    }

    #[test]
    fn mono_always_uses_voice_zero_and_retriggers() {
        let mut p = pool(VoiceMode::Mono);
        assert_eq!(p.note_on(60).kind, AssignKind::Fresh);
        let a = p.note_on(62);
        assert_eq!(a.voice, 0);
        assert_eq!(a.kind, AssignKind::Retrigger);
        assert_eq!(p.active_count(), 1);
    }

    #[test]
    fn legato_binds_held_notes_and_returns_to_previous() {
        let mut p = pool(VoiceMode::Legato);
        assert_eq!(p.note_on(60).kind, AssignKind::Fresh);
        let a = p.note_on(64);
        assert_eq!((a.voice, a.kind), (0, AssignKind::Legato));
        assert_eq!(p.note_off(64), NoteOff::Retarget { voice: 0, note: 60 });
        assert_eq!(p.note(0), Some(60));
        assert_eq!(p.note_off(60), NoteOff::Release(0));
        // Nach dem Ausklingen bindet nichts mehr, neuer Start.
        assert_eq!(p.note_on(65).kind, AssignKind::Retrigger);
    }

    #[test]
    fn all_notes_off_releases_everything_held() {
        let mut p = pool(VoiceMode::Poly);
        p.note_on(60);
        p.note_on(61);
        let mask = p.all_notes_off();
        assert_eq!(mask.count_ones(), 2);
        assert_eq!(p.active_count(), 2);
        for v in 0..4 {
            assert!(p.state(v) != SlotState::Held);
        }
    }

    #[test]
    fn out_of_range_voice_index_is_safe() {
        let mut p = pool(VoiceMode::Poly);
        p.set_level(99, 1.0);
        p.mark_free(99);
        assert_eq!(p.note(99), None);
        assert!(p.is_free(99));
        assert_eq!(p.state(99), SlotState::Free);
    }
}
