//! Clip teilen und Einträge des Clip Kontextmenüs, ohne gpui.
//!
//! Geteilt wird an einem Tick strikt im Inneren des Clips. Der linke Teil behält Beginn und
//! Kennung und wird kürzer, der rechte beginnt am Teilungspunkt. Bei Audio rückt `offset` des
//! rechten Teils um die Länge des linken vor. Bei MIDI liegen die Noten relativ zum Clip Beginn:
//! Noten vor dem Schnitt bleiben links, Noten ab dem Schnitt gehen nach rechts und werden
//! zurückgesetzt, eine Note über den Schnitt wird links gekürzt und rechts als Rest angelegt.

use rustdaw_model::{ClipId, Project, Tick};

use super::edit::ReplaceClipEdit;
use super::viewport::Snap;

/// Ein Eintrag des Clip Kontextmenüs. Die Farbauswahl ist kein Eintrag, sie hat eine eigene Zeile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClipMenuItem {
    /// Name an Ort und Stelle ändern.
    Rename,
    /// Direkt hinter dem Original duplizieren.
    Duplicate,
    /// Am Abspielkopf teilen.
    SplitAtPlayhead,
    /// An der Stelle des Rechtsklicks teilen.
    SplitAtMouse,
    /// Piano Roll öffnen (nur MIDI).
    OpenPianoRoll,
    /// Löschen.
    Delete,
}

impl ClipMenuItem {
    /// Beschriftung im Menü.
    pub fn label(self) -> &'static str {
        match self {
            Self::Rename => "Umbenennen",
            Self::Duplicate => "Duplizieren",
            Self::SplitAtPlayhead => "Teilen am Abspielkopf",
            Self::SplitAtMouse => "Teilen an der Maus",
            Self::OpenPianoRoll => "In Piano Roll öffnen",
            Self::Delete => "Löschen",
        }
    }
}

/// Ob `at` strikt im Inneren von `clip` liegt, also zwei nicht leere Teile entstehen.
pub fn can_split(_project: &Project, _clip: ClipId, _at: Tick) -> bool {
    false
}

/// Der Tick, an dem ein Rechtsklick bei `tick` teilt: auf das Raster gerastet, mit Alt
/// (`alt`) auf den Tick genau (siehe `drag_snap`).
pub fn split_tick(_project: &Project, _snap: Snap, _alt: bool, tick: Tick) -> Tick {
    tick
}

/// Edit zum Teilen von `clip` bei `at` mit der Kennung `new_id` für den rechten Teil. `None`,
/// wenn es den Clip nicht gibt oder `at` nicht strikt im Inneren liegt.
pub fn split_edit(
    _project: &Project,
    _clip: ClipId,
    _at: Tick,
    _new_id: ClipId,
) -> Option<ReplaceClipEdit> {
    None
}

/// Die Einträge des Kontextmenüs für `clip`, in Anzeigereihenfolge. Teilen am Abspielkopf nur,
/// wenn der Kopf im Inneren liegt, Teilen an der Maus nur, wenn `mouse_split` (schon gerastet)
/// im Inneren liegt, die Piano Roll nur bei MIDI Clips. Leer, wenn es den Clip nicht gibt.
pub fn menu_items(
    _project: &Project,
    _clip: ClipId,
    _playhead: Tick,
    _mouse_split: Tick,
) -> Vec<ClipMenuItem> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use rustdaw_model::{AssetId, Clip, ClipContent, Note, Rgb, Track, TrackId, TrackKind};

    fn note(start: u64, length: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity: 100,
        }
    }

    fn audio(id: u32, start: u64, length: u64, offset: u64) -> Clip {
        Clip {
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick(offset),
            name: format!("Take {id}"),
            color: Some(Rgb(4, 5, 6)),
            content: ClipContent::Audio {
                asset: AssetId(7),
                gain_db: -3.0,
            },
        }
    }

    fn midi(id: u32, start: u64, length: u64, notes: Vec<Note>) -> Clip {
        Clip {
            content: ClipContent::Midi { notes },
            ..audio(id, start, length, 0)
        }
    }

    /// Spur 1 Audio: Clips 10 (1000..3000, Offset 500), 11 (5000..6000). Spur 2 MIDI: Clip 20
    /// (0..1000) mit Noten bei 0 (100), 300 (400, kreuzt den Schnitt bei 500), 500 (100) und
    /// 800 (100).
    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        a.clips = vec![audio(10, 1000, 2000, 500), audio(11, 5000, 1000, 0)];
        let mut m = Track::new(TrackId(2), "M", Rgb(1, 2, 3), TrackKind::Midi);
        m.clips = vec![midi(
            20,
            0,
            1000,
            vec![
                note(0, 100, 60),
                note(300, 400, 62),
                note(500, 100, 64),
                note(800, 100, 65),
            ],
        )];
        p.tracks = vec![a, m];
        p
    }

    fn clip(p: &Project, id: u32) -> &Clip {
        p.tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .find(|c| c.id == ClipId(id))
            .expect("Clip")
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn splitting_audio_advances_the_offset_of_the_right_part() {
        let mut p = project();
        let edit = split_edit(&p, ClipId(10), Tick(1800), ClipId(30)).expect("Edit");
        edit.apply_project(&mut p);
        let (l, r) = (clip(&p, 10), clip(&p, 30));
        assert_eq!(
            (l.start, l.length, l.offset),
            (Tick(1000), Tick(800), Tick(500))
        );
        assert_eq!(
            (r.start, r.length, r.offset),
            (Tick(1800), Tick(1200), Tick(1300))
        );
        assert_eq!(l.end(), r.start);
        assert_eq!(r.end(), Tick(3000));
        assert_eq!((l.name.as_str(), r.name.as_str()), ("Take 10", "Take 10"));
        assert_eq!((l.color, r.color), (Some(Rgb(4, 5, 6)), Some(Rgb(4, 5, 6))));
        assert_eq!(l.content, r.content);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_right_part_sits_directly_behind_the_left_one() {
        let mut p = project();
        let edit = split_edit(&p, ClipId(10), Tick(2000), ClipId(30)).expect("Edit");
        edit.apply_project(&mut p);
        let ids: Vec<u32> = p.tracks[0].clips.iter().map(|c| c.id.0).collect();
        assert_eq!(ids, [10, 30, 11]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn splitting_midi_cuts_and_rebases_the_notes() {
        let mut p = project();
        let edit = split_edit(&p, ClipId(20), Tick(500), ClipId(30)).expect("Edit");
        edit.apply_project(&mut p);
        let (l, r) = (clip(&p, 20), clip(&p, 30));
        assert_eq!((l.start, l.length), (Tick::ZERO, Tick(500)));
        assert_eq!((r.start, r.length), (Tick(500), Tick(500)));
        assert_eq!(
            l.content,
            ClipContent::Midi {
                notes: vec![note(0, 100, 60), note(300, 200, 62)]
            }
        );
        assert_eq!(
            r.content,
            ClipContent::Midi {
                notes: vec![note(0, 200, 62), note(0, 100, 64), note(300, 100, 65)]
            }
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_note_ending_exactly_at_the_split_stays_left() {
        let mut p = project();
        let edit = split_edit(&p, ClipId(20), Tick(700), ClipId(30)).expect("Edit");
        edit.apply_project(&mut p);
        let ClipContent::Midi { notes: left } = &clip(&p, 20).content else {
            panic!("MIDI");
        };
        assert!(left.contains(&note(300, 400, 62)));
        let ClipContent::Midi { notes: right } = &clip(&p, 30).content else {
            panic!("MIDI");
        };
        assert!(!right.iter().any(|n| n.pitch == 62));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn undo_and_redo_restore_the_project_exactly() {
        for (clip_id, at) in [(10, 1800), (20, 500)] {
            let mut p = project();
            let before = p.clone();
            let edit = split_edit(&p, ClipId(clip_id), Tick(at), ClipId(30)).expect("Edit");
            edit.apply_project(&mut p);
            let after = p.clone();
            assert_ne!(after, before);
            edit.revert_project(&mut p);
            assert_eq!(p, before, "Undo bei Clip {clip_id}");
            edit.apply_project(&mut p);
            assert_eq!(p, after, "Redo bei Clip {clip_id}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_edit_is_one_step_with_the_label_and_reports_the_new_id() {
        let p = project();
        let edit = split_edit(&p, ClipId(10), Tick(1800), ClipId(30)).expect("Edit");
        assert_eq!(edit.label(), "Clip teilen");
        assert_eq!(edit.new_clip_id(), Some(ClipId(30)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn only_strictly_inside_points_split() {
        let p = project();
        // Clip 10 liegt bei 1000..3000.
        for at in [0, 999, 1000, 3000, 3001] {
            assert!(!can_split(&p, ClipId(10), Tick(at)), "{at}");
            assert!(
                split_edit(&p, ClipId(10), Tick(at), ClipId(30)).is_none(),
                "{at}"
            );
        }
        for at in [1001, 2000, 2999] {
            assert!(can_split(&p, ClipId(10), Tick(at)), "{at}");
        }
        assert!(!can_split(&p, ClipId(99), Tick(2000)));
        assert!(split_edit(&p, ClipId(99), Tick(2000), ClipId(30)).is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_mouse_split_snaps_unless_alt_is_held() {
        let p = project();
        // 4/4 bei 960 Ticks pro Viertel: Viertel = 960.
        assert_eq!(split_tick(&p, Snap::Div(4), false, Tick(1100)), Tick(960));
        assert_eq!(split_tick(&p, Snap::Div(4), false, Tick(1500)), Tick(1920));
        assert_eq!(split_tick(&p, Snap::Div(4), true, Tick(1100)), Tick(1100));
        assert_eq!(split_tick(&p, Snap::Off, false, Tick(1101)), Tick(1101));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn menu_items_follow_the_clip_kind_and_the_positions() {
        let p = project();
        use ClipMenuItem::*;
        assert_eq!(
            menu_items(&p, ClipId(10), Tick(2000), Tick(1500)),
            [Rename, Duplicate, SplitAtPlayhead, SplitAtMouse, Delete]
        );
        assert_eq!(
            menu_items(&p, ClipId(10), Tick(0), Tick(1000)),
            [Rename, Duplicate, Delete]
        );
        assert_eq!(
            menu_items(&p, ClipId(20), Tick(500), Tick(500)),
            [
                Rename,
                Duplicate,
                SplitAtPlayhead,
                SplitAtMouse,
                OpenPianoRoll,
                Delete
            ]
        );
        assert!(menu_items(&p, ClipId(99), Tick(2000), Tick(2000)).is_empty());
    }

    #[test]
    fn labels_are_german() {
        assert_eq!(
            ClipMenuItem::SplitAtPlayhead.label(),
            "Teilen am Abspielkopf"
        );
        assert_eq!(ClipMenuItem::SplitAtMouse.label(), "Teilen an der Maus");
        assert_eq!(ClipMenuItem::OpenPianoRoll.label(), "In Piano Roll öffnen");
    }
}
