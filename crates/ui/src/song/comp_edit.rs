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

/// Der Stand von `track` zur Gruppe `group`: die Gruppe und alle ihre Clips, leer ohne Spur
/// oder Gruppe.
#[must_use]
pub fn state_of(project: &Project, track: TrackId, group: TakeGroupId) -> CompState {
    let Some(track) = project.track(track) else {
        return CompState::default();
    };
    CompState {
        group: track
            .take_groups
            .iter()
            .enumerate()
            .find(|(_, g)| g.id == group)
            .map(|(i, g)| (i, g.clone())),
        clips: track
            .clips
            .iter()
            .enumerate()
            .filter(|(_, c)| c.comp_of == Some(group))
            .map(|(i, c)| (i, c.clone()))
            .collect(),
    }
}

/// Die Clips von `group` mit frischen Kennungen, ab `at` hintereinander in der Liste.
fn derived(project: &mut Project, group: &TakeGroup, at: usize) -> Vec<(usize, Clip)> {
    group
        .materialize(|| project.next_clip_id())
        .into_iter()
        .enumerate()
        .map(|(i, c)| (at.saturating_add(i), c))
        .collect()
}

/// Die Änderung, mit der auf `track` die Gruppe `group` durch `new` ersetzt wird (`None`
/// entfernt sie samt Clips): die Clips leitet `new` mit frischen Kennungen ab, sie liegen, wo
/// der erste alte lag. `None` ohne Spur oder Gruppe oder ohne Änderung.
pub fn replace_group(
    project: &mut Project,
    track: TrackId,
    group: TakeGroupId,
    new: Option<TakeGroup>,
) -> Option<CompChange> {
    let before = state_of(project, track, group);
    let (at, old) = before.group.as_ref()?;
    let at = *at;
    if new.as_ref() == Some(old) {
        return None;
    }
    let first = before
        .clips
        .first()
        .map(|(i, _)| *i)
        .or_else(|| project.track(track).map(|t| t.clips.len()))?;
    let after = match new {
        Some(new) => {
            let clips = derived(project, &new, first);
            CompState {
                group: Some((at, new)),
                clips,
            }
        }
        None => CompState::default(),
    };
    Some(CompChange {
        track,
        before,
        after,
    })
}

/// Die Änderung, mit der auf `track` die neue Gruppe `group` samt ihren Clips entsteht, `None`
/// ohne Spur.
pub fn create_group(project: &mut Project, track: TrackId, group: TakeGroup) -> Option<CompChange> {
    let (groups, clips) = project
        .track(track)
        .map(|t| (t.take_groups.len(), t.clips.len()))?;
    let derived = derived(project, &group, clips);
    Some(CompChange {
        track,
        before: CompState::default(),
        after: CompState {
            group: Some((groups, group)),
            clips: derived,
        },
    })
}

/// "Comp auflösen": die Clips bleiben als normale Clips, die Gruppe fällt weg.
#[must_use]
pub fn dissolve_change(
    project: &Project,
    track: TrackId,
    group: TakeGroupId,
) -> Option<CompChange> {
    let before = state_of(project, track, group);
    before.group.as_ref()?;
    let clips = before
        .clips
        .iter()
        .map(|(i, c)| {
            let mut c = c.clone();
            c.comp_of = None;
            (*i, c)
        })
        .collect();
    Some(CompChange {
        track,
        before,
        after: CompState { group: None, clips },
    })
}

/// Ersetzt auf der Spur den Stand `from` durch `to`.
fn swap(project: &mut Project, track: TrackId, from: &CompState, to: &CompState) {
    let Some(track) = project.track_mut(track) else {
        return;
    };
    track
        .clips
        .retain(|c| !from.clips.iter().any(|(_, old)| old.id == c.id));
    if let Some((_, group)) = &from.group {
        track.take_groups.retain(|g| g.id != group.id);
    }
    if let Some((at, group)) = &to.group
        && !track.take_groups.iter().any(|g| g.id == group.id)
    {
        let at = (*at).min(track.take_groups.len());
        track.take_groups.insert(at, group.clone());
    }
    // Aufsteigend eingefügt landet jeder wieder auf seinem Platz.
    for (at, clip) in &to.clips {
        if !track.clips.iter().any(|c| c.id == clip.id) {
            let at = (*at).min(track.clips.len());
            track.clips.insert(at, clip.clone());
        }
    }
}

impl CompState {
    fn heap(&self) -> usize {
        self.group.as_ref().map_or(0, |(_, g)| take_group_heap(g))
            + std::mem::size_of_val(self.clips.as_slice())
            + self.clips.iter().map(|(_, c)| clip_heap(c)).sum::<usize>()
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        if let Some((_, group)) = &self.group {
            out.extend(group.takes.iter().map(|t| t.asset));
        }
        for (_, clip) in &self.clips {
            clip_assets(clip, out);
        }
    }
}

impl Edit for CompEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self)
            + std::mem::size_of_val(self.changes.as_slice())
            + self
                .changes
                .iter()
                .map(|c| c.before.heap() + c.after.heap())
                .sum::<usize>()
            + self.new_track.as_ref().map_or(0, |(_, t)| track_heap(t))
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        for change in &self.changes {
            change.before.assets(out);
            change.after.assets(out);
        }
        if let Some((_, track)) = &self.new_track {
            track_assets(track, out);
        }
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        for c in &self.changes {
            swap(project, c.track, &c.before, &c.after);
        }
        if let Some((behind, track)) = &self.new_track
            && project.track(track.id).is_none()
        {
            match behind.and_then(|id| project.tracks.iter().position(|t| t.id == id)) {
                Some(at) => project.tracks.insert(at + 1, track.clone()),
                None => insert_track_in_order(project, track.clone()),
            }
        }
    }

    fn revert_project(&self, project: &mut Project) {
        if let Some((_, track)) = &self.new_track {
            project.tracks.retain(|t| t.id != track.id);
        }
        for c in self.changes.iter().rev() {
            swap(project, c.track, &c.after, &c.before);
        }
    }

    fn label(&self) -> String {
        match self.kind {
            CompKind::Record => "Takes aufnehmen",
            CompKind::Select => "Comp ändern",
            CompKind::Boundary => "Comp Grenze verschieben",
            CompKind::Crossfade => "Comp Überblendung ändern",
            CompKind::Dissolve => "Comp auflösen",
            CompKind::DeleteTake => "Take löschen",
            CompKind::TakeToTrack => "Take als eigene Spur",
        }
        .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{ClipContent, ClipId, CompSegment, Fades, Rgb, Take, Tick, TrackKind};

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
                warp: None,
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
    fn creating_adds_group_and_clips_and_undo_restores_exactly() {
        let (mut p, t) = project();
        let g = group(&mut p, 2);
        let change = create_group(&mut p, t, g.clone()).expect("Gruppe");
        let e = edit(CompKind::Record, change);
        let before = p.clone();
        e.apply_project(&mut p);
        let track = p.track(t).unwrap();
        assert_eq!(track.take_groups, std::slice::from_ref(&g));
        assert_eq!(track.clips.len(), 3);
        assert_eq!(track.clips[2].comp_of, Some(g.id));
        let done = p.clone();
        e.revert_project(&mut p);
        assert_eq!(p, before);
        e.apply_project(&mut p);
        assert_eq!(p, done, "Redo bringt dieselben Kennungen");
    }

    #[test]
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
    fn an_unchanged_group_gives_no_change() {
        let (mut p, t, gid) = with_group();
        let same = p.track(t).unwrap().take_groups[0].clone();
        assert_eq!(replace_group(&mut p, t, gid, Some(same)), None);
        assert_eq!(replace_group(&mut p, t, TakeGroupId(99), None), None);
    }

    #[test]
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
