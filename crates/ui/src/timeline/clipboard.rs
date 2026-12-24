//! Interne Zwischenablage für Clips (Strg+C, Strg+X, Strg+V), ohne gpui.
//!
//! [`Clipboard::copy`] merkt sich die gewählten Clips mit Inhalt und Spur, [`Clipboard::paste`]
//! macht daraus einen [`GroupClipEdit`], also einen Undo Schritt.
//!
//! # Regeln
//!
//! * Der früheste Clip landet auf dem gerasteten Abspielkopf, die anderen behalten ihren Abstand.
//! * Ist eine Spur gewählt, landet die oberste Quellspur dort, die anderen im selben Abstand
//!   darunter. Ohne Wahl geht jeder Clip auf seine Ursprungsspur.
//! * Audio nur auf Audio, MIDI nur auf MIDI. Was nicht passt (andere Art, Spur fehlt, Ende der
//!   Spurliste), wird übersprungen und gezählt.
//! * Die Zwischenablage hält die Clips selbst, nicht ihre Kennungen: sie überlebt Löschen und
//!   Ausschneiden. Die Dateien dazu nennt [`Clipboard::assets`].

use std::collections::BTreeSet;

use rustdaw_model::{AssetId, Clip, ClipId, Project, Tick, TrackId, TrackKind};

use super::edit::{
    ClipEditKind, ClipPlacement, ReplaceClipEdit, compatible, placement_of, snap_at,
};
use super::group::GroupClipEdit;
use super::viewport::Snap;
use crate::history::Edit;

/// Ein kopierter Clip mit der Spur, von der er stammt.
#[derive(Clone, Debug, PartialEq)]
struct Entry {
    track: TrackId,
    /// Platz der Spur in der Spurliste beim Kopieren.
    row: usize,
    kind: TrackKind,
    clip: Clip,
}

/// Die kopierten Clips.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Clipboard {
    entries: Vec<Entry>,
}

/// Ergebnis eines Einfügens.
#[derive(Clone, Debug, PartialEq)]
pub struct Paste {
    /// Der Edit, `None` wenn kein Clip passt.
    pub edit: Option<GroupClipEdit>,
    /// Zahl der Clips, die nicht gepasst haben.
    pub skipped: usize,
}

/// Meldung für die Statuszeile, wenn `skipped` Clips nicht eingefügt wurden, sonst `None`.
pub fn skipped_status(skipped: usize) -> Option<String> {
    match skipped {
        0 => None,
        1 => Some("1 Clip passt nicht auf die Spur und wurde nicht eingefügt".to_owned()),
        n => Some(format!(
            "{n} Clips passen nicht auf die Spuren und wurden nicht eingefügt"
        )),
    }
}

impl Clipboard {
    /// Kopiert die Clips `ids` mit Inhalt und Spur. Unbekannte Kennungen fehlen.
    pub fn copy(project: &Project, ids: &[ClipId]) -> Self {
        let mut entries: Vec<Entry> = ids
            .iter()
            .filter_map(|id| {
                let place = placement_of(project, *id)?;
                let row = project.tracks.iter().position(|t| t.id == place.track)?;
                Some(Entry {
                    track: place.track,
                    row,
                    kind: project.tracks.get(row)?.kind,
                    clip: place.clip,
                })
            })
            .collect();
        entries.sort_by_key(|e| (e.row, e.clip.start, e.clip.id.0));
        Self { entries }
    }

    /// Ob nichts kopiert ist.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Trägt die Dateien der kopierten Audio Clips in `out` ein.
    pub fn assets(&self, out: &mut BTreeSet<AssetId>) {
        for entry in &self.entries {
            crate::song::import::clip_assets(&entry.clip, out);
        }
    }

    /// Fügt die Clips bei `playhead` (auf `snap` gerastet) ein, mit der obersten Quellspur auf
    /// `track`. Die Kennungen kommen aus `new_id`.
    pub fn paste(
        &self,
        project: &Project,
        playhead: Tick,
        snap: Snap,
        track: Option<TrackId>,
        mut new_id: impl FnMut() -> ClipId,
    ) -> Paste {
        let first_start = self.entries.iter().map(|e| e.clip.start.0).min();
        let first_row = self.entries.first().map(|e| e.row);
        let (Some(first_start), Some(first_row)) = (first_start, first_row) else {
            return Paste {
                edit: None,
                skipped: 0,
            };
        };
        let at = snap_at(project, snap, playhead).0;
        let base = track.and_then(|id| project.tracks.iter().position(|t| t.id == id));
        let mut scratch = project.clone();
        let mut edits = Vec::new();
        let mut skipped = 0;
        for entry in &self.entries {
            let target = match base {
                // Die Einträge sind nach Spur sortiert, keiner liegt über der ersten.
                Some(base) => scratch.tracks.get(base + (entry.row - first_row)),
                None => scratch.track(entry.track),
            };
            let Some(target) = target.filter(|t| compatible(entry.kind, t.kind)) else {
                skipped += 1;
                continue;
            };
            let edit = ReplaceClipEdit {
                kind: ClipEditKind::Paste,
                before: None,
                after: Some(ClipPlacement {
                    track: target.id,
                    index: target.clips.len(),
                    clip: Clip {
                        id: new_id(),
                        start: Tick(at.saturating_add(entry.clip.start.0 - first_start)),
                        ..entry.clip.clone()
                    },
                }),
                also: None,
            };
            edit.apply_project(&mut scratch);
            edits.push(edit);
        }
        Paste {
            edit: (!edits.is_empty()).then_some(GroupClipEdit {
                kind: ClipEditKind::Paste,
                edits,
            }),
            skipped,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{ClipContent, Fades, Note, Rgb, Track};

    fn id(n: u32) -> ClipId {
        ClipId(n)
    }

    fn midi(n: u32, start: u64) -> Clip {
        Clip {
            comp_of: None,
            id: id(n),
            start: Tick(start),
            length: Tick(960),
            offset: Tick(10),
            name: format!("C{n}"),
            color: Some(Rgb(9, 8, 7)),
            content: ClipContent::Midi {
                notes: vec![Note {
                    start: Tick(5),
                    length: Tick(100),
                    pitch: 60,
                    velocity: 90,
                }],
            },
        }
    }

    fn audio(n: u32, start: u64) -> Clip {
        Clip {
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(7),
                gain_db: -4.0,
                fades: Fades {
                    fade_in: Tick(20),
                    fade_out: Tick(30),
                    ..Fades::NONE
                },
            },
            ..midi(n, start)
        }
    }

    /// Spuren 1, 2 (MIDI), 3 (Audio), 4 (MIDI). Clips: 1 auf Spur 1 (1920), 2 auf Spur 2 (2880),
    /// 3 auf Spur 3 (3000).
    fn project() -> Project {
        let mut p = Project::new("T");
        let track = |n, kind| Track::new(TrackId(n), "S", Rgb(1, 2, 3), kind);
        let mut a = track(1, TrackKind::Midi);
        a.clips = vec![midi(1, 1920)];
        let mut b = track(2, TrackKind::Midi);
        b.clips = vec![midi(2, 2880)];
        let mut c = track(3, TrackKind::Audio);
        c.clips = vec![audio(3, 3000)];
        p.tracks = vec![a, b, c, track(4, TrackKind::Midi)];
        p
    }

    fn ids_from(start: u32) -> impl FnMut() -> ClipId {
        let mut next = start;
        move || {
            next += 1;
            id(next)
        }
    }

    fn pasted(p: &Paste) -> Vec<(u32, u32, u64)> {
        p.edit.as_ref().map_or_else(Vec::new, |e| {
            e.edits
                .iter()
                .filter_map(|e| e.after.as_ref())
                .map(|a| (a.clip.id.0, a.track.0, a.clip.start.0))
                .collect()
        })
    }

    #[test]
    fn pastes_across_tracks_at_the_snapped_playhead_with_fresh_ids() {
        let p = project();
        let board = Clipboard::copy(&p, &[id(2), id(1), id(3)]);
        let paste = board.paste(&p, Tick(7700), Snap::Bar, None, ids_from(100));
        assert_eq!(
            pasted(&paste),
            [(101, 1, 7680), (102, 2, 8640), (103, 3, 8760)]
        );
        assert_eq!(paste.skipped, 0);
        let edit = paste.edit.expect("Edit");
        assert_eq!(edit.new_clip_ids(), [id(101), id(102), id(103)]);
        assert_eq!(edit.label(), "3 Clips einfügen");
    }

    #[test]
    fn snap_off_takes_the_playhead_exactly() {
        let p = project();
        let board = Clipboard::copy(&p, &[id(1)]);
        let paste = board.paste(&p, Tick(7701), Snap::Off, None, ids_from(100));
        assert_eq!(pasted(&paste), [(101, 1, 7701)]);
    }

    #[test]
    fn the_content_is_kept() {
        let p = project();
        let board = Clipboard::copy(&p, &[id(3)]);
        let paste = board.paste(&p, Tick(0), Snap::Off, None, ids_from(100));
        let clip = paste.edit.expect("Edit").edits[0]
            .after
            .clone()
            .expect("Clip")
            .clip;
        assert_eq!(
            clip,
            Clip {
                id: id(101),
                start: Tick(0),
                ..audio(3, 3000)
            }
        );
        let mut assets = BTreeSet::new();
        board.assets(&mut assets);
        assert_eq!(assets, BTreeSet::from([AssetId(7)]));
    }

    #[test]
    fn the_first_source_track_maps_to_the_selected_track() {
        let p = project();
        let board = Clipboard::copy(&p, &[id(1), id(2)]);
        // Spur 2 gewählt: Spur 1 -> 2, Spur 2 -> 3 (Audio, passt nicht).
        let paste = board.paste(&p, Tick(0), Snap::Off, Some(TrackId(2)), ids_from(100));
        assert_eq!(pasted(&paste), [(101, 2, 0)]);
        assert_eq!(paste.skipped, 1);
    }

    #[test]
    fn clips_running_off_the_end_are_skipped() {
        let p = project();
        let board = Clipboard::copy(&p, &[id(1), id(2)]);
        let paste = board.paste(&p, Tick(0), Snap::Off, Some(TrackId(4)), ids_from(100));
        assert_eq!(pasted(&paste), [(101, 4, 0)]);
        assert_eq!(paste.skipped, 1);
    }

    #[test]
    fn a_kind_mismatch_pastes_nothing() {
        let p = project();
        let board = Clipboard::copy(&p, &[id(3)]);
        let paste = board.paste(&p, Tick(0), Snap::Off, Some(TrackId(1)), ids_from(100));
        assert_eq!(paste.edit, None);
        assert_eq!(paste.skipped, 1);
    }

    #[test]
    fn a_removed_source_track_is_skipped_and_cut_clips_survive() {
        let mut p = project();
        let board = Clipboard::copy(&p, &[id(1), id(2)]);
        p.tracks.remove(0);
        let paste = board.paste(&p, Tick(0), Snap::Off, None, ids_from(100));
        assert_eq!(pasted(&paste), [(101, 2, 960)]);
        assert_eq!(paste.skipped, 1);
    }

    #[test]
    fn an_empty_clipboard_does_nothing() {
        let p = project();
        let board = Clipboard::copy(&p, &[id(99)]);
        assert!(board.is_empty());
        let paste = board.paste(&p, Tick(0), Snap::Off, None, ids_from(100));
        assert_eq!((paste.edit, paste.skipped), (None, 0));
    }

    #[test]
    fn undo_and_redo_restore_the_project_exactly() {
        let mut p = project();
        let before = p.clone();
        let board = Clipboard::copy(&p, &[id(1), id(2), id(3)]);
        let edit = board
            .paste(&p, Tick(960), Snap::Off, None, ids_from(100))
            .edit
            .expect("Edit");
        edit.apply_project(&mut p);
        let after = p.clone();
        assert_ne!(after, before);
        edit.revert_project(&mut p);
        assert_eq!(p, before);
        edit.apply_project(&mut p);
        assert_eq!(p, after);
    }

    #[test]
    fn the_status_names_the_number_of_skipped_clips() {
        assert_eq!(skipped_status(0), None);
        assert!(skipped_status(1).is_some_and(|s| s.starts_with("1 Clip ")));
        assert!(skipped_status(2).is_some_and(|s| s.starts_with("2 Clips ")));
    }
}
