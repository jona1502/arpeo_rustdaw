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

/// Fester Pool mit `N` Stimmen (1 bis 64).
#[derive(Clone, Debug)]
pub struct VoicePool<const N: usize>;

impl<const N: usize> VoicePool<N> {
    /// Neuer Pool, alle Stimmen frei.
    pub fn new(_mode: VoiceMode, _policy: StealPolicy) -> Self {
        Self
    }

    /// Aendert die Verteilungsregel.
    pub fn set_mode(&mut self, _mode: VoiceMode) {
        unimplemented!()
    }

    /// Aendert die Klauregel.
    pub fn set_policy(&mut self, _policy: StealPolicy) {
        unimplemented!()
    }

    /// Note an, liefert die zu nutzende Stimme.
    pub fn note_on(&mut self, _note: u8) -> Assign {
        unimplemented!()
    }

    /// Note aus.
    pub fn note_off(&mut self, _note: u8) -> NoteOff {
        unimplemented!()
    }

    /// Sustain Pedal, liefert die Maske der Stimmen, die jetzt ausklingen sollen.
    pub fn sustain_pedal(&mut self, _down: bool) -> u64 {
        unimplemented!()
    }

    /// Alle gehaltenen Noten loslassen, liefert die Maske der betroffenen Stimmen.
    pub fn all_notes_off(&mut self) -> u64 {
        unimplemented!()
    }

    /// Meldet eine Stimme als frei, etwa nach dem Ende der Huellkurve.
    pub fn mark_free(&mut self, _voice: usize) {
        unimplemented!()
    }

    /// Meldet den aktuellen Pegel einer Stimme fuer die Klauregel.
    pub fn set_level(&mut self, _voice: usize, _level: f32) {
        unimplemented!()
    }

    /// Note einer belegten Stimme.
    pub fn note(&self, _voice: usize) -> Option<u8> {
        unimplemented!()
    }

    /// Zustand einer Stimme, ausserhalb des Bereichs `Free`.
    pub fn state(&self, _voice: usize) -> SlotState {
        unimplemented!()
    }

    /// `true`, wenn die Stimme frei ist.
    pub fn is_free(&self, _voice: usize) -> bool {
        unimplemented!()
    }

    /// Anzahl belegter Stimmen.
    pub fn active_count(&self) -> usize {
        unimplemented!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pool(mode: VoiceMode) -> VoicePool<4> {
        VoicePool::new(mode, StealPolicy::Oldest)
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn mono_always_uses_voice_zero_and_retriggers() {
        let mut p = pool(VoiceMode::Mono);
        assert_eq!(p.note_on(60).kind, AssignKind::Fresh);
        let a = p.note_on(62);
        assert_eq!(a.voice, 0);
        assert_eq!(a.kind, AssignKind::Retrigger);
        assert_eq!(p.active_count(), 1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn out_of_range_voice_index_is_safe() {
        let mut p = pool(VoiceMode::Poly);
        p.set_level(99, 1.0);
        p.mark_free(99);
        assert_eq!(p.note(99), None);
        assert!(p.is_free(99));
        assert_eq!(p.state(99), SlotState::Free);
    }
}
