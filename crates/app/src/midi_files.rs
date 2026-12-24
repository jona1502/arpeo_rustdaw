//! MIDI Dateien für die Oberfläche (ADR 0069): übersetzt zwischen dem Projekt und
//! [`rustdaw_io::MidiFile`]. Das Format selbst liest und schreibt `io`.

use std::path::Path;

use rustdaw_io::{MidiFile, MidiNote, MidiTempo, MidiTimeSig, MidiTrack, read_midi, write_midi};
use rustdaw_model::{
    ClipContent, Note, PPQ, Project, TempoMap, Tick, TimeSig, TimeSigChange, Track, TrackKind,
};
use rustdaw_ui::song::midi_files::{MidiDropped, MidiFiles, MidiPart, MidiSong, MidiWritten};

use crate::tempo_ramp::tempo_changes;

/// Mikrosekunden pro Minute.
const MINUTE: f64 = 60_000_000.0;

/// Liest und schreibt MIDI Dateien für die Oberfläche.
#[derive(Clone, Copy, Debug, Default)]
pub struct StandardMidi;

impl MidiFiles for StandardMidi {
    fn read(&self, path: &Path) -> Result<MidiSong, String> {
        let file = read_midi(path, PPQ).map_err(|e| e.to_string())?;
        let stem = path
            .file_stem()
            .map_or_else(|| "MIDI".into(), |s| s.to_string_lossy());
        Ok(song_from(file, &stem))
    }

    fn write(&self, path: &Path, project: &Project) -> Result<MidiWritten, String> {
        let file = file_from(project);
        let notes = file.tracks.iter().map(|t| t.notes.len()).sum();
        if notes == 0 {
            return Err("keine Instrumentenspur mit Noten".to_owned());
        }
        write_midi(path, &file, PPQ).map_err(|e| e.to_string())?;
        Ok(MidiWritten {
            tracks: file.tracks.len(),
            notes,
        })
    }
}

/// Die Spuren mit Noten, Tempo und Taktart einer Datei namens `stem`.
fn song_from(file: MidiFile, stem: &str) -> MidiSong {
    let tracks: Vec<MidiTrack> = file
        .tracks
        .into_iter()
        .filter(|t| !t.notes.is_empty())
        .collect();
    let names = part_names(&tracks, stem);
    let parts = tracks.into_iter().zip(names).map(|(track, name)| MidiPart {
        name,
        notes: track.notes.into_iter().map(note_from).collect(),
    });
    let skipped = file.skipped;
    MidiSong {
        parts: parts.collect(),
        tempos: file
            .tempos
            .iter()
            .map(|t| (Tick(t.tick), MINUTE / f64::from(t.micros_per_quarter)))
            .collect(),
        time_sigs: file
            .time_sigs
            .iter()
            .filter_map(|s| Some((Tick(s.tick), TimeSig::new(s.num, s.den).ok()?)))
            .collect(),
        dropped: MidiDropped {
            controllers: skipped.controllers,
            pitch_bends: skipped.pitch_bends,
            pressure: skipped.pressure,
            programs: skipped.programs,
            sysex: skipped.sysex,
            other: skipped.other,
            time_sigs: 0,
        },
    }
}

fn note_from(note: MidiNote) -> Note {
    Note {
        start: Tick(note.start),
        length: Tick(note.length),
        pitch: note.pitch,
        velocity: note.velocity,
    }
}

/// Die Namen der Spuren. Ohne eigenen Namen heißt eine wie die Datei, bei mehreren dazu ihr Kanal
/// oder, wenn zwei denselben haben, ihre Nummer.
fn part_names(tracks: &[MidiTrack], stem: &str) -> Vec<String> {
    let same_channel = |channel| tracks.iter().filter(|t| t.channel == channel).count();
    let name = |(index, track): (usize, &MidiTrack)| match (&track.name, track.channel) {
        (Some(name), _) => name.clone(),
        (None, _) if tracks.len() == 1 => stem.to_owned(),
        (None, Some(channel)) if same_channel(Some(channel)) == 1 => {
            format!("{stem} Kanal {}", channel + 1)
        }
        (None, _) => format!("{stem} {}", index + 1),
    };
    tracks.iter().enumerate().map(name).collect()
}

/// Die Instrumentenspuren des Projekts mit Tempo und Taktart. Rampen im Tempo werden wie für die
/// Engine zu kleinen Stufen, das Format kennt nur Sprünge.
fn file_from(project: &Project) -> MidiFile {
    let map = &project.tempo_map;
    let mut tempos: Vec<MidiTempo> = tempo_changes(map, PPQ)
        .into_iter()
        .map(|(tick, bpm)| MidiTempo {
            tick,
            micros_per_quarter: (MINUTE / bpm).round() as u32,
        })
        .collect();
    tempos.dedup_by_key(|t| t.micros_per_quarter);
    MidiFile {
        name: Some(project.name.clone()),
        tracks: project
            .tracks
            .iter()
            .filter(|t| t.kind == TrackKind::Midi)
            .map(track_from)
            .collect(),
        tempos,
        time_sigs: time_sigs(map),
        ..MidiFile::default()
    }
}

/// Die Taktarten mit ihrem Beginn in Ticks. Ein Durchlauf: `bar_start_tick` je Wechsel liefe die
/// Karte jedes Mal von vorn ab.
fn time_sigs(map: &TempoMap) -> Vec<MidiTimeSig> {
    let mut tick = 0_u64;
    let mut last: Option<TimeSigChange> = None;
    map.time_sigs()
        .iter()
        .map(|c| {
            if let Some(last) = last.replace(*c) {
                let bars = u64::from(c.bar.saturating_sub(last.bar));
                tick = tick.saturating_add(bars.saturating_mul(last.sig.ticks_per_bar()));
            }
            MidiTimeSig {
                tick,
                num: c.sig.num(),
                den: c.sig.den(),
            }
        })
        .collect()
}

/// Alle Noten der Spur auf der Zeitleiste, wie die Engine sie spielt: am Ende ihres Clips
/// abgeschnitten.
fn track_from(track: &Track) -> MidiTrack {
    let mut notes = Vec::new();
    for clip in &track.clips {
        let ClipContent::Midi { notes: content } = &clip.content else {
            continue;
        };
        for note in content {
            let end = note.start.saturating_add(note.length).min(clip.length);
            if end > note.start {
                notes.push(MidiNote {
                    start: clip.start.saturating_add(note.start).0,
                    pitch: note.pitch,
                    length: end.saturating_sub(note.start).0,
                    velocity: note.velocity,
                });
            }
        }
    }
    notes.sort_unstable();
    MidiTrack {
        name: Some(track.name.clone()),
        channel: None,
        notes,
    }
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
    fn many_time_signatures_are_written_in_one_pass() {
        let sigs = [TimeSig::new(3, 4).unwrap(), TimeSig::COMMON];
        let mut p = empty_project();
        let mut want = Vec::new();
        let mut tick = 0;
        for i in 0..100_000_u32 {
            // Abstände von einem und zwei Takten.
            let (bar, sig) = (1 + i + i / 2, sigs[i as usize % 2]);
            p.tempo_map.set_time_sig(bar, sig);
            want.push(tick);
            tick += u64::from(1 + i % 2) * sig.ticks_per_bar();
        }
        let start = std::time::Instant::now();
        let got: Vec<u64> = file_from(&p).time_sigs.iter().map(|s| s.tick).collect();
        assert!(got == want, "falsche Zeiten");
        // Quadratisch dauert das in diesem Bau weit über eine halbe Minute.
        assert!(start.elapsed().as_secs() < 5, "{:?}", start.elapsed());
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
