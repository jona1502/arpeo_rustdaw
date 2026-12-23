//! Neuer leerer MIDI Clip per Doppelklick in eine freie Stelle einer MIDI Spur.
//!
//! Reine Logik ohne gpui: wo der Clip liegt, wie lang er wird und der Edit dazu.

use rustdaw_model::{Clip, ClipContent, ClipId, Project, Tick, TrackId, TrackKind};

use super::arrange::bar_floor;
use super::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit};

/// Beginn und Länge des neuen Clips für einen Doppelklick bei `tick` auf `track`.
///
/// Der Clip beginnt am Taktanfang unter `tick` und ist einen Takt lang, höchstens bis zum
/// Beginn des nächsten Clips der Spur. `None`, wenn die Spur fehlt oder keine MIDI Spur ist
/// oder am Taktanfang schon ein Clip liegt (kein Platz).
pub fn free_span(project: &Project, track: TrackId, tick: Tick) -> Option<(Tick, Tick)> {
    let track = project.track(track)?;
    if track.kind != TrackKind::Midi {
        return None;
    }
    let map = &project.tempo_map;
    let start = bar_floor(project, tick);
    let bar = map.tick_to_barbeat(start).bar;
    let bar_end = map.bar_start_tick(bar.saturating_add(1));
    // Liegt der Taktanfang in einem Clip, ist dort kein Platz.
    if track
        .clips
        .iter()
        .any(|c| c.start <= start && start < c.end())
    {
        return None;
    }
    let limit = track
        .clips
        .iter()
        .map(|c| c.start)
        .filter(|s| *s >= start)
        .min()
        .map_or(bar_end, |next| next.min(bar_end));
    let length = Tick(limit.0.saturating_sub(start.0));
    (length > Tick::ZERO).then_some((start, length))
}

/// Edit, der auf `track` einen leeren MIDI Clip mit der Kennung `new_id` anlegt (siehe
/// [`free_span`]). Name ist der Spurname, die Farbe bleibt `None` (es gilt die Spurfarbe). Der
/// Clip kommt oben auf die Clip Liste. `None`, wenn kein Platz ist.
pub fn create_clip_edit(
    project: &Project,
    track: TrackId,
    tick: Tick,
    new_id: ClipId,
) -> Option<ReplaceClipEdit> {
    let (start, length) = free_span(project, track, tick)?;
    let t = project.track(track)?;
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Create,
        before: None,
        after: Some(ClipPlacement {
            track,
            index: t.clips.len(),
            clip: Clip {
                comp_of: None,
                id: new_id,
                start,
                length,
                offset: Tick::ZERO,
                name: t.name.clone(),
                color: None,
                content: ClipContent::Midi { notes: Vec::new() },
            },
        }),
        also: None,
    })
}

/// Ob `clip` auf `track` ein MIDI Clip ist, den die Piano Roll öffnen kann.
pub fn is_midi_clip(project: &Project, track: TrackId, clip: ClipId) -> bool {
    project
        .track(track)
        .and_then(|t| t.clips.iter().find(|c| c.id == clip))
        .is_some_and(|c| matches!(c.content, ClipContent::Midi { .. }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use rustdaw_model::{Rgb, Track};

    fn clip(id: u32, start: u64, length: u64) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick::ZERO,
            name: format!("C{id}"),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        }
    }

    /// 4/4, ein Takt = 3840 Ticks. Spur 1 MIDI "Keys" mit Clips 10 (3840..7680) und
    /// 11 (11520..13440), Spur 2 Audio, Spur 3 Bus.
    fn project() -> Project {
        let mut p = Project::new("T");
        let mut keys = Track::new(TrackId(1), "Keys", Rgb(1, 2, 3), TrackKind::Midi);
        keys.clips = vec![clip(10, 3840, 3840), clip(11, 11_520, 1920)];
        let audio = Track::new(TrackId(2), "Gtr", Rgb(1, 2, 3), TrackKind::Audio);
        let bus = Track::new(TrackId(3), "Verb", Rgb(1, 2, 3), TrackKind::Bus);
        p.tracks = vec![keys, audio, bus];
        p
    }

    #[test]
    fn span_is_one_bar_snapped_to_the_bar_under_the_mouse() {
        let p = project();
        assert_eq!(
            free_span(&p, TrackId(1), Tick(100)),
            Some((Tick::ZERO, Tick(3840)))
        );
        assert_eq!(
            free_span(&p, TrackId(1), Tick(8000)),
            Some((Tick(7680), Tick(3840)))
        );
    }

    #[test]
    fn span_is_shortened_to_the_next_clip() {
        let mut p = project();
        // Takt 1 ist frei, Clip 10 beginnt bei 3840: voller Takt passt genau.
        assert_eq!(
            free_span(&p, TrackId(1), Tick(0)),
            Some((Tick::ZERO, Tick(3840)))
        );
        // Folgender Clip beginnt mitten im Takt.
        if let Some(t) = p.track_mut(TrackId(1)) {
            t.clips = vec![clip(10, 1000, 500)];
        }
        assert_eq!(
            free_span(&p, TrackId(1), Tick(10)),
            Some((Tick::ZERO, Tick(1000)))
        );
    }

    #[test]
    fn no_span_without_room_or_on_other_tracks() {
        let p = project();
        // Der Taktanfang liegt schon in Clip 10.
        assert_eq!(free_span(&p, TrackId(1), Tick(5000)), None);
        // Ein Clip beginnt genau am Taktanfang.
        assert_eq!(free_span(&p, TrackId(1), Tick(3840)), None);
        // Audio, Bus und unbekannte Spur.
        assert_eq!(free_span(&p, TrackId(2), Tick(0)), None);
        assert_eq!(free_span(&p, TrackId(3), Tick(0)), None);
        assert_eq!(free_span(&p, TrackId(99), Tick(0)), None);
    }

    #[test]
    fn edit_creates_an_empty_midi_clip_named_after_the_track() {
        let mut p = project();
        let id = p.next_clip_id();
        let edit = create_clip_edit(&p, TrackId(1), Tick(8000), id).expect("Edit");
        assert_eq!(edit.kind, ClipEditKind::Create);
        assert_eq!(edit.new_clip_id(), Some(id));
        assert_eq!(edit.label(), "Clip Keys anlegen");
        let before = p.clone();
        edit.apply_project(&mut p);
        let track = p.track(TrackId(1)).expect("Spur");
        let new = track.clips.last().expect("Clip");
        assert_eq!(new.id, id);
        assert_eq!(
            (new.start, new.length, new.offset),
            (Tick(7680), Tick(3840), Tick::ZERO)
        );
        assert_eq!(new.name, "Keys");
        assert_eq!(new.color, None);
        assert_eq!(new.content, ClipContent::Midi { notes: Vec::new() });
        // Der Clip stößt an Clip 11 (11520), ohne ihn zu überlappen.
        assert!(new.end() <= Tick(11_520));
        edit.revert_project(&mut p);
        assert_eq!(p, before, "Undo entfernt den Clip in einem Schritt");
    }

    #[test]
    fn edit_is_none_without_room() {
        let p = project();
        assert_eq!(
            create_clip_edit(&p, TrackId(1), Tick(5000), ClipId(5)),
            None
        );
        assert_eq!(create_clip_edit(&p, TrackId(2), Tick(0), ClipId(5)), None);
    }

    #[test]
    fn midi_clip_opens_in_the_piano_roll() {
        let p = project();
        assert!(is_midi_clip(&p, TrackId(1), ClipId(10)));
    }

    #[test]
    fn audio_or_missing_clips_do_not_open() {
        let mut p = project();
        let mut audio = clip(20, 0, 3840);
        audio.content = ClipContent::Audio {
            warp: None,
            asset: rustdaw_model::AssetId(1),
            gain_db: 0.0,
            fades: rustdaw_model::Fades::NONE,
        };
        p.tracks[1].clips.push(audio);
        assert!(!is_midi_clip(&p, TrackId(2), ClipId(20)));
        assert!(!is_midi_clip(&p, TrackId(1), ClipId(99)));
        assert!(!is_midi_clip(&p, TrackId(9), ClipId(10)));
    }
}
