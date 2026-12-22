//! Undo Schritt für Takes und Comp (ADR 0038): eine Take Gruppe und ihre abgeleiteten Clips
//! ändern sich zusammen, in einem Schritt, und kommen beim Zurücknehmen samt Kennungen und
//! Reihenfolge wieder.
//!
//! Ein Edit hält je betroffener Spur den Stand vorher und nachher ([`CompState`]). Damit sind
//! Anlegen (Loop Aufnahme), Comp ändern, "Comp auflösen", "Take löschen" und "Take als eigene
//! Spur" derselbe Edit. Die Kennungen vergibt der Bauer aus dem Projekt, bevor der Edit
//! angewendet wird.

use std::collections::BTreeSet;

use rustdaw_model::{AssetId, Clip, Project, TakeGroup, TakeGroupId, Track, TrackId};

use crate::history::{Commands, Edit, insert_track_in_order};
use crate::history_size::{clip_heap, take_group_heap, track_heap};
use crate::song::import::{clip_assets, track_assets};

/// Stand einer Spur, soweit eine Gruppe ihn betrifft.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct CompState {
    /// Die Gruppe mit ihrem Platz in `Track::take_groups`, `None`: es gibt sie nicht.
    pub group: Option<(usize, TakeGroup)>,
    /// Ihre Clips mit ihrem Platz in `Track::clips`, aufsteigend.
    pub clips: Vec<(usize, Clip)>,
}

/// Vorher und Nachher auf einer Spur.
#[derive(Clone, Debug, PartialEq)]
pub struct CompChange {
    /// Die Spur.
    pub track: TrackId,
    /// Stand vor der Änderung.
    pub before: CompState,
    /// Stand danach.
    pub after: CompState,
}

/// Art der Änderung, für das Label.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CompKind {
    /// Loop Aufnahme legt Takes an.
    Record,
    /// Ein Bereich im Comp kommt aus einem anderen Take.
    Select,
    /// Eine Grenze im Comp verschoben.
    Boundary,
    /// Eine Überblendung geändert.
    Crossfade,
    /// Comp auflösen: die Clips bleiben, die Gruppe fällt weg.
    Dissolve,
    /// Ein Take gelöscht.
    DeleteTake,
    /// Ein Take als eigene Spur.
    TakeToTrack,
}

/// Der Edit.
#[derive(Clone, Debug, PartialEq)]
pub struct CompEdit {
    /// Art der Änderung.
    pub kind: CompKind,
    /// Die Änderungen je Spur.
    pub changes: Vec<CompChange>,
    /// Eine neue Spur (samt Clips) und hinter welcher sie steht (`None`: ans Ende).
    pub new_track: Option<(Option<TrackId>, Track)>,
}

/// Der Stand von `track` zur Gruppe `group`, leer ohne Spur oder Gruppe.
pub fn state_of(_project: &Project, _track: TrackId, _group: TakeGroupId) -> CompState {
    CompState::default()
}

/// Die Änderung, mit der auf `track` die Gruppe `group` durch `new` ersetzt wird: die Clips
/// leitet `new` mit frischen Kennungen ab. `None` ohne Spur oder Gruppe oder ohne Änderung.
pub fn replace_group(
    _project: &mut Project,
    _track: TrackId,
    _group: TakeGroupId,
    _new: Option<TakeGroup>,
) -> Option<CompChange> {
    None
}

/// Die Änderung, mit der auf `track` die neue Gruppe `group` samt ihren Clips entsteht.
pub fn create_group(
    _project: &mut Project,
    _track: TrackId,
    _group: TakeGroup,
) -> Option<CompChange> {
    None
}

/// "Comp auflösen": die Clips bleiben als normale Clips, die Gruppe fällt weg.
pub fn dissolve_change(
    _project: &Project,
    _track: TrackId,
    _group: TakeGroupId,
) -> Option<CompChange> {
    None
}

impl Edit for CompEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
    }

    fn assets(&self, _out: &mut BTreeSet<AssetId>) {}

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, _project: &mut Project) {}

    fn revert_project(&self, _project: &mut Project) {}

    fn label(&self) -> String {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{
        ClipContent, ClipId, CompSegment, Fades, Rgb, Take, TakeId, Tick, TrackKind,
    };

    fn plain_clip(project: &mut Project, start: u64) -> Clip {
        Clip {
            id: project.next_clip_id(),
            start: Tick(start),
            length: Tick(100),
            offset: Tick::ZERO,
            name: "n".into(),
            color: None,
            content: ClipContent::Audio {
                asset: AssetId(9),
                gain_db: 0.0,
                fades: Fades::NONE,
            },
            comp_of: None,
        }
    }

    /// Eine Spur mit einem normalen Clip vor und hinter der Stelle der Gruppe.
    fn project() -> (Project, TrackId) {
        let mut p = Project::new("x");
        let id = p.next_track_id();
        let mut track = Track::new(id, "a", Rgb(0, 0, 0), TrackKind::Audio);
        let a = plain_clip(&mut p, 0);
        let b = plain_clip(&mut p, 9000);
        track.clips = vec![a, b];
        p.tracks.push(track);
        (p, id)
    }

    fn group(p: &mut Project, takes: usize) -> TakeGroup {
        let id = p.next_take_group_id();
        let takes: Vec<Take> = (0..takes)
            .map(|i| Take {
                id: p.next_take_id(),
                name: format!("Take {}", i + 1),
                asset: AssetId(1),
                offset: Tick(1000 * i as u64),
                lead: Tick::ZERO,
                length: Tick(1000),
                gain_db: 0.0,
            })
            .collect();
        let comp = takes
            .last()
            .map(|t| CompSegment {
                take: t.id,
                start: Tick(1000),
                length: Tick(1000),
                fade_in: Tick(10),
                fade_out: Tick(10),
            })
            .into_iter()
            .collect();
        TakeGroup {
            id,
            start: Tick(1000),
            length: Tick(1000),
            takes,
            comp,
        }
    }

    fn edit(kind: CompKind, change: CompChange) -> CompEdit {
        CompEdit {
            kind,
            changes: vec![change],
            new_track: None,
        }
    }

    fn ids(p: &Project, track: TrackId) -> Vec<ClipId> {
        p.track(track).unwrap().clips.iter().map(|c| c.id).collect()
    }

    /// Projekt mit angelegter Gruppe, dazu ein Clip hinter den abgeleiteten in der Liste.
    fn with_group() -> (Project, TrackId, TakeGroupId) {
        let (mut p, t) = project();
        let g = group(&mut p, 2);
        let gid = g.id;
        let change = create_group(&mut p, t, g).expect("Gruppe");
        edit(CompKind::Record, change).apply_project(&mut p);
        let extra = plain_clip(&mut p, 20_000);
        p.track_mut(t).unwrap().clips.insert(3, extra);
        (p, t, gid)
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn creating_adds_group_and_clips_and_undo_restores_exactly() {
        let (mut p, t) = project();
        let g = group(&mut p, 2);
        let change = create_group(&mut p, t, g.clone()).expect("Gruppe");
        let e = edit(CompKind::Record, change);
        let before = p.clone();
        e.apply_project(&mut p);
        let track = p.track(t).unwrap();
        assert_eq!(track.take_groups, [g.clone()]);
        assert_eq!(track.clips.len(), 3);
        assert_eq!(track.clips[2].comp_of, Some(g.id));
        let done = p.clone();
        e.revert_project(&mut p);
        assert_eq!(p, before);
        e.apply_project(&mut p);
        assert_eq!(p, done, "Redo bringt dieselben Kennungen");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn replacing_keeps_the_place_in_the_clip_list_and_undo_restores_ids_and_order() {
        let (mut p, t, gid) = with_group();
        let before = p.clone();
        let mut new = p.track(t).unwrap().take_groups[0].clone();
        let first = new.takes[0].id;
        new.comp = vec![
            CompSegment {
                take: first,
                start: Tick(1000),
                length: Tick(500),
                fade_in: Tick(10),
                fade_out: Tick(10),
            },
            CompSegment {
                start: Tick(1500),
                length: Tick(500),
                ..new.comp[0]
            },
        ];
        let change = replace_group(&mut p, t, gid, Some(new)).expect("Änderung");
        let e = edit(CompKind::Select, change);
        e.apply_project(&mut p);
        // Zwei Clips dort, wo der eine lag, die fremden bleiben an ihrem Platz.
        let got = ids(&p, t);
        let old = ids(&before, t);
        assert_eq!(got.len(), 5);
        assert_eq!((got[0], got[1], got[4]), (old[0], old[1], old[3]));
        e.revert_project(&mut p);
        assert_eq!(p.tracks, before.tracks);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn an_unchanged_group_gives_no_change() {
        let (mut p, t, gid) = with_group();
        let same = p.track(t).unwrap().take_groups[0].clone();
        assert_eq!(replace_group(&mut p, t, gid, Some(same)), None);
        assert_eq!(replace_group(&mut p, t, TakeGroupId(99), None), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dissolving_keeps_the_clips_and_undo_links_them_again() {
        let (mut p, t, gid) = with_group();
        let before = p.clone();
        let change = dissolve_change(&p, t, gid).expect("auflösen");
        let e = edit(CompKind::Dissolve, change);
        e.apply_project(&mut p);
        let track = p.track(t).unwrap();
        assert!(track.take_groups.is_empty());
        assert_eq!(ids(&p, t), ids(&before, t), "dieselben Clips");
        assert!(track.clips.iter().all(|c| c.comp_of.is_none()));
        e.revert_project(&mut p);
        assert_eq!(p, before);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn removing_the_group_removes_its_clips_and_a_new_track_is_part_of_the_step() {
        let (mut p, t, gid) = with_group();
        let before = p.clone();
        let change = replace_group(&mut p, t, gid, None).expect("weg");
        let new_id = p.next_track_id();
        let mut track = Track::new(new_id, "neu", Rgb(1, 1, 1), TrackKind::Audio);
        track.clips = vec![plain_clip(&mut p, 0)];
        let mut e = edit(CompKind::TakeToTrack, change);
        e.new_track = Some((Some(t), track));
        e.apply_project(&mut p);
        assert_eq!(p.tracks[1].id, new_id);
        assert_eq!(p.track(t).unwrap().clips.len(), 3);
        e.revert_project(&mut p);
        assert_eq!(p.tracks, before.tracks);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_edit_names_its_files_and_counts_its_size() {
        let (mut p, t) = project();
        let mut g = group(&mut p, 2);
        g.takes[0].asset = AssetId(4);
        let change = create_group(&mut p, t, g).expect("Gruppe");
        let e = edit(CompKind::Record, change);
        let mut out = BTreeSet::new();
        e.assets(&mut out);
        assert_eq!(out, BTreeSet::from([AssetId(1), AssetId(4)]));
        assert!(e.approx_bytes() > std::mem::size_of_val(&e));
        assert_eq!(e.label(), "Takes aufnehmen");
    }
}
