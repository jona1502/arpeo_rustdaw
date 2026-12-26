//! Die Befehle zu Takes und Comp (ADR 0038) als fertige Undo Schritte: Comp ändern, "Comp
//! auflösen", "Take löschen" und "Take als eigene Spur". Alle geben `None`, wenn es nichts zu
//! tun gibt, und lassen den Edit noch nicht angewendet.

use rustdaw_model::{
    Clip, ClipContent, Project, Rgb, TakeGroup, TakeGroupId, TakeId, Tick, TrackId,
};

use crate::song::comp::{delete_take, material};
use crate::song::comp_edit::{CompEdit, CompKind, dissolve_change, replace_group};
use crate::song::import::punch_fades;
use crate::song::track_ops::duplicate_edit;
use crate::timeline::edit::edge_fade_ticks;

/// Die Gruppe `group` auf `track`.
fn find(project: &Project, track: TrackId, group: TakeGroupId) -> Option<&TakeGroup> {
    project
        .track(track)?
        .take_groups
        .iter()
        .find(|g| g.id == group)
}

/// Die kurze Blende der Comp Stücke dieser Gruppe.
#[must_use]
pub fn group_fade(project: &Project, group: &TakeGroup) -> Tick {
    edge_fade_ticks(project, group.start).min(edge_fade_ticks(project, group.end()))
}

fn single(kind: CompKind, change: crate::song::comp_edit::CompChange) -> CompEdit {
    CompEdit {
        kind,
        changes: vec![change],
        new_track: None,
    }
}

/// Die Gruppe auf `track` wird zu `new` (Bereich, Grenze oder Überblendung, je nach `kind`).
pub fn change_comp(
    project: &mut Project,
    track: TrackId,
    new: TakeGroup,
    kind: CompKind,
) -> Option<CompEdit> {
    let group = new.id;
    replace_group(project, track, group, Some(new)).map(|c| single(kind, c))
}

/// "Comp auflösen": die Clips bleiben als normale Clips.
#[must_use]
pub fn dissolve(project: &Project, track: TrackId, group: TakeGroupId) -> Option<CompEdit> {
    dissolve_change(project, track, group).map(|c| single(CompKind::Dissolve, c))
}

/// "Take löschen": seine Stücke füllen die anderen Takes, mit dem letzten fällt die Gruppe weg.
pub fn remove_take(
    project: &mut Project,
    track: TrackId,
    group: TakeGroupId,
    take: TakeId,
) -> Option<CompEdit> {
    let old = find(project, track, group)?;
    old.take(take)?;
    let new = delete_take(old, take, group_fade(project, old));
    replace_group(project, track, group, new).map(|c| single(CompKind::DeleteTake, c))
}

/// "Take als eigene Spur": eine Kopie der Spur (Fader, Effekte, Automation) direkt darunter,
/// darauf nur der Take als normaler Clip. Die Gruppe bleibt, wie sie ist.
pub fn take_to_track(
    project: &mut Project,
    track: TrackId,
    group: TakeGroupId,
    take: TakeId,
    color: Rgb,
) -> Option<CompEdit> {
    let owner = project.track(track)?.name.clone();
    let old = find(project, track, group)?;
    let found = old.take(take)?.clone();
    let (from, to) = material(old, &found);
    if from >= to {
        return None;
    }
    let length = to.saturating_sub(from);
    let fades = punch_fades(project, from, length, true, true);
    let mut copy = duplicate_edit(project, track, color)?.track;
    // Der Take einer Aufnahme trägt den Namen der Spur schon ("Lead Vocal 03 Take 2").
    copy.name = if found.name.starts_with(&owner) {
        found.name.clone()
    } else {
        format!("{owner} {}", found.name)
    };
    copy.take_groups.clear();
    copy.frozen = None;
    copy.mute = false;
    copy.solo = false;
    copy.clips = vec![Clip {
        id: project.next_clip_id(),
        start: from,
        length,
        offset: found.offset,
        name: found.name,
        color: None,
        content: ClipContent::Audio {
            asset: found.asset,
            gain_db: found.gain_db,
            fades,
            warp: None,
        },
        comp_of: None,
    }];
    Some(CompEdit {
        kind: CompKind::TakeToTrack,
        changes: Vec::new(),
        new_track: Some((Some(track), copy)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use crate::song::comp::fill_gaps;
    use crate::song::comp_edit::create_group;
    use rustdaw_model::{AssetId, Take, Track, TrackKind};

    /// Spur "Gitarre" mit zwei Takes über 1920..9600, der zweite kommt 1920 Ticks spät.
    fn project() -> (Project, TrackId, TakeGroupId, [TakeId; 2]) {
        let mut p = Project::new("t");
        let id = p.next_track_id();
        let mut track = Track::new(id, "Gitarre", Rgb(1, 2, 3), TrackKind::Audio);
        track.volume_db = -6.0;
        track.mute = true;
        p.tracks.push(track);
        let gid = p.next_take_group_id();
        let takes: Vec<Take> = [(0, 7680), (1920, 7680)]
            .into_iter()
            .enumerate()
            .map(|(i, (lead, length))| Take {
                id: p.next_take_id(),
                name: format!("Take {}", i + 1),
                asset: AssetId(i as u32),
                offset: Tick(7680 * i as u64),
                lead: Tick(lead),
                length: Tick(length),
                gain_db: 0.0,
            })
            .collect();
        let ids = [takes[0].id, takes[1].id];
        let mut group = TakeGroup {
            id: gid,
            start: Tick(1920),
            length: Tick(7680),
            takes,
            comp: Vec::new(),
        };
        fill_gaps(&mut group, Tick(10));
        let change = create_group(&mut p, id, group).expect("Gruppe");
        single(CompKind::Record, change).apply_project(&mut p);
        (p, id, gid, ids)
    }

    #[test]
    fn deleting_a_take_fills_from_the_other_and_the_last_one_takes_the_group() {
        let (mut p, t, gid, [first, second]) = project();
        let before = p.clone();
        let edit = remove_take(&mut p, t, gid, second).expect("löschen");
        assert_eq!(edit.label(), "Take löschen");
        edit.apply_project(&mut p);
        let track = &p.tracks[0];
        assert_eq!(track.take_groups[0].takes.len(), 1);
        assert_eq!(track.clips.len(), 1);
        assert_eq!(track.clips[0].name, "Take 1");
        let last = remove_take(&mut p, t, gid, first).expect("letzter");
        last.apply_project(&mut p);
        assert!(p.tracks[0].take_groups.is_empty());
        assert!(p.tracks[0].clips.is_empty());
        last.revert_project(&mut p);
        edit.revert_project(&mut p);
        assert_eq!(p.tracks, before.tracks);
    }

    #[test]
    fn a_take_becomes_its_own_track_below_and_the_group_stays() {
        let (mut p, t, gid, [_, second]) = project();
        let before = p.clone();
        let edit = take_to_track(&mut p, t, gid, second, Rgb(9, 9, 9)).expect("Spur");
        edit.apply_project(&mut p);
        assert_eq!(p.tracks.len(), 2);
        assert_eq!(p.tracks[0], before.tracks[0]);
        let new = &p.tracks[1];
        assert_eq!(new.name, "Gitarre Take 2");
        assert_eq!(
            (new.color, new.volume_db, new.mute),
            (Rgb(9, 9, 9), -6.0, false)
        );
        assert!(new.take_groups.is_empty());
        let clip = &new.clips[0];
        assert_eq!((clip.start, clip.length), (Tick(3840), Tick(5760)));
        assert_eq!((clip.offset, clip.comp_of), (Tick(7680), None));
        edit.revert_project(&mut p);
        assert_eq!(p.tracks, before.tracks);
    }

    #[test]
    fn unknown_ids_and_unchanged_groups_do_nothing() {
        let (mut p, t, gid, [first, _]) = project();
        assert_eq!(remove_take(&mut p, t, gid, TakeId(99)), None);
        assert_eq!(remove_take(&mut p, t, TakeGroupId(99), first), None);
        assert_eq!(
            take_to_track(&mut p, t, gid, TakeId(99), Rgb(0, 0, 0)),
            None
        );
        assert_eq!(p.tracks.len(), 1);
        let same = p.tracks[0].take_groups[0].clone();
        assert_eq!(change_comp(&mut p, t, same, CompKind::Select), None);
        assert!(dissolve(&p, t, TakeGroupId(99)).is_none());
    }

    #[test]
    fn dissolving_leaves_normal_clips() {
        let (mut p, t, gid, _) = project();
        let edit = dissolve(&p, t, gid).expect("auflösen");
        edit.apply_project(&mut p);
        assert!(p.tracks[0].take_groups.is_empty());
        assert!(p.tracks[0].clips.iter().all(|c| c.comp_of.is_none()));
    }
}
