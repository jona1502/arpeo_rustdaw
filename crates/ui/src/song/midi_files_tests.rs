use super::*;
use crate::history::History;
use crate::song::demo::{demo_project, empty_project};
use rustdaw_model::{ClipContent, PPQ, Rgb, TempoMap, Track, TrackId, TrackKind};
use rustdaw_protocol::Command;

const BAR: u64 = 4 * PPQ;

fn note(start: u64, length: u64) -> Note {
    Note {
        start: Tick(start),
        length: Tick(length),
        pitch: 60,
        velocity: 100,
    }
}

fn part(name: &str, notes: &[(u64, u64)]) -> MidiPart {
    MidiPart {
        name: name.into(),
        notes: notes.iter().map(|&(s, l)| note(s, l)).collect(),
    }
}

/// Zwei Spuren mit 96 BPM in 3/4.
fn song() -> MidiSong {
    MidiSong {
        parts: vec![part("Bass", &[(0, 960)]), part("Lead", &[(960, BAR)])],
        tempos: vec![(Tick(0), 96.0)],
        time_sigs: vec![(Tick(0), TimeSig::new(3, 4).unwrap())],
        dropped: MidiDropped::default(),
    }
}

fn read(name: &str, result: Result<MidiSong, String>) -> ReadMidi {
    ReadMidi {
        path: PathBuf::from("/x").join(name),
        result,
    }
}

fn track(p: &mut Project, name: &str, kind: TrackKind) -> TrackId {
    let id = p.next_track_id();
    p.tracks.push(Track::new(id, name, Rgb(1, 2, 3), kind));
    id
}

fn on(track: TrackId, tick: u64) -> DropTarget {
    DropTarget {
        track: Some(track),
        ..DropTarget::new_track(Tick(tick))
    }
}

fn plan(p: &mut Project, files: Vec<ReadMidi>, target: DropTarget) -> MidiImportPlan {
    plan_midi_import(p, &Theme::dark(), files, target)
}

/// Plant und wendet an.
fn import(p: &mut Project, song: MidiSong, target: DropTarget) -> String {
    let plan = plan(p, vec![read("lied.mid", Ok(song))], target);
    plan.edit.expect("Edit").apply_project(p);
    plan.message
}

fn names(p: &Project) -> Vec<&str> {
    p.tracks.iter().map(|t| t.name.as_str()).collect()
}

#[test]
fn an_empty_project_gets_a_track_per_part_and_the_tempo_of_the_file() {
    let mut p = empty_project();
    let message = import(&mut p, song(), DropTarget::new_track(Tick::ZERO));
    assert_eq!(names(&p), ["Bass", "Lead"]);
    assert!(p.tracks.iter().all(|t| t.kind == TrackKind::Midi));
    assert_ne!(p.tracks[0].color, p.tracks[1].color);
    // Drei Viertel je Takt: 960 Ticks füllen einen, 4800 zwei Takte.
    let clip = |i: usize| &p.tracks[i].clips[0];
    assert_eq!((clip(0).start, clip(0).length), (Tick(0), Tick(3 * PPQ)));
    assert_eq!(clip(1).length, Tick(6 * PPQ));
    assert_eq!(
        clip(1).content,
        ClipContent::Midi {
            notes: vec![note(960, BAR)]
        }
    );
    assert_eq!(
        p.tempo_map,
        TempoMap::new(96.0, TimeSig::new(3, 4).unwrap())
    );
    assert_eq!(
        message,
        "2 Instrumentenspuren angelegt: Bass, Lead, Tempo 96 BPM und 3/4 übernommen"
    );
}

#[test]
fn an_instrument_track_takes_the_first_part_and_new_tracks_follow_below() {
    let mut p = empty_project();
    let keys = track(&mut p, "Keys", TrackKind::Midi);
    track(&mut p, "Vocals", TrackKind::Audio);
    let message = import(&mut p, song(), on(keys, BAR));
    // Takt 2 im 3/4 der Datei.
    assert_eq!(names(&p), ["Keys", "Lead", "Vocals"]);
    assert_eq!(p.tracks[0].clips[0].start, Tick(3 * PPQ));
    assert_eq!(p.tracks[0].clips[0].name, "Bass");
    assert_eq!(p.tracks[1].clips[0].start, Tick(3 * PPQ));
    assert!(message.starts_with("MIDI Clip auf Keys angelegt, 1 Instrumentenspur"));
}

#[test]
fn other_tracks_stay_untouched() {
    let mut p = empty_project();
    let vocals = track(&mut p, "Vocals", TrackKind::Audio);
    let hall = track(&mut p, "Hall", TrackKind::Bus);
    // Auch mit Alt nimmt eine Audio Spur keine Noten.
    import(&mut p, song(), on(vocals, 0).with_keep_track(true));
    assert_eq!(names(&p), ["Vocals", "Bass", "Lead", "Hall"]);
    import(&mut p, song(), on(hall, 0));
    assert_eq!(names(&p).last(), Some(&"Hall"));
    assert_eq!(p.tracks.len(), 6);
}

#[test]
fn a_project_with_content_keeps_its_tempo_and_the_message_says_so() {
    let mut p = demo_project();
    let before = p.tempo_map.clone();
    let message = import(&mut p, song(), DropTarget::new_track(Tick::ZERO));
    assert_eq!(p.tempo_map, before);
    assert!(
        message.contains("Datei hat 96 BPM und 3/4, das Projekt behält sein Tempo"),
        "{message}"
    );
    // Gleiches Tempo braucht keinen Hinweis.
    let same = MidiSong {
        tempos: vec![(Tick(0), before.tempo_at(Tick::ZERO))],
        time_sigs: vec![(Tick(0), before.time_sig_at_bar(1))],
        ..song()
    };
    let message = import(&mut p, same, DropTarget::new_track(Tick::ZERO));
    assert!(!message.contains("BPM"), "{message}");
}

#[test]
fn later_tempos_and_bars_move_with_the_clips() {
    let three = TimeSig::new(3, 4).unwrap();
    let file = MidiSong {
        tempos: vec![(Tick(BAR), 90.0)],
        time_sigs: vec![
            (Tick(2 * BAR), three),
            (Tick(2 * BAR + 1), TimeSig::COMMON),
            (Tick(2 * BAR + 6 * PPQ), TimeSig::COMMON),
        ],
        ..song()
    };
    let mut p = empty_project();
    // Vor dem ersten Wechsel gelten 120 BPM und 4/4, nicht das Tempo des Projekts. Takt 2 beginnt
    // damit später als im Raster der Ablage.
    p.tempo_map = TempoMap::new(77.0, three);
    let message = import(&mut p, file, DropTarget::new_track(Tick(3 * PPQ)));
    assert_eq!(p.tracks[0].clips[0].start, Tick(BAR));
    let map = &p.tempo_map;
    assert_eq!(map.tempo_at(Tick(2 * BAR - 1)), 120.0);
    assert_eq!(map.tempo_at(Tick(2 * BAR)), 90.0);
    let bars: Vec<_> = map.time_sigs().iter().map(|c| (c.bar, c.sig)).collect();
    assert_eq!(
        bars,
        [(1, TimeSig::COMMON), (4, three), (6, TimeSig::COMMON)]
    );
    assert!(
        message.contains("1 Taktwechsel mitten im Takt"),
        "{message}"
    );
}

#[test]
fn a_drop_stays_on_its_bar_when_the_file_brings_other_bars() {
    let three = TimeSig::new(3, 4).unwrap();
    let place = |project: TimeSig, file: TimeSig, tick: u64| {
        let mut p = empty_project();
        p.tempo_map = TempoMap::new(120.0, project);
        let turn = 4 * file.ticks_per_bar();
        let song = MidiSong {
            time_sigs: vec![(Tick(0), file), (Tick(turn), project)],
            ..song()
        };
        let message = import(&mut p, song, DropTarget::new_track(Tick(tick)));
        let at = p.tempo_map.tick_to_barbeat(p.tracks[0].clips[0].start);
        assert_eq!(message.contains("mitten im Takt"), at.beat != 1);
        let last = p.tempo_map.time_sigs().last().map(|c| (c.bar, c.sig));
        (at.bar, at.beat, last)
    };
    let common = TimeSig::COMMON;
    assert_eq!(place(common, three, BAR), (2, 1, Some((6, common))));
    assert_eq!(place(three, common, 3 * PPQ), (2, 1, Some((6, three))));
    // Mitten im Takt bleibt die Zählzeit, solange der neue Takt sie hat.
    let (bar, beat, _) = place(common, three, BAR + PPQ);
    assert_eq!((bar, beat), (2, 2));
    let (bar, beat, _) = place(common, three, BAR + 3 * PPQ);
    assert_eq!((bar, beat), (2, 1));
}

#[test]
fn the_import_is_one_undo_step_with_the_tempo() {
    let mut p = empty_project();
    let blank = p.clone();
    let edit = plan(
        &mut p,
        vec![read("lied.mid", Ok(song()))],
        DropTarget::new_track(Tick::ZERO),
    )
    .edit
    .unwrap();
    edit.apply_project(&mut p);
    let after = p.clone();
    let mut history = History::new();
    history.push(edit);
    assert_eq!(history.undo_len(), 1);
    assert_eq!(
        history.undo_label().as_deref(),
        Some("MIDI lied importieren")
    );
    let commands = history.undo_in(&mut p).unwrap();
    assert!(commands.contains(&Command::SetTempo { bpm: 120.0 }));
    assert_eq!((&p.tracks, &p.tempo_map), (&blank.tracks, &blank.tempo_map));
    let commands = history.redo_in(&mut p).unwrap();
    assert!(commands.contains(&Command::SetTempo { bpm: 96.0 }));
    assert_eq!(p, after);
}

#[test]
fn unreadable_and_silent_files_are_named_and_the_rest_is_imported() {
    let mut p = empty_project();
    let files = vec![
        read("a.mid", Err("keine MIDI Datei".into())),
        read("b.mid", Ok(MidiSong::default())),
        read("c.mid", Ok(song())),
    ];
    let got = plan(&mut p, files, DropTarget::new_track(Tick::ZERO));
    assert!(
        got.message
            .starts_with("a.mid: keine MIDI Datei, b.mid: keine Noten, 2 Instrumentenspuren"),
        "{}",
        got.message
    );
    let edit = got.edit.unwrap();
    assert_eq!(edit.name, "c");
    assert!(edit.tempo.is_some(), "Tempo der ersten Datei mit Noten");
    let none = plan(
        &mut p,
        vec![read("a.mid", Err("x".into()))],
        DropTarget::new_track(Tick::ZERO),
    );
    assert_eq!((none.edit, none.message.as_str()), (None, "a.mid: x"));
}

#[test]
fn what_the_project_cannot_hold_is_counted() {
    let mut p = empty_project();
    let file = |controllers| {
        let dropped = MidiDropped {
            controllers,
            pitch_bends: 3,
            ..MidiDropped::default()
        };
        read("x.mid", Ok(MidiSong { dropped, ..song() }))
    };
    let got = plan(
        &mut p,
        vec![file(12), file(1)],
        DropTarget::new_track(Tick::ZERO),
    );
    assert!(
        got.message
            .ends_with("weggelassen: 13 Controller, 6 Pitchbend"),
        "{}",
        got.message
    );
    assert!(
        got.message
            .starts_with("4 Instrumentenspuren angelegt: Bass, Lead, Bass und 1 weitere"),
        "{}",
        got.message
    );
}

#[test]
fn only_content_that_hangs_on_the_tempo_makes_a_project_not_blank() {
    let mut p = empty_project();
    assert!(is_blank(&p));
    p.tempo_map = TempoMap::new(140.0, TimeSig::COMMON);
    track(&mut p, "Leer", TrackKind::Audio);
    assert!(is_blank(&p));
    p.tempo_map.set_tempo(Tick(BAR), 90.0);
    assert!(!is_blank(&p));
    assert!(!is_blank(&demo_project()));
}

#[test]
fn the_export_path_gets_an_extension_once() {
    let path = |s: &str| export_path(PathBuf::from(s));
    assert_eq!(path("/a/x.mid"), ("/a/x.mid".into(), false));
    assert_eq!(path("/a/x.MIDI"), ("/a/x.MIDI".into(), false));
    assert_eq!(path("/a/x v1.2"), ("/a/x v1.2.mid".into(), true));
}
