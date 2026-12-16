//! Mehrere Clips gemeinsam bewegen, kopieren und löschen, ohne gpui.
//!
//! Beim Ziehen eines Clips der Auswahl bestimmt der Zug des Hauptclips (siehe
//! [`super::edit::DragState`]) Zeitversatz und Spurversatz, [`group_previews`] überträgt beides
//! auf alle gewählten Clips. Beim Loslassen macht [`group_move_edit`] daraus genau einen
//! [`GroupClipEdit`], also einen Undo Schritt.
//!
//! # Regeln
//!
//! * Alle Clips bekommen denselben Zeitversatz. Der Beginn eines Clips wird nie negativ, die
//!   Gruppe stoppt am Anfang des Songs, statt sich zu verformen.
//! * Wechselt der Hauptclip die Spur, folgen alle um gleich viele Spuren. Geht das für einen
//!   Clip nicht (Ende der Spurliste, andere Spurart), bleibt die ganze Gruppe auf ihren Spuren.
//! * Unveränderte Clips tauchen im Edit nicht auf.

#![expect(
    unused_imports,
    unused_mut,
    unused_variables,
    reason = "Rumpf folgt im nächsten Commit"
)]

use std::any::Any;

use rustdaw_model::{Clip, ClipId, Project, Tick, TrackId};

use super::edit::{
    ClipEditKind, ClipPlacement, Preview, ReplaceClipEdit, compatible, placement_of,
};
use crate::history::{Commands, Edit};

/// Mehrere Clip Edits als ein Schritt. Die Teile gelten der Reihe nach, jeder rechnet mit dem
/// Stand nach seinen Vorgängern, Zurücknehmen geht in umgekehrter Reihenfolge.
#[derive(Clone, Debug, PartialEq)]
pub struct GroupClipEdit {
    /// Art der Änderung, für das Label.
    pub kind: ClipEditKind,
    /// Die Teile, in Anwendungsreihenfolge.
    pub edits: Vec<ReplaceClipEdit>,
}

impl GroupClipEdit {
    /// Kennungen der neu angelegten Clips (Kopien).
    pub fn new_clip_ids(&self) -> Vec<ClipId> {
        todo!("implemented in next commit")
    }

    /// Sorgt dafür, dass `project.next_clip_id()` nie die Kennung eines angelegten Clips
    /// vergibt, siehe [`ReplaceClipEdit::reserve_ids`].
    pub fn reserve_ids(&self, project: &mut Project) {
        todo!("implemented in next commit")
    }
}

impl Edit for GroupClipEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        todo!("implemented in next commit")
    }

    fn revert_project(&self, project: &mut Project) {
        todo!("implemented in next commit")
    }

    fn label(&self) -> String {
        todo!("implemented in next commit")
    }

    fn as_any(&self) -> Option<&dyn Any> {
        todo!("implemented in next commit")
    }
}

/// Um wie viele Spuren die Gruppe wandert, wenn der Hauptclip von `from` nach `to` wechselt.
/// 0, wenn das für irgendeinen Clip nicht geht (außerhalb der Spuren, andere Spurart).
pub fn group_track_shift(project: &Project, ids: &[ClipId], from: TrackId, to: TrackId) -> isize {
    todo!("implemented in next commit")
}

/// Die Vorschauen aller gewählten Clips (`ids`) zum Zug des Hauptclips `primary`, der Hauptclip
/// eingeschlossen. Clips, die es nicht gibt, fehlen.
pub fn group_previews(project: &Project, ids: &[ClipId], primary: Preview) -> Vec<Preview> {
    todo!("implemented in next commit")
}

/// Edit zum gemeinsamen Verschieben der Clips auf ihre `previews`. Mit `copy` entstehen
/// stattdessen Kopien mit Kennungen aus `new_id`, die Originale bleiben. `None`, wenn sich
/// nichts ändert.
pub fn group_move_edit(
    project: &Project,
    previews: &[Preview],
    copy: bool,
    mut new_id: impl FnMut() -> ClipId,
) -> Option<GroupClipEdit> {
    todo!("implemented in next commit")
}

/// Edit zum Löschen aller `ids`, `None` wenn keiner davon existiert.
pub fn group_delete_edit(project: &Project, ids: &[ClipId]) -> Option<GroupClipEdit> {
    todo!("implemented in next commit")
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{ClipContent, Rgb, Track, TrackKind};

    fn id(n: u32) -> ClipId {
        ClipId(n)
    }

    fn clip(n: u32, start: u64, length: u64) -> Clip {
        Clip {
            id: id(n),
            start: Tick(start),
            length: Tick(length),
            offset: Tick::ZERO,
            name: format!("C{n}"),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        }
    }

    /// Spuren 1 und 2 (MIDI), 3 (Audio). Spur 1: Clips 1 (960..1920), 2 (3840..4800).
    /// Spur 2: Clip 3 (1000..2000).
    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Midi);
        a.clips = vec![clip(1, 960, 960), clip(2, 3840, 960)];
        let mut b = Track::new(TrackId(2), "B", Rgb(1, 2, 3), TrackKind::Midi);
        b.clips = vec![clip(3, 1000, 1000)];
        let c = Track::new(TrackId(3), "C", Rgb(1, 2, 3), TrackKind::Audio);
        p.tracks = vec![a, b, c];
        p
    }

    fn pv(clip: u32, track: u32, start: u64) -> Preview {
        Preview {
            clip: id(clip),
            track: TrackId(track),
            start: Tick(start),
            length: Tick(960),
            offset: Tick::ZERO,
            copy: false,
        }
    }

    fn starts(p: &Project) -> Vec<(u32, u32, u64)> {
        p.tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(|c| (t.id.0, c.id.0, c.start.0)))
            .collect()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn previews_shift_every_clip_by_the_primary_delta() {
        let p = project();
        let out = group_previews(&p, &[id(1), id(3)], pv(1, 1, 1920));
        let got: Vec<_> = out
            .iter()
            .map(|v| (v.clip.0, v.track.0, v.start.0))
            .collect();
        assert_eq!(got, vec![(1, 1, 1920), (3, 2, 1960)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn previews_stop_at_the_start_of_the_song() {
        let p = project();
        // Der Hauptclip wollte 960 nach links, Clip 3 darf nur 1000 weit, Clip 1 nur 960.
        let out = group_previews(&p, &[id(1), id(3)], pv(3, 2, 0));
        let got: Vec<_> = out.iter().map(|v| (v.clip.0, v.start.0)).collect();
        assert_eq!(got, vec![(1, 0), (3, 40)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn previews_follow_a_track_change_of_the_primary() {
        let p = project();
        let out = group_previews(&p, &[id(1), id(2)], pv(1, 2, 960));
        assert!(out.iter().all(|v| v.track == TrackId(2)));
        // Clip 3 liegt schon auf Spur 2, eine Spur tiefer wäre die Audiospur: bleibt.
        let out = group_previews(&p, &[id(1), id(3)], pv(1, 2, 960));
        let tracks: Vec<_> = out.iter().map(|v| v.track.0).collect();
        assert_eq!(tracks, vec![1, 2]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn track_shift_is_refused_when_one_clip_would_not_fit() {
        let p = project();
        assert_eq!(
            group_track_shift(&p, &[id(1), id(2)], TrackId(1), TrackId(2)),
            1
        );
        assert_eq!(
            group_track_shift(&p, &[id(1), id(3)], TrackId(1), TrackId(2)),
            0
        );
        assert_eq!(group_track_shift(&p, &[id(1)], TrackId(1), TrackId(9)), 0);
        assert_eq!(group_track_shift(&p, &[id(3)], TrackId(2), TrackId(1)), -1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn move_edit_is_one_step_and_reverts_exactly() {
        let p = project();
        let previews = group_previews(&p, &[id(1), id(2), id(3)], pv(2, 1, 4800));
        let edit = group_move_edit(&p, &previews, false, || id(99)).expect("Änderung");
        assert_eq!(edit.edits.len(), 3);
        assert_eq!(edit.label(), "3 Clips verschieben");
        let mut q = p.clone();
        edit.apply_project(&mut q);
        assert_eq!(starts(&q), vec![(1, 1, 1920), (1, 2, 4800), (2, 3, 1960)]);
        edit.revert_project(&mut q);
        assert_eq!(q, p);
        edit.apply_project(&mut q);
        assert_eq!(starts(&q), vec![(1, 1, 1920), (1, 2, 4800), (2, 3, 1960)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn move_edit_across_tracks_reverts_the_clip_order() {
        let p = project();
        let previews = group_previews(&p, &[id(1), id(2)], pv(1, 2, 960));
        let edit = group_move_edit(&p, &previews, false, || id(99)).expect("Änderung");
        let mut q = p.clone();
        edit.apply_project(&mut q);
        let ids: Vec<u32> = q.tracks[1].clips.iter().map(|c| c.id.0).collect();
        assert_eq!(ids, vec![3, 1, 2]);
        assert!(q.tracks[0].clips.is_empty());
        edit.revert_project(&mut q);
        assert_eq!(q, p);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn unchanged_previews_give_no_edit() {
        let p = project();
        let previews = group_previews(&p, &[id(1), id(2)], pv(1, 1, 960));
        assert_eq!(group_move_edit(&p, &previews, false, || id(99)), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn copy_edit_keeps_the_originals_and_uses_fresh_ids() {
        let p = project();
        let mut next = 50;
        let previews = group_previews(&p, &[id(1), id(3)], pv(1, 1, 2880));
        let edit = group_move_edit(&p, &previews, true, || {
            next += 1;
            id(next)
        })
        .expect("Kopie");
        assert_eq!(edit.label(), "2 Clips kopieren");
        assert_eq!(edit.new_clip_ids(), vec![id(51), id(52)]);
        let mut q = p.clone();
        edit.apply_project(&mut q);
        assert_eq!(
            starts(&q),
            vec![
                (1, 1, 960),
                (1, 2, 3840),
                (1, 51, 2880),
                (2, 3, 1000),
                (2, 52, 2920)
            ]
        );
        edit.revert_project(&mut q);
        assert_eq!(q, p);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn reserve_ids_moves_the_counter_past_the_copies() {
        let mut p = project();
        let edit = GroupClipEdit {
            kind: ClipEditKind::Copy,
            edits: group_move_edit(&p, &[pv(1, 1, 2880)], true, || id(7))
                .expect("Kopie")
                .edits,
        };
        edit.reserve_ids(&mut p);
        assert!(p.next_clip_id() > id(7));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn delete_edit_removes_all_and_restores_the_order() {
        let p = project();
        let edit = group_delete_edit(&p, &[id(2), id(1), id(3), id(77)]).expect("Löschen");
        assert_eq!(edit.edits.len(), 3);
        assert_eq!(edit.label(), "3 Clips löschen");
        let mut q = p.clone();
        edit.apply_project(&mut q);
        assert!(starts(&q).is_empty());
        edit.revert_project(&mut q);
        assert_eq!(q, p);
        assert_eq!(group_delete_edit(&p, &[id(77)]), None);
    }
}
