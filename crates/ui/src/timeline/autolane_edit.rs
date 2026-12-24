//! Edits der Automation Zeilen für die Historie (ADR 0040, Oberfläche und Undo): eine Geste ist
//! ein [`LaneEdit`] mit der ganzen Lane vorher und nachher (Lanes sind klein), dazu
//! [`AddLaneEdit`] und [`RemoveLaneEdit`].
//!
//! Eine Lane hat keinen Befehl an die Engine: sie gelangt mit dem nächsten Stand des Songs in den
//! Plan der Engine (ADR 0019). Die Edits ändern deshalb nur das Projekt, `apply` und `revert`
//! liefern keine Befehle.

use rustdaw_model::{AutoLane, AutoTarget, LaneId, Project};

use super::lane_target::LaneOwner;
use crate::history::{Commands, Edit};

/// Die Lanes des Besitzers zum Ändern, `None` ohne die Spur.
pub(crate) fn lanes_mut(project: &mut Project, owner: LaneOwner) -> Option<&mut Vec<AutoLane>> {
    match owner {
        LaneOwner::Master => Some(&mut project.master_lanes),
        LaneOwner::Track(id) => project.track_mut(id).map(|t| &mut t.lanes),
    }
}

/// Ersetzt die Lane mit der Kennung von `lane` beim Besitzer, legt sie nicht an.
fn replace_lane(project: &mut Project, owner: LaneOwner, lane: &AutoLane) {
    if let Some(slot) =
        lanes_mut(project, owner).and_then(|l| l.iter_mut().find(|l| l.id == lane.id))
    {
        *slot = lane.clone();
    }
}

/// Eine Änderung an einer Lane, ein Schritt der Historie.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneEdit {
    /// Der Besitzer der Lane: eine Spur oder der Master.
    pub owner: LaneOwner,
    /// Die Lane vor der Änderung.
    pub before: AutoLane,
    /// Die Lane danach.
    pub after: AutoLane,
}

impl Edit for LaneEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
            + crate::history_size::lane_heap(&self.before)
            + crate::history_size::lane_heap(&self.after)
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        replace_lane(project, self.owner, &self.after);
    }

    fn revert_project(&self, project: &mut Project) {
        replace_lane(project, self.owner, &self.before);
    }

    fn label(&self) -> String {
        let (b, a) = (&self.before, &self.after);
        if a.points.len() > b.points.len() {
            "Automation Punkt setzen".into()
        } else if a.points.len() < b.points.len() {
            "Automation Punkte löschen".into()
        } else if a.mode != b.mode {
            "Automation Modus ändern".into()
        } else if a
            .points
            .iter()
            .zip(&b.points)
            .any(|(x, y)| x.curve != y.curve)
        {
            "Automation Kurvenform ändern".into()
        } else {
            "Automation ändern".into()
        }
    }
}

/// Eine Strecke, die die Aufnahme von Automation (Touch, Latch, Write) in eine Lane geschrieben
/// hat: ein [`LaneEdit`] mit eigenem Namen in der Historie. Ein Durchlauf ist ein Schritt.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordLaneEdit(pub LaneEdit);

impl Edit for RecordLaneEdit {
    fn approx_bytes(&self) -> usize {
        self.0.approx_bytes()
    }

    fn apply(&self, out: &mut Commands) {
        self.0.apply(out);
    }

    fn revert(&self, out: &mut Commands) {
        self.0.revert(out);
    }

    fn apply_project(&self, project: &mut Project) {
        self.0.apply_project(project);
    }

    fn revert_project(&self, project: &mut Project) {
        self.0.revert_project(project);
    }

    fn label(&self) -> String {
        "Automation aufnehmen".into()
    }
}

/// Eine neue Lane an einer Spur.
#[derive(Clone, Debug, PartialEq)]
pub struct AddLaneEdit {
    /// Der Besitzer der Lane.
    pub owner: LaneOwner,
    /// Die Lane.
    pub lane: AutoLane,
    /// Platz in `Track::lanes`.
    pub index: usize,
}

fn insert_lane(project: &mut Project, owner: LaneOwner, lane: &AutoLane, index: usize) {
    if let Some(lanes) = lanes_mut(project, owner)
        && !lanes.iter().any(|l| l.id == lane.id)
    {
        let at = index.min(lanes.len());
        lanes.insert(at, lane.clone());
    }
}

fn remove_lane(project: &mut Project, owner: LaneOwner, lane: &AutoLane) {
    if let Some(lanes) = lanes_mut(project, owner) {
        lanes.retain(|l| l.id != lane.id);
    }
}

impl Edit for AddLaneEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self) + crate::history_size::lane_heap(&self.lane)
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        insert_lane(project, self.owner, &self.lane, self.index);
    }

    fn revert_project(&self, project: &mut Project) {
        remove_lane(project, self.owner, &self.lane);
    }

    fn label(&self) -> String {
        "Automation Lane anlegen".into()
    }
}

/// Eine entfernte Lane samt Punkten, damit Undo sie ganz zurückbringt.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoveLaneEdit {
    /// Der Besitzer der Lane.
    pub owner: LaneOwner,
    /// Die Lane mit allen Punkten.
    pub lane: AutoLane,
    /// Platz in `Track::lanes`.
    pub index: usize,
}

impl Edit for RemoveLaneEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self) + crate::history_size::lane_heap(&self.lane)
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        remove_lane(project, self.owner, &self.lane);
    }

    fn revert_project(&self, project: &mut Project) {
        insert_lane(project, self.owner, &self.lane, self.index);
    }

    fn label(&self) -> String {
        "Automation Lane entfernen".into()
    }
}

/// Der Edit, der eine neue, leere Lane für `target` an den Besitzer legt. `None` ohne die Spur,
/// wenn das Ziel nicht zum Besitzer gehört (ein Master Ziel an einer Spur und umgekehrt) oder
/// wenn er für dieses Ziel schon eine Lane hat (höchstens eine je Ziel). Die Kennung kommt aus
/// dem Zähler des Projekts, der Edit ist noch nicht angewendet.
pub fn add_lane_edit(
    project: &mut Project,
    owner: LaneOwner,
    target: AutoTarget,
) -> Option<AddLaneEdit> {
    if super::lane_target::owner_of(target) != owner {
        return None;
    }
    let index = {
        let lanes = super::lane_target::lanes_of(project, owner);
        if let LaneOwner::Track(id) = owner {
            project.track(id)?;
        }
        if lanes.iter().any(|l| l.target == target) {
            return None;
        }
        lanes.len()
    };
    let id = project.next_lane_id();
    Some(AddLaneEdit {
        owner,
        lane: AutoLane::new(id, target),
        index,
    })
}

/// Der Edit, der die Lane `lane` des Besitzers entfernt. `None` ohne die Spur oder die Lane.
pub fn remove_lane_edit(
    project: &Project,
    owner: LaneOwner,
    lane: LaneId,
) -> Option<RemoveLaneEdit> {
    let lanes = super::lane_target::lanes_of(project, owner);
    let index = lanes.iter().position(|l| l.id == lane)?;
    Some(RemoveLaneEdit {
        owner,
        lane: lanes.get(index)?.clone(),
        index,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use rustdaw_model::{
        AutoMode, AutoPoint, AutoTarget, LaneId, PointCurve, Rgb, Tick, Track, TrackKind,
    };

    fn project() -> Project {
        let mut p = Project::new("t");
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "Drums", Rgb(1, 2, 3), TrackKind::Audio));
        p
    }

    fn track(p: &Project) -> rustdaw_model::TrackId {
        p.tracks[0].id
    }

    fn own(p: &Project) -> LaneOwner {
        LaneOwner::Track(track(p))
    }

    fn with_point(mut lane: AutoLane, tick: u64, value: f32) -> AutoLane {
        lane.insert_point(AutoPoint {
            tick: Tick(tick),
            value,
            curve: PointCurve::Linear,
        });
        lane
    }

    #[test]
    fn lane_edits_are_estimated_by_their_points() {
        let mut p = project();
        let t = track(&p);
        let add = add_lane_edit(&mut p, LaneOwner::Track(t), AutoTarget::TrackVolume(t)).unwrap();
        let mut lane = add.lane.clone();
        for i in 0..1000 {
            lane = with_point(lane, i * 10, 0.5);
        }
        let point = std::mem::size_of::<AutoPoint>();
        let edit = LaneEdit {
            owner: LaneOwner::Track(t),
            before: lane.clone(),
            after: with_point(lane.clone(), 1_000_000, 0.1),
        };
        assert!(edit.approx_bytes() >= 2000 * point);
        assert_eq!(
            RecordLaneEdit(edit.clone()).approx_bytes(),
            edit.approx_bytes()
        );
        let remove = RemoveLaneEdit {
            owner: LaneOwner::Track(t),
            lane,
            index: 0,
        };
        assert!(remove.approx_bytes() >= 1000 * point);
        assert!(remove.approx_bytes() < edit.approx_bytes());
    }

    #[test]
    fn a_lane_edit_applies_and_reverts_the_whole_lane() {
        let mut p = project();
        let t = track(&p);
        let add = add_lane_edit(&mut p, LaneOwner::Track(t), AutoTarget::TrackVolume(t)).unwrap();
        add.apply_project(&mut p);
        let before = p.tracks[0].lanes[0].clone();
        let after = with_point(before.clone(), 480, 0.4);
        let edit = LaneEdit {
            owner: LaneOwner::Track(t),
            before: before.clone(),
            after: after.clone(),
        };
        edit.apply_project(&mut p);
        assert_eq!(p.tracks[0].lanes[0], after);
        edit.revert_project(&mut p);
        assert_eq!(p.tracks[0].lanes[0], before);
    }

    #[test]
    fn a_recording_is_a_lane_edit_with_its_own_name() {
        let mut p = project();
        let t = track(&p);
        let add = add_lane_edit(&mut p, LaneOwner::Track(t), AutoTarget::TrackVolume(t)).unwrap();
        add.apply_project(&mut p);
        let before = p.tracks[0].lanes[0].clone();
        let after = with_point(before.clone(), 480, 0.4);
        let edit = RecordLaneEdit(LaneEdit {
            owner: LaneOwner::Track(t),
            before: before.clone(),
            after: after.clone(),
        });
        edit.apply_project(&mut p);
        assert_eq!(p.tracks[0].lanes[0], after);
        edit.revert_project(&mut p);
        assert_eq!(p.tracks[0].lanes[0], before);
        assert_eq!(edit.label(), "Automation aufnehmen");
    }

    #[test]
    fn a_lane_edit_for_a_missing_lane_or_track_changes_nothing() {
        let mut p = project();
        let snapshot = p.clone();
        let lane = AutoLane::new(LaneId(9), AutoTarget::MasterVolume);
        let edit = LaneEdit {
            owner: own(&p),
            before: lane.clone(),
            after: with_point(lane.clone(), 1, 0.5),
        };
        edit.apply_project(&mut p);
        let other = LaneEdit {
            owner: LaneOwner::Track(rustdaw_model::TrackId(99)),
            ..edit
        };
        other.apply_project(&mut p);
        assert_eq!(p.tracks, snapshot.tracks);
    }

    #[test]
    fn adding_gives_each_target_at_most_one_lane() {
        let mut p = project();
        let t = track(&p);
        let vol = AutoTarget::TrackVolume(t);
        let a = add_lane_edit(&mut p, LaneOwner::Track(t), vol).unwrap();
        a.apply_project(&mut p);
        assert!(add_lane_edit(&mut p, LaneOwner::Track(t), vol).is_none());
        let b = add_lane_edit(&mut p, LaneOwner::Track(t), AutoTarget::TrackPan(t)).unwrap();
        b.apply_project(&mut p);
        assert_ne!(a.lane.id, b.lane.id);
        assert_eq!(b.index, 1);
        assert_eq!(p.tracks[0].lanes.len(), 2);
        assert!(add_lane_edit(&mut p, LaneOwner::Track(rustdaw_model::TrackId(99)), vol).is_none());
    }

    #[test]
    fn add_reverts_to_no_lane_and_redo_keeps_the_id() {
        let mut p = project();
        let t = track(&p);
        let add = add_lane_edit(&mut p, LaneOwner::Track(t), AutoTarget::TrackPan(t)).unwrap();
        add.apply_project(&mut p);
        add.revert_project(&mut p);
        assert!(p.tracks[0].lanes.is_empty());
        add.apply_project(&mut p);
        assert_eq!(p.tracks[0].lanes[0].id, add.lane.id);
        // Zweimal anwenden legt sie nicht doppelt an.
        add.apply_project(&mut p);
        assert_eq!(p.tracks[0].lanes.len(), 1);
    }

    #[test]
    fn remove_takes_the_points_back_on_undo_at_the_same_place() {
        let mut p = project();
        let t = track(&p);
        for target in [AutoTarget::TrackVolume(t), AutoTarget::TrackPan(t)] {
            let add = add_lane_edit(&mut p, LaneOwner::Track(t), target).unwrap();
            add.apply_project(&mut p);
        }
        let lane = with_point(p.tracks[0].lanes[0].clone(), 960, 0.9);
        p.tracks[0].lanes[0] = lane.clone();
        let rm = remove_lane_edit(&p, own(&p), lane.id).unwrap();
        rm.apply_project(&mut p);
        assert_eq!(p.tracks[0].lanes.len(), 1);
        assert_eq!(p.tracks[0].lanes[0].target, AutoTarget::TrackPan(t));
        rm.revert_project(&mut p);
        assert_eq!(p.tracks[0].lanes[0], lane);
        assert_eq!(p.tracks[0].lanes.len(), 2);
        assert!(remove_lane_edit(&p, own(&p), LaneId(77)).is_none());
        assert!(
            remove_lane_edit(&p, LaneOwner::Track(rustdaw_model::TrackId(99)), lane.id).is_none()
        );
    }

    #[test]
    fn the_edits_send_no_engine_commands() {
        let mut p = project();
        let t = track(&p);
        let add = add_lane_edit(&mut p, LaneOwner::Track(t), AutoTarget::TrackVolume(t)).unwrap();
        let mut out = Commands::new();
        add.apply(&mut out);
        add.revert(&mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn one_gesture_is_one_undo_step() {
        let mut p = project();
        let t = track(&p);
        let add = add_lane_edit(&mut p, LaneOwner::Track(t), AutoTarget::TrackVolume(t)).unwrap();
        add.apply_project(&mut p);
        let mut history = History::new();
        history.push(add);
        let before = p.tracks[0].lanes[0].clone();
        // Ein Zug über viele Zwischenstände meldet erst beim Loslassen einen einzigen Edit.
        let after = with_point(with_point(before.clone(), 0, 0.2), 960, 0.8);
        let edit = LaneEdit {
            owner: LaneOwner::Track(t),
            before: before.clone(),
            after: after.clone(),
        };
        edit.apply_project(&mut p);
        history.push(edit);
        history.undo_in(&mut p);
        assert_eq!(
            p.tracks[0].lanes[0], before,
            "ein Undo nimmt die ganze Geste"
        );
        history.redo_in(&mut p);
        assert_eq!(p.tracks[0].lanes[0], after);
        history.undo_in(&mut p);
        history.undo_in(&mut p);
        assert!(p.tracks[0].lanes.is_empty());
    }

    #[test]
    fn master_lanes_add_edit_and_remove_with_undo() {
        let mut p = project();
        let mut history = History::new();
        let add = add_lane_edit(&mut p, LaneOwner::Master, AutoTarget::MasterVolume).unwrap();
        add.apply_project(&mut p);
        history.push(add);
        assert_eq!(p.master_lanes.len(), 1);
        assert!(p.tracks[0].lanes.is_empty(), "die Spur bleibt unberührt");
        // Höchstens eine Lane je Ziel.
        assert!(add_lane_edit(&mut p, LaneOwner::Master, AutoTarget::MasterVolume).is_none());
        let before = p.master_lanes[0].clone();
        let after = with_point(before.clone(), 480, 0.6);
        let edit = LaneEdit {
            owner: LaneOwner::Master,
            before: before.clone(),
            after: after.clone(),
        };
        edit.apply_project(&mut p);
        history.push(edit);
        assert_eq!(p.master_lanes[0], after);
        let rm = remove_lane_edit(&p, LaneOwner::Master, after.id).unwrap();
        rm.apply_project(&mut p);
        history.push(rm);
        assert!(p.master_lanes.is_empty());
        history.undo_in(&mut p);
        assert_eq!(
            p.master_lanes,
            std::slice::from_ref(&after),
            "Undo bringt die Punkte zurück"
        );
        history.undo_in(&mut p);
        assert_eq!(p.master_lanes, [before]);
        history.undo_in(&mut p);
        assert!(p.master_lanes.is_empty());
        history.redo_in(&mut p);
        assert_eq!(p.master_lanes[0].id, after.id);
    }

    #[test]
    fn targets_only_go_to_their_own_owner() {
        let mut p = project();
        let t = track(&p);
        // Ein Master Ziel an einer Spur und ein Spurziel am Master gibt es nicht.
        assert!(add_lane_edit(&mut p, LaneOwner::Track(t), AutoTarget::MasterVolume).is_none());
        assert!(add_lane_edit(&mut p, LaneOwner::Master, AutoTarget::TrackMute(t)).is_none());
        // Mute, Send und Insert an der eigenen Spur gehen.
        for target in [
            AutoTarget::TrackMute(t),
            AutoTarget::Send { track: t, slot: 0 },
            AutoTarget::Insert {
                track: t,
                slot: 1,
                param: rustdaw_model::ParamId(3),
            },
        ] {
            let add = add_lane_edit(&mut p, LaneOwner::Track(t), target).unwrap();
            add.apply_project(&mut p);
        }
        assert_eq!(p.tracks[0].lanes.len(), 3);
        // Ein Master Insert nur am Master.
        let mi = AutoTarget::MasterInsert {
            slot: 0,
            param: rustdaw_model::ParamId(0),
        };
        assert!(add_lane_edit(&mut p, LaneOwner::Master, mi).is_some());
    }

    #[test]
    fn labels_name_the_change() {
        let base = AutoLane::new(LaneId(0), AutoTarget::MasterVolume);
        let one = with_point(base.clone(), 0, 0.5);
        let label = |b: &AutoLane, a: &AutoLane| {
            LaneEdit {
                owner: LaneOwner::Master,
                before: b.clone(),
                after: a.clone(),
            }
            .label()
        };
        assert_eq!(label(&base, &one), "Automation Punkt setzen");
        assert_eq!(label(&one, &base), "Automation Punkte löschen");
        let mut off = one.clone();
        off.mode = AutoMode::Off;
        assert_eq!(label(&one, &off), "Automation Modus ändern");
        let moved = with_point(AutoLane::new(LaneId(0), AutoTarget::MasterVolume), 0, 0.9);
        assert_eq!(label(&one, &moved), "Automation ändern");
        let mut curved = one.clone();
        curved.points[0].curve = PointCurve::Hold;
        assert_eq!(label(&one, &curved), "Automation Kurvenform ändern");
    }
}
