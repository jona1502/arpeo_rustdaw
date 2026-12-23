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

use std::any::Any;

use rustdaw_model::{Clip, ClipId, Project, Rgb, Tick, TrackId};

use super::edit::{
    ClipEditKind, ClipPlacement, GrabZone, Preview, ReplaceClipEdit, compatible, meter_at,
    min_length, placement_of, recolor_edit,
};
use super::viewport::Snap;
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
        self.edits.iter().filter_map(|e| e.new_clip_id()).collect()
    }

    /// Sorgt dafür, dass `project.next_clip_id()` nie die Kennung eines angelegten Clips
    /// vergibt, siehe [`ReplaceClipEdit::reserve_ids`].
    pub fn reserve_ids(&self, project: &mut Project) {
        for edit in &self.edits {
            edit.reserve_ids(project);
        }
    }
}

impl Edit for GroupClipEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self) + self.edits.iter().map(|e| e.approx_bytes()).sum::<usize>()
    }

    fn assets(&self, out: &mut std::collections::BTreeSet<rustdaw_model::AssetId>) {
        for edit in &self.edits {
            edit.assets(out);
        }
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        for edit in &self.edits {
            edit.apply_project(project);
        }
    }

    fn revert_project(&self, project: &mut Project) {
        for edit in self.edits.iter().rev() {
            edit.revert_project(project);
        }
    }

    fn label(&self) -> String {
        if self.kind == ClipEditKind::Crossfade {
            return "Crossfade".to_owned();
        }
        if self.kind == ClipEditKind::Split {
            return "Clip an Transienten teilen".to_owned();
        }
        let what = match self.kind {
            ClipEditKind::Copy => "kopieren",
            ClipEditKind::Delete => "löschen",
            ClipEditKind::Duplicate => "duplizieren",
            ClipEditKind::Resize => "in der Länge ändern",
            ClipEditKind::Recolor => "umfärben",
            ClipEditKind::Gain => "Gain ändern",
            ClipEditKind::Quantize => "quantisieren",
            ClipEditKind::Align => "auf Takt ausrichten",
            ClipEditKind::Paste => "einfügen",
            _ => "verschieben",
        };
        // Im Modus Shuffle zählen nur die bearbeiteten Clips, nicht die nachrückenden.
        let main: Vec<&ReplaceClipEdit> = self
            .edits
            .iter()
            .filter(|e| e.kind != ClipEditKind::Shift)
            .collect();
        // Ein einzelner Clip heißt wie sein eigener Edit, mit Namen.
        let base = match main.as_slice() {
            [one] => one.label(),
            _ => format!("{} Clips {what}", main.len()),
        };
        if main.len() == self.edits.len() {
            base
        } else {
            format!("{base} (Shuffle)")
        }
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// Um wie viele Spuren die Gruppe wandert, wenn der Hauptclip von `from` nach `to` wechselt.
/// 0, wenn das für irgendeinen Clip nicht geht (außerhalb der Spuren, andere Spurart).
pub fn group_track_shift(project: &Project, ids: &[ClipId], from: TrackId, to: TrackId) -> isize {
    let index_of = |id: TrackId| project.tracks.iter().position(|t| t.id == id);
    let (Some(a), Some(b)) = (index_of(from), index_of(to)) else {
        return 0;
    };
    let shift = b as isize - a as isize;
    let fits = ids.iter().all(|id| {
        let Some(place) = placement_of(project, *id) else {
            return true;
        };
        let Some(i) = index_of(place.track) else {
            return false;
        };
        let target = i
            .checked_add_signed(shift)
            .and_then(|j| project.tracks.get(j));
        let kind = project.tracks.get(i).map(|t| t.kind);
        matches!((kind, target), (Some(k), Some(t)) if compatible(k, t.kind))
    });
    if fits { shift } else { 0 }
}

/// Die Vorschauen aller gewählten Clips (`ids`) zum Zug des Hauptclips `primary`, der Hauptclip
/// eingeschlossen. Clips, die es nicht gibt, fehlen.
pub fn group_previews(project: &Project, ids: &[ClipId], primary: Preview) -> Vec<Preview> {
    let Some(origin) = placement_of(project, primary.clip) else {
        return Vec::new();
    };
    let wanted = primary.start.0 as i64 - origin.clip.start.0 as i64;
    let shift = group_track_shift(project, ids, origin.track, primary.track);
    let min_start = ids
        .iter()
        .filter_map(|id| placement_of(project, *id))
        .map(|p| p.clip.start.0 as i64)
        .min()
        .unwrap_or(0);
    // Die Gruppe stoppt am Songanfang.
    let delta = wanted.max(-min_start);
    ids.iter()
        .filter_map(|id| placement_of(project, *id))
        .map(|p| {
            let from = project.tracks.iter().position(|t| t.id == p.track);
            let track = from
                .and_then(|i| i.checked_add_signed(shift))
                .and_then(|j| project.tracks.get(j))
                .map_or(p.track, |t| t.id);
            Preview {
                clip: p.clip.id,
                track,
                start: Tick(p.clip.start.0.saturating_add_signed(delta)),
                length: p.clip.length,
                offset: p.clip.offset,
                copy: primary.copy,
            }
        })
        .collect()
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
    let mut scratch = project.clone();
    let mut edits = Vec::new();
    for pv in previews {
        let before = placement_of(&scratch, pv.clip)?;
        let moved = |id: ClipId| Clip {
            id,
            start: pv.start,
            length: pv.length,
            offset: pv.offset,
            ..before.clip.clone()
        };
        if pv.start == before.clip.start && pv.track == before.track {
            continue;
        }
        let len = scratch.track(pv.track)?.clips.len();
        let edit = if copy {
            ReplaceClipEdit {
                kind: ClipEditKind::Copy,
                before: None,
                after: Some(ClipPlacement {
                    track: pv.track,
                    index: len,
                    clip: moved(new_id()),
                }),
                also: None,
            }
        } else {
            let others = len - usize::from(pv.track == before.track).min(len);
            ReplaceClipEdit {
                kind: ClipEditKind::Move,
                after: Some(ClipPlacement {
                    track: pv.track,
                    index: others,
                    clip: moved(before.clip.id),
                }),
                before: Some(before.clone()),
                also: None,
            }
        };
        edit.apply_project(&mut scratch);
        edits.push(edit);
    }
    (!edits.is_empty()).then_some(GroupClipEdit {
        kind: if copy {
            ClipEditKind::Copy
        } else {
            ClipEditKind::Move
        },
        edits,
    })
}

/// Edit zum Löschen aller `ids`, `None` wenn keiner davon existiert.
pub fn group_delete_edit(project: &Project, ids: &[ClipId]) -> Option<GroupClipEdit> {
    let mut scratch = project.clone();
    let mut edits = Vec::new();
    for id in ids {
        let Some(before) = placement_of(&scratch, *id) else {
            continue;
        };
        let edit = ReplaceClipEdit {
            kind: ClipEditKind::Delete,
            before: Some(before),
            after: None,
            also: None,
        };
        edit.apply_project(&mut scratch);
        edits.push(edit);
    }
    (!edits.is_empty()).then_some(GroupClipEdit {
        kind: ClipEditKind::Delete,
        edits,
    })
}

/// Edit zum gemeinsamen Duplizieren: die Kopien liegen direkt hinter dem Ende der Auswahl, der
/// Block behält seine Anordnung (gleicher Zeitversatz für alle, jeder auf seiner Spur). Die
/// Kennungen kommen aus `new_id`. `None`, wenn keiner der Clips existiert.
pub fn group_duplicate_edit(
    project: &Project,
    ids: &[ClipId],
    mut new_id: impl FnMut() -> ClipId,
) -> Option<GroupClipEdit> {
    let places: Vec<ClipPlacement> = ids
        .iter()
        .filter_map(|id| placement_of(project, *id))
        .collect();
    let first = places.iter().map(|p| p.clip.start.0).min()?;
    let last = places.iter().map(|p| p.clip.end().0).max()?;
    let shift = last.saturating_sub(first);
    let mut scratch = project.clone();
    let mut edits = Vec::new();
    for place in places {
        let len = scratch.track(place.track)?.clips.len();
        let edit = ReplaceClipEdit {
            kind: ClipEditKind::Duplicate,
            before: None,
            after: Some(ClipPlacement {
                track: place.track,
                index: len,
                clip: Clip {
                    id: new_id(),
                    start: Tick(place.clip.start.0.saturating_add(shift)),
                    ..place.clip
                },
            }),
            also: None,
        };
        edit.apply_project(&mut scratch);
        edits.push(edit);
    }
    Some(GroupClipEdit {
        kind: ClipEditKind::Duplicate,
        edits,
    })
}

/// Kleinste Länge eines Clips beim Ziehen am Rand: ein Raster Schritt, nie mehr als der Clip
/// schon lang ist (wie [`super::edit::DragState`]).
fn min_len(project: &Project, clip: &Clip, snap: Snap) -> u64 {
    min_length(snap, meter_at(project, clip.start))
        .0
        .min(clip.length.0)
        .max(1)
}

/// `base` um `delta` verschoben, nie unter 0.
fn offset_by(base: u64, delta: i64) -> u64 {
    base.saturating_add_signed(delta)
}

/// Die Vorschauen aller gewählten Clips (`ids`), wenn der Hauptclip am Rand gezogen wird:
/// `primary` ist seine Vorschau, `zone` der gegriffene Rand. Alle Clips bekommen dieselbe
/// Randverschiebung, jeder wird auf seine Mindestlänge und sein Material begrenzt wie beim
/// einzelnen Zug. Bei [`GrabZone::Body`] leer.
pub fn group_resize_previews(
    project: &Project,
    ids: &[ClipId],
    primary: Preview,
    zone: GrabZone,
    snap: Snap,
) -> Vec<Preview> {
    let Some(origin) = placement_of(project, primary.clip) else {
        return Vec::new();
    };
    let o = &origin.clip;
    let delta = match zone {
        GrabZone::Body => return Vec::new(),
        GrabZone::LeftEdge => primary.start.0 as i64 - o.start.0 as i64,
        GrabZone::RightEdge => {
            let end = primary.start.0.saturating_add(primary.length.0);
            end as i64 - o.end().0 as i64
        }
    };
    ids.iter()
        .filter_map(|id| placement_of(project, *id))
        .map(|p| {
            let c = &p.clip;
            let min = min_len(project, c, snap);
            let end = c.end().0;
            let (start, length, offset) = if zone == GrabZone::LeftEdge {
                let lower = c.start.0.saturating_sub(c.offset.0);
                let upper = end.saturating_sub(min).max(c.start.0);
                let start = offset_by(c.start.0, delta).clamp(lower, upper);
                // Der Offset wandert um dieselbe Strecke wie der Beginn.
                let moved = start as i64 - c.start.0 as i64;
                (start, end - start, offset_by(c.offset.0, moved))
            } else {
                let new_end = offset_by(end, delta).max(c.start.0.saturating_add(min));
                (c.start.0, new_end - c.start.0, c.offset.0)
            };
            Preview {
                clip: c.id,
                track: p.track,
                start: Tick(start),
                length: Tick(length),
                offset: Tick(offset),
                copy: false,
            }
        })
        .collect()
}

/// Edit zum gemeinsamen Ändern der Länge auf die `previews`. Unveränderte Clips fehlen, `None`,
/// wenn sich nichts ändert.
pub fn group_resize_edit(project: &Project, previews: &[Preview]) -> Option<GroupClipEdit> {
    let edits: Vec<ReplaceClipEdit> = previews
        .iter()
        .filter_map(|pv| {
            let before = placement_of(project, pv.clip)?;
            let c = &before.clip;
            if (pv.start, pv.length, pv.offset) == (c.start, c.length, c.offset) {
                return None;
            }
            let after = ClipPlacement {
                clip: Clip {
                    start: pv.start,
                    length: pv.length,
                    offset: pv.offset,
                    ..c.clone()
                }
                .clamp_fades(),
                ..before.clone()
            };
            Some(ReplaceClipEdit {
                kind: ClipEditKind::Resize,
                before: Some(before),
                after: Some(after),
                also: None,
            })
        })
        .collect();
    (!edits.is_empty()).then_some(GroupClipEdit {
        kind: ClipEditKind::Resize,
        edits,
    })
}

/// Edit zum Setzen der Farbe aller `ids` (`None` = Spurfarbe). Clips, deren Farbe schon passt,
/// fehlen, `None`, wenn sich nichts ändert.
pub fn group_recolor_edit(
    project: &Project,
    ids: &[ClipId],
    color: Option<Rgb>,
) -> Option<GroupClipEdit> {
    let edits: Vec<ReplaceClipEdit> = ids
        .iter()
        .filter_map(|id| recolor_edit(project, *id, color))
        .collect();
    (!edits.is_empty()).then_some(GroupClipEdit {
        kind: ClipEditKind::Recolor,
        edits,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{ClipContent, Track, TrackKind};

    fn id(n: u32) -> ClipId {
        ClipId(n)
    }

    fn clip(n: u32, start: u64, length: u64) -> Clip {
        Clip {
            comp_of: None,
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
    fn previews_stop_at_the_start_of_the_song() {
        let p = project();
        // Der Hauptclip wollte 960 nach links, Clip 3 darf nur 1000 weit, Clip 1 nur 960.
        let out = group_previews(&p, &[id(1), id(3)], pv(3, 2, 0));
        let got: Vec<_> = out.iter().map(|v| (v.clip.0, v.start.0)).collect();
        assert_eq!(got, vec![(1, 0), (3, 40)]);
    }

    #[test]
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
    fn unchanged_previews_give_no_edit() {
        let p = project();
        let previews = group_previews(&p, &[id(1), id(2)], pv(1, 1, 960));
        assert_eq!(group_move_edit(&p, &previews, false, || id(99)), None);
    }

    #[test]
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

    fn quad(clip: u32, start: u64, length: u64, offset: u64) -> Preview {
        Preview {
            length: Tick(length),
            offset: Tick(offset),
            ..pv(clip, 1, start)
        }
    }

    fn lengths(p: &Project) -> Vec<(u32, u64, u64, u64)> {
        p.tracks
            .iter()
            .flat_map(|t| {
                t.clips
                    .iter()
                    .map(|c| (c.id.0, c.start.0, c.length.0, c.offset.0))
            })
            .collect()
    }

    #[test]
    fn duplicate_places_the_block_after_the_selection_end() {
        let p = project();
        let mut next = 50;
        let edit = group_duplicate_edit(&p, &[id(1), id(3)], || {
            next += 1;
            id(next)
        })
        .expect("Duplikat");
        assert_eq!(edit.label(), "2 Clips duplizieren");
        assert_eq!(edit.new_clip_ids(), vec![id(51), id(52)]);
        let mut q = p.clone();
        edit.apply_project(&mut q);
        // Block von 960 bis 2000: Versatz 1040 für beide, jeder auf seiner Spur.
        assert_eq!(
            starts(&q),
            vec![
                (1, 1, 960),
                (1, 2, 3840),
                (1, 51, 2000),
                (2, 3, 1000),
                (2, 52, 2040)
            ]
        );
        edit.revert_project(&mut q);
        assert_eq!(q, p);
    }

    #[test]
    fn duplicate_of_one_clip_matches_the_single_duplicate() {
        let p = project();
        let group = group_duplicate_edit(&p, &[id(2)], || id(60)).expect("Duplikat");
        let single = crate::timeline::edit::duplicate_edit(&p, id(2), id(60)).expect("Duplikat");
        assert_eq!(group.edits, vec![single]);
    }

    #[test]
    fn duplicate_ignores_unknown_clips() {
        let p = project();
        assert_eq!(group_duplicate_edit(&p, &[id(77)], || id(60)), None);
        let edit = group_duplicate_edit(&p, &[id(77), id(1)], || id(60)).expect("Duplikat");
        assert_eq!(edit.edits.len(), 1);
    }

    #[test]
    fn right_edge_moves_every_end_by_the_same_delta() {
        let p = project();
        let out = group_resize_previews(
            &p,
            &[id(1), id(2), id(3)],
            quad(1, 960, 1460, 0),
            GrabZone::RightEdge,
            Snap::Off,
        );
        let got: Vec<_> = out
            .iter()
            .map(|v| (v.clip.0, v.start.0, v.length.0))
            .collect();
        assert_eq!(got, vec![(1, 960, 1460), (2, 3840, 1460), (3, 1000, 1500)]);
    }

    #[test]
    fn right_edge_keeps_the_minimum_length_of_each_clip() {
        let p = project();
        // Der Hauptclip 3 wird um 100 kürzer gezogen, bleibt aber bei einem Schlag (960), und
        // Clip 1 fällt nicht darunter.
        let out = group_resize_previews(
            &p,
            &[id(1), id(3)],
            Preview {
                length: Tick(900),
                ..pv(3, 2, 1000)
            },
            GrabZone::RightEdge,
            Snap::Beat,
        );
        let got: Vec<_> = out.iter().map(|v| (v.clip.0, v.length.0)).collect();
        assert_eq!(got, vec![(1, 960), (3, 960)]);
    }

    #[test]
    fn left_edge_moves_the_start_and_the_offset() {
        let mut p = project();
        p.tracks[0].clips[0].offset = Tick(500);
        let out = group_resize_previews(
            &p,
            &[id(1), id(3)],
            quad(1, 560, 1360, 100),
            GrabZone::LeftEdge,
            Snap::Off,
        );
        let got: Vec<_> = out
            .iter()
            .map(|v| (v.clip.0, v.start.0, v.length.0, v.offset.0))
            .collect();
        // Clip 3 hat kein Material vor seinem Beginn, er bleibt stehen.
        assert_eq!(got, vec![(1, 560, 1360, 100), (3, 1000, 1000, 0)]);
    }

    #[test]
    fn left_edge_stops_at_the_minimum_length_per_clip() {
        let p = project();
        let out = group_resize_previews(
            &p,
            &[id(1), id(3)],
            quad(1, 1460, 460, 500),
            GrabZone::LeftEdge,
            Snap::Beat,
        );
        let got: Vec<_> = out
            .iter()
            .map(|v| (v.clip.0, v.start.0, v.length.0, v.offset.0))
            .collect();
        // Clip 1 ist schon so kurz wie ein Schlag, Clip 3 darf bis 1040 (Länge 960).
        assert_eq!(got, vec![(1, 960, 960, 0), (3, 1040, 960, 40)]);
    }

    #[test]
    fn body_zone_gives_no_resize_previews() {
        let p = project();
        let out = group_resize_previews(&p, &[id(1)], pv(1, 1, 960), GrabZone::Body, Snap::Off);
        assert!(out.is_empty());
    }

    #[test]
    fn resize_edit_is_one_step_and_skips_unchanged_clips() {
        let p = project();
        let previews = group_resize_previews(
            &p,
            &[id(1), id(2), id(3)],
            quad(1, 960, 1460, 0),
            GrabZone::RightEdge,
            Snap::Off,
        );
        let edit = group_resize_edit(&p, &previews).expect("Änderung");
        assert_eq!(edit.edits.len(), 3);
        assert_eq!(edit.label(), "3 Clips in der Länge ändern");
        let mut q = p.clone();
        edit.apply_project(&mut q);
        assert_eq!(
            lengths(&q),
            vec![(1, 960, 1460, 0), (2, 3840, 1460, 0), (3, 1000, 1500, 0)]
        );
        edit.revert_project(&mut q);
        assert_eq!(q, p);
        let same = group_resize_previews(
            &p,
            &[id(1)],
            quad(1, 960, 960, 0),
            GrabZone::RightEdge,
            Snap::Off,
        );
        assert_eq!(group_resize_edit(&p, &same), None);
    }

    #[test]
    fn recolor_applies_to_all_and_skips_matching_clips() {
        let mut p = project();
        p.tracks[0].clips[1].color = Some(Rgb(9, 9, 9));
        let edit =
            group_recolor_edit(&p, &[id(1), id(2), id(3)], Some(Rgb(9, 9, 9))).expect("Farbe");
        assert_eq!(edit.edits.len(), 2);
        assert_eq!(edit.label(), "2 Clips umfärben");
        let mut q = p.clone();
        edit.apply_project(&mut q);
        assert!(
            q.tracks
                .iter()
                .flat_map(|t| &t.clips)
                .all(|c| c.color == Some(Rgb(9, 9, 9)))
        );
        edit.revert_project(&mut q);
        assert_eq!(q, p);
        assert_eq!(group_recolor_edit(&p, &[id(2)], Some(Rgb(9, 9, 9))), None);
    }
}
