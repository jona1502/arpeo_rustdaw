//! Edits der Automation Zeilen für die Historie (ADR 0040, Oberfläche und Undo): eine Geste ist
//! ein [`LaneEdit`] mit der ganzen Lane vorher und nachher (Lanes sind klein), dazu
//! [`AddLaneEdit`] und [`RemoveLaneEdit`].
//!
//! Eine Lane hat keinen Befehl an die Engine: sie gelangt mit dem nächsten Stand des Songs in den
//! Plan der Engine (ADR 0019). Die Edits ändern deshalb nur das Projekt, `apply` und `revert`
//! liefern keine Befehle.

use rustdaw_model::{AutoLane, Project, TrackId};

use crate::history::{Commands, Edit};

/// Ersetzt die Lane mit der Kennung von `lane` in der Spur, legt sie nicht an.
fn replace_lane(project: &mut Project, track: TrackId, lane: &AutoLane) {
    if let Some(slot) = project
        .track_mut(track)
        .and_then(|t| t.lanes.iter_mut().find(|l| l.id == lane.id))
    {
        *slot = lane.clone();
    }
}

/// Eine Änderung an einer Lane, ein Schritt der Historie.
#[derive(Clone, Debug, PartialEq)]
pub struct LaneEdit {
    /// Die Spur, die die Lane besitzt.
    pub track: TrackId,
    /// Die Lane vor der Änderung.
    pub before: AutoLane,
    /// Die Lane danach.
    pub after: AutoLane,
}

impl Edit for LaneEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        replace_lane(project, self.track, &self.after);
    }

    fn revert_project(&self, project: &mut Project) {
        replace_lane(project, self.track, &self.before);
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

/// Eine neue Lane an einer Spur.
#[derive(Clone, Debug, PartialEq)]
pub struct AddLaneEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Die Lane.
    pub lane: AutoLane,
    /// Platz in `Track::lanes`.
    pub index: usize,
}

fn insert_lane(project: &mut Project, track: TrackId, lane: &AutoLane, index: usize) {
    if let Some(t) = project.track_mut(track)
        && !t.lanes.iter().any(|l| l.id == lane.id)
    {
        let at = index.min(t.lanes.len());
        t.lanes.insert(at, lane.clone());
    }
}

fn remove_lane(project: &mut Project, track: TrackId, lane: &AutoLane) {
    if let Some(t) = project.track_mut(track) {
        t.lanes.retain(|l| l.id != lane.id);
    }
}

impl Edit for AddLaneEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        insert_lane(project, self.track, &self.lane, self.index);
    }

    fn revert_project(&self, project: &mut Project) {
        remove_lane(project, self.track, &self.lane);
    }

    fn label(&self) -> String {
        "Automation Lane anlegen".into()
    }
}

/// Eine entfernte Lane samt Punkten, damit Undo sie ganz zurückbringt.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoveLaneEdit {
    /// Die Spur.
    pub track: TrackId,
    /// Die Lane mit allen Punkten.
    pub lane: AutoLane,
    /// Platz in `Track::lanes`.
    pub index: usize,
}

impl Edit for RemoveLaneEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        remove_lane(project, self.track, &self.lane);
    }

    fn revert_project(&self, project: &mut Project) {
        insert_lane(project, self.track, &self.lane, self.index);
    }

    fn label(&self) -> String {
        "Automation Lane entfernen".into()
    }
}

/// Der Edit, der eine neue, leere Lane für `target` an die Spur legt. `None` ohne die Spur oder
/// wenn sie für dieses Ziel schon eine Lane hat (höchstens eine je Ziel). Die Kennung kommt aus
/// dem Zähler des Projekts, der Edit ist noch nicht angewendet.
pub fn add_lane_edit(
    project: &mut Project,
    track: TrackId,
    target: rustdaw_model::AutoTarget,
) -> Option<AddLaneEdit> {
    let t = project.track(track)?;
    if t.lanes.iter().any(|l| l.target == target) {
        return None;
    }
    let index = t.lanes.len();
    let id = project.next_lane_id();
    Some(AddLaneEdit {
        track,
        lane: AutoLane::new(id, target),
        index,
    })
}

/// Der Edit, der die Lane `lane` der Spur entfernt. `None` ohne die Spur oder die Lane.
pub fn remove_lane_edit(
    project: &Project,
    track: TrackId,
    lane: rustdaw_model::LaneId,
) -> Option<RemoveLaneEdit> {
    let t = project.track(track)?;
    let index = t.lanes.iter().position(|l| l.id == lane)?;
    Some(RemoveLaneEdit {
        track,
        lane: t.lanes.get(index)?.clone(),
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

    fn track(p: &Project) -> TrackId {
        p.tracks[0].id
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
    fn a_lane_edit_applies_and_reverts_the_whole_lane() {
        let mut p = project();
        let t = track(&p);
        let add = add_lane_edit(&mut p, t, AutoTarget::TrackVolume(t)).unwrap();
        add.apply_project(&mut p);
        let before = p.tracks[0].lanes[0].clone();
        let after = with_point(before.clone(), 480, 0.4);
        let edit = LaneEdit {
            track: t,
            before: before.clone(),
            after: after.clone(),
        };
        edit.apply_project(&mut p);
        assert_eq!(p.tracks[0].lanes[0], after);
        edit.revert_project(&mut p);
        assert_eq!(p.tracks[0].lanes[0], before);
    }

    #[test]
    fn a_lane_edit_for_a_missing_lane_or_track_changes_nothing() {
        let mut p = project();
        let snapshot = p.clone();
        let lane = AutoLane::new(LaneId(9), AutoTarget::MasterVolume);
        let edit = LaneEdit {
            track: track(&p),
            before: lane.clone(),
            after: with_point(lane.clone(), 1, 0.5),
        };
        edit.apply_project(&mut p);
        let other = LaneEdit {
            track: TrackId(99),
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
        let a = add_lane_edit(&mut p, t, vol).unwrap();
        a.apply_project(&mut p);
        assert!(add_lane_edit(&mut p, t, vol).is_none());
        let b = add_lane_edit(&mut p, t, AutoTarget::TrackPan(t)).unwrap();
        b.apply_project(&mut p);
        assert_ne!(a.lane.id, b.lane.id);
        assert_eq!(b.index, 1);
        assert_eq!(p.tracks[0].lanes.len(), 2);
        assert!(add_lane_edit(&mut p, TrackId(99), vol).is_none());
    }

    #[test]
    fn add_reverts_to_no_lane_and_redo_keeps_the_id() {
        let mut p = project();
        let t = track(&p);
        let add = add_lane_edit(&mut p, t, AutoTarget::TrackPan(t)).unwrap();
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
            let add = add_lane_edit(&mut p, t, target).unwrap();
            add.apply_project(&mut p);
        }
        let lane = with_point(p.tracks[0].lanes[0].clone(), 960, 0.9);
        p.tracks[0].lanes[0] = lane.clone();
        let rm = remove_lane_edit(&p, t, lane.id).unwrap();
        rm.apply_project(&mut p);
        assert_eq!(p.tracks[0].lanes.len(), 1);
        assert_eq!(p.tracks[0].lanes[0].target, AutoTarget::TrackPan(t));
        rm.revert_project(&mut p);
        assert_eq!(p.tracks[0].lanes[0], lane);
        assert_eq!(p.tracks[0].lanes.len(), 2);
        assert!(remove_lane_edit(&p, t, LaneId(77)).is_none());
        assert!(remove_lane_edit(&p, TrackId(99), lane.id).is_none());
    }

    #[test]
    fn the_edits_send_no_engine_commands() {
        let mut p = project();
        let t = track(&p);
        let add = add_lane_edit(&mut p, t, AutoTarget::TrackVolume(t)).unwrap();
        let mut out = Commands::new();
        add.apply(&mut out);
        add.revert(&mut out);
        assert!(out.is_empty());
    }

    #[test]
    fn one_gesture_is_one_undo_step() {
        let mut p = project();
        let t = track(&p);
        let add = add_lane_edit(&mut p, t, AutoTarget::TrackVolume(t)).unwrap();
        add.apply_project(&mut p);
        let mut history = History::new();
        history.push(add);
        let before = p.tracks[0].lanes[0].clone();
        // Ein Zug über viele Zwischenstände meldet erst beim Loslassen einen einzigen Edit.
        let after = with_point(with_point(before.clone(), 0, 0.2), 960, 0.8);
        let edit = LaneEdit {
            track: t,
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
    fn labels_name_the_change() {
        let base = AutoLane::new(LaneId(0), AutoTarget::MasterVolume);
        let one = with_point(base.clone(), 0, 0.5);
        let label = |b: &AutoLane, a: &AutoLane| {
            LaneEdit {
                track: TrackId(0),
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
