//! Edit "Clip an Projekt Tempo anpassen", ohne gpui.
//!
//! Der Clip zeigt danach auf eine neue, gedehnte Audio Datei (ein anderes Asset), Länge und
//! Offset skalieren mit dem Verhältnis. Alles ist ein [`ReplaceClipEdit`], also ein Undo
//! Schritt, und Rückgängig stellt die alte Datei Referenz samt Länge wieder her. `model` bleibt
//! unberührt, die Datei Zuordnung liegt in der Asset Tabelle der Oberfläche.

use rustdaw_model::{AssetId, Clip, ClipContent, ClipId, Project, Tick};

use super::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit, edge_fade_ticks, placement_of};

fn scaled(ticks: Tick, ratio: f64) -> Tick {
    Tick((ticks.0 as f64 * ratio).round() as u64)
}

/// Edit, der `clip` auf das Asset `new_asset` umstellt und Länge, Offset und Blenden mit
/// `ratio` (neue Dauer durch alte Dauer) skaliert. `None` bei MIDI, unbekanntem Clip oder einem
/// Verhältnis, das nicht endlich und positiv ist. Würde der gedehnte Clip in den nächsten Clip
/// derselben Spur ragen, wird er am Beginn des nächsten gekürzt (zerstörungsfrei, der Offset
/// bleibt) und bekommt dort eine kurze Ausblendung, im selben Undo Schritt.
pub fn stretch_edit(
    project: &Project,
    clip: ClipId,
    new_asset: AssetId,
    ratio: f64,
) -> Option<ReplaceClipEdit> {
    if !ratio.is_finite() || ratio <= 0.0 {
        return None;
    }
    let before = placement_of(project, clip)?;
    let ClipContent::Audio {
        gain_db, mut fades, ..
    } = before.clip.content
    else {
        return None;
    };
    let mut length = Tick(scaled(before.clip.length, ratio).0.max(1));
    fades.fade_in = scaled(fades.fade_in, ratio);
    fades.fade_out = scaled(fades.fade_out, ratio);
    let next_start = project
        .track(before.track)
        .into_iter()
        .flat_map(|t| &t.clips)
        .filter(|c| c.id != clip && c.start > before.clip.start)
        .map(|c| c.start)
        .min();
    if let Some(next) = next_start
        && before.clip.start.0 + length.0 > next.0
    {
        length = Tick(next.0 - before.clip.start.0);
        // Die alte Ausblendung gehörte zum abgeschnittenen Ende, an seine Stelle tritt die kurze.
        let short = edge_fade_ticks(project, next).min(length);
        fades.fade_in = fades.fade_in.min(Tick(length.0 - short.0));
        fades.fade_out = short;
    }
    let after = ClipPlacement {
        clip: Clip {
            length,
            offset: scaled(before.clip.offset, ratio),
            content: ClipContent::Audio {
                warp: None,
                asset: new_asset,
                gain_db,
                fades: fades.clamped(length),
            },
            ..before.clip.clone()
        },
        ..before.clone()
    };
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Stretch,
        before: Some(before),
        after: Some(after),
        also: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use rustdaw_model::{Clip, Fades, Rgb, Tick, Track, TrackId, TrackKind};

    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        a.clips = vec![
            Clip {
                comp_of: None,
                id: ClipId(10),
                start: Tick(1000),
                length: Tick(3840),
                offset: Tick(480),
                name: "Loop".to_owned(),
                color: None,
                content: ClipContent::Audio {
                    warp: None,
                    asset: AssetId(7),
                    gain_db: -3.0,
                    fades: Fades {
                        fade_in: Tick(1000),
                        fade_out: Tick(2000),
                        curve: rustdaw_model::FadeCurve::Linear,
                    },
                },
            },
            Clip {
                comp_of: None,
                id: ClipId(11),
                start: Tick(0),
                length: Tick(100),
                offset: Tick::ZERO,
                name: "Midi".to_owned(),
                color: None,
                content: ClipContent::Midi { notes: vec![] },
            },
        ];
        p.tracks = vec![a];
        p
    }

    fn clip_of(p: &Project, id: u32) -> Clip {
        p.tracks[0]
            .clips
            .iter()
            .find(|c| c.id == ClipId(id))
            .unwrap()
            .clone()
    }

    #[test]
    fn the_clip_points_to_the_new_asset_with_scaled_length_and_offset() {
        let mut p = project();
        let edit = stretch_edit(&p, ClipId(10), AssetId(8), 0.5).expect("edit");
        edit.apply_project(&mut p);
        let c = clip_of(&p, 10);
        assert_eq!(c.length, Tick(1920));
        assert_eq!(c.offset, Tick(240));
        assert_eq!(c.start, Tick(1000));
        let ClipContent::Audio {
            asset,
            gain_db,
            fades,
            ..
        } = c.content
        else {
            panic!("audio")
        };
        assert_eq!(asset, AssetId(8));
        assert_eq!(gain_db, -3.0);
        assert!(fades.fade_in.0 + fades.fade_out.0 <= 1920, "{fades:?}");
    }

    #[test]
    fn undo_restores_the_original_asset_and_length() {
        let mut p = project();
        let before = p.clone();
        let edit = stretch_edit(&p, ClipId(10), AssetId(8), 1.25).expect("edit");
        edit.apply_project(&mut p);
        assert_ne!(clip_of(&p, 10), clip_of(&before, 10));
        edit.revert_project(&mut p);
        assert_eq!(clip_of(&p, 10), clip_of(&before, 10));
    }

    #[test]
    fn midi_unknown_clips_and_bad_ratios_give_no_edit() {
        let p = project();
        assert!(stretch_edit(&p, ClipId(11), AssetId(8), 0.5).is_none());
        assert!(stretch_edit(&p, ClipId(99), AssetId(8), 0.5).is_none());
        for bad in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            assert!(stretch_edit(&p, ClipId(10), AssetId(8), bad).is_none());
        }
    }

    fn with_next_clip_at(start: u64) -> Project {
        let mut p = project();
        p.tracks[0].clips.push(Clip {
            comp_of: None,
            id: ClipId(12),
            start: Tick(start),
            length: Tick(500),
            offset: Tick::ZERO,
            name: "Next".to_owned(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(9),
                gain_db: 0.0,
                fades: Fades::NONE,
            },
        });
        p
    }

    #[test]
    fn a_longer_clip_is_trimmed_to_the_start_of_the_next_one_with_a_short_fade_out() {
        let mut p = with_next_clip_at(3000);
        let before = p.clone();
        let edit = stretch_edit(&p, ClipId(10), AssetId(8), 2.0).expect("edit");
        edit.apply_project(&mut p);
        let c = clip_of(&p, 10);
        // Ohne Kürzen wäre der Clip 7680 Ticks lang und reichte bis 8680.
        assert_eq!(c.start, Tick(1000));
        assert_eq!(c.length, Tick(2000));
        // Der Offset skaliert weiter, nur das Ende ist gekürzt.
        assert_eq!(c.offset, Tick(960));
        let ClipContent::Audio { fades, .. } = c.content else {
            panic!("audio")
        };
        // Die gedehnte Ausblendung (4000) wird auf den Platz begrenzt, die kurze ist enthalten.
        assert!(fades.fade_in.0 + fades.fade_out.0 <= 2000, "{fades:?}");
        assert!(fades.fade_out.0 > 0);
        assert_eq!(clip_of(&p, 12), clip_of(&before, 12));
        edit.revert_project(&mut p);
        assert_eq!(p, before);
    }

    #[test]
    fn the_trimmed_clip_gets_the_short_fade_out_when_it_had_none() {
        let mut p = with_next_clip_at(3000);
        if let ClipContent::Audio { fades, .. } = &mut p.tracks[0].clips[0].content {
            *fades = Fades::NONE;
        }
        let edit = stretch_edit(&p, ClipId(10), AssetId(8), 2.0).expect("edit");
        edit.apply_project(&mut p);
        let ClipContent::Audio { fades, .. } = clip_of(&p, 10).content else {
            panic!("audio")
        };
        // 5 ms bei 120 BPM sind 9,6 Ticks.
        assert!((9..=10).contains(&fades.fade_out.0), "{fades:?}");
        assert_eq!(fades.fade_in, Tick::ZERO);
    }

    #[test]
    fn no_trim_when_the_stretched_clip_stays_clear_of_the_next_one() {
        // Das Ende liegt bei 1000 + 7680 = 8680, der nächste Clip beginnt danach.
        let p = with_next_clip_at(9000);
        let edit = stretch_edit(&p, ClipId(10), AssetId(8), 2.0).expect("edit");
        assert_eq!(edit.after.as_ref().unwrap().clip.length, Tick(7680));
        // Ein kürzerer Clip wird nie gekürzt, auch wenn ein Clip dicht dahinter liegt.
        let p = with_next_clip_at(4900);
        let edit = stretch_edit(&p, ClipId(10), AssetId(8), 0.5).expect("edit");
        assert_eq!(edit.after.as_ref().unwrap().clip.length, Tick(1920));
    }

    #[test]
    fn a_clip_on_another_track_or_before_the_clip_does_not_trim() {
        let mut p = project();
        // Der MIDI Clip 11 liegt vor dem Clip, auf einer anderen Spur liegt nichts im Weg.
        let mut b = Track::new(TrackId(2), "B", Rgb(1, 2, 3), TrackKind::Audio);
        b.clips = vec![with_next_clip_at(2000).tracks[0].clips[2].clone()];
        p.tracks.push(b);
        let edit = stretch_edit(&p, ClipId(10), AssetId(8), 2.0).expect("edit");
        assert_eq!(edit.after.as_ref().unwrap().clip.length, Tick(7680));
    }

    #[test]
    fn the_label_names_the_clip() {
        let p = project();
        let edit = stretch_edit(&p, ClipId(10), AssetId(8), 0.5).expect("edit");
        assert_eq!(edit.label(), "Clip Loop an Projekt Tempo anpassen");
    }
}
