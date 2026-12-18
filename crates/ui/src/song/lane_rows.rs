//! Automation Zeilen unter den Spuren ohne gpui (ADR 0040): welche Spuren ihre Zeilen zeigen,
//! welche Ziele eine Spur noch anbieten kann und wie hoch die Zeilen sind.
//!
//! Zeigen ist Zustand der Ansicht (wie das Einklappen), nicht des Projekts: er wird nicht
//! gespeichert und hat keine Undo Schritte. Hinzufügen und Entfernen einer Lane sind dagegen
//! Edits ([`crate::timeline::autolane_edit`]).

use std::collections::HashSet;

use rustdaw_model::{AutoLane, Project, Track, TrackId};

use crate::timeline::autolane::LaneKind;

/// Die Spuren, deren Automation Zeilen gezeigt werden.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LanesShown(HashSet<TrackId>);

impl LanesShown {
    /// Ob die Zeilen der Spur gezeigt werden.
    pub fn contains(&self, track: TrackId) -> bool {
        self.0.contains(&track)
    }

    /// Zeigt oder verbirgt die Zeilen. Gibt zurück, ob sie danach gezeigt werden.
    pub fn toggle(&mut self, track: TrackId) -> bool {
        if self.0.remove(&track) {
            false
        } else {
            self.0.insert(track);
            true
        }
    }

    /// Zeigt die Zeilen der Spur (ohne sie zu verbergen, wenn sie schon da sind).
    pub fn show(&mut self, track: TrackId) {
        self.0.insert(track);
    }

    /// Vergisst Spuren, die es im Projekt nicht mehr gibt.
    pub fn retain_existing(&mut self, project: &Project) {
        self.0.retain(|id| project.track(*id).is_some());
    }

    /// Anzahl der Spuren mit gezeigten Zeilen.
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Ob keine Spur ihre Zeilen zeigt.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Die Lanes der Spur, die die Oberfläche zeigt (Lautstärke und Pan), in der Reihenfolge der
/// Spur. Andere Ziele (Stumm, Sends, Inserts) kommen in späteren Schritten.
pub fn visible_lanes(track: &Track) -> impl Iterator<Item = &AutoLane> {
    track
        .lanes
        .iter()
        .filter(|l| LaneKind::of(l.target).is_some_and(|(_, owner)| owner == track.id))
}

/// Die Ziele, für die die Spur noch keine Lane hat, in der Reihenfolge des Menüs.
pub fn free_kinds(track: &Track) -> Vec<LaneKind> {
    LaneKind::ALL
        .into_iter()
        .filter(|kind| {
            !track
                .lanes
                .iter()
                .any(|l| l.target == kind.target(track.id))
        })
        .collect()
}

/// Ob unter den Lanes der Spur eine Zeile "+ Lane" steht: solange noch ein Ziel frei ist.
pub fn has_add_row(track: &Track) -> bool {
    !free_kinds(track).is_empty()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{AutoTarget, LaneId, Rgb, TrackKind};

    fn track() -> Track {
        Track::new(TrackId(3), "A", Rgb(0, 0, 0), TrackKind::Audio)
    }

    #[test]
    fn toggling_shows_and_hides() {
        let mut shown = LanesShown::default();
        assert!(shown.is_empty());
        assert!(shown.toggle(TrackId(3)));
        assert!(shown.contains(TrackId(3)));
        assert!(!shown.toggle(TrackId(3)));
        assert!(shown.is_empty());
        shown.show(TrackId(1));
        shown.show(TrackId(1));
        assert_eq!(shown.len(), 1);
    }

    #[test]
    fn deleted_tracks_are_forgotten() {
        let mut p = Project::new("t");
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "A", Rgb(0, 0, 0), TrackKind::Audio));
        let mut shown = LanesShown::default();
        shown.show(id);
        shown.show(TrackId(77));
        shown.retain_existing(&p);
        assert!(shown.contains(id));
        assert!(!shown.contains(TrackId(77)));
    }

    #[test]
    fn a_track_offers_each_target_once() {
        let mut t = track();
        assert_eq!(free_kinds(&t), [LaneKind::Volume, LaneKind::Pan]);
        assert!(has_add_row(&t));
        t.lanes
            .push(AutoLane::new(LaneId(0), AutoTarget::TrackPan(t.id)));
        assert_eq!(free_kinds(&t), [LaneKind::Volume]);
        t.lanes
            .push(AutoLane::new(LaneId(1), AutoTarget::TrackVolume(t.id)));
        assert!(free_kinds(&t).is_empty());
        assert!(!has_add_row(&t));
    }

    #[test]
    fn only_volume_and_pan_of_the_own_track_are_visible() {
        let mut t = track();
        t.lanes
            .push(AutoLane::new(LaneId(0), AutoTarget::TrackMute(t.id)));
        t.lanes.push(AutoLane::new(
            LaneId(1),
            AutoTarget::TrackVolume(TrackId(9)),
        ));
        t.lanes
            .push(AutoLane::new(LaneId(2), AutoTarget::TrackPan(t.id)));
        let ids: Vec<_> = visible_lanes(&t).map(|l| l.id).collect();
        assert_eq!(ids, [LaneId(2)]);
    }
}
