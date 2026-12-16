//! Demo Projekt "Night Passage", so wie der Entwurf `docs/design/songidee1.png` es zeigt.
//!
//! Die Zahlen (Clip Grenzen, Akkord Positionen) sind im Bild gemessen und auf Viertelnoten
//! gerundet. Die Zeitleiste zeichnet Clips, Sektionen und Akkorde erst mit einer späteren
//! Aufgabe, die Daten sind aber vollständig.

use rustdaw_model::{
    AssetId, ChordMark, Clip, ClipContent, Note, PPQ, Project, Rgb, Section, Send, Slot, TempoMap,
    Tick, TimeSig, Track, TrackKind,
};

use crate::theme::{Color, Theme};

/// Die Bus Spuren, Ziele der Sends. Sie haben im Entwurf keine Zeile in der Spurliste.
const BUSES: [&str; 4] = ["Room", "Para", "Plate", "Delay"];

/// Eine Spur des Entwurfs: Name, Art, Inserts, Sends (Bus Index und Pegel), Clips in
/// Viertelnoten von Taktanfang 1 an (Beginn, Ende, MIDI Muster).
struct TrackSpec {
    name: &'static str,
    kind: TrackKind,
    inserts: &'static [&'static str],
    sends: [(usize, f32); 2],
    clips: &'static [(u64, u64)],
}

// Bus Indizes in BUSES.
const ROOM: usize = 0;
const PARA: usize = 1;
const PLATE: usize = 2;
const DELAY: usize = 3;

/// Die acht Spuren von oben nach unten. Die Spurfarbe ist der Eintrag gleichen Index in
/// `Theme::track_palette`.
const TRACKS: [TrackSpec; 8] = [
    TrackSpec {
        name: "Drums",
        kind: TrackKind::Audio,
        inserts: &["EQ", "Comp", "Sat"],
        sends: [(ROOM, -14.0), (PARA, -18.0)],
        clips: &[(0, 32), (36, 63), (64, 80)],
    },
    TrackSpec {
        name: "Bass",
        kind: TrackKind::Audio,
        inserts: &["EQ", "Comp"],
        sends: [(ROOM, -16.0), (PLATE, -20.0)],
        clips: &[(0, 36), (36, 64), (65, 80)],
    },
    TrackSpec {
        name: "Piano",
        kind: TrackKind::Midi,
        inserts: &["EQ", "Reverb"],
        sends: [(ROOM, -18.0), (DELAY, -22.0)],
        clips: &[(0, 36), (40, 64), (65, 80)],
    },
    TrackSpec {
        name: "Guitar L",
        kind: TrackKind::Audio,
        inserts: &["EQ", "Comp", "Sat"],
        sends: [(ROOM, -15.0), (PLATE, -19.0)],
        clips: &[(0, 16), (20, 41), (50, 80)],
    },
    TrackSpec {
        name: "Guitar R",
        kind: TrackKind::Audio,
        inserts: &["EQ", "Comp"],
        sends: [(ROOM, -15.0), (PLATE, -19.0)],
        clips: &[(0, 16), (20, 41), (50, 80)],
    },
    TrackSpec {
        name: "Lead Vocal",
        kind: TrackKind::Audio,
        inserts: &["EQ", "Comp", "DeEss", "Reverb"],
        sends: [(ROOM, -12.0), (DELAY, -18.0)],
        clips: &[(8, 48), (56, 80)],
    },
    TrackSpec {
        name: "Harmony",
        kind: TrackKind::Audio,
        inserts: &["EQ", "Comp", "Reverb"],
        sends: [(ROOM, -17.0), (PLATE, -20.0)],
        clips: &[(22, 44), (55, 80)],
    },
    TrackSpec {
        name: "Strings",
        kind: TrackKind::Midi,
        inserts: &["Reverb"],
        sends: [(ROOM, -20.0), (DELAY, -24.0)],
        clips: &[(32, 80)],
    },
];

/// Die Abschnitte: Name und Beginn in Takten ab 1, jeder vier Takte lang.
const SECTIONS: [(&str, u64); 5] = [
    ("Verse", 1),
    ("Chorus", 5),
    ("Verse", 9),
    ("Bridge", 13),
    ("Chorus", 17),
];

/// Länge eines Abschnitts in Takten.
const SECTION_BARS: u64 = 4;

/// Die Akkorde mit ihrem Beginn in Viertelnoten ab Songanfang. Die Positionen sind im Bild
/// gemessen (etwa 1,15 Takte pro Akkord, nicht auf Takte ausgerichtet) und auf Viertelnoten
/// gerundet.
const CHORDS: [(&str, u64); 16] = [
    ("Cmaj", 0),
    ("Am", 5),
    ("Fmaj7", 10),
    ("G", 14),
    ("Cmaj", 19),
    ("Am", 24),
    ("Fmaj7", 28),
    ("G", 34),
    ("Cmaj", 38),
    ("Em", 43),
    ("Am", 48),
    ("F", 52),
    ("G", 57),
    ("Cmaj", 62),
    ("Am", 67),
    ("G", 72),
];

/// Das Demo Projekt der Song Seite: 124 bpm in 4/4, acht Spuren, vier Bus Spuren als
/// Send Ziele, fünf Sektionen und 16 Akkorde.
pub fn demo_project() -> Project {
    let theme = Theme::dark();
    let mut project = Project::new("Night Passage");
    project.tempo_map = TempoMap::new(124.0, TimeSig::COMMON);

    // Busse zuerst anlegen, damit die Sends ihre Kennungen kennen. In die Liste kommen sie
    // erst hinter die Spuren.
    let bus_color = rgb(theme.text_dim);
    let buses: Vec<Track> = BUSES
        .iter()
        .map(|name| {
            let id = project.next_track_id();
            Track::new(id, *name, bus_color, TrackKind::Bus)
        })
        .collect();

    let mut asset = 0;
    for (spec, color) in TRACKS.iter().zip(theme.track_palette) {
        let id = project.next_track_id();
        let mut track = Track::new(id, spec.name, rgb(color), spec.kind);
        track.rec_arm = spec.name == "Lead Vocal";
        for (slot, plugin) in track.inserts.iter_mut().zip(spec.inserts) {
            *slot = Slot::Plugin {
                name: (*plugin).to_string(),
                bypass: false,
            };
        }
        for (send, (bus, level_db)) in track.sends.iter_mut().zip(spec.sends) {
            *send = Send {
                target: buses.get(bus).map(|b| b.id),
                level_db,
                ..Send::default()
            };
        }
        for (n, &(start, end)) in spec.clips.iter().enumerate() {
            let clip_id = project.next_clip_id();
            let length = Tick(end.saturating_sub(start) * PPQ);
            let content = match spec.kind {
                TrackKind::Midi => ClipContent::Midi {
                    notes: notes(spec.name, length),
                },
                _ => {
                    asset += 1;
                    ClipContent::Audio {
                        asset: AssetId(asset),
                        gain_db: 0.0,
                    }
                }
            };
            track.clips.push(Clip {
                id: clip_id,
                start: Tick(start * PPQ),
                length,
                offset: Tick::ZERO,
                name: format!("{} {}", spec.name, n + 1),
                color: None,
                content,
            });
        }
        project.tracks.push(track);
    }
    project.tracks.extend(buses);

    let section_color = rgb(theme.section_bg);
    for (name, bar) in SECTIONS {
        let id = project.next_section_id();
        project.sections.push(Section {
            id,
            name: name.to_string(),
            start: Tick((bar - 1) * 4 * PPQ),
            length: Tick(SECTION_BARS * 4 * PPQ),
            color: section_color,
        });
    }
    project.chords = CHORDS
        .iter()
        .map(|&(name, beat)| ChordMark {
            at: Tick(beat * PPQ),
            name: name.to_string(),
        })
        .collect();
    project
}

/// Eine Theme Farbe als Spurfarbe des Modells.
fn rgb(c: Color) -> Rgb {
    Rgb(c.r, c.g, c.b)
}

/// Einfache Anzeige Noten für einen MIDI Clip der Länge `length`: Klavier schlägt alle zwei
/// Viertel einen Akkordton an, Streicher halten einen Ton pro Takt. Nur zur Anzeige.
fn notes(track: &str, length: Tick) -> Vec<Note> {
    let (step, pitches): (u64, &[u8]) = if track == "Strings" {
        (4, &[48, 55, 64, 60])
    } else {
        (2, &[60, 64, 67, 72, 67, 64])
    };
    let step_ticks = step * PPQ;
    let mut out = Vec::new();
    let mut start = 0;
    for pitch in pitches.iter().cycle() {
        if start + step_ticks > length.0 {
            break;
        }
        out.push(Note {
            start: Tick(start),
            length: Tick(step_ticks),
            pitch: *pitch,
            velocity: 90,
        });
        start += step_ticks;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::track_list::list_tracks;
    use crate::theme::Theme;
    use rustdaw_model::{ClipContent, PPQ, Rgb, Slot, Tick, TimeSig, Track, TrackKind};

    fn track<'a>(project: &'a Project, name: &str) -> &'a Track {
        project
            .tracks
            .iter()
            .find(|t| t.name == name)
            .unwrap_or_else(|| panic!("Spur {name} fehlt"))
    }

    fn beats(n: u64) -> Tick {
        Tick(n * PPQ)
    }

    const NAMES: [&str; 8] = [
        "Drums",
        "Bass",
        "Piano",
        "Guitar L",
        "Guitar R",
        "Lead Vocal",
        "Harmony",
        "Strings",
    ];

    #[test]
    fn project_has_name_tempo_and_time_signature() {
        let p = demo_project();
        assert_eq!(p.name, "Night Passage");
        assert_eq!(p.tempo_map.tempo_at(Tick::ZERO), 124.0);
        assert_eq!(p.tempo_map.time_sig_at_bar(1), TimeSig::COMMON);
        assert_eq!(p.loop_range, None);
    }

    #[test]
    fn eight_visible_tracks_in_the_order_of_the_design() {
        let p = demo_project();
        let names: Vec<&str> = list_tracks(&p).map(|t| t.name.as_str()).collect();
        assert_eq!(names, NAMES);
    }

    #[test]
    fn buses_are_hidden_and_come_after_the_tracks() {
        let p = demo_project();
        let buses: Vec<&str> = p
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Bus)
            .map(|t| t.name.as_str())
            .collect();
        assert_eq!(buses, ["Room", "Para", "Plate", "Delay"]);
        assert_eq!(p.tracks.len(), 12);
        assert!(p.tracks[8..].iter().all(|t| t.kind == TrackKind::Bus));
    }

    #[test]
    fn track_ids_are_unique() {
        let p = demo_project();
        let mut ids: Vec<u32> = p.tracks.iter().map(|t| t.id.0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), p.tracks.len());
    }

    #[test]
    fn track_colors_come_from_the_theme_palette_in_order() {
        let p = demo_project();
        let palette = Theme::dark().track_palette;
        for (name, c) in NAMES.iter().zip(palette) {
            assert_eq!(track(&p, name).color, Rgb(c.r, c.g, c.b), "{name}");
        }
    }

    #[test]
    fn only_piano_and_strings_are_midi() {
        let p = demo_project();
        for name in NAMES {
            let expected = if name == "Piano" || name == "Strings" {
                TrackKind::Midi
            } else {
                TrackKind::Audio
            };
            assert_eq!(track(&p, name).kind, expected, "{name}");
        }
    }

    fn inserts(t: &Track) -> Vec<&str> {
        t.inserts
            .iter()
            .filter_map(|s| match s {
                Slot::Plugin {
                    name,
                    bypass: false,
                } => Some(name.as_str()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn inserts_are_filled_from_slot_a_without_gaps() {
        let p = demo_project();
        let expect: [(&str, &[&str]); 8] = [
            ("Drums", &["EQ", "Comp", "Sat"]),
            ("Bass", &["EQ", "Comp"]),
            ("Piano", &["EQ", "Reverb"]),
            ("Guitar L", &["EQ", "Comp", "Sat"]),
            ("Guitar R", &["EQ", "Comp"]),
            ("Lead Vocal", &["EQ", "Comp", "DeEss", "Reverb"]),
            ("Harmony", &["EQ", "Comp", "Reverb"]),
            ("Strings", &["Reverb"]),
        ];
        for (name, plugins) in expect {
            let t = track(&p, name);
            assert_eq!(inserts(t), plugins, "{name}");
            // Plätze hinter den Plugins sind frei.
            assert!(t.inserts[plugins.len()..].iter().all(|s| *s == Slot::Empty));
        }
    }

    #[test]
    fn sends_have_bus_targets_and_the_levels_of_the_design() {
        let p = demo_project();
        let expect: [(&str, [(&str, f32); 2]); 8] = [
            ("Drums", [("Room", -14.0), ("Para", -18.0)]),
            ("Bass", [("Room", -16.0), ("Plate", -20.0)]),
            ("Piano", [("Room", -18.0), ("Delay", -22.0)]),
            ("Guitar L", [("Room", -15.0), ("Plate", -19.0)]),
            ("Guitar R", [("Room", -15.0), ("Plate", -19.0)]),
            ("Lead Vocal", [("Room", -12.0), ("Delay", -18.0)]),
            ("Harmony", [("Room", -17.0), ("Plate", -20.0)]),
            ("Strings", [("Room", -20.0), ("Delay", -24.0)]),
        ];
        for (name, sends) in expect {
            let t = track(&p, name);
            for (slot, (bus, db)) in sends.into_iter().enumerate() {
                let send = t.sends[slot];
                let target = send.target.and_then(|id| p.track(id));
                assert_eq!(target.map(|b| b.name.as_str()), Some(bus), "{name} {slot}");
                assert_eq!(target.map(|b| b.kind), Some(TrackKind::Bus));
                assert_eq!(send.level_db, db, "{name} {slot}");
            }
            assert!(t.sends[2..].iter().all(|s| s.target.is_none()), "{name}");
        }
    }

    #[test]
    fn only_lead_vocal_is_armed_and_nothing_is_muted_or_solo() {
        let p = demo_project();
        for t in &p.tracks {
            assert_eq!(t.rec_arm, t.name == "Lead Vocal", "{}", t.name);
            assert!(!t.mute && !t.solo, "{}", t.name);
        }
    }

    #[test]
    fn sections_follow_the_ruler_of_the_design() {
        let p = demo_project();
        let got: Vec<(&str, Tick, Tick)> = p
            .sections
            .iter()
            .map(|s| (s.name.as_str(), s.start, s.length))
            .collect();
        let bar = |n: u64| beats(4 * (n - 1));
        assert_eq!(
            got,
            [
                ("Verse", bar(1), beats(16)),
                ("Chorus", bar(5), beats(16)),
                ("Verse", bar(9), beats(16)),
                ("Bridge", bar(13), beats(16)),
                ("Chorus", bar(17), beats(16)),
            ]
        );
        let mut ids: Vec<u32> = p.sections.iter().map(|s| s.id.0).collect();
        ids.dedup();
        assert_eq!(ids.len(), 5);
    }

    #[test]
    fn sixteen_chords_with_measured_positions() {
        let p = demo_project();
        let names: Vec<&str> = p.chords.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "Cmaj", "Am", "Fmaj7", "G", "Cmaj", "Am", "Fmaj7", "G", "Cmaj", "Em", "Am", "F",
                "G", "Cmaj", "Am", "G"
            ]
        );
        let at: Vec<u64> = p.chords.iter().map(|c| c.at.0 / PPQ).collect();
        assert_eq!(
            at,
            [0, 5, 10, 14, 19, 24, 28, 34, 38, 43, 48, 52, 57, 62, 67, 72]
        );
        assert!(p.chords.iter().all(|c| c.at.0 % PPQ == 0));
    }

    fn spans(t: &Track) -> Vec<(u64, u64)> {
        t.clips
            .iter()
            .map(|c| (c.start.0 / PPQ, c.end().0 / PPQ))
            .collect()
    }

    #[test]
    fn clips_sit_where_the_design_draws_them() {
        let p = demo_project();
        let expect: [(&str, &[(u64, u64)]); 8] = [
            ("Drums", &[(0, 32), (36, 63), (64, 80)]),
            ("Bass", &[(0, 36), (36, 64), (65, 80)]),
            ("Piano", &[(0, 36), (40, 64), (65, 80)]),
            ("Guitar L", &[(0, 16), (20, 41), (50, 80)]),
            ("Guitar R", &[(0, 16), (20, 41), (50, 80)]),
            ("Lead Vocal", &[(8, 48), (56, 80)]),
            ("Harmony", &[(22, 44), (55, 80)]),
            ("Strings", &[(32, 80)]),
        ];
        for (name, want) in expect {
            assert_eq!(spans(track(&p, name)), want, "{name}");
        }
    }

    #[test]
    fn clips_do_not_overlap_and_ids_are_unique_in_the_project() {
        let p = demo_project();
        let mut ids = Vec::new();
        for t in &p.tracks {
            for pair in t.clips.windows(2) {
                assert!(pair[0].end() <= pair[1].start, "{}", t.name);
            }
            ids.extend(t.clips.iter().map(|c| c.id.0));
        }
        let n = ids.len();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), n);
        assert!(n > 0);
        assert!(p.tracks[8..].iter().all(|t| t.clips.is_empty()));
    }

    #[test]
    fn clip_content_matches_the_track_kind() {
        let p = demo_project();
        for t in p.tracks.iter().filter(|t| !t.clips.is_empty()) {
            for c in &t.clips {
                match (&c.content, t.kind) {
                    (ClipContent::Audio { .. }, TrackKind::Audio) => {}
                    (ClipContent::Midi { notes }, TrackKind::Midi) => {
                        assert!(!notes.is_empty(), "{}", t.name);
                        assert!(
                            notes
                                .iter()
                                .all(|n| n.start.saturating_add(n.length) <= c.length)
                        );
                    }
                    _ => panic!("{}: Inhalt passt nicht zur Art", t.name),
                }
            }
        }
    }
}
