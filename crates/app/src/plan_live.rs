//! Live Werte der Spuren für die Engine (ADR 0019, Nachtrag "Live Mixer der Plan Spuren").
//!
//! Der Mixer ändert Lautstärke, Pan, Mute und Solo einer Spur im Projekt, die Oberfläche meldet
//! danach einen neuen Stand. Die Insert Plätze brauchen ebenfalls keinen neuen Plan, sie gehen
//! eigene Wege an die Engine ([`crate::insert_sync`]) und zählen hier nicht als Änderung. Unterscheidet sich der nur in diesen Werten vom zuletzt gemeldeten,
//! braucht die Engine keinen neuen Plan (ein Tausch beendet gehaltene Noten): [`mix_changes`]
//! liefert stattdessen die geänderten Werte als `PlanTrackValue` je Plan Spur, die Brücke reicht
//! sie als `SetPlanTrack` an die Engine.
//!
//! Plan Spuren sind die Spuren des Projekts in derselben Reihenfolge wie im Plan Bauer
//! ([`crate::plan_build::build_plan`]), der Index im Plan ist der Index in `Project::tracks`.
//! [`plan_track_ids`] liefert dazu die `TrackId` je Index, für die Pegel der Clip Spuren.

use rustdaw_engine::PlanTrackValue;
use rustdaw_model::{Project, TrackId};

/// Die `TrackId` jeder Plan Spur, Index wie `Plan::tracks`.
pub fn plan_track_ids(project: &Project) -> Vec<TrackId> {
    project.tracks.iter().map(|t| t.id).collect()
}

/// Die Live Werte, die von `old` zu `new` geändert sind, je Plan Spur, wenn sich die beiden
/// Projekte nur in Lautstärke, Pan, Mute, Solo und Insert Plätzen von Spuren unterscheiden
/// (Inserts ergeben keinen Wert). `None`, wenn sich
/// noch etwas anderes geändert hat, dann braucht die Engine einen neuen Plan. Je Spur in der
/// Reihenfolge Pegel, Pan, Mute, Solo, Pegel linear wie im Plan Bauer.
pub fn mix_changes(old: &Project, new: &Project) -> Option<Vec<(usize, PlanTrackValue)>> {
    if old.tracks.len() != new.tracks.len() {
        return None;
    }
    // Alles außer den Mixer Werten muss gleich sein, auch Felder, die später dazukommen.
    let mut rest = new.clone();
    for (t, o) in rest.tracks.iter_mut().zip(&old.tracks) {
        t.volume_db = o.volume_db;
        t.pan = o.pan;
        t.mute = o.mute;
        t.solo = o.solo;
        t.inserts.clone_from(&o.inserts);
    }
    // Die Master Plätze gehen eigene Wege (`master_sync`), sie brauchen keinen Plan.
    rest.master_inserts.clone_from(&old.master_inserts);
    if rest != *old {
        return None;
    }
    let mut values = Vec::new();
    for (i, (o, n)) in old.tracks.iter().zip(&new.tracks).enumerate() {
        if o.volume_db != n.volume_db {
            values.push((i, PlanTrackValue::Gain(db_to_gain(n.volume_db))));
        }
        if o.pan != n.pan {
            values.push((i, PlanTrackValue::Pan(n.pan)));
        }
        if o.mute != n.mute {
            values.push((i, PlanTrackValue::Mute(n.mute)));
        }
        if o.solo != n.solo {
            values.push((i, PlanTrackValue::Solo(n.solo)));
        }
    }
    Some(values)
}

/// Dezibel in lineare Verstärkung, dieselbe Rechnung wie im Plan Bauer (ein Test vergleicht).
fn db_to_gain(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_build::build_plan;
    use rustdaw_model::{Clip, ClipContent, ClipId, Rgb, Tick, Track, TrackKind};

    fn project() -> Project {
        let mut p = Project::new("t");
        for (id, name) in [(4, "a"), (1, "b"), (7, "c")] {
            p.tracks.push(Track::new(
                TrackId(id),
                name,
                Rgb(1, 2, 3),
                TrackKind::Audio,
            ));
        }
        p
    }

    #[test]
    fn ids_follow_the_order_of_the_plan_tracks() {
        let mut p = project();
        p.tracks[1].volume_db = -6.0;
        let plan = build_plan(1, 48_000, &p, &[], |_| None);
        let ids = plan_track_ids(&p);
        assert_eq!(ids, vec![TrackId(4), TrackId(1), TrackId(7)]);
        assert_eq!(ids.len(), plan.tracks.len());
    }

    #[test]
    fn a_mixer_change_gives_the_values_of_the_plan_builder() {
        let old = project();
        let mut new = old.clone();
        new.tracks[1].volume_db = -6.0;
        new.tracks[2].pan = -0.5;
        new.tracks[0].mute = true;
        new.tracks[2].solo = true;
        let changes = mix_changes(&old, &new).expect("nur Mixer Werte");
        let plan = build_plan(1, 48_000, &new, &[], |_| None);
        assert_eq!(
            changes,
            vec![
                (0, PlanTrackValue::Mute(true)),
                (1, PlanTrackValue::Gain(plan.tracks[1].gain)),
                (2, PlanTrackValue::Pan(-0.5)),
                (2, PlanTrackValue::Solo(true)),
            ]
        );
    }

    #[test]
    fn an_unchanged_project_gives_no_values() {
        let p = project();
        assert_eq!(mix_changes(&p, &p.clone()), Some(Vec::new()));
    }

    #[test]
    fn an_insert_change_needs_no_new_plan_and_gives_no_values() {
        let old = project();
        let mut new = old.clone();
        new.tracks[1].inserts[3] = rustdaw_model::Slot::Plugin {
            name: "EQ".into(),
            bypass: true,
        };
        assert_eq!(mix_changes(&old, &new), Some(Vec::new()));
        new.tracks[0].pan = 0.5;
        assert_eq!(
            mix_changes(&old, &new),
            Some(vec![(0, PlanTrackValue::Pan(0.5))])
        );
    }

    #[test]
    fn any_other_change_needs_a_new_plan() {
        let old = project();
        let mut clip = old.clone();
        clip.tracks[0].clips.push(Clip {
            id: ClipId(1),
            start: Tick(0),
            length: Tick(960),
            offset: Tick::ZERO,
            name: "c".into(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        });
        let mut added = old.clone();
        added
            .tracks
            .push(Track::new(TrackId(9), "d", Rgb(0, 0, 0), TrackKind::Audio));
        let mut moved = old.clone();
        moved.tracks.swap(0, 1);
        let mut looped = old.clone();
        looped.loop_range = Some((Tick(0), Tick(960)));
        let mut both = old.clone();
        both.tracks[0].volume_db = -3.0;
        both.loop_range = Some((Tick(0), Tick(960)));
        let mut routed = old.clone();
        routed.tracks[0].output = Some(TrackId(1));
        for (what, new) in [
            ("Ausgang", routed),
            ("Clip", clip),
            ("Spur", added),
            ("Reihenfolge", moved),
            ("Schleife", looped),
            ("Mixer und Schleife", both),
        ] {
            assert_eq!(mix_changes(&old, &new), None, "{what}");
        }
    }

    #[test]
    fn master_inserts_alone_need_neither_a_plan_nor_live_values() {
        // Die Master Plätze gehen eigene Wege (`master_sync`), ein neuer Plan wäre nur ein
        // Tausch ohne Grund.
        let old = project();
        let mut new = old.clone();
        new.master_inserts[0] = rustdaw_model::Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
        };
        assert_eq!(mix_changes(&old, &new), Some(Vec::new()));
        new.tracks[1].pan = 0.5;
        assert_eq!(
            mix_changes(&old, &new),
            Some(vec![(1, PlanTrackValue::Pan(0.5))])
        );
    }
}
