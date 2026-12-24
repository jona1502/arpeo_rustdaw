//! Verschieben eines Effekts auf eine andere Spur oder den Master, ohne gpui.
//!
//! Ein Schritt im Verlauf: der Effekt verlässt seinen Platz, belegt den neuen, und die Lanes seiner
//! Parameter ziehen zum neuen Besitzer mit. Innerhalb einer Spur ordnet
//! [`crate::mixer::full::insert_move`] um. Ein Oberflächen Edit über die vorhandenen Modelltypen,
//! `model` bleibt unverändert.

use rustdaw_model::{AutoLane, AutoTarget, LaneId, Project, Slot};

use crate::history::{Commands, Edit};
use crate::history_size::lane_heap;
use crate::mixer::master::MASTER_NAME;
use crate::popup::effect_logic::{InsertOwner, Key};
use crate::song::plugin_choice::{copy_slot, fits};
use crate::timeline::autolane_edit::lanes_mut;
use crate::timeline::lane_target::{LaneOwner, lanes_of};

/// Verschiebt einen Effekt samt Automation zu einem anderen Besitzer.
#[derive(Clone, Debug, PartialEq)]
pub struct MoveEffectEdit {
    /// Besitzer und Platz vorher.
    pub from: Key,
    /// Besitzer und Platz danach, vorher frei.
    pub to: Key,
    /// Name des Ziels, nur für das Label.
    name: String,
    /// Der Inhalt des alten Platzes.
    taken: Slot,
    /// Der Inhalt des neuen: derselbe Effekt, ein Plugin mit eigener Instanz.
    placed: Slot,
    /// Die Lanes, die mitziehen, mit ihrer Stelle beim alten Besitzer.
    lanes: Vec<(usize, LaneId)>,
    /// Lanes des neuen Besitzers, die ein früherer Effekt im Platz hinterließ und die dasselbe Ziel
    /// hätten wie eine mitziehende. Sie weichen, Zurücknehmen bringt sie wieder.
    displaced: Vec<(usize, AutoLane)>,
}

/// Der Edit dazu. `None` bei gleichem Besitzer, leerem altem oder belegtem neuem Platz, fehlender
/// Spur und einem Instrument, das am Ziel keine Noten bekommt.
pub fn move_effect_edit(project: &Project, from: Key, to: Key) -> Option<MoveEffectEdit> {
    let taken = slots(project, from.0)?.get(from.1)?;
    let free = matches!(slots(project, to.0)?.get(to.1)?, Slot::Empty);
    if from.0 == to.0 || !free || matches!(taken, Slot::Empty) {
        return None;
    }
    let (name, suits) = match to.0 {
        InsertOwner::Track(id) => {
            let track = project.track(id)?;
            (track.name.clone(), fits(track, taken))
        }
        InsertOwner::Master => {
            let instrument = taken.external().is_some_and(|p| p.instrument);
            (MASTER_NAME.to_owned(), !instrument)
        }
    };
    if !suits {
        return None;
    }
    let moving = lanes_of(project, lane_owner(from.0)).iter().enumerate();
    let moving: Vec<(usize, &AutoLane)> = moving
        .filter(|(_, lane)| moved_target(lane.target, from, to).is_some())
        .collect();
    let in_the_way = |lane: &AutoLane| {
        let mut targets = moving.iter().map(|(_, l)| moved_target(l.target, from, to));
        targets.any(|target| target == Some(lane.target))
    };
    let displaced = lanes_of(project, lane_owner(to.0)).iter().enumerate();
    let displaced = displaced
        .filter(|(_, lane)| in_the_way(lane))
        .map(|(at, lane)| (at, lane.clone()))
        .collect();
    Some(MoveEffectEdit {
        from,
        to,
        name,
        taken: taken.clone(),
        placed: copy_slot(taken),
        lanes: moving.iter().map(|(at, lane)| (*at, lane.id)).collect(),
        displaced,
    })
}

fn slots(project: &Project, owner: InsertOwner) -> Option<&[Slot]> {
    match owner {
        InsertOwner::Track(id) => project.track(id).map(|t| t.inserts.as_slice()),
        InsertOwner::Master => Some(&project.master_inserts),
    }
}

fn set_slot(project: &mut Project, (owner, slot): Key, value: &Slot) {
    let slots = match owner {
        InsertOwner::Track(id) => project.track_mut(id).map(|t| &mut t.inserts),
        InsertOwner::Master => Some(&mut project.master_inserts),
    };
    if let Some(slot) = slots.and_then(|s| s.get_mut(slot)) {
        slot.clone_from(value);
    }
}

fn lane_owner(owner: InsertOwner) -> LaneOwner {
    match owner {
        InsertOwner::Track(id) => LaneOwner::Track(id),
        InsertOwner::Master => LaneOwner::Master,
    }
}

/// Das Ziel eines Parameters im Platz `from`, auf den Platz `to` gelegt. `None` für jedes andere.
fn moved_target(target: AutoTarget, from: Key, to: Key) -> Option<AutoTarget> {
    let (key, param) = match target {
        AutoTarget::Insert { track, slot, param } => {
            ((InsertOwner::Track(track), usize::from(slot)), param)
        }
        AutoTarget::MasterInsert { slot, param } => {
            ((InsertOwner::Master, usize::from(slot)), param)
        }
        _ => return None,
    };
    if key != from {
        return None;
    }
    let slot = u8::try_from(to.1).ok()?;
    Some(match to.0 {
        InsertOwner::Track(track) => AutoTarget::Insert { track, slot, param },
        InsertOwner::Master => AutoTarget::MasterInsert { slot, param },
    })
}

/// Nimmt die Lane beim Besitzer von `from` heraus und legt ihr Ziel auf `to`.
fn take_lane(project: &mut Project, id: LaneId, from: Key, to: Key) -> Option<AutoLane> {
    let lanes = lanes_mut(project, lane_owner(from.0))?;
    let at = lanes.iter().position(|l| l.id == id)?;
    let target = moved_target(lanes.get(at)?.target, from, to)?;
    let mut lane = lanes.remove(at);
    lane.target = target;
    Some(lane)
}

fn put_lane(project: &mut Project, owner: InsertOwner, at: usize, lane: AutoLane) {
    if let Some(lanes) = lanes_mut(project, lane_owner(owner)) {
        lanes.insert(at.min(lanes.len()), lane);
    }
}

impl MoveEffectEdit {
    /// Ob beide Besitzer noch da sind. Sonst ginge der Effekt verloren.
    fn possible(&self, project: &Project) -> bool {
        slots(project, self.from.0).is_some() && slots(project, self.to.0).is_some()
    }
}

impl Edit for MoveEffectEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        if !self.possible(project) {
            return;
        }
        set_slot(project, self.from, &Slot::Empty);
        set_slot(project, self.to, &self.placed);
        if let Some(lanes) = lanes_mut(project, lane_owner(self.to.0)) {
            lanes.retain(|l| !self.displaced.iter().any(|(_, d)| d.id == l.id));
        }
        for (_, id) in &self.lanes {
            if let Some(lane) = take_lane(project, *id, self.from, self.to) {
                put_lane(project, self.to.0, usize::MAX, lane);
            }
        }
    }

    fn revert_project(&self, project: &mut Project) {
        if !self.possible(project) {
            return;
        }
        set_slot(project, self.to, &Slot::Empty);
        set_slot(project, self.from, &self.taken);
        for (at, id) in &self.lanes {
            if let Some(lane) = take_lane(project, *id, self.to, self.from) {
                put_lane(project, self.from.0, *at, lane);
            }
        }
        for (at, lane) in &self.displaced {
            put_lane(project, self.to.0, *at, lane.clone());
        }
    }

    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
            + self.lanes.len() * std::mem::size_of::<(usize, LaneId)>()
            + self.displaced.iter().fold(0, |sum, (_, lane)| {
                sum + std::mem::size_of::<(usize, AutoLane)>() + lane_heap(lane)
            })
    }

    fn label(&self) -> String {
        let plugin = match &self.taken {
            Slot::Plugin { name, .. } => name.as_str(),
            Slot::Empty => "Insert",
        };
        format!("{plugin} nach {} verschieben", self.name)
    }
}
