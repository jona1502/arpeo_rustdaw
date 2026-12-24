//! Verschieben eines Inserts im Insert Stack des Inspektors per Ziehen.
//!
//! Anders als [`crate::song::inserts::MoveSlotEdit`] (Tausch mit dem Nachbarn) nimmt dieser
//! Edit das Plugin aus seinem Platz und setzt es an der Zielstelle ein, die Plätze dazwischen
//! rücken um eins nach. So bleibt die Reihenfolge der übrigen Effekte im Stack erhalten, wie
//! man es vom Ziehen in einer Liste erwartet. Ein Oberflächen Edit über die vorhandenen
//! Modelltypen, `model` bleibt unverändert.

use rustdaw_model::{INSERT_SLOTS, Project, Slot, TrackId};

use crate::history::{Commands, Edit};

/// Verschiebt das Plugin einer Spur von Platz `from` nach Platz `to`, die Plätze dazwischen
/// rücken nach. Zurücknehmen verschiebt von `to` zurück nach `from`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReorderSlotEdit {
    /// Die Spur.
    pub track: TrackId,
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
pub fn move_slot(inserts: &mut [Slot], from: usize, to: usize) {
    if from >= inserts.len() || to >= inserts.len() {
        return;
    }
    if from < to {
        inserts[from..=to].rotate_left(1);
    } else {
        inserts[to..=from].rotate_right(1);
    }
}

impl Edit for ReorderSlotEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        if let Some(track) = project.track_mut(self.track) {
            move_slot(&mut track.inserts, self.from, self.to);
        }
    }

    fn revert_project(&self, project: &mut Project) {
        if let Some(track) = project.track_mut(self.track) {
            move_slot(&mut track.inserts, self.to, self.from);
        }
    }

    fn label(&self) -> String {
        format!("{} in {} verschieben", self.plugin, self.name)
    }
}

/// Der Edit, der das Plugin im Platz `from` nach `to` verschiebt. `None` bei fehlender Spur,
/// leerem Platz `from`, Plätzen außerhalb von 0 bis 9 oder `from == to`.
pub fn reorder_edit(
    project: &Project,
    track: TrackId,
    from: usize,
    to: usize,
) -> Option<ReorderSlotEdit> {
    if from == to || to >= INSERT_SLOTS {
        return None;
    }
    let t = project.track(track)?;
    let Slot::Plugin { name, .. } = t.inserts.get(from)? else {
        return None;
    };
    Some(ReorderSlotEdit {
        track,
        name: t.name.clone(),
        plugin: name.clone(),
        from,
        to,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Rgb, Track, TrackKind};

    const T: TrackId = TrackId(0);

    fn plugin(name: &str) -> Slot {
        Slot::Plugin {
            name: name.into(),
            bypass: false,
            external: None,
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
                external: None
            }
        );
    }

    #[test]
    fn impossible_moves_give_no_edit() {
        let p = lead();
        assert_eq!(reorder_edit(&p, T, 1, 1), None);
        assert_eq!(reorder_edit(&p, T, 5, 0), None, "leerer Platz");
        assert_eq!(reorder_edit(&p, T, 0, INSERT_SLOTS), None);
        assert_eq!(reorder_edit(&p, T, INSERT_SLOTS, 0), None);
        assert_eq!(reorder_edit(&p, TrackId(7), 0, 1), None);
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
