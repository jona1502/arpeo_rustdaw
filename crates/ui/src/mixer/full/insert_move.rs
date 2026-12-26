//! Verschieben eines Inserts im Insert Stack des Inspektors per Ziehen.
//!
//! Anders als [`crate::song::inserts::MoveSlotEdit`] (Tausch mit dem Nachbarn) nimmt dieser
//! Edit das Plugin aus seinem Platz und setzt es an der Zielstelle ein, die Plätze dazwischen
//! rücken um eins nach. So bleibt die Reihenfolge der übrigen Effekte im Stack erhalten, wie
//! man es vom Ziehen in einer Liste erwartet. Ein Oberflächen Edit über die vorhandenen
//! Modelltypen, `model` bleibt unverändert.

use rustdaw_model::{AutoTarget, INSERT_SLOTS, Project, Slot};

use crate::history::{Commands, Edit};
use crate::mixer::master::MASTER_NAME;
use crate::popup::effect_logic::{InsertOwner, Key};

/// Eine neue Reihenfolge der Insert Plätze einer Spur oder des Masters. Reglerwerte, Fenster und Automation hängen
/// am Platz und müssen mit ihrem Effekt umziehen, alle lesen den Umzug hier ab.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SlotOrder {
    /// Wem die Plätze gehören.
    pub owner: InsertOwner,
    /// Je neuem Platz der alte.
    old: [usize; INSERT_SLOTS],
}

impl SlotOrder {
    /// Der Umzug, den `change` an den Plätzen vornimmt.
    pub fn new(owner: InsertOwner, change: impl FnOnce(&mut [usize])) -> Self {
        let mut old = std::array::from_fn(|slot| slot);
        change(&mut old);
        Self { owner, old }
    }

    /// Der neue Platz zum alten, außerhalb unverändert.
    pub fn new_slot(&self, old: usize) -> usize {
        self.old.iter().position(|o| *o == old).unwrap_or(old)
    }

    /// Wohin `key` zieht. Plätze anderer Besitzer bleiben.
    pub fn moved(&self, (owner, slot): Key) -> Key {
        if owner == self.owner {
            (owner, self.new_slot(slot))
        } else {
            (owner, slot)
        }
    }

    /// Die Plätze, deren Inhalt sich ändert.
    pub fn changed(&self) -> impl Iterator<Item = Key> + '_ {
        let changed = self.old.iter().enumerate().filter(|(new, old)| new != *old);
        changed.map(|(slot, _)| (self.owner, slot))
    }

    /// Ordnet die Plätze um, ihre Automation zieht mit.
    pub fn apply(&self, project: &mut Project) {
        let (inserts, lanes) = match self.owner {
            InsertOwner::Track(id) => {
                let Some(track) = project.track_mut(id) else {
                    return;
                };
                (&mut track.inserts, &mut track.lanes)
            }
            InsertOwner::Master => (&mut project.master_inserts, &mut project.master_lanes),
        };
        let before = inserts.clone();
        for (slot, &old) in inserts.iter_mut().zip(&self.old) {
            if let Some(effect) = before.get(old) {
                slot.clone_from(effect);
            }
        }
        for lane in lanes {
            let slot = match (&mut lane.target, self.owner) {
                (AutoTarget::Insert { track, slot, .. }, InsertOwner::Track(id))
                    if *track == id =>
                {
                    slot
                }
                (AutoTarget::MasterInsert { slot, .. }, InsertOwner::Master) => slot,
                _ => continue,
            };
            if let Ok(new) = u8::try_from(self.new_slot(usize::from(*slot))) {
                *slot = new;
            }
        }
    }
}

/// Verschiebt das Plugin einer Spur oder des Masters von Platz `from` nach Platz `to`, die Plätze dazwischen
/// rücken nach. Zurücknehmen verschiebt von `to` zurück nach `from`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReorderSlotEdit {
    /// Wem die Plätze gehören.
    pub owner: InsertOwner,
    /// Name der Spur, nur für das Label.
    pub name: String,
    /// Name des verschobenen Plugins, nur für das Label.
    pub plugin: String,
    /// Platz vor dem Verschieben, 0 bis 9.
    pub from: usize,
    /// Platz danach, 0 bis 9.
    pub to: usize,
}

/// Nimmt den Platz `from` heraus und setzt ihn bei `to` ein. Plätze außerhalb lassen alles
/// unberührt.
pub fn move_slot<T>(inserts: &mut [T], from: usize, to: usize) {
    if from >= inserts.len() || to >= inserts.len() {
        return;
    }
    if from < to {
        inserts[from..=to].rotate_left(1);
    } else {
        inserts[to..=from].rotate_right(1);
    }
}

impl ReorderSlotEdit {
    fn order(&self, redo: bool) -> SlotOrder {
        let (from, to) = if redo {
            (self.from, self.to)
        } else {
            (self.to, self.from)
        };
        SlotOrder::new(self.owner, |slots| move_slot(slots, from, to))
    }
}

impl Edit for ReorderSlotEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        self.order(true).apply(project);
    }

    fn revert_project(&self, project: &mut Project) {
        self.order(false).apply(project);
    }

    fn slot_order(&self, redo: bool) -> Option<SlotOrder> {
        Some(self.order(redo))
    }

    fn label(&self) -> String {
        format!("{} in {} verschieben", self.plugin, self.name)
    }
}

/// Der Edit, der das Plugin im Platz `from` nach `to` verschiebt. `None` bei fehlender Spur,
/// leerem Platz `from`, Plätzen außerhalb von 0 bis 9 oder `from == to`.
pub fn reorder_edit(
    project: &Project,
    owner: InsertOwner,
    from: usize,
    to: usize,
) -> Option<ReorderSlotEdit> {
    if from == to || to >= INSERT_SLOTS {
        return None;
    }
    let (title, slots) = match owner {
        InsertOwner::Track(id) => {
            let track = project.track(id)?;
            (track.name.as_str(), &track.inserts)
        }
        InsertOwner::Master => (MASTER_NAME, &project.master_inserts),
    };
    let Slot::Plugin { name, .. } = slots.get(from)? else {
        return None;
    };
    Some(ReorderSlotEdit {
        owner,
        name: title.to_owned(),
        plugin: name.clone(),
        from,
        to,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Rgb, Track, TrackId, TrackKind};

    const T: InsertOwner = InsertOwner::Track(TrackId(0));

    fn plugin(name: &str) -> Slot {
        Slot::Plugin {
            name: name.into(),
            bypass: false,
            external: None,
            sidechain: None,
        }
    }

    /// Lead mit EQ, Comp, DeEss und Reverb auf A bis D.
    fn lead() -> Project {
        let mut p = Project::new("T");
        let id = p.next_track_id();
        let mut track = Track::new(id, "Lead", Rgb(1, 2, 3), TrackKind::Audio);
        for (i, name) in ["EQ", "Comp", "DeEss", "Reverb"].into_iter().enumerate() {
            track.inserts[i] = plugin(name);
        }
        p.tracks.push(track);
        p
    }

    fn names(p: &Project) -> Vec<String> {
        p.tracks[0]
            .inserts
            .iter()
            .map(|s| match s {
                Slot::Plugin { name, .. } => name.clone(),
                Slot::Empty => "-".into(),
            })
            .take(6)
            .collect()
    }

    #[test]
    fn moving_down_shifts_the_slots_between_up_and_undoes() {
        let mut p = lead();
        let edit = reorder_edit(&p, T, 0, 2).expect("edit");
        assert_eq!(edit.label(), "EQ in Lead verschieben");
        edit.apply_project(&mut p);
        assert_eq!(names(&p), ["Comp", "DeEss", "EQ", "Reverb", "-", "-"]);
        edit.revert_project(&mut p);
        assert_eq!(names(&p), ["EQ", "Comp", "DeEss", "Reverb", "-", "-"]);
    }

    #[test]
    fn moving_up_shifts_the_slots_between_down_and_undoes() {
        let mut p = lead();
        let edit = reorder_edit(&p, T, 3, 0).expect("edit");
        edit.apply_project(&mut p);
        assert_eq!(names(&p), ["Reverb", "EQ", "Comp", "DeEss", "-", "-"]);
        edit.revert_project(&mut p);
        assert_eq!(names(&p), ["EQ", "Comp", "DeEss", "Reverb", "-", "-"]);
    }

    #[test]
    fn moving_onto_a_free_slot_keeps_the_bypass() {
        let mut p = lead();
        p.tracks[0].inserts[1] = Slot::Plugin {
            name: "Comp".into(),
            bypass: true,
            external: None,
            sidechain: None,
        };
        reorder_edit(&p, T, 1, 5)
            .expect("edit")
            .apply_project(&mut p);
        assert_eq!(names(&p), ["EQ", "DeEss", "Reverb", "-", "-", "Comp"]);
        assert_eq!(
            p.tracks[0].inserts[5],
            Slot::Plugin {
                name: "Comp".into(),
                bypass: true,
                external: None,
                sidechain: None,
            }
        );
    }

    #[test]
    fn the_master_moves_its_slots_and_lanes_and_nothing_else() {
        use rustdaw_model::{AutoLane, ParamId};
        let mut p = lead();
        p.master_inserts[0] = plugin("EQ");
        p.master_inserts[1] = plugin("Limiter");
        let param = ParamId(2);
        let targets = [
            AutoTarget::MasterInsert { slot: 0, param },
            AutoTarget::MasterInsert { slot: 1, param },
            AutoTarget::MasterVolume,
        ];
        p.master_lanes = targets
            .map(|target| AutoLane::new(p.next_lane_id(), target))
            .to_vec();
        let before = p.clone();
        let edit = reorder_edit(&p, InsertOwner::Master, 0, 2).expect("edit");
        assert_eq!(edit.label(), "EQ in Master verschieben");
        edit.apply_project(&mut p);
        assert_eq!(p.master_inserts[0], plugin("Limiter"));
        assert_eq!(p.master_inserts[2], plugin("EQ"));
        let now: Vec<_> = p.master_lanes.iter().map(|l| l.target).collect();
        let want = [
            AutoTarget::MasterInsert { slot: 2, param },
            AutoTarget::MasterInsert { slot: 0, param },
            AutoTarget::MasterVolume,
        ];
        assert_eq!(now, want);
        assert_eq!(p.tracks, before.tracks);
        edit.revert_project(&mut p);
        assert_eq!(p, before);
        assert_eq!(reorder_edit(&p, InsertOwner::Master, 5, 0), None);
    }

    #[test]
    fn impossible_moves_give_no_edit() {
        let p = lead();
        assert_eq!(reorder_edit(&p, T, 1, 1), None);
        assert_eq!(reorder_edit(&p, T, 5, 0), None, "leerer Platz");
        assert_eq!(reorder_edit(&p, T, 0, INSERT_SLOTS), None);
        assert_eq!(reorder_edit(&p, T, INSERT_SLOTS, 0), None);
        assert_eq!(reorder_edit(&p, InsertOwner::Track(TrackId(7)), 0, 1), None);
    }

    #[test]
    fn move_slot_ignores_out_of_range() {
        let mut slots = [plugin("A"), plugin("B"), Slot::Empty];
        move_slot(&mut slots, 0, 3);
        move_slot(&mut slots, 9, 0);
        assert_eq!(slots, [plugin("A"), plugin("B"), Slot::Empty]);
        move_slot(&mut slots, 0, 2);
        assert_eq!(slots, [plugin("B"), Slot::Empty, plugin("A")]);
    }
}
