//! Automation Zeilen unter den Spuren ohne gpui (ADR 0040): welche Spuren ihre Zeilen zeigen,
//! welche Ziele eine Spur noch anbieten kann und wie hoch die Zeilen sind.
//!
//! Zeigen ist Zustand der Ansicht (wie das Einklappen), nicht des Projekts: er wird nicht
//! gespeichert und hat keine Undo Schritte. Hinzufügen und Entfernen einer Lane sind dagegen
//! Edits ([`crate::timeline::autolane_edit`]).

use std::collections::HashSet;

use rustdaw_model::{AutoLane, Project, Track, TrackId};

use crate::timeline::lane_target::{LaneOwner, has_free_target, owner_of};
use crate::timeline::plugin_params::PluginParams;

/// Die Spuren (und der Master), deren Automation Zeilen gezeigt werden.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct LanesShown {
    tracks: HashSet<TrackId>,
    master: bool,
    takes: HashSet<TrackId>,
}

impl LanesShown {
    /// Ob die Zeilen der Spur gezeigt werden.
    pub fn contains(&self, track: TrackId) -> bool {
        self.tracks.contains(&track)
    }

    /// Zeigt oder verbirgt die Zeilen. Gibt zurück, ob sie danach gezeigt werden.
    pub fn toggle(&mut self, track: TrackId) -> bool {
        if self.tracks.remove(&track) {
            false
        } else {
            self.tracks.insert(track);
            true
        }
    }

    /// Zeigt die Zeilen der Spur (ohne sie zu verbergen, wenn sie schon da sind).
    pub fn show(&mut self, track: TrackId) {
        self.tracks.insert(track);
    }

    /// Ob die Zeilen des Besitzers gezeigt werden.
    pub fn contains_owner(&self, owner: LaneOwner) -> bool {
        match owner {
            LaneOwner::Track(id) => self.contains(id),
            LaneOwner::Master => self.master,
        }
    }

    /// Zeigt die Zeilen des Besitzers.
    pub fn show_owner(&mut self, owner: LaneOwner) {
        match owner {
            LaneOwner::Track(id) => self.show(id),
            LaneOwner::Master => self.master = true,
        }
    }

    /// Ob die Zeilen des Masters gezeigt werden.
    pub fn master(&self) -> bool {
        self.master
    }

    /// Zeigt oder verbirgt die Zeilen des Masters. Gibt zurück, ob sie danach gezeigt werden.
    pub fn toggle_master(&mut self) -> bool {
        self.master = !self.master;
        self.master
    }

    /// Ob die Take Zeilen der Spur gezeigt werden (ADR 0038).
    pub fn takes_shown(&self, track: TrackId) -> bool {
        self.takes.contains(&track)
    }

    /// Klappt die Take Zeilen auf oder zu. Gibt zurück, ob sie danach gezeigt werden.
    pub fn toggle_takes(&mut self, track: TrackId) -> bool {
        if self.takes.remove(&track) {
            false
        } else {
            self.takes.insert(track);
            true
        }
    }

    /// Klappt die Take Zeilen auf, etwa nach einer Loop Aufnahme.
    pub fn show_takes(&mut self, track: TrackId) {
        self.takes.insert(track);
    }

    /// Vergisst Spuren, die es im Projekt nicht mehr gibt.
    pub fn retain_existing(&mut self, project: &Project) {
        self.tracks.retain(|id| project.track(*id).is_some());
        self.takes.retain(|id| project.track(*id).is_some());
    }

    /// Anzahl der Spuren mit gezeigten Zeilen (ohne den Master).
    pub fn len(&self) -> usize {
        self.tracks.len()
    }

    /// Ob weder eine Spur noch der Master seine Zeilen zeigt.
    pub fn is_empty(&self) -> bool {
        self.tracks.is_empty() && !self.master && self.takes.is_empty()
    }
}

/// Das offene Menü "+ Lane": für wen, wo es steht (`P`, die Stelle im Fenster, gehört der
/// Ansicht) und welches Untermenü gerade offen ist.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneMenu<P> {
    /// Der Besitzer, dem die neue Lane gehört.
    pub owner: LaneOwner,
    /// Stelle im Fenster.
    pub at: P,
    /// Pfad zum offenen Untermenü (Indizes ab der Wurzel), leer für die oberste Liste.
    pub path: Vec<usize>,
}

/// Was die Wahl eines Eintrags im Menü bewirkt.
#[derive(Clone, Debug, PartialEq)]
pub enum LaneMenuPick {
    /// Das Untermenü ist offen, das Menü bleibt.
    Entered,
    /// Das Ziel ist gewählt: die neue Lane, das Menü geht zu.
    Target(rustdaw_model::AutoTarget),
    /// Der Eintrag ist ausgegraut oder gibt es nicht: nichts passiert.
    Ignored,
}

impl<P> LaneMenu<P> {
    /// Wählt den Eintrag `index` der offenen Liste.
    pub fn pick(&mut self, project: &Project, params: &PluginParams, index: usize) -> LaneMenuPick {
        let root = crate::timeline::lane_target::add_menu(project, params, self.owner);
        let mut path = self.path.clone();
        path.push(index);
        match crate::timeline::lane_target::entry_at(&root, &path) {
            Some(entry) if !entry.enabled() => LaneMenuPick::Ignored,
            Some(crate::timeline::lane_target::MenuEntry::Group { .. }) => {
                self.path = path;
                LaneMenuPick::Entered
            }
            Some(crate::timeline::lane_target::MenuEntry::Target { target, .. }) => {
                LaneMenuPick::Target(*target)
            }
            None => LaneMenuPick::Ignored,
        }
    }

    /// Geht ein Untermenü zurück. Gibt zurück, ob es eines gab.
    pub fn back(&mut self) -> bool {
        self.path.pop().is_some()
    }
}

/// Die Lanes der Spur, die die Oberfläche zeigt, in der Reihenfolge der Spur: alle Lanes mit
/// Ziel auf diese Spur, auch die, deren Ziel fehlt (sie bleiben, bis man sie entfernt). Lanes
/// mit dem Ziel einer anderen Spur oder des Masters zeigt die Spur nicht.
pub fn visible_lanes(track: &Track) -> impl Iterator<Item = &AutoLane> {
    track
        .lanes
        .iter()
        .filter(|l| owner_of(l.target) == LaneOwner::Track(track.id))
}

/// Die Lanes des Masters, die die Oberfläche zeigt (nur Master Ziele).
pub fn visible_master_lanes(project: &Project) -> impl Iterator<Item = &AutoLane> {
    project
        .master_lanes
        .iter()
        .filter(|l| owner_of(l.target) == LaneOwner::Master)
}

/// Ob unter den Lanes eine Zeile "+ Lane" steht: solange noch ein Ziel frei ist.
pub fn has_add_row(project: &Project, owner: LaneOwner) -> bool {
    has_free_target(project, owner)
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
    fn the_add_row_stays_while_a_target_is_free() {
        let mut p = Project::new("t");
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "A", Rgb(0, 0, 0), TrackKind::Audio));
        let owner = LaneOwner::Track(id);
        assert!(has_add_row(&p, owner));
        for target in [
            AutoTarget::TrackVolume(id),
            AutoTarget::TrackPan(id),
            AutoTarget::TrackMute(id),
        ] {
            let lane_id = p.next_lane_id();
            p.track_mut(id)
                .unwrap()
                .lanes
                .push(AutoLane::new(lane_id, target));
        }
        // Ohne Sends und Inserts ist nichts mehr frei.
        assert!(!has_add_row(&p, owner));
        assert!(has_add_row(&p, LaneOwner::Master));
        p.master_lanes
            .push(AutoLane::new(LaneId(50), AutoTarget::MasterVolume));
        assert!(!has_add_row(&p, LaneOwner::Master));
    }

    #[test]
    fn the_master_is_shown_apart_from_the_tracks() {
        let mut shown = LanesShown::default();
        assert!(!shown.master());
        assert!(shown.toggle_master());
        assert!(shown.contains_owner(LaneOwner::Master));
        assert!(!shown.contains_owner(LaneOwner::Track(TrackId(1))));
        assert!(!shown.is_empty());
        assert_eq!(shown.len(), 0);
        assert!(!shown.toggle_master());
        shown.show_owner(LaneOwner::Master);
        shown.show_owner(LaneOwner::Track(TrackId(1)));
        assert!(shown.contains(TrackId(1)));
        assert!(shown.master());
    }

    #[test]
    fn all_targets_of_the_own_track_are_visible_even_when_the_target_is_gone() {
        let mut t = track();
        t.lanes
            .push(AutoLane::new(LaneId(0), AutoTarget::TrackMute(t.id)));
        t.lanes.push(AutoLane::new(
            LaneId(1),
            AutoTarget::TrackVolume(TrackId(9)),
        ));
        t.lanes
            .push(AutoLane::new(LaneId(2), AutoTarget::TrackPan(t.id)));
        t.lanes.push(AutoLane::new(
            LaneId(3),
            AutoTarget::Send {
                track: t.id,
                slot: 7,
            },
        ));
        t.lanes
            .push(AutoLane::new(LaneId(4), AutoTarget::MasterVolume));
        let ids: Vec<_> = visible_lanes(&t).map(|l| l.id).collect();
        assert_eq!(ids, [LaneId(0), LaneId(2), LaneId(3)]);
    }

    #[test]
    fn the_menu_enters_groups_and_picks_free_targets_only() {
        use rustdaw_model::{ParamId, Slot};
        let mut p = Project::new("t");
        let id = p.next_track_id();
        let mut t = Track::new(id, "A", Rgb(0, 0, 0), TrackKind::Audio);
        t.inserts[0] = Slot::Plugin {
            name: "Limiter".to_owned(),
            bypass: false,
            external: None,
            sidechain: None,
        };
        p.tracks.push(t);
        let mut menu = LaneMenu {
            owner: LaneOwner::Track(id),
            at: (),
            path: Vec::new(),
        };
        // 3 Mute, 4 Inserts (Eintrag 4), darin der Platz A, darin die Parameter.
        assert_eq!(
            menu.pick(&p, &PluginParams::default(), 2),
            LaneMenuPick::Target(AutoTarget::TrackMute(id))
        );
        // Sends ist leer: ausgegraut.
        assert_eq!(
            menu.pick(&p, &PluginParams::default(), 3),
            LaneMenuPick::Ignored
        );
        assert!(menu.path.is_empty());
        assert_eq!(
            menu.pick(&p, &PluginParams::default(), 4),
            LaneMenuPick::Entered
        );
        assert_eq!(
            menu.pick(&p, &PluginParams::default(), 0),
            LaneMenuPick::Entered
        );
        assert_eq!(menu.path, [4, 0]);
        assert_eq!(
            menu.pick(&p, &PluginParams::default(), 1),
            LaneMenuPick::Target(AutoTarget::Insert {
                track: id,
                slot: 0,
                param: ParamId(1)
            })
        );
        assert_eq!(
            menu.pick(&p, &PluginParams::default(), 99),
            LaneMenuPick::Ignored
        );
        assert!(menu.back());
        assert!(menu.back());
        assert!(!menu.back());
        // Belegt: ausgegraut.
        let lane_id = p.next_lane_id();
        p.track_mut(id)
            .unwrap()
            .lanes
            .push(AutoLane::new(lane_id, AutoTarget::TrackMute(id)));
        assert_eq!(
            menu.pick(&p, &PluginParams::default(), 2),
            LaneMenuPick::Ignored
        );
    }

    #[test]
    fn only_master_targets_are_visible_on_the_master() {
        let mut p = Project::new("t");
        p.master_lanes
            .push(AutoLane::new(LaneId(0), AutoTarget::MasterVolume));
        p.master_lanes
            .push(AutoLane::new(LaneId(1), AutoTarget::TrackPan(TrackId(0))));
        let ids: Vec<_> = visible_master_lanes(&p).map(|l| l.id).collect();
        assert_eq!(ids, [LaneId(0)]);
    }
}
