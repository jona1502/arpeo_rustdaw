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

use rustdaw_model::{ClipId, Project};

use super::edit::{GrabZone, Preview};
use super::group::GroupClipEdit;

/// Die Vorschauen eines Zugs am Inneren eines Clips im Modus Shuffle: zuerst `primary` (der
/// gezogene Clip, mit `copy` die Kopie), dann alle nachrückenden Clips. Leer, wenn es den Clip
/// nicht gibt.
pub fn shuffle_move_previews(_project: &Project, _primary: Preview) -> Vec<Preview> {
    Vec::new()
}

/// Die Vorschauen eines Zugs am Rand eines Clips im Modus Shuffle: zuerst der Clip selbst (am
/// linken Rand mit festem Beginn), dann die nachrückenden Clips. Leer bei [`GrabZone::Body`] und
/// wenn es den Clip nicht gibt.
pub fn shuffle_resize_previews(
    _project: &Project,
    _primary: Preview,
    _zone: GrabZone,
) -> Vec<Preview> {
    Vec::new()
}

/// Edit aus Vorschauen wie von [`shuffle_move_previews`] oder [`shuffle_resize_previews`]: der
/// erste Eintrag ist der bearbeitete Clip, mit `copy` entsteht eine Kopie mit der Kennung aus
/// `new_id`. `None`, wenn sich nichts ändert.
pub fn shuffle_edit(
    _project: &Project,
    _previews: &[Preview],
    _copy: bool,
    _new_id: impl FnOnce() -> ClipId,
) -> Option<GroupClipEdit> {
    None
}

/// Edit zum Löschen aller `ids` im Modus Shuffle, `None` wenn keiner davon existiert.
pub fn shuffle_delete_edit(_project: &Project, _ids: &[ClipId]) -> Option<GroupClipEdit> {
    None
}

/// Edit zum Duplizieren von `clip` direkt hinter das Original im Modus Shuffle: die späteren
/// Clips rücken um die Länge nach hinten. `None`, wenn es den Clip nicht gibt.
pub fn shuffle_duplicate_edit(
    _project: &Project,
    _clip: ClipId,
    _new_id: ClipId,
) -> Option<GroupClipEdit> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use crate::timeline::edit::ClipEditKind;
    use rustdaw_model::{AssetId, Clip, ClipContent, Rgb, Tick, Track, TrackId, TrackKind};

    fn clip(n: u32, start: u64, length: u64) -> Clip {
        Clip {
            id: ClipId(n),
            start: Tick(start),
            length: Tick(length),
            offset: Tick::ZERO,
            name: format!("C{n}"),
            color: None,
            content: ClipContent::Audio {
                asset: AssetId(1),
                gain_db: 0.0,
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn unknown_clips_have_no_previews() {
        let p = project();
        let mut ghost = pv(&p, 1, 1, 0);
        ghost.clip = ClipId(99);
        assert!(shuffle_move_previews(&p, ghost).is_empty());
        assert!(shuffle_resize_previews(&p, ghost, GrabZone::RightEdge).is_empty());
        assert!(shuffle_resize_previews(&p, pv(&p, 1, 1, 0), GrabZone::Body).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn unchanged_previews_make_no_edit() {
        let p = project();
        let previews = shuffle_move_previews(&p, pv(&p, 2, 1, 100));
        assert_eq!(shuffle_edit(&p, &previews, false, || ClipId(77)), None);
        assert_eq!(shuffle_edit(&p, &[], false, || ClipId(77)), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
