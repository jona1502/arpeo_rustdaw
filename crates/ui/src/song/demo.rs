//! Das leere Start Projekt und das Demo Projekt "Night Passage", das den Entwurf
//! `docs/design/songidee1.png` nachbaut.
//!
//! Die Zahlen (Clip Grenzen) sind im Bild gemessen und auf Viertelnoten
//! gerundet. Die Zeitleiste zeichnet Clips und Sektionen erst mit einer späteren
//! Aufgabe, die Daten sind aber vollständig.

use rustdaw_model::{
    AssetId, Clip, ClipContent, Note, PPQ, Project, Rgb, Section, TempoMap, Tick, TimeSig, Track,
    TrackKind,
};

use crate::theme::{Color, Theme};

/// Eine Spur des Entwurfs: Name, Art und Clips in Viertelnoten ab Songanfang (Beginn, Ende).
struct TrackSpec {
    name: &'static str,
    kind: TrackKind,
    clips: &'static [(u64, u64)],
}

/// Die acht Spuren von oben nach unten. Die Spurfarbe ist der Eintrag gleichen Index in
/// [`TRACK_COLORS`].
const TRACKS: [TrackSpec; 8] = [
    TrackSpec {
        name: "Drums",
        kind: TrackKind::Audio,
        clips: &[(0, 32), (36, 63), (64, 80)],
    },
    TrackSpec {
        name: "Bass",
        kind: TrackKind::Audio,
        clips: &[(0, 36), (36, 64), (65, 80)],
    },
    TrackSpec {
        name: "Piano",
        kind: TrackKind::Midi,
        clips: &[(0, 36), (40, 64), (65, 80)],
    },
    TrackSpec {
        name: "Guitar L",
        kind: TrackKind::Audio,
        clips: &[(0, 16), (20, 41), (50, 80)],
    },
    TrackSpec {
        name: "Guitar R",
        kind: TrackKind::Audio,
        clips: &[(0, 16), (20, 41), (50, 80)],
    },
    TrackSpec {
        name: "Lead Vocal",
        kind: TrackKind::Audio,
        clips: &[(8, 48), (56, 80)],
    },
    TrackSpec {
        name: "Harmony",
        kind: TrackKind::Audio,
        clips: &[(22, 44), (55, 80)],
    },
    TrackSpec {
        name: "Strings",
        kind: TrackKind::Midi,
        clips: &[(32, 80)],
    },
];

/// Die Spurfarben des Entwurfs, gemessen (ADR 0012), in der Reihenfolge von [`TRACKS`]. Das Demo
/// nimmt sie aus dieser Liste und nicht aus `Theme::track_palette`, damit der Sichtvergleich mit
/// dem Bild stimmt, auch wenn die Palette für neue Spuren andere Farben bekommt.
const TRACK_COLORS: [u32; 8] = [
    0x549893, 0x5e8bc1, 0x9381c6, 0xcea159, 0xcd9f5b, 0xd57767, 0x917cc4, 0x569d98,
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

/// Ein Projekt, das die Oberfläche **lädt** (Demo, Neu, später eine Datei): die Aufnahme Modi der
/// Automation Lanes (Touch, Latch, Write) werden zu `Read`, damit ein Projekt nie schreibend
/// startet (ADR 0040, Normalisierung beim Laden). `Off` bleibt. Jeder Weg, der ein ganzes Projekt
/// in die Oberfläche bringt, geht hierdurch.
#[must_use]
pub fn loaded(mut project: Project) -> Project {
    project.normalise_lane_modes();
    project
}

/// Das Demo Projekt der Song Seite: 124 bpm in 4/4, acht Spuren mit Clips, fünf Sektionen.
///
/// Die Effekte im Entwurf (Inserts, Sends, Bus Spuren) zeigen nur, wie eine Spurliste mit
/// mehreren Effekten aussieht. Das Demo startet bewusst ohne Effekte: alle Plätze sind frei,
/// es gibt keine Sends und keine Bus Spuren.
pub fn demo_project() -> Project {
    let theme = Theme::dark();
    let mut project = Project::new("Night Passage");
    project.tempo_map = TempoMap::new(124.0, TimeSig::COMMON);

    let mut asset = 0;
    for (spec, hex) in TRACKS.iter().zip(TRACK_COLORS) {
        let id = project.next_track_id();
        let mut track = Track::new(id, spec.name, hex_rgb(hex), spec.kind);
        track.rec_arm = spec.name == "Lead Vocal";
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
                        warp: None,
                        asset: AssetId(asset),
                        gain_db: 0.0,
                        fades: rustdaw_model::Fades::NONE,
                    }
                }
            };
            track.clips.push(Clip {
                comp_of: None,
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
    project
}

/// Das leere Projekt, mit dem die Song Seite startet: "Neues Projekt", 120 bpm in 4/4, ohne
/// Spuren, Clips und Abschnitte.
pub fn empty_project() -> Project {
    let mut project = Project::new("Neues Projekt");
    project.tempo_map = TempoMap::new(120.0, TimeSig::COMMON);
    project
}

/// Ein Wert der Form `0xRRGGBB` als Farbe des Modells.
fn hex_rgb(hex: u32) -> Rgb {
    let c = Color::hex(hex);
    rgb(c)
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
    use rustdaw_model::{ClipContent, PPQ, Rgb, Send, Slot, Tick, TimeSig, Track, TrackKind};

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
    fn loading_turns_recording_modes_into_read_and_keeps_off() {
        use rustdaw_model::{AutoLane, AutoMode, AutoTarget, LaneId, TrackId};
        let mut p = empty_project();
        let mut track = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        for (i, mode) in [
            AutoMode::Touch,
            AutoMode::Latch,
            AutoMode::Write,
            AutoMode::Off,
            AutoMode::Read,
        ]
        .into_iter()
        .enumerate()
        {
            let mut lane = AutoLane::new(LaneId(i as u32), AutoTarget::TrackVolume(TrackId(1)));
            lane.mode = mode;
            track.lanes.push(lane);
        }
        p.tracks.push(track);
        let mut master = AutoLane::new(LaneId(9), AutoTarget::MasterVolume);
        master.mode = AutoMode::Write;
        p.master_lanes.push(master);
        let p = loaded(p);
        let modes: Vec<AutoMode> = p.tracks[0].lanes.iter().map(|l| l.mode).collect();
        assert_eq!(
            modes,
            [
                AutoMode::Read,
                AutoMode::Read,
                AutoMode::Read,
                AutoMode::Off,
                AutoMode::Read
            ]
        );
        assert_eq!(p.master_lanes[0].mode, AutoMode::Read);
    }

    #[test]
    fn project_has_name_tempo_and_time_signature() {
        let p = demo_project();
        assert_eq!(p.name, "Night Passage");
        assert_eq!(p.tempo_map.tempo_at(Tick::ZERO), 124.0);
        assert_eq!(p.tempo_map.time_sig_at_bar(1), TimeSig::COMMON);
        assert_eq!(p.loop_range, None);
    }

    #[test]
    fn empty_project_has_name_tempo_and_time_signature_but_no_content() {
        let p = empty_project();
        assert_eq!(p.name, "Neues Projekt");
        assert_eq!(p.tempo_map.tempo_at(Tick::ZERO), 120.0);
        assert_eq!(p.tempo_map.time_sig_at_bar(1), TimeSig::COMMON);
        assert!(p.tracks.is_empty());
        assert!(p.sections.is_empty());
        assert_eq!(p.loop_range, None);
    }

    #[test]
    fn empty_project_hands_out_ids_from_zero() {
        let mut p = empty_project();
        assert_eq!(p.next_track_id().0, 0);
        assert_eq!(p.next_clip_id().0, 0);
        assert_eq!(p.next_section_id().0, 0);
    }

    #[test]
    fn eight_visible_tracks_in_the_order_of_the_design() {
        let p = demo_project();
        let names: Vec<&str> = list_tracks(&p).map(|t| t.name.as_str()).collect();
        assert_eq!(names, NAMES);
    }

    #[test]
    fn demo_has_no_bus_tracks() {
        let p = demo_project();
        assert_eq!(p.tracks.len(), 8);
        assert!(p.tracks.iter().all(|t| t.kind != TrackKind::Bus));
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
    fn demo_track_colors_are_the_measured_design_colors() {
        // Quadratfarben des Entwurfs (ADR 0012), damit der Sichtvergleich mit dem Bild stimmt,
        // egal wie die Palette für neue Spuren aussieht.
        let measured = [
            0x549893, 0x5e8bc1, 0x9381c6, 0xcea159, 0xcd9f5b, 0xd57767, 0x917cc4, 0x569d98,
        ];
        let p = demo_project();
        for (name, hex) in NAMES.iter().zip(measured) {
            let (r, g, b) = ((hex >> 16) as u8, (hex >> 8) as u8, hex as u8);
            assert_eq!(track(&p, name).color, Rgb(r, g, b), "{name}");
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

    #[test]
    fn demo_starts_without_effects() {
        let p = demo_project();
        for t in &p.tracks {
            assert!(t.inserts.iter().all(|s| *s == Slot::Empty), "{}", t.name);
            assert!(t.sends.iter().all(|s| *s == Send::default()), "{}", t.name);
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
