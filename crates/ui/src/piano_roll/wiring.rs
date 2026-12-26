//! Verbindet die Piano Roll mit dem Projekt der Song Seite, ohne gpui.
//!
//! Die Shell fragt hier, welchen Clip die Piano Roll zeigen soll (den gewählten Clip der
//! Zeitleiste mit seiner Spurfarbe) und mit welcher Taktart sie rastet.

use rustdaw_model::{Clip, ClipId, Note, Project, Rgb, Slot, Tick, TimeSig, TrackId};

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

/// Name des eingebauten Instruments, es spielt jede Spur ohne Plugin Instrument.
pub const BUILTIN_INSTRUMENT: &str = "Synth";

/// Name der Spur und des Instruments, das ihre Noten spielt, `None` ohne die Spur.
pub fn track_title(project: &Project, track: TrackId) -> Option<(String, String)> {
    let track = project.track(track)?;
    let plugin = track.inserts.iter().find_map(|slot| match slot {
        Slot::Plugin {
            name,
            external: Some(plugin),
            ..
        } if plugin.instrument => Some(name.as_str()),
        _ => None,
    });
    let instrument = plugin.unwrap_or(BUILTIN_INSTRUMENT);
    Some((track.name.clone(), instrument.to_owned()))
}

/// Wie lang der Clip höchstens werden kann, bevor er in den nächsten Clip seiner Spur ragt.
/// `None` ohne Clip dahinter.
pub fn clip_limit(project: &Project, track: TrackId, clip: ClipId) -> Option<Tick> {
    let clips = &project.track(track)?.clips;
    let own = clips.iter().find(|c| c.id == clip)?;
    clips
        .iter()
        .filter(|c| c.start > own.start)
        .map(|c| c.start.saturating_sub(own.start))
        .min()
}

/// Noten anderer MIDI Clips als Ghost Notes für den Clip `(track, clip)`, ohne ihren
/// Herkunftsclip. Regeln wie [`super::ghosts::collect`].
pub fn ghost_notes(project: &Project, track: TrackId, clip: ClipId) -> Vec<Note> {
    super::ghosts::collect(project, track, clip)
        .into_iter()
        .map(|g| g.note)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{ClipContent, Track, TrackKind};

    fn project() -> Project {
        let mut p = Project::new("T");
        let id = p.next_track_id();
        let mut track = Track::new(id, "Keys", Rgb(10, 20, 30), TrackKind::Midi);
        track.clips.push(Clip {
            comp_of: None,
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

    fn midi_clip(id: u32, start: u64, length: u64, notes: Vec<Note>) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick(0),
            name: "C".into(),
            color: None,
            content: ClipContent::Midi { notes },
        }
    }

    fn n(start: u64, length: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity: 90,
        }
    }

    /// Spur 0 mit Clip 7 (1000..2000), Spur 1 (MIDI) und Spur 2 (Bus) leer.
    fn ghost_project() -> Project {
        let mut p = Project::new("G");
        for (i, kind) in [TrackKind::Midi, TrackKind::Midi, TrackKind::Bus]
            .into_iter()
            .enumerate()
        {
            let id = p.next_track_id();
            assert_eq!(id, TrackId(i as u32));
            p.tracks.push(Track::new(id, "T", Rgb(1, 2, 3), kind));
        }
        p.tracks[0]
            .clips
            .push(midi_clip(7, 1000, 1000, vec![n(0, 10, 50)]));
        p
    }

    #[test]
    fn ghosts_of_other_clips_are_relative_to_the_clip_start() {
        let mut p = ghost_project();
        p.tracks[0].clips.push(midi_clip(
            8,
            1500,
            1000,
            vec![n(0, 100, 60), n(200, 50, 62)],
        ));
        p.tracks[1]
            .clips
            .push(midi_clip(9, 1000, 500, vec![n(100, 100, 64)]));
        let ghosts = ghost_notes(&p, TrackId(0), ClipId(7));
        assert_eq!(
            ghosts,
            vec![n(100, 100, 64), n(500, 100, 60), n(700, 50, 62)]
        );
    }

    #[test]
    fn the_clip_itself_never_ghosts() {
        let p = ghost_project();
        assert!(ghost_notes(&p, TrackId(0), ClipId(7)).is_empty());
    }

    #[test]
    fn ghosts_are_cut_to_the_clip_and_to_their_source_clip() {
        let mut p = ghost_project();
        // Beginnt vor dem Clip: Note ragt von 900 bis 1100, im Clip bleibt 0..100.
        p.tracks[1]
            .clips
            .push(midi_clip(9, 800, 600, vec![n(100, 200, 60)]));
        // Reicht über das Clipende (2000): Note 1900..2100 wird auf 1900..2000 gekürzt.
        p.tracks[1]
            .clips
            .push(midi_clip(10, 1800, 600, vec![n(100, 200, 62)]));
        // Quellclip ist nur 150 lang: die Note ab 100 wird auf 50 gekürzt, die ab 150 fällt weg.
        p.tracks[1].clips.push(midi_clip(
            11,
            1200,
            150,
            vec![n(100, 500, 64), n(150, 10, 65)],
        ));
        let ghosts = ghost_notes(&p, TrackId(0), ClipId(7));
        assert_eq!(ghosts, vec![n(0, 100, 60), n(300, 50, 64), n(900, 100, 62)]);
    }

    #[test]
    fn clips_outside_the_range_and_audio_clips_give_nothing() {
        let mut p = ghost_project();
        p.tracks[1]
            .clips
            .push(midi_clip(9, 0, 1000, vec![n(0, 500, 60)]));
        p.tracks[1]
            .clips
            .push(midi_clip(10, 2000, 500, vec![n(0, 50, 60)]));
        let mut audio = midi_clip(11, 1000, 500, vec![]);
        audio.content = ClipContent::Audio {
            warp: None,
            asset: rustdaw_model::AssetId(1),
            gain_db: 0.0,
            fades: rustdaw_model::Fades::NONE,
        };
        p.tracks[1].clips.push(audio);
        assert!(ghost_notes(&p, TrackId(0), ClipId(7)).is_empty());
    }

    #[test]
    fn a_clip_may_grow_up_to_the_next_one_on_its_track() {
        let mut p = ghost_project();
        assert_eq!(clip_limit(&p, TrackId(0), ClipId(7)), None);
        p.tracks[1].clips.push(midi_clip(8, 2500, 10, vec![]));
        assert_eq!(clip_limit(&p, TrackId(0), ClipId(7)), None, "andere Spur");
        p.tracks[0].clips.push(midi_clip(9, 0, 10, vec![]));
        p.tracks[0].clips.push(midi_clip(10, 9000, 10, vec![]));
        p.tracks[0].clips.push(midi_clip(11, 3000, 10, vec![]));
        assert_eq!(clip_limit(&p, TrackId(0), ClipId(7)), Some(Tick(2000)));
        assert_eq!(clip_limit(&p, TrackId(0), ClipId(99)), None);
    }

    #[test]
    fn the_title_names_the_track_and_what_plays_it() {
        use rustdaw_model::PluginRef;
        let mut p = project();
        let title = |p: &Project| track_title(p, TrackId(0)).expect("Spur");
        assert_eq!(title(&p), ("Keys".into(), BUILTIN_INSTRUMENT.into()));
        let slot = |name: &str, instrument| Slot::Plugin {
            name: name.into(),
            bypass: false,
            external: Some(PluginRef {
                id: name.into(),
                path: Default::default(),
                instance: 1,
                instrument,
                cables: Default::default(),
            }),
        };
        // Ein Effekt spielt keine Noten, das Instrument dahinter schon.
        p.tracks[0].inserts[0] = slot("Hall", false);
        assert_eq!(title(&p).1, BUILTIN_INSTRUMENT);
        p.tracks[0].inserts[1] = slot("Surge XT", true);
        assert_eq!(title(&p).1, "Surge XT");
        assert_eq!(track_title(&p, TrackId(9)), None);
    }

    #[test]
    fn a_missing_clip_gives_no_ghosts() {
        let p = ghost_project();
        assert!(ghost_notes(&p, TrackId(0), ClipId(99)).is_empty());
        assert!(ghost_notes(&p, TrackId(5), ClipId(7)).is_empty());
    }
}
