//! Demo Projekt "Night Passage", so wie der Entwurf `docs/design/songidee1.png` es zeigt.
//!
//! Die Zahlen (Clip Grenzen, Akkord Positionen) sind im Bild gemessen und auf Viertelnoten
//! gerundet. Die Zeitleiste zeichnet Clips, Sektionen und Akkorde erst mit einer späteren
//! Aufgabe, die Daten sind aber vollständig.

use rustdaw_model::Project;

/// Das Demo Projekt der Song Seite: 124 bpm in 4/4, acht Spuren, vier Bus Spuren als
/// Send Ziele, fünf Sektionen und 16 Akkorde.
pub fn demo_project() -> Project {
    Project::new("")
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
    #[ignore = "implemented in next commit"]
    fn project_has_name_tempo_and_time_signature() {
        let p = demo_project();
        assert_eq!(p.name, "Night Passage");
        assert_eq!(p.tempo_map.tempo_at(Tick::ZERO), 124.0);
        assert_eq!(p.tempo_map.time_sig_at_bar(1), TimeSig::COMMON);
        assert_eq!(p.loop_range, None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn eight_visible_tracks_in_the_order_of_the_design() {
        let p = demo_project();
        let names: Vec<&str> = list_tracks(&p).map(|t| t.name.as_str()).collect();
        assert_eq!(names, NAMES);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn track_ids_are_unique() {
        let p = demo_project();
        let mut ids: Vec<u32> = p.tracks.iter().map(|t| t.id.0).collect();
        ids.sort_unstable();
        ids.dedup();
        assert_eq!(ids.len(), p.tracks.len());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn track_colors_come_from_the_theme_palette_in_order() {
        let p = demo_project();
        let palette = Theme::dark().track_palette;
        for (name, c) in NAMES.iter().zip(palette) {
            assert_eq!(track(&p, name).color, Rgb(c.r, c.g, c.b), "{name}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn only_lead_vocal_is_armed_and_nothing_is_muted_or_solo() {
        let p = demo_project();
        for t in &p.tracks {
            assert_eq!(t.rec_arm, t.name == "Lead Vocal", "{}", t.name);
            assert!(!t.mute && !t.solo, "{}", t.name);
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
