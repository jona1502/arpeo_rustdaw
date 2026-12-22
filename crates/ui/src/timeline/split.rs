//! Clip teilen und Einträge des Clip Kontextmenüs, ohne gpui.
//!
//! Geteilt wird an einem Tick strikt im Inneren des Clips. Der linke Teil behält Beginn und
//! Kennung und wird kürzer, der rechte beginnt am Teilungspunkt. Bei Audio rückt `offset` des
//! rechten Teils um die Länge des linken vor. Bei MIDI liegen die Noten relativ zum Clip Beginn:
//! Noten vor dem Schnitt bleiben links, Noten ab dem Schnitt gehen nach rechts und werden
//! zurückgesetzt, eine Note über den Schnitt wird links gekürzt und rechts als Rest angelegt.

use rustdaw_model::{Clip, ClipContent, ClipId, Fades, Note, Project, Tick};

use super::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit, placement_of, snap_at};
use super::fade::crossfade_edit;
use super::gain::clip_gain_db;
use super::viewport::{Snap, drag_snap};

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
    /// Clip Gain auf 0 dB zurücksetzen (nur Audio mit Gain ungleich 0 dB).
    ResetGain,
    /// Mit dem überlappenden Nachbarn überblenden (nur Audio mit Überlapp).
    Crossfade,
    /// Tempo aus der Audio Datei des Clips erkennen (nur Audio).
    DetectTempo,
    /// Die gewählten Audio Clips auf den Takt ausrichten (nur Audio).
    AlignToBeat,
    /// Transienten Anzeige ein oder aus (nur Audio).
    ToggleTransients,
    /// Die gewählten Audio Clips an ihren Transienten teilen (nur Audio, Anzeige an).
    SplitAtTransients,
    /// Die gewählten Audio Clips auf das Raster quantisieren (nur Audio, Anzeige an).
    Quantize,
    /// Clip an das Projekt Tempo anpassen (nur Audio).
    StretchToTempo,
    /// Löschen.
    Delete,
    /// Die Gruppe des Comps auflösen, der der Clip gehört (ADR 0038).
    DissolveComp,
    /// Ausschneiden (Strg+X).
    Cut,
    /// Kopieren (Strg+C).
    Copy,
    /// Am Abspielkopf einfügen (Strg+V), nur bei gefüllter Zwischenablage.
    Paste,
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
            Self::ResetGain => "Clip Gain zurücksetzen",
            Self::Crossfade => "Crossfade",
            Self::DetectTempo => "Tempo aus Clip erkennen",
            Self::AlignToBeat => "Auf Takt ausrichten",
            Self::ToggleTransients => "Transienten anzeigen",
            Self::SplitAtTransients => "An Transienten teilen",
            Self::Quantize => "Quantisieren an Raster",
            Self::StretchToTempo => "Clip an Projekt Tempo anpassen",
            Self::Delete => "Löschen",
            Self::DissolveComp => "Comp auflösen",
            Self::Cut => "Ausschneiden",
            Self::Copy => "Kopieren",
            Self::Paste => "Einfügen",
        }
    }
}

/// Ob `at` strikt im Inneren von `clip` liegt, also zwei nicht leere Teile entstehen.
pub fn can_split(project: &Project, clip: ClipId, at: Tick) -> bool {
    find(project, clip).is_some_and(|c| c.start < at && at < c.end())
}

fn find(project: &Project, clip: ClipId) -> Option<&Clip> {
    project
        .tracks
        .iter()
        .flat_map(|t| t.clips.iter())
        .find(|c| c.id == clip)
}

/// Der Tick, an dem ein Rechtsklick bei `tick` teilt: auf das Raster gerastet, mit Alt
/// (`alt`) auf den Tick genau (siehe [`drag_snap`]).
pub fn split_tick(project: &Project, snap: Snap, alt: bool, tick: Tick) -> Tick {
    snap_at(project, drag_snap(snap, alt), tick)
}

/// Teilt Noten bei `at` (relativ zum Clip): links bleibt, was vor dem Schnitt beginnt (eine
/// kreuzende Note gekürzt), rechts kommt, was ab dem Schnitt klingt, zurückgesetzt um `at`.
fn split_notes(notes: &[Note], at: u64) -> (Vec<Note>, Vec<Note>) {
    let mut left = Vec::new();
    let mut right = Vec::new();
    for n in notes {
        let end = n.start.0.saturating_add(n.length.0);
        if n.start.0 >= at {
            right.push(Note {
                start: Tick(n.start.0 - at),
                ..*n
            });
        } else if end <= at {
            left.push(*n);
        } else {
            left.push(Note {
                length: Tick(at - n.start.0),
                ..*n
            });
            right.push(Note {
                start: Tick::ZERO,
                length: Tick(end - at),
                ..*n
            });
        }
    }
    (left, right)
}

/// `clip` mit geänderten Blenden (nur Audio), danach auf die Länge begrenzt.
fn with_fades(mut clip: Clip, f: impl FnOnce(Fades) -> Fades) -> Clip {
    if let ClipContent::Audio { fades, .. } = &mut clip.content {
        *fades = f(*fades);
    }
    clip.clamp_fades()
}

/// Edit zum Teilen von `clip` bei `at` mit der Kennung `new_id` für den rechten Teil. `None`,
/// wenn es den Clip nicht gibt oder `at` nicht strikt im Inneren liegt.
pub fn split_edit(
    project: &Project,
    clip: ClipId,
    at: Tick,
    new_id: ClipId,
) -> Option<ReplaceClipEdit> {
    let before = placement_of(project, clip)?;
    let c = &before.clip;
    if !(c.start < at && at < c.end()) {
        return None;
    }
    let cut = at.0 - c.start.0;
    let (left_content, right_content, right_offset) = match &c.content {
        ClipContent::Audio { .. } => (
            c.content.clone(),
            c.content.clone(),
            Tick(c.offset.0.saturating_add(cut)),
        ),
        ClipContent::Midi { notes } => {
            let (l, r) = split_notes(notes, cut);
            (
                ClipContent::Midi { notes: l },
                ClipContent::Midi { notes: r },
                c.offset,
            )
        }
    };
    let left = Clip {
        length: Tick(cut),
        content: left_content,
        ..c.clone()
    };
    let right = Clip {
        id: new_id,
        start: at,
        length: Tick(c.length.0 - cut),
        offset: right_offset,
        content: right_content,
        ..c.clone()
    };
    // Der Schnitt ist keine Blende: links endet der Clip ohne Ausblendung, rechts beginnt er
    // ohne Einblendung. Die äußeren Blenden bleiben, begrenzt auf die neue Länge.
    let left = with_fades(left, |f| Fades {
        fade_out: Tick::ZERO,
        ..f
    });
    let right = with_fades(right, |f| Fades {
        fade_in: Tick::ZERO,
        ..f
    });
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Split,
        after: Some(ClipPlacement {
            clip: left,
            ..before.clone()
        }),
        also: Some(ClipPlacement {
            track: before.track,
            index: before.index + 1,
            clip: right,
        }),
        before: Some(before),
    })
}

/// Die Einträge des Kontextmenüs für `clip`, in Anzeigereihenfolge. Teilen am Abspielkopf nur,
/// wenn der Kopf im Inneren liegt, Teilen an der Maus nur, wenn `mouse_split` (schon gerastet)
/// im Inneren liegt, die Piano Roll nur bei MIDI Clips, die Tempo Erkennung nur bei Audio Clips,
/// das Zurücksetzen des Gains nur bei Audio Clips mit Gain ungleich 0 dB. Leer, wenn es den Clip nicht gibt.
pub fn menu_items(
    project: &Project,
    clip: ClipId,
    playhead: Tick,
    mouse_split: Tick,
) -> Vec<ClipMenuItem> {
    let Some(c) = find(project, clip) else {
        return Vec::new();
    };
    let mut items = vec![
        ClipMenuItem::Rename,
        ClipMenuItem::Cut,
        ClipMenuItem::Copy,
        ClipMenuItem::Duplicate,
    ];
    if can_split(project, clip, playhead) {
        items.push(ClipMenuItem::SplitAtPlayhead);
    }
    if can_split(project, clip, mouse_split) {
        items.push(ClipMenuItem::SplitAtMouse);
    }
    if matches!(c.content, ClipContent::Midi { .. }) {
        items.push(ClipMenuItem::OpenPianoRoll);
    } else {
        if clip_gain_db(c).is_some_and(|db| db != 0.0) {
            items.push(ClipMenuItem::ResetGain);
        }
        if crossfade_edit(project, clip).is_some() {
            items.push(ClipMenuItem::Crossfade);
        }
        items.push(ClipMenuItem::DetectTempo);
        items.push(ClipMenuItem::AlignToBeat);
        items.push(ClipMenuItem::StretchToTempo);
    }
    if c.comp_of.is_some() {
        items.push(ClipMenuItem::DissolveComp);
    }
    items.push(ClipMenuItem::Delete);
    items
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
            comp_of: None,
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick(offset),
            name: format!("Take {id}"),
            color: Some(Rgb(4, 5, 6)),
            content: ClipContent::Audio {
                asset: AssetId(7),
                gain_db: -3.0,
                fades: rustdaw_model::Fades::NONE,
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
    fn the_right_part_sits_directly_behind_the_left_one() {
        let mut p = project();
        let edit = split_edit(&p, ClipId(10), Tick(2000), ClipId(30)).expect("Edit");
        edit.apply_project(&mut p);
        let ids: Vec<u32> = p.tracks[0].clips.iter().map(|c| c.id.0).collect();
        assert_eq!(ids, [10, 30, 11]);
    }

    #[test]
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
    fn the_edit_is_one_step_with_the_label_and_reports_the_new_id() {
        let p = project();
        let edit = split_edit(&p, ClipId(10), Tick(1800), ClipId(30)).expect("Edit");
        assert_eq!(edit.label(), "Clip teilen");
        assert_eq!(edit.new_clip_id(), Some(ClipId(30)));
    }

    #[test]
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
    fn the_mouse_split_snaps_unless_alt_is_held() {
        let p = project();
        // 4/4 bei 960 Ticks pro Viertel: Viertel = 960.
        assert_eq!(split_tick(&p, Snap::Div(4), false, Tick(1100)), Tick(960));
        assert_eq!(split_tick(&p, Snap::Div(4), false, Tick(1500)), Tick(1920));
        assert_eq!(split_tick(&p, Snap::Div(4), true, Tick(1100)), Tick(1100));
        assert_eq!(split_tick(&p, Snap::Off, false, Tick(1101)), Tick(1101));
    }

    #[test]
    fn menu_items_follow_the_clip_kind_and_the_positions() {
        let p = project();
        use ClipMenuItem::*;
        assert_eq!(
            menu_items(&p, ClipId(10), Tick(2000), Tick(1500)),
            [
                Rename,
                Cut,
                Copy,
                Duplicate,
                SplitAtPlayhead,
                SplitAtMouse,
                ResetGain,
                DetectTempo,
                AlignToBeat,
                StretchToTempo,
                Delete
            ]
        );
        assert_eq!(
            menu_items(&p, ClipId(10), Tick(0), Tick(1000)),
            [
                Rename,
                Cut,
                Copy,
                Duplicate,
                ResetGain,
                DetectTempo,
                AlignToBeat,
                StretchToTempo,
                Delete
            ]
        );
        assert_eq!(
            menu_items(&p, ClipId(20), Tick(500), Tick(500)),
            [
                Rename,
                Cut,
                Copy,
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
    fn reset_gain_is_offered_only_for_audio_clips_off_zero_db() {
        let mut p = project();
        let at = |p: &Project, id: u32| menu_items(p, ClipId(id), Tick(0), Tick(0));
        assert!(at(&p, 10).contains(&ClipMenuItem::ResetGain));
        assert!(!at(&p, 20).contains(&ClipMenuItem::ResetGain), "MIDI");
        p.tracks[0].clips[1].content = ClipContent::Audio {
            asset: AssetId(7),
            gain_db: 0.0,
            fades: rustdaw_model::Fades::NONE,
        };
        assert!(!at(&p, 11).contains(&ClipMenuItem::ResetGain), "0 dB");
        assert_eq!(ClipMenuItem::ResetGain.label(), "Clip Gain zurücksetzen");
    }

    #[test]
    fn stretch_to_tempo_is_offered_for_audio_clips_only() {
        let p = project();
        let at = |id: u32| menu_items(&p, ClipId(id), Tick(0), Tick(0));
        assert!(at(10).contains(&ClipMenuItem::StretchToTempo));
        assert!(!at(20).contains(&ClipMenuItem::StretchToTempo), "MIDI");
        assert_eq!(
            ClipMenuItem::StretchToTempo.label(),
            "Clip an Projekt Tempo anpassen"
        );
    }

    #[test]
    fn crossfade_is_offered_only_for_audio_clips_with_an_overlapping_neighbour() {
        let mut p = project();
        let at = |p: &Project, id: u32| menu_items(p, ClipId(id), Tick(0), Tick(0));
        assert!(!at(&p, 10).contains(&ClipMenuItem::Crossfade), "no overlap");
        // Clip 11 beginnt jetzt vor dem Ende von Clip 10 (1000 + 2000 = 3000).
        p.tracks[0].clips[1].start = Tick(2500);
        assert!(at(&p, 10).contains(&ClipMenuItem::Crossfade));
        assert!(at(&p, 11).contains(&ClipMenuItem::Crossfade));
        assert!(!at(&p, 20).contains(&ClipMenuItem::Crossfade), "MIDI");
        assert_eq!(ClipMenuItem::Crossfade.label(), "Crossfade");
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

    #[test]
    fn only_audio_clips_offer_the_tempo_detection_before_delete() {
        let p = project();
        let audio = menu_items(&p, ClipId(10), Tick(0), Tick(1000));
        assert_eq!(
            audio[audio.len() - 4..],
            [
                ClipMenuItem::DetectTempo,
                ClipMenuItem::AlignToBeat,
                ClipMenuItem::StretchToTempo,
                ClipMenuItem::Delete
            ]
        );
        let midi = menu_items(&p, ClipId(20), Tick(0), Tick(0));
        assert!(!midi.contains(&ClipMenuItem::DetectTempo));
        assert_eq!(ClipMenuItem::DetectTempo.label(), "Tempo aus Clip erkennen");
        assert!(!midi.contains(&ClipMenuItem::AlignToBeat));
        assert_eq!(ClipMenuItem::AlignToBeat.label(), "Auf Takt ausrichten");
    }

    #[test]
    fn only_a_comp_clip_offers_to_dissolve() {
        let mut p = Project::new("t");
        let id = p.next_track_id();
        let mut track = Track::new(id, "a", Rgb(0, 0, 0), TrackKind::Audio);
        let normal = audio(1, 0, 1000, 0);
        let mut derived = audio(2, 2000, 1000, 0);
        derived.comp_of = Some(rustdaw_model::TakeGroupId(0));
        track.clips = vec![normal, derived];
        p.tracks.push(track);
        let has = |clip| {
            menu_items(&p, ClipId(clip), Tick(0), Tick(0)).contains(&ClipMenuItem::DissolveComp)
        };
        assert!(!has(1));
        assert!(has(2));
    }
}
