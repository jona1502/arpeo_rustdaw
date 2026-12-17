//! Eingangs Monitoring je Spur (ADR 0027): welche Spuren der Nutzer mit dem "I" Knopf zum
//! Mithören geschaltet hat, und was davon die Engine hören soll.
//!
//! Der Schalter ist reiner Oberflächen Zustand (das Modell kennt ihn nicht, er wird nicht
//! gespeichert und hat kein Undo). Gehört wird nur, wenn die Spur auch scharf ist: nimmt jemand
//! die Aufnahme Taste weg, verstummt das Monitoring, ohne dass der Schalter fällt.

use std::collections::HashSet;

use rustdaw_model::{Project, TrackId};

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

    /// Ob "I" der Spur an ist, auch wenn sie nicht scharf ist.
    pub fn is_on(&self, track: TrackId) -> bool {
        self.on.contains(&track)
    }

    /// Alle Spuren mit "I".
    pub fn on_set(&self) -> &HashSet<TrackId> {
        &self.on
    }

    /// Die Änderungen `(Index der Plan Spur, an)`, die die Engine für `project` noch braucht.
    /// Gehört wird eine Spur mit "I" und `rec_arm`. Spuren, die es nicht mehr gibt, fallen aus
    /// dem Schalter.
    pub fn changes(&mut self, project: &Project) -> Vec<(usize, bool)> {
        self.on
            .retain(|id| project.tracks.iter().any(|t| t.id == *id));
        let heard: HashSet<usize> = project
            .tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| t.rec_arm && self.on.contains(&t.id))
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

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Project, Rgb, Track, TrackKind};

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
    fn only_armed_tracks_with_the_switch_are_heard_and_changes_are_sent_once() {
        let p = project(&[true, true, false]);
        let (a, b, c) = (p.tracks[0].id, p.tracks[1].id, p.tracks[2].id);
        let mut m = MonitorState::default();
        m.toggle(a);
        m.toggle(c);
        assert_eq!(m.changes(&p), [(0, true)], "c ist nicht scharf");
        assert!(m.changes(&p).is_empty(), "nichts Neues");
        m.toggle(b);
        assert_eq!(m.changes(&p), [(1, true)]);
        m.toggle(a);
        assert_eq!(m.changes(&p), [(0, false)]);
    }

    #[test]
    fn disarming_silences_the_monitor_without_dropping_the_switch() {
        let mut p = project(&[true]);
        let id = p.tracks[0].id;
        let mut m = MonitorState::default();
        m.toggle(id);
        assert_eq!(m.changes(&p), [(0, true)]);
        p.tracks[0].rec_arm = false;
        assert_eq!(m.changes(&p), [(0, false)]);
        assert!(m.is_on(id));
        p.tracks[0].rec_arm = true;
        assert_eq!(m.changes(&p), [(0, true)]);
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
