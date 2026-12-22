//! Edit Modus Shuffle, ohne gpui: spätere Clips derselben Spur rücken nach.
//!
//! # Regeln
//!
//! * **Spätere Clips** einer Spur sind die, deren Beginn am oder hinter dem Ende des bearbeiteten
//!   Clips liegt (vor der Änderung). Clips, die ihn überlappen, bleiben stehen.
//! * **Verschieben auf derselben Spur.** Die späteren Clips wandern um denselben Versatz mit, die
//!   Lücke vor dem Clip wird größer oder kleiner, die Abstände dahinter bleiben.
//! * **Verschieben auf eine andere Spur.** Auf der alten Spur schließt sich die Lücke (spätere
//!   Clips rücken um die Länge des Clips nach vorn). Auf der neuen Spur öffnet sich eine Lücke:
//!   Clips, die am oder hinter dem neuen Beginn anfangen, rücken um die Länge nach hinten.
//! * **Kopieren (Strg) und Duplizieren** öffnen nur die Lücke am Ziel, das Original bleibt.
//! * **Löschen** schließt die Lücke. Mehrere Clips werden von hinten nach vorn gelöscht, damit
//!   jeder nur die Clips hinter sich verschiebt.
//! * **Rechter Rand.** Die späteren Clips wandern um die Längenänderung.
//! * **Linker Rand.** Der Beginn des Clips bleibt stehen, der Inhalt wird vorn gekürzt oder
//!   verlängert (`offset` wie beim normalen Zug), das Ende und die späteren Clips wandern um die
//!   Längenänderung (wie Pro Tools).
//! * Gruppen (mehr als ein gewählter Clip) rücken nur beim Löschen nach, Verschieben, Kürzen und
//!   Duplizieren einer Gruppe verhalten sich wie im Modus Grid.
//! * Jede Geste ist ein [`GroupClipEdit`], also ein Undo Schritt. Nachrückende Clips sind Teile
//!   der Art [`ClipEditKind::Shift`] und behalten ihren Platz in der Clip Liste.

use std::collections::HashMap;

use rustdaw_model::{Clip, ClipId, Project, Tick, TrackId};

use super::edit::{ClipEditKind, ClipPlacement, GrabZone, Preview, ReplaceClipEdit, placement_of};
use super::group::GroupClipEdit;
use crate::history::Edit;

/// Vorschau für `clip` auf `track` mit neuem Beginn, Länge und Offset bleiben.
fn shifted_preview(clip: &Clip, track: TrackId, start: u64) -> Preview {
    Preview {
        clip: clip.id,
        track,
        start: Tick(start),
        length: clip.length,
        offset: clip.offset,
        copy: false,
    }
}

/// Die späteren Clips auf `track` (Beginn am oder hinter `from`, ohne `except`), jeder um
/// `delta` verschoben, nie vor Tick 0. Unveränderte fehlen.
fn tail(project: &Project, track: TrackId, from: Tick, delta: i64, except: ClipId) -> Vec<Preview> {
    if delta == 0 {
        return Vec::new();
    }
    project.track(track).map_or_else(Vec::new, |t| {
        t.clips
            .iter()
            .filter(|c| c.id != except && c.start >= from)
            .map(|c| shifted_preview(c, track, c.start.0.saturating_add_signed(delta)))
            .collect()
    })
}

/// Längenunterschied `to - from` als vorzeichenbehaftete Zahl, gesättigt.
fn diff(to: Tick, from: Tick) -> i64 {
    let d = i128::from(to.0) - i128::from(from.0);
    d.clamp(i128::from(i64::MIN), i128::from(i64::MAX)) as i64
}

/// Die Vorschauen eines Zugs am Inneren eines Clips im Modus Shuffle: zuerst `primary` (der
/// gezogene Clip, mit `copy` die Kopie), dann alle nachrückenden Clips. Leer, wenn es den Clip
/// nicht gibt.
pub fn shuffle_move_previews(project: &Project, primary: Preview) -> Vec<Preview> {
    let Some(origin) = placement_of(project, primary.clip) else {
        return Vec::new();
    };
    let o = &origin.clip;
    let mut out = vec![primary];
    if !primary.copy && primary.track == origin.track {
        // Auf derselben Spur wandert der Rest mit.
        out.extend(tail(
            project,
            origin.track,
            o.end(),
            diff(primary.start, o.start),
            o.id,
        ));
        return out;
    }
    // Neuer Beginn je Clip, zuerst die Lücke an der alten Stelle schließen ...
    let mut moved: HashMap<ClipId, (TrackId, u64)> = HashMap::new();
    if !primary.copy {
        let close = diff(Tick::ZERO, o.length);
        for pv in tail(project, origin.track, o.end(), close, o.id) {
            moved.insert(pv.clip, (pv.track, pv.start.0));
        }
    }
    // ... dann am Ziel eine öffnen. Bei einer Kopie rückt auch das Original, wenn es dahinter liegt.
    if let Some(target) = project.track(primary.track) {
        for c in &target.clips {
            if !primary.copy && c.id == o.id {
                continue;
            }
            let now = moved.get(&c.id).map_or(c.start.0, |(_, s)| *s);
            if now >= primary.start.0 {
                moved.insert(c.id, (target.id, now.saturating_add(primary.length.0)));
            }
        }
    }
    // In der Reihenfolge der Spuren und Clip Listen, damit die Vorschau stabil bleibt.
    for track in &project.tracks {
        for c in &track.clips {
            if let Some((t, start)) = moved.get(&c.id)
                && (*t != track.id || *start != c.start.0)
            {
                out.push(shifted_preview(c, *t, *start));
            }
        }
    }
    out
}

/// Die Vorschauen eines Zugs am Rand eines Clips im Modus Shuffle: zuerst der Clip selbst (am
/// linken Rand mit festem Beginn), dann die nachrückenden Clips. Leer bei [`GrabZone::Body`] und
/// wenn es den Clip nicht gibt.
pub fn shuffle_resize_previews(
    project: &Project,
    primary: Preview,
    zone: GrabZone,
) -> Vec<Preview> {
    let Some(origin) = placement_of(project, primary.clip) else {
        return Vec::new();
    };
    let o = &origin.clip;
    let main = match zone {
        GrabZone::Body => return Vec::new(),
        // Der Beginn bleibt stehen, Länge und Offset kommen aus dem normalen Zug.
        GrabZone::LeftEdge => Preview {
            start: o.start,
            ..primary
        },
        GrabZone::RightEdge => primary,
    };
    let mut out = vec![main];
    out.extend(tail(
        project,
        origin.track,
        o.end(),
        diff(main.length, o.length),
        o.id,
    ));
    out
}

/// Ersetzt `before` durch `clip` am selben Platz der Clip Liste.
fn in_place(kind: ClipEditKind, before: ClipPlacement, clip: Clip) -> ReplaceClipEdit {
    ReplaceClipEdit {
        kind,
        after: Some(ClipPlacement {
            clip,
            ..before.clone()
        }),
        before: Some(before),
        also: None,
    }
}

/// Der Edit für den bearbeiteten Clip, `None` wenn sich nichts ändert.
fn main_edit(
    scratch: &Project,
    pv: &Preview,
    copy: bool,
    new_id: impl FnOnce() -> ClipId,
) -> Option<ReplaceClipEdit> {
    let before = placement_of(scratch, pv.clip)?;
    let c = &before.clip;
    let clip = |id: ClipId| {
        Clip {
            id,
            start: pv.start,
            length: pv.length,
            offset: pv.offset,
            ..c.clone()
        }
        .clamp_fades()
    };
    let len = scratch.track(pv.track)?.clips.len();
    if copy {
        return Some(ReplaceClipEdit {
            kind: ClipEditKind::Copy,
            before: None,
            after: Some(ClipPlacement {
                track: pv.track,
                index: len,
                clip: clip(new_id()),
            }),
            also: None,
        });
    }
    if (pv.length, pv.offset) != (c.length, c.offset) {
        return Some(in_place(ClipEditKind::Resize, before.clone(), clip(c.id)));
    }
    if pv.start == c.start && pv.track == before.track {
        return None;
    }
    // Wie beim normalen Verschieben liegt der Clip danach oben.
    let others = len - usize::from(pv.track == before.track).min(len);
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Move,
        after: Some(ClipPlacement {
            track: pv.track,
            index: others,
            clip: clip(c.id),
        }),
        before: Some(before.clone()),
        also: None,
    })
}

/// Edit für einen nachrückenden Clip am selben Platz, `None` wenn er schon dort steht.
fn shift_edit(scratch: &Project, pv: &Preview) -> Option<ReplaceClipEdit> {
    let before = placement_of(scratch, pv.clip)?;
    if before.clip.start == pv.start {
        return None;
    }
    let clip = Clip {
        start: pv.start,
        ..before.clip.clone()
    };
    Some(in_place(ClipEditKind::Shift, before, clip))
}

/// Edit aus Vorschauen wie von [`shuffle_move_previews`] oder [`shuffle_resize_previews`]: der
/// erste Eintrag ist der bearbeitete Clip, mit `copy` entsteht eine Kopie mit der Kennung aus
/// `new_id`. `None`, wenn sich nichts ändert.
pub fn shuffle_edit(
    project: &Project,
    previews: &[Preview],
    copy: bool,
    new_id: impl FnOnce() -> ClipId,
) -> Option<GroupClipEdit> {
    let (first, rest) = previews.split_first()?;
    let mut scratch = project.clone();
    let main = main_edit(&scratch, first, copy, new_id)?;
    let kind = main.kind;
    main.apply_project(&mut scratch);
    let mut edits = vec![main];
    for pv in rest {
        // Nachrückende Clips wechseln nie die Spur.
        if let Some(edit) = shift_edit(&scratch, pv) {
            edit.apply_project(&mut scratch);
            edits.push(edit);
        }
    }
    Some(GroupClipEdit { kind, edits })
}

/// Edit zum Löschen aller `ids` im Modus Shuffle, `None` wenn keiner davon existiert.
pub fn shuffle_delete_edit(project: &Project, ids: &[ClipId]) -> Option<GroupClipEdit> {
    let mut places: Vec<ClipPlacement> = ids
        .iter()
        .filter_map(|id| placement_of(project, *id))
        .collect();
    // Von hinten nach vorn, damit jeder nur die Clips hinter sich verschiebt.
    places.sort_by_key(|p| std::cmp::Reverse(p.clip.start));
    let mut scratch = project.clone();
    let mut edits = Vec::new();
    for place in places {
        let Some(before) = placement_of(&scratch, place.clip.id) else {
            continue;
        };
        let (track, end, length, id) = (
            before.track,
            before.clip.end(),
            before.clip.length,
            before.clip.id,
        );
        let delete = ReplaceClipEdit {
            kind: ClipEditKind::Delete,
            before: Some(before),
            after: None,
            also: None,
        };
        delete.apply_project(&mut scratch);
        edits.push(delete);
        for pv in tail(&scratch, track, end, diff(Tick::ZERO, length), id) {
            if let Some(edit) = shift_edit(&scratch, &pv) {
                edit.apply_project(&mut scratch);
                edits.push(edit);
            }
        }
    }
    (!edits.is_empty()).then_some(GroupClipEdit {
        kind: ClipEditKind::Delete,
        edits,
    })
}

/// Edit zum Duplizieren von `clip` direkt hinter das Original im Modus Shuffle: die späteren
/// Clips rücken um die Länge nach hinten. `None`, wenn es den Clip nicht gibt.
pub fn shuffle_duplicate_edit(
    project: &Project,
    clip: ClipId,
    new_id: ClipId,
) -> Option<GroupClipEdit> {
    let origin = placement_of(project, clip)?;
    let o = &origin.clip;
    let mut scratch = project.clone();
    let mut edits = Vec::new();
    for pv in tail(
        project,
        origin.track,
        o.end(),
        diff(o.length, Tick::ZERO),
        o.id,
    ) {
        if let Some(edit) = shift_edit(&scratch, &pv) {
            edit.apply_project(&mut scratch);
            edits.push(edit);
        }
    }
    let len = scratch.track(origin.track)?.clips.len();
    let duplicate = ReplaceClipEdit {
        kind: ClipEditKind::Duplicate,
        before: None,
        after: Some(ClipPlacement {
            track: origin.track,
            index: len,
            clip: Clip {
                id: new_id,
                start: o.end(),
                ..o.clone()
            },
        }),
        also: None,
    };
    edits.push(duplicate);
    Some(GroupClipEdit {
        kind: ClipEditKind::Duplicate,
        edits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{AssetId, Clip, ClipContent, Rgb, Tick, Track, TrackId, TrackKind};

    fn clip(n: u32, start: u64, length: u64) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(n),
            start: Tick(start),
            length: Tick(length),
            offset: Tick::ZERO,
            name: format!("C{n}"),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(1),
                gain_db: 0.0,
                fades: rustdaw_model::Fades::NONE,
            },
        }
    }

    /// Spur 1: Clips 1 (0..100), 2 (100..200), 3 (300..400), 4 (50..150, überlappt 1 und 2).
    /// Spur 2: Clips 5 (0..100), 6 (200..300). Spur 3 MIDI leer.
    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        a.clips = vec![
            clip(1, 0, 100),
            clip(2, 100, 100),
            clip(3, 300, 100),
            clip(4, 50, 100),
        ];
        let mut b = Track::new(TrackId(2), "B", Rgb(1, 2, 3), TrackKind::Audio);
        b.clips = vec![clip(5, 0, 100), clip(6, 200, 100)];
        let c = Track::new(TrackId(3), "C", Rgb(1, 2, 3), TrackKind::Midi);
        p.tracks = vec![a, b, c];
        p
    }

    fn pv(p: &Project, id: u32, track: u32, start: u64) -> Preview {
        let c = p
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .find(|c| c.id == ClipId(id))
            .expect("Clip");
        Preview {
            clip: c.id,
            track: TrackId(track),
            start: Tick(start),
            length: c.length,
            offset: c.offset,
            copy: false,
        }
    }

    /// `(Kennung, Spur, Beginn)` der Vorschauen.
    fn spots(previews: &[Preview]) -> Vec<(u32, u32, u64)> {
        previews
            .iter()
            .map(|p| (p.clip.0, p.track.0, p.start.0))
            .collect()
    }

    /// `(Kennung, Beginn, Länge)` aller Clips einer Spur in Listenreihenfolge.
    fn layout(p: &Project, track: u32) -> Vec<(u32, u64, u64)> {
        p.track(TrackId(track))
            .map(|t| {
                t.clips
                    .iter()
                    .map(|c| (c.id.0, c.start.0, c.length.0))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn moving_on_the_same_track_takes_the_later_clips_along() {
        let p = project();
        // Clip 2 (100..200) um 50 nach hinten: Clip 3 (ab 300) wandert mit, 1 und 4 bleiben.
        let previews = shuffle_move_previews(&p, pv(&p, 2, 1, 150));
        assert_eq!(spots(&previews), vec![(2, 1, 150), (3, 1, 350)]);
        // Nach vorn: die Lücke vor Clip 3 bleibt gleich.
        let previews = shuffle_move_previews(&p, pv(&p, 2, 1, 120));
        assert_eq!(spots(&previews), vec![(2, 1, 120), (3, 1, 320)]);
    }

    #[test]
    fn moving_to_another_track_closes_and_opens_gaps() {
        let p = project();
        // Clip 2 (100..200) auf Spur 2 bei 150: Spur 1 schließt die Lücke (3 auf 200),
        // Spur 2 öffnet eine bei 150 (6 von 200 auf 300), 5 beginnt davor und bleibt.
        let previews = shuffle_move_previews(&p, pv(&p, 2, 2, 150));
        assert_eq!(
            spots(&previews),
            vec![(2, 2, 150), (3, 1, 200), (6, 2, 300)]
        );
    }

    #[test]
    fn copying_only_opens_a_gap_at_the_target() {
        let p = project();
        let mut copy = pv(&p, 1, 2, 100);
        copy.copy = true;
        let previews = shuffle_move_previews(&p, copy);
        // Spur 1 bleibt, auf Spur 2 rückt 6 (ab 200) um 100 nach hinten.
        assert_eq!(spots(&previews), vec![(1, 2, 100), (6, 2, 300)]);
        assert!(previews[0].copy);
        assert!(!previews[1].copy);
    }

    #[test]
    fn unknown_clips_have_no_previews() {
        let p = project();
        let mut ghost = pv(&p, 1, 1, 0);
        ghost.clip = ClipId(99);
        assert!(shuffle_move_previews(&p, ghost).is_empty());
        assert!(shuffle_resize_previews(&p, ghost, GrabZone::RightEdge).is_empty());
        assert!(shuffle_resize_previews(&p, pv(&p, 1, 1, 0), GrabZone::Body).is_empty());
    }

    #[test]
    fn right_edge_moves_the_later_clips_by_the_length_change() {
        let p = project();
        let mut longer = pv(&p, 2, 1, 100);
        longer.length = Tick(150);
        let previews = shuffle_resize_previews(&p, longer, GrabZone::RightEdge);
        assert_eq!(spots(&previews), vec![(2, 1, 100), (3, 1, 350)]);
        let mut shorter = pv(&p, 2, 1, 100);
        shorter.length = Tick(40);
        let previews = shuffle_resize_previews(&p, shorter, GrabZone::RightEdge);
        assert_eq!(spots(&previews), vec![(2, 1, 100), (3, 1, 240)]);
    }

    #[test]
    fn left_edge_keeps_the_start_and_trims_the_content() {
        let p = project();
        // Der normale Zug am linken Rand: Beginn 130, Länge 70, Offset 30.
        let mut trimmed = pv(&p, 2, 1, 130);
        trimmed.length = Tick(70);
        trimmed.offset = Tick(30);
        let previews = shuffle_resize_previews(&p, trimmed, GrabZone::LeftEdge);
        assert_eq!(previews[0].start, Tick(100));
        assert_eq!(previews[0].length, Tick(70));
        assert_eq!(previews[0].offset, Tick(30));
        assert_eq!(spots(&previews[1..]), vec![(3, 1, 270)]);
    }

    #[test]
    fn move_edit_is_one_undo_step_and_restores_the_order() {
        let p = project();
        let previews = shuffle_move_previews(&p, pv(&p, 2, 2, 150));
        let edit = shuffle_edit(&p, &previews, false, || ClipId(77)).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Move);
        assert_eq!(edit.edits[0].kind, ClipEditKind::Move);
        assert!(
            edit.edits[1..]
                .iter()
                .all(|e| e.kind == ClipEditKind::Shift)
        );
        let mut q = p.clone();
        edit.apply_project(&mut q);
        assert_eq!(
            layout(&q, 1),
            vec![(1, 0, 100), (3, 200, 100), (4, 50, 100)]
        );
        assert_eq!(
            layout(&q, 2),
            vec![(5, 0, 100), (6, 300, 100), (2, 150, 100)]
        );
        edit.revert_project(&mut q);
        assert_eq!(q, p);
        assert_eq!(edit.label(), "Clip C2 verschieben (Shuffle)");
    }

    #[test]
    fn copy_edit_uses_the_new_id_and_keeps_the_original() {
        let p = project();
        let mut copy = pv(&p, 1, 2, 100);
        copy.copy = true;
        let previews = shuffle_move_previews(&p, copy);
        let edit = shuffle_edit(&p, &previews, true, || ClipId(77)).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Copy);
        assert_eq!(edit.new_clip_ids(), vec![ClipId(77)]);
        let mut q = p.clone();
        edit.apply_project(&mut q);
        assert_eq!(layout(&q, 1), layout(&p, 1));
        assert_eq!(
            layout(&q, 2),
            vec![(5, 0, 100), (6, 300, 100), (77, 100, 100)]
        );
        edit.revert_project(&mut q);
        assert_eq!(q, p);
    }

    #[test]
    fn resize_edit_changes_length_and_offset_in_place() {
        let p = project();
        let mut trimmed = pv(&p, 2, 1, 130);
        trimmed.length = Tick(70);
        trimmed.offset = Tick(30);
        let previews = shuffle_resize_previews(&p, trimmed, GrabZone::LeftEdge);
        let edit = shuffle_edit(&p, &previews, false, || ClipId(77)).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Resize);
        let mut q = p.clone();
        edit.apply_project(&mut q);
        // Reihenfolge der Liste bleibt.
        assert_eq!(
            layout(&q, 1),
            vec![(1, 0, 100), (2, 100, 70), (3, 270, 100), (4, 50, 100)]
        );
        let c2 = q.track(TrackId(1)).map(|t| t.clips[1].offset);
        assert_eq!(c2, Some(Tick(30)));
        edit.revert_project(&mut q);
        assert_eq!(q, p);
    }

    #[test]
    fn unchanged_previews_make_no_edit() {
        let p = project();
        let previews = shuffle_move_previews(&p, pv(&p, 2, 1, 100));
        assert_eq!(shuffle_edit(&p, &previews, false, || ClipId(77)), None);
        assert_eq!(shuffle_edit(&p, &[], false, || ClipId(77)), None);
    }

    #[test]
    fn deleting_closes_the_gap() {
        let p = project();
        let edit = shuffle_delete_edit(&p, &[ClipId(2)]).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Delete);
        let mut q = p.clone();
        edit.apply_project(&mut q);
        // 3 rückt um 100 vor, 1 und 4 (beginnen vor dem Ende von 2) bleiben.
        assert_eq!(
            layout(&q, 1),
            vec![(1, 0, 100), (3, 200, 100), (4, 50, 100)]
        );
        assert_eq!(layout(&q, 2), layout(&p, 2));
        edit.revert_project(&mut q);
        assert_eq!(q, p);
        assert_eq!(edit.label(), "Clip C2 löschen (Shuffle)");
    }

    #[test]
    fn deleting_several_clips_works_from_the_back() {
        let p = project();
        // 1 (0..100) und 3 (300..400): erst 3 (nichts dahinter), dann 1, dann rückt 2 vor
        // (100 auf 0). 4 beginnt vor dem Ende von 1 und bleibt.
        let edit = shuffle_delete_edit(&p, &[ClipId(1), ClipId(3), ClipId(6)]).expect("Edit");
        let mut q = p.clone();
        edit.apply_project(&mut q);
        assert_eq!(layout(&q, 1), vec![(2, 0, 100), (4, 50, 100)]);
        assert_eq!(layout(&q, 2), vec![(5, 0, 100)]);
        edit.revert_project(&mut q);
        assert_eq!(q, p);
        assert_eq!(edit.label(), "3 Clips löschen (Shuffle)");
        assert_eq!(shuffle_delete_edit(&p, &[ClipId(99)]), None);
        // Ohne spätere Clips rückt nichts nach, das Label nennt den Clip.
        let edit = shuffle_delete_edit(&p, &[ClipId(3)]).expect("Edit");
        assert_eq!(edit.label(), "Clip C3 löschen");
    }

    #[test]
    fn duplicating_opens_a_gap_behind_the_original() {
        let p = project();
        let edit = shuffle_duplicate_edit(&p, ClipId(2), ClipId(77)).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Duplicate);
        assert_eq!(edit.new_clip_ids(), vec![ClipId(77)]);
        let mut q = p.clone();
        edit.apply_project(&mut q);
        assert_eq!(
            layout(&q, 1),
            vec![
                (1, 0, 100),
                (2, 100, 100),
                (3, 400, 100),
                (4, 50, 100),
                (77, 200, 100)
            ]
        );
        edit.revert_project(&mut q);
        assert_eq!(q, p);
        assert_eq!(shuffle_duplicate_edit(&p, ClipId(99), ClipId(77)), None);
    }
}
