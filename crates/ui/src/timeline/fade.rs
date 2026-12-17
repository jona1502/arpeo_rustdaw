//! Blenden eines Audio Clips setzen, als ein Undo Schritt (ADR 0010, Nachtrag Blenden).

use rustdaw_model::{ClipContent, ClipId, Fades, Project};

use super::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit, placement_of};

/// Edit, der die Blenden von `clip` auf `fades` setzt, vorher auf die Länge des Clips begrenzt.
/// `None` bei MIDI, unbekanntem Clip oder wenn sich nichts ändert.
pub fn fades_edit(project: &Project, clip: ClipId, fades: Fades) -> Option<ReplaceClipEdit> {
    let before = placement_of(project, clip)?;
    let ClipContent::Audio {
        asset,
        gain_db,
        fades: old,
    } = before.clip.content
    else {
        return None;
    };
    let fades = fades.clamped(before.clip.length);
    if fades == old {
        return None;
    }
    let after = ClipPlacement {
        clip: rustdaw_model::Clip {
            content: ClipContent::Audio {
                asset,
                gain_db,
                fades,
            },
            ..before.clip.clone()
        },
        ..before.clone()
    };
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Fade,
        before: Some(before),
        after: Some(after),
        also: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use rustdaw_model::{AssetId, Clip, FadeCurve, Rgb, Tick, Track, TrackId, TrackKind};

    fn project(content: ClipContent) -> Project {
        let mut p = Project::default();
        let mut t = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        t.clips.push(Clip {
            id: ClipId(1),
            start: Tick(0),
            length: Tick(1000),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content,
        });
        p.tracks.push(t);
        p
    }

    fn audio() -> ClipContent {
        ClipContent::Audio {
            asset: AssetId(1),
            gain_db: -2.0,
            fades: Fades::NONE,
        }
    }

    fn fades_of(p: &Project) -> Fades {
        p.tracks[0].clips[0].fades().expect("audio")
    }

    #[test]
    fn sets_clamps_and_undoes() {
        let mut p = project(audio());
        let want = Fades {
            fade_in: Tick(800),
            fade_out: Tick(800),
            curve: FadeCurve::EqualPower,
        };
        let edit = fades_edit(&p, ClipId(1), want).expect("edit");
        edit.apply_project(&mut p);
        assert_eq!(fades_of(&p).fade_in, Tick(800));
        assert_eq!(fades_of(&p).fade_out, Tick(200), "sum clamped to length");
        assert!(matches!(
            p.tracks[0].clips[0].content,
            ClipContent::Audio { gain_db, .. } if gain_db == -2.0
        ));
        edit.revert_project(&mut p);
        assert_eq!(fades_of(&p), Fades::NONE);
    }

    #[test]
    fn no_edit_for_midi_unknown_or_same() {
        let midi = project(ClipContent::Midi { notes: Vec::new() });
        assert!(fades_edit(&midi, ClipId(1), Fades::NONE).is_none());
        let p = project(audio());
        assert!(fades_edit(&p, ClipId(9), Fades::NONE).is_none());
        assert!(fades_edit(&p, ClipId(1), Fades::NONE).is_none());
    }

    #[test]
    fn resize_clamps_fades_in_one_step() {
        use crate::timeline::edit::resize_edit;
        let mut p = project(ClipContent::Audio {
            asset: AssetId(1),
            gain_db: 0.0,
            fades: Fades {
                fade_in: Tick(400),
                fade_out: Tick(400),
                curve: FadeCurve::Linear,
            },
        });
        let edit = resize_edit(&p, ClipId(1), Tick(500)).expect("edit");
        edit.apply_project(&mut p);
        assert_eq!(fades_of(&p).fade_in, Tick(400));
        assert_eq!(fades_of(&p).fade_out, Tick(100));
        edit.revert_project(&mut p);
        assert_eq!(fades_of(&p).fade_out, Tick(400));
    }
}
