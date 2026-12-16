//! Kleine Beispielprojekte für Tests und Sichttests der Zeitleiste.
//!
//! [`night_passage`] bildet den Entwurf `docs/design/songidee1.png` nach: acht Spuren, fünf
//! Sektionen, Akkorde und Clips an den Stellen des Bildes. [`stress`] erzeugt viele Clips zum
//! Messen. Das eigentliche Demo Projekt der Song Seite entsteht getrennt davon.

use rustdaw_model::{
    AssetId, ChordMark, Clip, ClipContent, ClipId, Note, PPQ, Project, Rgb, Section, Tick, Track,
    TrackId, TrackKind,
};

/// Ticks eines 4/4 Takts.
const BAR: u64 = 4 * PPQ;

/// Der im Entwurf gewählte Clip, der erste von Lead Vocal. Kennungen laufen ab 0 über die
/// Clips der fünf Spuren davor (je drei), daher 15.
pub const SELECTED_CLIP: ClipId = ClipId(15);

/// Ticks ab dem Anfang des Takts `bar` (Takt 1 ist Tick 0), `bar` darf ein Bruchteil sein.
fn bars(bar: f64) -> u64 {
    ((bar - 1.0).max(0.0) * BAR as f64).round() as u64
}

/// Einfacher, reproduzierbarer Zufall für die Noten.
fn lcg(state: &mut u64) -> u64 {
    *state = state
        .wrapping_mul(6_364_136_223_846_793_005)
        .wrapping_add(1_442_695_040_888_963_407);
    *state >> 33
}

fn notes(seed: u64, length: u64) -> Vec<Note> {
    let mut state = seed;
    let mut out = Vec::new();
    let mut at = 0;
    while at < length {
        let step = PPQ / 2 * (1 + lcg(&mut state) % 4);
        let len = (PPQ / 2 * (1 + lcg(&mut state) % 3)).min(length - at);
        out.push(Note {
            start: Tick(at),
            length: Tick(len),
            pitch: 48 + (lcg(&mut state) % 24) as u8,
            velocity: 90,
        });
        at += step;
    }
    out
}

/// Der Entwurf als Projekt. Spuren und Clips in der Reihenfolge des Bildes.
pub fn night_passage() -> Project {
    let mut p = Project::new("Night Passage");
    p.tempo_map.set_tempo(Tick::ZERO, 124.0);

    // (Name, Farbe, Art, Clips als Takt von bis)
    #[allow(clippy::type_complexity)]
    let spec: [(&str, Rgb, TrackKind, &[(f64, f64)]); 8] = [
        (
            "Drums",
            Rgb(0x54, 0x98, 0x93),
            TrackKind::Audio,
            &[(1.0, 9.0), (10.0, 17.0), (17.2, 21.0)],
        ),
        (
            "Bass",
            Rgb(0x5e, 0x8b, 0xc1),
            TrackKind::Audio,
            &[(1.0, 10.0), (10.1, 17.0), (17.2, 21.0)],
        ),
        (
            "Piano",
            Rgb(0x93, 0x81, 0xc6),
            TrackKind::Midi,
            &[(1.0, 10.0), (11.0, 17.0), (17.3, 21.0)],
        ),
        (
            "Guitar L",
            Rgb(0xce, 0xa1, 0x59),
            TrackKind::Audio,
            &[(1.0, 5.0), (6.0, 11.4), (13.4, 21.0)],
        ),
        (
            "Guitar R",
            Rgb(0xcd, 0x9f, 0x5b),
            TrackKind::Audio,
            &[(1.0, 5.0), (6.0, 11.4), (13.4, 21.0)],
        ),
        (
            "Lead Vocal",
            Rgb(0xd5, 0x77, 0x67),
            TrackKind::Audio,
            &[(3.0, 13.0), (15.0, 21.0)],
        ),
        (
            "Harmony",
            Rgb(0x91, 0x7c, 0xc4),
            TrackKind::Audio,
            &[(6.5, 12.0), (14.8, 21.0)],
        ),
        (
            "Strings",
            Rgb(0x56, 0x9d, 0x98),
            TrackKind::Midi,
            &[(9.0, 21.0)],
        ),
    ];
    for (name, color, kind, clips) in spec {
        let id = p.next_track_id();
        let mut track = Track::new(id, name, color, kind);
        for &(from, to) in clips {
            let clip_id = p.next_clip_id();
            let (start, length) = (bars(from), bars(to) - bars(from));
            let content = match kind {
                TrackKind::Midi => ClipContent::Midi {
                    notes: notes(u64::from(clip_id.0) + 1, length),
                },
                _ => ClipContent::Audio {
                    asset: AssetId(clip_id.0),
                    gain_db: 0.0,
                },
            };
            track.clips.push(Clip {
                id: clip_id,
                start: Tick(start),
                length: Tick(length),
                offset: Tick::ZERO,
                name: name.to_owned(),
                color: None,
                content,
            });
        }
        p.tracks.push(track);
    }

    for (i, name) in ["Verse", "Chorus", "Verse", "Bridge", "Chorus"]
        .into_iter()
        .enumerate()
    {
        let id = p.next_section_id();
        p.sections.push(Section {
            id,
            name: name.to_owned(),
            start: Tick(i as u64 * 4 * BAR),
            length: Tick(4 * BAR),
            color: Rgb(0x33, 0x3d, 0x44),
        });
    }

    let chords = [
        "Cmaj", "Am", "Fmaj7", "G", "Cmaj", "Am", "Fmaj7", "G", "Cmaj", "Em", "Am", "F", "G",
        "Cmaj", "Am", "G", "Cmaj", "Am", "Fmaj7", "G",
    ];
    for (i, name) in chords.into_iter().enumerate() {
        p.chords.push(ChordMark {
            at: Tick(i as u64 * BAR),
            name: name.to_owned(),
        });
    }
    p
}

/// Viele Clips zum Messen: `tracks` Spuren mit je `clips_per_track` Clips von einem Takt Länge
/// und einem Takt Lücke, abwechselnd Audio und MIDI.
pub fn stress(tracks: usize, clips_per_track: usize) -> Project {
    let mut p = Project::new("Stress");
    for t in 0..tracks {
        let id: TrackId = p.next_track_id();
        let midi = t % 4 == 3;
        let kind = if midi {
            TrackKind::Midi
        } else {
            TrackKind::Audio
        };
        let shade = (40 + (t * 23) % 180) as u8;
        let mut track = Track::new(id, format!("Spur {}", t + 1), Rgb(shade, 150, 200), kind);
        for c in 0..clips_per_track {
            let clip_id = p.next_clip_id();
            let length = BAR;
            let content = if midi {
                ClipContent::Midi {
                    notes: notes(u64::from(clip_id.0), length),
                }
            } else {
                ClipContent::Audio {
                    asset: AssetId(clip_id.0),
                    gain_db: 0.0,
                }
            };
            track.clips.push(Clip {
                id: clip_id,
                start: Tick(c as u64 * 2 * BAR),
                length: Tick(length),
                offset: Tick::ZERO,
                name: String::new(),
                color: None,
                content,
            });
        }
        p.tracks.push(track);
    }
    p
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn night_passage_matches_the_design() {
        let p = night_passage();
        let names: Vec<&str> = p.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Drums",
                "Bass",
                "Piano",
                "Guitar L",
                "Guitar R",
                "Lead Vocal",
                "Harmony",
                "Strings"
            ]
        );
        let sections: Vec<&str> = p.sections.iter().map(|s| s.name.as_str()).collect();
        assert_eq!(sections, ["Verse", "Chorus", "Verse", "Bridge", "Chorus"]);
        assert_eq!(p.chords.len(), 20);
    }

    #[test]
    fn ids_are_unique_and_the_selected_clip_exists() {
        let p = night_passage();
        let ids: Vec<ClipId> = p
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter().map(|c| c.id))
            .collect();
        assert_eq!(ids.iter().collect::<HashSet<_>>().len(), ids.len());
        let lead = p.tracks.iter().find(|t| t.name == "Lead Vocal");
        let first = lead.and_then(|t| t.clips.first());
        assert_eq!(first.map(|c| c.id), Some(SELECTED_CLIP));
    }

    #[test]
    fn clips_have_length_and_midi_clips_have_notes_inside() {
        let p = night_passage();
        for t in &p.tracks {
            for c in &t.clips {
                assert!(c.length > Tick::ZERO, "{}", t.name);
                if let ClipContent::Midi { notes } = &c.content {
                    assert!(!notes.is_empty());
                    assert!(notes.iter().all(|n| n.start.0 + n.length.0 <= c.length.0));
                }
            }
        }
    }

    #[test]
    fn sections_and_chords_are_sorted() {
        let p = night_passage();
        assert!(p.sections.windows(2).all(|w| w[0].end() == w[1].start));
        assert!(p.chords.windows(2).all(|w| w[0].at < w[1].at));
    }

    #[test]
    fn stress_has_the_requested_size() {
        let p = stress(10, 20);
        assert_eq!(p.tracks.len(), 10);
        assert!(p.tracks.iter().all(|t| t.clips.len() == 20));
        assert!(p.tracks.iter().any(|t| t.kind == TrackKind::Midi));
    }
}
