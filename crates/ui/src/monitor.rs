//! Eingangs Monitoring je Spur (ADR 0027): welche Spuren der Nutzer mit dem "I" Knopf zum
//! Mithören geschaltet hat, und was davon die Engine hören soll.
//!
//! Der Schalter ist reiner Oberflächen Zustand (das Modell kennt ihn nicht, er wird nicht
//! gespeichert und hat kein Undo). Gehört wird jede Spur mit "I", unabhängig von der
//! Aufnahme Taste (wie in anderen DAWs, Nachtrag in ADR 0027). Der Schalter sitzt auf jeder
//! Audio Spur im Spurkopf, im Dock Mixer und im Voll Mixer, alle lesen denselben Zustand.

use std::collections::HashSet;

use rustdaw_model::{Project, Track, TrackId, TrackKind};

/// Schalter und zuletzt an die Engine gemeldeter Stand.
#[derive(Debug, Default)]
pub struct MonitorState {
    /// Spuren mit "I".
    on: HashSet<TrackId>,
    /// Plan Spuren (Index in `Project::tracks`), die der Engine zuletzt als überwacht gemeldet
    /// wurden.
    sent: HashSet<usize>,
}

impl MonitorState {
    /// Schaltet "I" der Spur um und liefert den neuen Wert.
    pub fn toggle(&mut self, track: TrackId) -> bool {
        if self.on.remove(&track) {
            false
        } else {
            self.on.insert(track);
            true
        }
    }

    /// Schaltet alle "I" aus, beim Wechsel des Projekts. [`MonitorState::changes`] meldet der
    /// Engine danach, was abzuschalten ist.
    pub fn clear(&mut self) {
        self.on.clear();
    }

    /// Ob "I" der Spur an ist.
    pub fn is_on(&self, track: TrackId) -> bool {
        self.on.contains(&track)
    }

    /// Alle Spuren mit "I".
    pub fn on_set(&self) -> &HashSet<TrackId> {
        &self.on
    }

    /// Die Änderungen `(Index der Plan Spur, an)`, die die Engine für `project` noch braucht.
    /// Gehört wird jede Spur mit "I", ob scharf oder nicht. Spuren, die es nicht mehr gibt, fallen aus
    /// dem Schalter.
    pub fn changes(&mut self, project: &Project) -> Vec<(usize, bool)> {
        self.on
            .retain(|id| project.tracks.iter().any(|t| t.id == *id));
        let heard: HashSet<usize> = project
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| self.on.contains(&t.id))
            .map(|(i, _)| i)
            .collect();
        let mut changes: Vec<(usize, bool)> = self
            .sent
            .difference(&heard)
            .map(|&i| (i, false))
            .chain(heard.difference(&self.sent).map(|&i| (i, true)))
            .collect();
        changes.sort_unstable();
        self.sent = heard;
        changes
    }

    /// Alle Plan Spuren wieder melden (nach neuer Engine), mit dem Stand von `project`.
    pub fn resend(&mut self, project: &Project) -> Vec<(usize, bool)> {
        self.sent.clear();
        self.changes(project)
    }
}

/// Tooltip des "I" Knopfs in allen drei Ansichten.
pub const MONITOR_TIP: &str = "Eingang mithören";

/// Ob die Spur einen "I" Knopf bekommt (Spurkopf, Dock Mixer, Voll Mixer).
pub fn has_monitor_button(track: &Track) -> bool {
    track.kind == TrackKind::Audio
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Project, Rgb};

    fn project(armed: &[bool]) -> Project {
        let mut p = Project::new("t");
        for (i, &arm) in armed.iter().enumerate() {
            let mut t = Track::new(
                p.next_track_id(),
                format!("t{i}"),
                Rgb(1, 2, 3),
                TrackKind::Audio,
            );
            t.rec_arm = arm;
            p.tracks.push(t);
        }
        p
    }

    #[test]
    fn toggle_flips_and_reports_the_new_value() {
        let mut m = MonitorState::default();
        assert!(m.toggle(TrackId(3)));
        assert!(m.is_on(TrackId(3)));
        assert!(!m.toggle(TrackId(3)));
        assert!(!m.is_on(TrackId(3)));
    }

    #[test]
    fn tracks_with_the_switch_are_heard_without_arm_and_changes_are_sent_once() {
        let p = project(&[false, true, false]);
        let (a, b, c) = (p.tracks[0].id, p.tracks[1].id, p.tracks[2].id);
        let mut m = MonitorState::default();
        m.toggle(a);
        assert_eq!(
            m.changes(&p),
            [(0, true)],
            "a ist nicht scharf, wird aber gehört"
        );
        assert!(m.changes(&p).is_empty(), "nichts Neues");
        m.toggle(b);
        assert_eq!(m.changes(&p), [(1, true)]);
        m.toggle(a);
        assert_eq!(m.changes(&p), [(0, false)]);
        assert!(!m.is_on(c));
        assert!(m.changes(&p).is_empty(), "c hat keinen Schalter");
    }

    #[test]
    fn arming_and_disarming_does_not_change_what_is_heard() {
        let mut p = project(&[true]);
        let id = p.tracks[0].id;
        let mut m = MonitorState::default();
        m.toggle(id);
        assert_eq!(m.changes(&p), [(0, true)]);
        p.tracks[0].rec_arm = false;
        assert!(m.changes(&p).is_empty());
        assert!(m.is_on(id));
        p.tracks[0].rec_arm = true;
        assert!(m.changes(&p).is_empty());
    }

    #[test]
    fn the_switch_is_one_state_for_all_views() {
        let p = project(&[false, false]);
        let (a, b) = (p.tracks[0].id, p.tracks[1].id);
        let mut m = MonitorState::default();
        // Ein Klick im Spurkopf, dann im Voll Mixer: jede Ansicht liest `on_set`.
        m.toggle(a);
        assert!(m.on_set().contains(&a) && !m.on_set().contains(&b));
        m.toggle(b);
        assert!(m.on_set().contains(&a) && m.on_set().contains(&b));
        m.toggle(a);
        assert_eq!(m.on_set().iter().copied().collect::<Vec<_>>(), [b]);
        assert_eq!(m.changes(&p), [(1, true)]);
    }

    #[test]
    fn only_audio_tracks_have_the_monitor_button() {
        for (kind, want) in [
            (TrackKind::Audio, true),
            (TrackKind::Midi, false),
            (TrackKind::Bus, false),
        ] {
            let t = Track::new(TrackId(1), "t", Rgb(1, 2, 3), kind);
            assert_eq!(has_monitor_button(&t), want, "{kind:?}");
        }
    }

    #[test]
    fn a_deleted_track_drops_out_and_resend_repeats_the_current_state() {
        let mut p = project(&[true, true]);
        let (a, b) = (p.tracks[0].id, p.tracks[1].id);
        let mut m = MonitorState::default();
        m.toggle(a);
        m.toggle(b);
        m.changes(&p);
        p.tracks.remove(0);
        // `b` rückt auf Index 0 vor, `a` ist weg: die alte Meldung für Index 1 fällt, die für 0
        // bleibt (b war an, Index 0 ist weiter an).
        assert_eq!(m.changes(&p), [(1, false)]);
        assert!(!m.is_on(a));
        assert_eq!(m.resend(&p), [(0, true)]);
    }
}
