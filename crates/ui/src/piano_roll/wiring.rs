//! Verbindet die Piano Roll mit dem Projekt der Song Seite, ohne gpui.
//!
//! Die Shell fragt hier, welchen Clip die Piano Roll zeigen soll (den gewählten Clip der
//! Zeitleiste mit seiner Spurfarbe) und mit welcher Taktart sie rastet.

use rustdaw_model::{Clip, ClipId, Project, Rgb, TimeSig, TrackId};

/// Der gewählte Clip mit Spur und Spurfarbe, `None` ohne Auswahl oder wenn es ihn nicht mehr
/// gibt. Audio Clips kommen auch zurück, die Ansicht zeigt dann ihren Hinweis.
pub fn selected_clip(
    project: &Project,
    selected: Option<(TrackId, ClipId)>,
) -> Option<(TrackId, Clip, Rgb)> {
    let (track_id, clip_id) = selected?;
    let track = project.track(track_id)?;
    let clip = track.clips.iter().find(|c| c.id == clip_id)?;
    Some((track_id, clip.clone(), track.color))
}

/// Taktart am Anfang des Clips, nach ihr rastet die Piano Roll.
pub fn clip_meter(project: &Project, clip: &Clip) -> TimeSig {
    let map = &project.tempo_map;
    map.time_sig_at_bar(map.tick_to_barbeat(clip.start).bar)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{ClipContent, Note, Tick, Track, TrackKind};

    fn project() -> Project {
        let mut p = Project::new("T");
        let id = p.next_track_id();
        let mut track = Track::new(id, "Keys", Rgb(10, 20, 30), TrackKind::Midi);
        track.clips.push(Clip {
            id: ClipId(7),
            start: Tick(0),
            length: Tick(3840),
            offset: Tick(0),
            name: "Akkorde".into(),
            color: None,
            content: ClipContent::Midi {
                notes: vec![Note {
                    start: Tick(0),
                    length: Tick(960),
                    pitch: 60,
                    velocity: 100,
                }],
            },
        });
        p.tracks.push(track);
        p
    }

    #[test]
    fn selected_clip_comes_with_its_track_colour() {
        let p = project();
        let (track, clip, color) = selected_clip(&p, Some((TrackId(0), ClipId(7)))).expect("clip");
        assert_eq!(
            (track, clip.id, color),
            (TrackId(0), ClipId(7), Rgb(10, 20, 30))
        );
    }

    #[test]
    fn no_selection_or_a_missing_clip_gives_none() {
        let p = project();
        assert!(selected_clip(&p, None).is_none());
        assert!(selected_clip(&p, Some((TrackId(0), ClipId(99)))).is_none());
        assert!(selected_clip(&p, Some((TrackId(5), ClipId(7)))).is_none());
    }

    #[test]
    fn meter_of_a_plain_project_is_the_default() {
        let p = project();
        let clip = &p.tracks[0].clips[0];
        assert_eq!(clip_meter(&p, clip), p.tempo_map.time_sig_at_bar(1));
    }
}
