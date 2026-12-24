use super::*;
use crate::write::Rng;

const PPQ: u64 = 960;

/// Kopf mit Format, Spurzahl und Auflösung.
fn head(format: u16, tracks: u16, division: u16) -> Vec<u8> {
    let mut out = b"MThd\0\0\0\x06".to_vec();
    for value in [format, tracks, division] {
        out.extend(value.to_be_bytes());
    }
    out
}

fn chunk(kind: &[u8; 4], body: &[u8]) -> Vec<u8> {
    let mut out = kind.to_vec();
    out.extend((body.len() as u32).to_be_bytes());
    out.extend(body);
    out
}

/// Format 1 mit 96 Ticks pro Viertel und diesen Spuren.
fn file(tracks: &[&[u8]]) -> Vec<u8> {
    let mut out = head(1, tracks.len() as u16, 96);
    for body in tracks {
        out.extend(chunk(b"MTrk", body));
    }
    out
}

fn parse(bytes: &[u8]) -> MidiFile {
    parse_midi(bytes, PPQ).expect("lesbar")
}

fn note(start: u64, length: u64, pitch: u8, velocity: u8) -> MidiNote {
    MidiNote {
        start,
        pitch,
        length,
        velocity,
    }
}

fn track(name: &str, channel: u8, notes: Vec<MidiNote>) -> MidiTrack {
    MidiTrack {
        name: (!name.is_empty()).then(|| name.to_owned()),
        channel: Some(channel),
        notes,
    }
}

#[test]
fn running_status_and_a_silent_note_on_end_a_note() {
    // Ein Akkord mit laufendem Status, beendet durch Note On mit Velocity 0 und Note Off.
    let body = [
        0, 0x90, 60, 100, 0, 64, 90, 96, 60, 0, 0, 0x80, 64, 0, 0, 0xFF, 0x2F, 0,
    ];
    let got = parse(&file(&[&body]));
    assert_eq!(
        got.tracks,
        [track(
            "",
            0,
            vec![note(0, 960, 60, 100), note(0, 960, 64, 90)]
        )]
    );
    assert_eq!(got.skipped, MidiSkipped::default());
}

#[test]
fn ticks_are_converted_and_rounded() {
    let mut bytes = head(1, 1, 7);
    bytes.extend(chunk(b"MTrk", &[1, 0x90, 60, 1, 7, 60, 0]));
    // 1/7 Viertel sind 137,14 Ticks, 8/7 sind 1097,14.
    assert_eq!(parse(&bytes).tracks[0].notes, [note(137, 960, 60, 1)]);
    // Feiner als das Modell: die Note bleibt hörbar.
    let mut bytes = head(1, 1, 30_000);
    bytes.extend(chunk(b"MTrk", &[0, 0x90, 60, 1, 1, 60, 0]));
    assert_eq!(parse(&bytes).tracks[0].notes, [note(0, 1, 60, 1)]);
}

#[test]
fn tempo_time_signature_and_names_are_read() {
    let conductor = [
        0, 0xFF, 0x03, 4, b'L', b'i', b'e', b'd', 0, 0xFF, 0x51, 3, 0x07, 0xA1, 0x20, 0, 0xFF,
        0x58, 4, 6, 3, 24, 8, 96, 0xFF, 0x51, 3, 0x0F, 0x42, 0x40, 0, 0xFF, 0x2F, 0,
    ];
    // "Flöte" in Latin-1.
    let flute = [
        0, 0xFF, 0x03, 5, b'F', b'l', 0xF6, b't', b'e', 0, 0x93, 72, 80, 48, 72, 0,
    ];
    let got = parse(&file(&[&conductor, &flute]));
    assert_eq!(got.name.as_deref(), Some("Lied"));
    let tempo = |tick, micros_per_quarter| MidiTempo {
        tick,
        micros_per_quarter,
    };
    assert_eq!(got.tempos, [tempo(0, 500_000), tempo(960, 1_000_000)]);
    let sig = MidiTimeSig {
        tick: 0,
        num: 6,
        den: 8,
    };
    assert_eq!(got.time_sigs, [sig]);
    assert_eq!(got.tracks, [track("Flöte", 3, vec![note(0, 480, 72, 80)])]);
}

#[test]
fn a_latin_name_keeps_its_last_letter() {
    let named = |name: &[u8]| {
        let mut body = vec![0, 0xFF, 0x03, name.len() as u8];
        body.extend(name);
        body.extend([0, 0x90, 60, 100, 10, 60, 0, 0, 0xFF, 0x2F, 0]);
        parse(&file(&[&body])).tracks[0].name.clone()
    };
    for name in ["Café", "à", "Fö"] {
        let latin: Vec<u8> = name.chars().map(|c| c as u8).collect();
        assert_eq!(named(&latin).as_deref(), Some(name));
        assert_eq!(named(name.as_bytes()).as_deref(), Some(name));
    }
}

#[test]
fn the_last_of_two_tempos_at_one_tick_wins() {
    let body = [
        0, 0xFF, 0x51, 3, 1, 0, 0, 0, 0xFF, 0x51, 3, 2, 0, 0, 1, 0xFF, 0x51, 3, 3, 0, 0,
    ];
    let got: Vec<u32> = parse(&file(&[&body]))
        .tempos
        .iter()
        .map(|t| t.micros_per_quarter)
        .collect();
    assert_eq!(got, [0x02_0000, 0x03_0000]);
}

#[test]
fn format_zero_is_split_by_channel() {
    let mut bytes = head(0, 1, 96);
    bytes.extend(chunk(
        b"MTrk",
        &[
            0, 0xFF, 0x03, 1, b'x', 0, 0x99, 36, 100, 0, 0x90, 60, 90, 96, 60, 0, 0, 0x89, 36, 0,
        ],
    ));
    let got = parse(&bytes);
    assert_eq!(got.name.as_deref(), Some("x"));
    assert_eq!(
        got.tracks,
        [
            track("", 0, vec![note(0, 960, 60, 90)]),
            track("", 9, vec![note(0, 960, 36, 100)]),
        ]
    );
}

#[test]
fn a_track_with_several_channels_stays_one_track_in_format_one() {
    // Dieselbe Tonhöhe auf zwei Kanälen: jedes Aus gehört zu seinem Kanal.
    let body = [
        0, 0x90, 60, 1, 0, 0x91, 60, 2, 96, 0x81, 60, 0, 96, 0x80, 60, 0,
    ];
    let got = parse(&file(&[&body]));
    assert_eq!(got.tracks.len(), 1);
    assert_eq!(got.tracks[0].channel, None);
    assert_eq!(
        got.tracks[0].notes,
        [note(0, 960, 60, 2), note(0, 1_920, 60, 1)]
    );
}

#[test]
fn everything_else_is_skipped_and_counted() {
    let body = [
        0, 0xB0, 64, 127, 0, 64, 0, // zwei Controller
        0, 0xE0, 0, 64, // Pitchbend
        0, 0xC0, 5, // Programm
        0, 0xD0, 5, 0, 0xA0, 60, 5, // Aftertouch
        0, 0xF0, 3, 1, 2, 0xF7, 0, 0xF7, 1, 9, // SysEx
        0, 0xFF, 0x7F, 2, 1, 2, 0, 0xFF, 0x05, 1, b'a', // Hersteller, Liedtext
        0, 0xFF, 0x51, 3, 0, 0, 0, // Tempo 0
        0, 0xFF, 0x58, 4, 0, 2, 24, 8, // Taktart 0/4
        0, 0xF2, 0, 0, // Songposition
        0, 0x90, 60, 100, 96, 60, 0,
    ];
    let got = parse(&file(&[&body]));
    assert_eq!(
        got.skipped,
        MidiSkipped {
            controllers: 2,
            pitch_bends: 1,
            pressure: 2,
            programs: 1,
            sysex: 2,
            other: 5,
        }
    );
    assert_eq!(got.tracks[0].notes, [note(0, 960, 60, 100)]);
    assert!(got.tempos.is_empty() && got.time_sigs.is_empty());
}

#[test]
fn unknown_chunks_and_a_longer_header_are_skipped() {
    let mut bytes = b"MThd\0\0\0\x08\0\x01\0\x01\0\x60\0\0".to_vec();
    bytes.extend(chunk(b"XFIH", &[1, 2, 3]));
    bytes.extend(chunk(b"MTrk", &[0, 0x90, 60, 100, 96, 60, 0]));
    bytes.extend(b"Rest");
    assert_eq!(parse(&bytes).tracks.len(), 1);
}

#[test]
fn a_hanging_note_ends_with_the_track_and_a_lone_off_is_ignored() {
    let body = [0, 0x80, 50, 0, 0, 0x90, 60, 100, 96, 0xFF, 0x2F, 0];
    let got = parse(&file(&[&body]));
    assert_eq!(got.tracks[0].notes, [note(0, 960, 60, 100)]);
}

#[test]
fn overlapping_notes_of_one_pitch_end_in_order() {
    let body = [0, 0x90, 60, 1, 96, 60, 2, 96, 60, 0, 96, 60, 0];
    assert_eq!(
        parse(&file(&[&body])).tracks[0].notes,
        [note(0, 1_920, 60, 1), note(960, 1_920, 60, 2)]
    );
}

#[test]
fn smpte_and_other_formats_are_refused_with_a_message() {
    let error = |bytes: &[u8]| parse_midi(bytes, PPQ).unwrap_err().to_string();
    assert!(error(&head(1, 0, 0xE728)).contains("SMPTE"));
    assert!(error(&head(2, 0, 96)).contains("Format 2"));
    assert!(error(&head(7, 0, 96)).contains("Format 7"));
    assert!(error(&head(1, 0, 0)).contains("beschädigt"));
    assert_eq!(error(b"RIFF\0\0\0\0WAVE"), "keine MIDI Datei");
    assert_eq!(error(b""), "keine MIDI Datei");
}

#[test]
fn lengths_beyond_the_file_are_refused() {
    // Eine Spur, ein SysEx und ein Name geben mehr an, als da ist.
    let mut long_track = head(1, 1, 96);
    long_track.extend(b"MTrk\xFF\xFF\xFF\xFF\0");
    let sysex = file(&[&[0, 0xF0, 0xFF, 0xFF, 0xFF, 0x7F, 1]]);
    let name = file(&[&[0, 0xFF, 0x03, 9, b'x']]);
    let missing = head(1, 3, 96);
    for bytes in [
        long_track,
        sysex,
        name,
        missing,
        b"MThd\xFF\xFF\xFF\xFF".to_vec(),
    ] {
        assert!(
            matches!(parse_midi(&bytes, PPQ), Err(MidiError::Truncated)),
            "{bytes:?}"
        );
    }
}

#[test]
fn broken_events_are_refused() {
    for body in [
        &[0, 60, 100][..],
        &[0, 0x90, 60, 0x90],
        &[0xFF, 0xFF, 0xFF, 0xFF, 0x7F, 0x90, 60, 1],
    ] {
        assert!(
            matches!(parse_midi(&file(&[body]), PPQ), Err(MidiError::Broken(_))),
            "{body:?}"
        );
    }
}

#[test]
fn the_number_of_notes_tracks_and_changes_is_limited() {
    let notes = |n: usize| {
        let mut body = vec![0, 0x90, 60, 100];
        body.extend([0, 60, 100].repeat(n - 1));
        file(&[&body])
    };
    let full = parse(&notes(MAX_MIDI_NOTES));
    assert_eq!(full.tracks[0].notes.len(), MAX_MIDI_NOTES);
    assert!(matches!(
        parse_midi(&notes(MAX_MIDI_NOTES + 1), PPQ),
        Err(MidiError::TooManyNotes)
    ));
    let one: &[u8] = &[0, 0x90, 60, 100];
    assert!(parse_midi(&file(&[one; MAX_MIDI_TRACKS]), PPQ).is_ok());
    assert!(matches!(
        parse_midi(&file(&[one; MAX_MIDI_TRACKS + 1]), PPQ),
        Err(MidiError::TooManyTracks)
    ));
    let tempos = [0, 0xFF, 0x51, 3, 1, 0, 0].repeat(MAX_MIDI_CHANGES + 1);
    assert!(matches!(
        parse_midi(&file(&[&tempos]), PPQ),
        Err(MidiError::TooManyChanges)
    ));
}

#[test]
fn a_note_far_beyond_any_song_is_refused() {
    let far = [0xFF, 0xFF, 0xFF, 0x7F, 0x90, 60, 100];
    assert!(matches!(
        parse_midi(&file(&[&far]), PPQ),
        Err(MidiError::TooLong)
    ));
    // Eine lange Pause vor dem Ende der Spur stört nicht, die Note hört vorher auf.
    let pause = [0, 0x90, 60, 100, 0xFF, 0xFF, 0xFF, 0x7F, 0xFF, 0x2F, 0];
    let got = parse(&file(&[&pause]));
    assert_eq!(got.tracks[0].notes[0].length, MAX_MIDI_QUARTERS * PPQ);
}

#[test]
fn names_are_cleaned_and_shortened() {
    let mut body = vec![0, 0xFF, 0x03, 0x84, 0x58];
    body.extend("ä\n".repeat(200).as_bytes());
    body.extend([0, 0x90, 60, 100]);
    let got = parse(&file(&[&body]));
    assert_eq!(got.tracks[0].name, Some("ä".repeat(MAX_NAME_CHARS)));
}

#[test]
fn a_known_file_is_written_byte_for_byte() {
    let song = MidiFile {
        name: Some("S".into()),
        tracks: vec![track("B", 1, vec![note(0, 960, 60, 100)])],
        tempos: vec![MidiTempo {
            tick: 0,
            micros_per_quarter: 500_000,
        }],
        time_sigs: vec![MidiTimeSig {
            tick: 0,
            num: 3,
            den: 4,
        }],
        skipped: MidiSkipped::default(),
    };
    let mut want = head(1, 2, 960);
    want.extend(chunk(
        b"MTrk",
        &[
            0, 0xFF, 0x03, 1, b'S', 0, 0xFF, 0x58, 4, 3, 2, 24, 8, 0, 0xFF, 0x51, 3, 0x07, 0xA1,
            0x20, 0, 0xFF, 0x2F, 0,
        ],
    ));
    want.extend(chunk(
        b"MTrk",
        &[
            0, 0xFF, 0x03, 1, b'B', 0, 0x91, 60, 100, 0x87, 0x40, 0x81, 60, 64, 0, 0xFF, 0x2F, 0,
        ],
    ));
    assert_eq!(encode_midi(&song, PPQ).unwrap(), want);
}

#[test]
fn what_does_not_fit_the_format_is_refused_when_writing() {
    let mut song = MidiFile {
        tracks: vec![track("", 0, vec![note(MAX_VARLEN + 1, 1, 60, 1)])],
        ..MidiFile::default()
    };
    assert!(matches!(encode_midi(&song, PPQ), Err(MidiError::TooLong)));
    song.tracks.clear();
    for ppq in [0, 0x8000] {
        assert!(matches!(
            encode_midi(&song, ppq),
            Err(MidiError::Resolution(_))
        ));
    }
}

#[test]
fn default_channels_leave_out_the_drums() {
    let got: Vec<u8> = (0..16).map(default_channel).collect();
    assert_eq!(got, [0, 1, 2, 3, 4, 5, 6, 7, 8, 10, 11, 12, 13, 14, 15, 0]);
}

/// Zufälliger Inhalt. Mit `overlap` dürfen sich gleiche Tonhöhen überlappen.
fn random_song(rng: &mut Rng, overlap: bool) -> MidiFile {
    let mut up_to = |n: u64| rng.next_u64() % n;
    let mut song = MidiFile {
        name: (up_to(2) == 0).then(|| "Größe".to_owned()),
        ..MidiFile::default()
    };
    let mut tick = 0;
    for _ in 0..up_to(5) {
        song.tempos.push(MidiTempo {
            tick,
            micros_per_quarter: 150_000 + up_to(2_000_000) as u32,
        });
        song.time_sigs.push(MidiTimeSig {
            tick,
            num: 1 + up_to(255) as u8,
            den: 1 << up_to(8),
        });
        tick += 1 + up_to(1 << 20);
    }
    for index in 0..up_to(6) {
        let mut notes = Vec::new();
        for pitch in 0..up_to(20) {
            let mut start = up_to(5_000);
            for _ in 0..1 + up_to(8) {
                let bits = 1 + up_to(20);
                let length = 1 + up_to(1 << bits);
                notes.push(note(start, length, pitch as u8 * 6, 1 + up_to(127) as u8));
                start += if overlap {
                    up_to(500)
                } else {
                    length + up_to(500)
                };
            }
        }
        notes.sort_unstable();
        song.tracks.push(MidiTrack {
            name: (up_to(2) == 0).then(|| format!("Spur {index}")),
            channel: (!notes.is_empty()).then(|| up_to(16) as u8),
            notes,
        });
    }
    song
}

#[test]
fn what_was_written_reads_back_the_same() {
    let mut rng = Rng(7);
    for round in 0..500 {
        let song = random_song(&mut rng, false);
        let bytes = encode_midi(&song, PPQ).unwrap();
        assert_eq!(parse(&bytes), song, "Runde {round}");
        assert_eq!(encode_midi(&parse(&bytes), PPQ).unwrap(), bytes);
    }
}

#[test]
fn overlapping_notes_give_the_same_file_again() {
    let mut rng = Rng(8);
    for round in 0..500 {
        let bytes = encode_midi(&random_song(&mut rng, true), PPQ).unwrap();
        assert_eq!(
            encode_midi(&parse(&bytes), PPQ).unwrap(),
            bytes,
            "Runde {round}"
        );
    }
}

#[test]
fn damaged_files_never_panic() {
    let mut rng = Rng(9);
    for _ in 0..3_000 {
        let mut bytes = encode_midi(&random_song(&mut rng, true), PPQ).unwrap();
        for _ in 0..1 + rng.next_u64() % 8 {
            let at = rng.next_u64() as usize % bytes.len();
            bytes[at] = rng.next_u64() as u8;
        }
        bytes.truncate(1 + rng.next_u64() as usize % (2 * bytes.len()));
        let _ = parse_midi(&bytes, PPQ);
        // Reiner Zufall hinter einem gültigen Kopf.
        let noise: Vec<u8> = (0..200).map(|_| rng.next_u64() as u8).collect();
        let _ = parse_midi(&file(&[&noise]), PPQ);
    }
}

#[test]
fn files_are_written_and_read_from_disk() {
    let dir = std::env::temp_dir().join(format!("arpeo-midi-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("lied.mid");
    let song = random_song(&mut Rng(3), false);
    write_midi(&path, &song, PPQ).unwrap();
    assert_eq!(read_midi(&path, PPQ).unwrap(), song);
    assert!(matches!(read_midi(&dir, PPQ), Err(MidiError::NotMidi)));
    assert!(matches!(
        read_midi(dir.join("fehlt.mid"), PPQ),
        Err(MidiError::Io(_))
    ));
    let big = std::fs::File::create(dir.join("gross.mid")).unwrap();
    big.set_len(MAX_MIDI_BYTES + 1).unwrap();
    assert!(matches!(
        read_midi(dir.join("gross.mid"), PPQ),
        Err(MidiError::TooLarge)
    ));
    std::fs::remove_dir_all(&dir).unwrap();
}
