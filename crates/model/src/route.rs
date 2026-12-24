//! Ausgang einer Spur: auf den Master oder in eine Bus Spur.
//!
//! `Track::output` ist `None` für den Master oder die Kennung einer Bus Spur. Erlaubt ist nur
//! ein Bus als Ziel, nie die Spur selbst und nie ein Ziel, das über seine eigenen Ausgänge
//! wieder bei der Spur ankommt (Kreis). [`Project::check_output`] prüft das vor einer Änderung.

use std::fmt;

use crate::id::TrackId;
use crate::project::Project;
use crate::track::TrackKind;

/// Warum ein Ausgang nicht erlaubt ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouteError {
    /// Die Spur gibt es nicht.
    UnknownTrack,
    /// Das Ziel gibt es nicht.
    UnknownTarget,
    /// Die Spur zeigt auf sich selbst.
    SelfRoute,
    /// Das Ziel ist keine Bus Spur.
    NotBus,
    /// Das Ziel spielt Noten und nimmt kein Audio.
    NoAudio,
    /// Das Ziel führt über seine Ausgänge zurück zur Spur.
    Cycle,
}

impl fmt::Display for RouteError {
    /// Kurzer Grund auf Deutsch, etwa für ein gesperrtes Ziel im Menü.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            RouteError::UnknownTrack => "Spur fehlt",
            RouteError::UnknownTarget => "Ziel fehlt",
            RouteError::SelfRoute => "eigene Spur",
            RouteError::NotBus => "kein Bus",
            RouteError::NoAudio => "nimmt kein Audio",
            RouteError::Cycle => "Kreis",
        })
    }
}

impl std::error::Error for RouteError {}

impl Project {
    /// Prüft, ob `track` auf `target` ausgeben darf. `None` (Master) ist für jede vorhandene
    /// Spur erlaubt.
    pub fn check_output(&self, track: TrackId, target: Option<TrackId>) -> Result<(), RouteError> {
        if self.track(track).is_none() {
            return Err(RouteError::UnknownTrack);
        }
        let Some(target) = target else {
            return Ok(());
        };
        if target == track {
            return Err(RouteError::SelfRoute);
        }
        let bus = self.track(target).ok_or(RouteError::UnknownTarget)?;
        if bus.kind != TrackKind::Bus {
            return Err(RouteError::NotBus);
        }
        // Den Ausgängen ab dem Ziel folgen. Mehr Schritte als Spuren gibt es nur in einem
        // gespeicherten Kreis, dann endet die Suche dort.
        let mut next = bus.output;
        for _ in 0..self.tracks.len() {
            let Some(id) = next else {
                return Ok(());
            };
            if id == track {
                return Err(RouteError::Cycle);
            }
            next = self.track(id).and_then(|t| t.output);
        }
        Ok(())
    }

    /// Die Spuren, deren Ausgang auf `bus` zeigt, in der Reihenfolge des Projekts.
    #[must_use]
    pub fn routed_to(&self, bus: TrackId) -> Vec<TrackId> {
        self.tracks
            .iter()
            .filter(|t| t.output == Some(bus))
            .map(|t| t.id)
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::{Rgb, Track};

    /// Drums (Audio), Keys (Midi), A (Bus), B (Bus), C (Bus).
    fn project() -> Project {
        let mut p = Project::new("t");
        for (name, kind) in [
            ("Drums", TrackKind::Audio),
            ("Keys", TrackKind::Midi),
            ("A", TrackKind::Bus),
            ("B", TrackKind::Bus),
            ("C", TrackKind::Bus),
        ] {
            let id = p.next_track_id();
            p.tracks.push(Track::new(id, name, Rgb(1, 2, 3), kind));
        }
        p
    }

    const DRUMS: TrackId = TrackId(0);
    const KEYS: TrackId = TrackId(1);
    const A: TrackId = TrackId(2);
    const B: TrackId = TrackId(3);
    const C: TrackId = TrackId(4);

    fn route(p: &mut Project, from: TrackId, to: Option<TrackId>) {
        p.track_mut(from).expect("track").output = to;
    }

    #[test]
    fn a_new_track_goes_to_the_master() {
        let p = project();
        assert!(p.tracks.iter().all(|t| t.output.is_none()));
        assert_eq!(p.check_output(DRUMS, None), Ok(()));
        assert_eq!(p.check_output(A, None), Ok(()));
    }

    #[test]
    fn only_buses_are_targets_and_never_the_track_itself() {
        let p = project();
        assert_eq!(p.check_output(DRUMS, Some(A)), Ok(()));
        assert_eq!(p.check_output(A, Some(B)), Ok(()), "Bus in Bus");
        assert_eq!(p.check_output(DRUMS, Some(KEYS)), Err(RouteError::NotBus));
        assert_eq!(p.check_output(A, Some(A)), Err(RouteError::SelfRoute));
        assert_eq!(
            p.check_output(DRUMS, Some(TrackId(99))),
            Err(RouteError::UnknownTarget)
        );
        assert_eq!(
            p.check_output(TrackId(99), Some(A)),
            Err(RouteError::UnknownTrack)
        );
        assert_eq!(
            p.check_output(TrackId(99), None),
            Err(RouteError::UnknownTrack)
        );
    }

    #[test]
    fn a_route_that_closes_a_cycle_is_rejected() {
        let mut p = project();
        route(&mut p, A, Some(B));
        route(&mut p, B, Some(C));
        assert_eq!(p.check_output(B, Some(A)), Err(RouteError::Cycle));
        assert_eq!(p.check_output(C, Some(A)), Err(RouteError::Cycle), "über B");
        assert_eq!(p.check_output(C, Some(B)), Err(RouteError::Cycle));
        // Eine Spur in einen Bus der Kette ist kein Kreis.
        assert_eq!(p.check_output(DRUMS, Some(A)), Ok(()));
        // Umhängen innerhalb der Kette ohne Kreis bleibt erlaubt.
        assert_eq!(p.check_output(A, Some(C)), Ok(()));
    }

    #[test]
    fn a_stored_cycle_does_not_hang_the_check() {
        // Ein Kreis, den nur ein kaputter Stand haben kann: die Prüfung endet trotzdem.
        let mut p = project();
        route(&mut p, A, Some(B));
        route(&mut p, B, Some(A));
        assert_eq!(p.check_output(DRUMS, Some(A)), Ok(()));
        assert_eq!(p.check_output(C, Some(A)), Ok(()));
    }

    #[test]
    fn routed_to_lists_the_tracks_on_a_bus_in_project_order() {
        let mut p = project();
        route(&mut p, KEYS, Some(A));
        route(&mut p, DRUMS, Some(A));
        route(&mut p, B, Some(A));
        assert_eq!(p.routed_to(A), vec![DRUMS, KEYS, B]);
        assert!(p.routed_to(B).is_empty());
    }

    #[test]
    fn every_error_has_a_short_german_reason() {
        for e in [
            RouteError::UnknownTrack,
            RouteError::UnknownTarget,
            RouteError::SelfRoute,
            RouteError::NotBus,
            RouteError::Cycle,
        ] {
            assert!(!e.to_string().is_empty(), "{e:?}");
        }
        assert_eq!(RouteError::Cycle.to_string(), "Kreis");
    }
}
