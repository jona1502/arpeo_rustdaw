//! MIDI Dateien für die Oberfläche (ADR 0069): übersetzt zwischen dem Projekt und
//! [`rustdaw_io::MidiFile`]. Das Format selbst liest und schreibt `io`.

use std::path::Path;

use rustdaw_io::{MidiFile, MidiTrack};
use rustdaw_model::Project;
use rustdaw_ui::song::midi_files::{MidiFiles, MidiSong, MidiWritten};

/// Liest und schreibt MIDI Dateien für die Oberfläche.
#[derive(Clone, Copy, Debug, Default)]
pub struct StandardMidi;

impl MidiFiles for StandardMidi {
    fn read(&self, _: &Path) -> Result<MidiSong, String> {
        Err("noch nicht umgesetzt".to_owned())
    }

    fn write(&self, path: &Path, project: &Project) -> Result<MidiWritten, String> {
        let _ = (path, file_from(project), part_names(&[], ""));
        Ok(MidiWritten {
            tracks: 0,
            notes: 0,
        })
    }
}

/// Die Namen der Spuren.
fn part_names(_: &[MidiTrack], _: &str) -> Vec<String> {
    Vec::new()
}

/// Die Instrumentenspuren des Projekts mit Tempo und Taktart.
fn file_from(_: &Project) -> MidiFile {
    MidiFile::default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{
        Clip, ClipContent, Note, PPQ, Rgb, TempoCurve, TempoMap, Tick, TimeSig, Track, TrackKind,
    };
    use rustdaw_ui::history::Edit;
    use rustdaw_ui::song::demo::empty_project;
    use rustdaw_ui::song::import::DropTarget;
    use rustdaw_ui::song::midi_files::{plan_midi_import, read_midi_files};
    use rustdaw_ui::theme::Theme;

    const BAR: u64 = 4 * PPQ;

    fn note(start: u64, length: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity: 100,
        }
    }

    fn track(p: &mut Project, name: &str, kind: TrackKind, clips: &[(u64, u64, &[Note])]) {
        let id = p.next_track_id();
        let mut track = Track::new(id, name, Rgb(1, 2, 3), kind);
        for &(start, length, notes) in clips {
            track.clips.push(Clip {
                id: p.next_clip_id(),
                start: Tick(start),
                length: Tick(length),
                offset: Tick(0),
                name: name.into(),
                color: None,
                content: ClipContent::Midi {
                    notes: notes.to_vec(),
                },
                comp_of: None,
            });
        }
        p.tracks.push(track);
    }

    fn project() -> Project {
        let mut p = empty_project();
        p.tempo_map = TempoMap::new(120.0, TimeSig::new(3, 4).unwrap());
        p.tempo_map.set_tempo(Tick(BAR), 90.0);
        p.tempo_map.set_time_sig(3, TimeSig::COMMON);
        let bass = [note(0, 480, 40), note(480, 5_000, 43), note(BAR, 10, 50)];
        track(
            &mut p,
            "Bass",
            TrackKind::Midi,
            &[(BAR, BAR, &bass), (0, 960, &[note(0, 960, 38)])],
        );
        track(&mut p, "Vocals", TrackKind::Audio, &[]);
        track(&mut p, "Leer", TrackKind::Midi, &[]);
        p
    }

    /// Eine Datei unter eigenem Namen, wird beim Drop gelöscht.
    struct TempFile(std::path::PathBuf);

    impl TempFile {
        fn new(name: &str) -> Self {
            let name = format!("arpeo-{}-{name}.mid", std::process::id());
            Self(std::env::temp_dir().join(name))
        }
    }

    impl Drop for TempFile {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    #[test]
    fn notes_are_placed_in_the_song_and_cut_at_the_end_of_their_clip() {
        let file = file_from(&project());
        let names: Vec<_> = file.tracks.iter().flat_map(|t| &t.name).collect();
        assert_eq!(names, ["Bass", "Leer"]);
        let notes: Vec<_> = file.tracks[0]
            .notes
            .iter()
            .map(|n| (n.start, n.length, n.pitch))
            .collect();
        assert_eq!(
            notes,
            [(0, 960, 38), (BAR, 480, 40), (BAR + 480, BAR - 480, 43)]
        );
    }

    #[test]
    fn an_exported_song_comes_back_with_notes_tempo_and_bars() {
        let out = TempFile::new("rundlauf");
        let song = project();
        let written = StandardMidi.write(&out.0, &song).unwrap();
        assert_eq!((written.tracks, written.notes), (2, 3));

        let mut back = empty_project();
        let read = read_midi_files(&StandardMidi, vec![out.0.clone()]);
        let target = DropTarget::new_track(Tick::ZERO);
        let plan = plan_midi_import(&mut back, &Theme::dark(), read, target);
        plan.edit.expect("Edit").apply_project(&mut back);
        assert!(!plan.message.contains("weggelassen"), "{}", plan.message);
        // Die leere Spur und die Audio Spur kommen nicht zurück.
        assert_eq!(back.tracks.len(), 1);
        assert_eq!(back.tracks[0].name, "Bass");
        assert_eq!(back.tempo_map.time_sigs(), song.tempo_map.time_sigs());
        for tick in [0, BAR, 20 * BAR] {
            let (a, b) = (&song.tempo_map, &back.tempo_map);
            assert!((a.tempo_at(Tick(tick)) - b.tempo_at(Tick(tick))).abs() < 1e-3);
        }
        assert_eq!(file_from(&back).tracks[0], file_from(&song).tracks[0]);
    }

    #[test]
    fn a_tempo_ramp_keeps_its_duration() {
        let mut p = empty_project();
        p.tempo_map.set_tempo(Tick(8 * BAR), 180.0);
        p.tempo_map.set_curve(Tick::ZERO, TempoCurve::Linear);
        let mut steps = TempoMap::default();
        for t in file_from(&p).tempos {
            steps.set_tempo(Tick(t.tick), 60_000_000.0 / f64::from(t.micros_per_quarter));
        }
        let end = Tick(8 * BAR);
        assert!((steps.tick_to_seconds(end) - p.tempo_map.tick_to_seconds(end)).abs() < 1e-3);
    }

    #[test]
    fn a_song_without_notes_is_not_written() {
        let out = TempFile::new("leer");
        assert!(StandardMidi.write(&out.0, &empty_project()).is_err());
        assert!(!out.0.exists());
    }

    #[test]
    fn tracks_without_a_name_are_told_apart() {
        let track = |name: Option<&str>, channel| MidiTrack {
            name: name.map(Into::into),
            channel,
            notes: Vec::new(),
        };
        let names = |tracks: &[MidiTrack]| part_names(tracks, "lied");
        assert_eq!(names(&[track(None, Some(3))]), ["lied"]);
        assert_eq!(
            names(&[
                track(Some("Bass"), Some(0)),
                track(None, Some(9)),
                track(None, Some(1)),
                track(None, Some(1)),
                track(None, None),
            ]),
            ["Bass", "lied Kanal 10", "lied 3", "lied 4", "lied 5"]
        );
    }

    #[test]
    fn errors_name_the_reason() {
        let bad = TempFile::new("kaputt");
        std::fs::write(&bad.0, b"RIFF").unwrap();
        assert_eq!(StandardMidi.read(&bad.0), Err("keine MIDI Datei".into()));
    }
}
