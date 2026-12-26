use super::*;

use rustdaw_model::{
    AssetEntry, AssetId, AutoLane, AutoMode, AutoPoint, AutoTarget, ChordEvent, ChordSym, Clip,
    ClipContent, ClipId, FadeCurve, Fades, InsertValues, Instrument, InstrumentKind, KeyChange,
    KeyMode, Note, ParamId, PointCurve, Project, Rgb, Section, Send, Slot, TempoCurve, TempoMap,
    Tick, TimeSig, Track, TrackId, TrackKind, Warp, WarpQuality,
};

const FIXTURE_V1: &str = include_str!("../../tests/fixtures/project_v1.rustdaw");

/// Kleiner eigener Zufall (xorshift64), damit jeder Lauf dieselben Fälle prüft.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: u64) -> u64 {
        self.next() % n.max(1)
    }

    fn flag(&mut self) -> bool {
        self.below(2) == 1
    }

    /// Ein f32 mit vollen Nachkommastellen.
    fn float(&mut self, min: f32, max: f32) -> f32 {
        min + (max - min) * ((self.next() >> 40) as f32 / (1u64 << 24) as f32)
    }

    fn db(&mut self) -> f32 {
        if self.below(8) == 0 {
            f32::NEG_INFINITY
        } else {
            self.float(-60.0, 6.0)
        }
    }

    fn name(&mut self) -> String {
        let pool = ["a", "Ä", " ", "\"", "\\", "\n", "🎸", "/", "{"];
        (0..self.below(8))
            .map(|_| pool[self.below(pool.len() as u64) as usize])
            .collect()
    }

    fn color(&mut self) -> Rgb {
        Rgb(self.next() as u8, self.next() as u8, self.next() as u8)
    }

    fn tick(&mut self) -> Tick {
        Tick(self.below(1 << 30))
    }

    fn curve(&mut self) -> PointCurve {
        match self.below(6) {
            0 => PointCurve::Hold,
            1 => PointCurve::Linear,
            2 => PointCurve::EaseIn,
            3 => PointCurve::EaseOut,
            4 => PointCurve::SCurve,
            _ => PointCurve::Bend(self.float(-1.0, 1.0)),
        }
    }
}

fn random_slot(r: &mut Rng) -> Slot {
    if r.below(4) == 0 {
        Slot::Plugin {
            name: r.name(),
            bypass: r.flag(),
            external: None,
        }
    } else {
        Slot::Empty
    }
}

fn random_lane(r: &mut Rng, project: &mut Project, target: AutoTarget) -> AutoLane {
    let mut lane = AutoLane::new(project.next_lane_id(), target);
    lane.mode = if r.flag() {
        AutoMode::Read
    } else {
        AutoMode::Off
    };
    for _ in 0..r.below(5) {
        let point = AutoPoint {
            tick: r.tick(),
            value: r.float(0.0, 1.0),
            curve: r.curve(),
        };
        lane.insert_point(point);
    }
    lane
}

fn random_clip(r: &mut Rng, project: &mut Project) -> Clip {
    let content = if r.flag() {
        ClipContent::Audio {
            warp: r.flag().then(|| Warp {
                source_bpm: 20.0 + r.below(38_000) as f64 / 100.0,
                follow: r.flag(),
                quality: if r.flag() {
                    WarpQuality::Beats
                } else {
                    WarpQuality::Tonal
                },
            }),
            asset: AssetId(r.below(6) as u32),
            gain_db: r.db(),
            fades: Fades {
                fade_in: r.tick(),
                fade_out: r.tick(),
                curve: if r.flag() {
                    FadeCurve::Linear
                } else {
                    FadeCurve::EqualPower
                },
            },
        }
    } else {
        ClipContent::Midi {
            notes: (0..r.below(6))
                .map(|_| Note {
                    start: r.tick(),
                    length: r.tick(),
                    pitch: r.below(128) as u8,
                    velocity: r.below(128) as u8,
                })
                .collect(),
        }
    };
    Clip {
        comp_of: None,
        id: project.next_clip_id(),
        start: r.tick(),
        length: r.tick(),
        offset: r.tick(),
        name: r.name(),
        color: r.flag().then(|| r.color()),
        content,
    }
}

/// Ein gültiges Zufallsprojekt: erst Busse, dann Spuren, Ausgänge und Sends nur auf Busse.
fn random_document(seed: u64) -> ProjectDocument {
    let r = &mut Rng(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1);
    let mut p = Project::new(r.name());
    p.tempo_map = TempoMap::new(f64::from(r.float(20.0, 400.0)), TimeSig::COMMON);
    for _ in 0..r.below(4) {
        let tick = r.tick();
        p.tempo_map
            .set_tempo(tick, f64::from(r.float(20.0, 400.0)) + 0.1);
        if r.flag() {
            p.tempo_map.set_curve(tick, TempoCurve::Linear);
        }
        let sig = TimeSig::new(1 + r.below(15) as u8, 1 << r.below(6)).expect("sig");
        p.tempo_map.set_time_sig(1 + r.below(50) as u32, sig);
    }
    let buses = r.below(3);
    let count = buses + r.below(5);
    let mut bus_ids: Vec<TrackId> = Vec::new();
    for i in 0..count {
        let kind = if i < buses {
            TrackKind::Bus
        } else if r.flag() {
            TrackKind::Audio
        } else {
            TrackKind::Midi
        };
        let id = p.next_track_id();
        let mut t = Track::new(id, r.name(), r.color(), kind);
        t.mute = r.flag();
        t.solo = r.flag();
        t.rec_arm = r.flag();
        t.volume_db = r.db();
        t.pan = r.float(-1.0, 1.0);
        if kind == TrackKind::Midi && r.flag() {
            t.instrument = Some(Instrument {
                kind: InstrumentKind::Synth,
                values: (0..r.below(40)).map(|_| r.float(-1e4, 1e4)).collect(),
            });
        }
        t.inserts = std::array::from_fn(|_| random_slot(r));
        if !bus_ids.is_empty() {
            if r.flag() {
                t.output = Some(bus_ids[r.below(bus_ids.len() as u64) as usize]);
            }
            for send in &mut t.sends {
                if r.below(5) == 0 {
                    *send = Send {
                        target: Some(bus_ids[r.below(bus_ids.len() as u64) as usize]),
                        level_db: r.db(),
                        pan: r.float(-1.0, 1.0),
                        mute: r.flag(),
                        pre_fader: r.flag(),
                    };
                }
            }
        }
        for _ in 0..r.below(4) {
            let clip = random_clip(r, &mut p);
            t.clips.push(clip);
        }
        let targets = [
            AutoTarget::TrackVolume(id),
            AutoTarget::TrackPan(id),
            AutoTarget::TrackMute(id),
            AutoTarget::Send { track: id, slot: 9 },
            AutoTarget::Insert {
                track: id,
                slot: 0,
                param: ParamId(r.below(20) as u32),
            },
        ];
        for target in targets {
            if r.below(6) == 0 {
                let lane = random_lane(r, &mut p, target);
                t.lanes.push(lane);
            }
        }
        if kind == TrackKind::Bus {
            bus_ids.push(id);
        }
        p.tracks.push(t);
    }
    for _ in 0..r.below(3) {
        let id = p.next_section_id();
        p.sections.push(Section {
            id,
            name: r.name(),
            start: r.tick(),
            length: r.tick(),
            color: r.color(),
        });
    }
    let mut end = 0;
    for _ in 0..r.below(4) {
        let start = end + r.below(500);
        let length = 1 + r.below(2000);
        end = start + length;
        let chord = r.flag().then(|| ChordSym {
            root: r.below(12) as u8,
            kind: r.below(40) as u8,
            bass: r.flag().then(|| r.below(12) as u8),
        });
        let id = p.next_chord_id();
        p.chords.push(ChordEvent {
            id,
            start: Tick(start),
            length: Tick(length),
            chord,
        });
    }
    let mut at = 0;
    for _ in 0..r.below(3) {
        p.keys.push(KeyChange {
            at: Tick(at),
            tonic: r.below(12) as u8,
            mode: if r.flag() {
                KeyMode::Major
            } else {
                KeyMode::Minor
            },
        });
        at += 1 + r.below(2000);
    }
    p.loop_range = r.flag().then(|| (Tick(10), Tick(11 + r.below(1000))));
    p.master_inserts = std::array::from_fn(|_| random_slot(r));
    if r.flag() {
        let lane = random_lane(r, &mut p, AutoTarget::MasterVolume);
        p.master_lanes.push(lane);
    }
    let assets = (0..r.below(5))
        .map(|i| AssetEntry {
            id: AssetId(i as u32),
            path: if r.flag() {
                PathBuf::from(format!("/proj/Audio Files/{i}_{}.wav", r.below(100)))
            } else {
                PathBuf::from(format!("/extern/{i}.wav"))
            },
        })
        .collect();
    let owners: Vec<Option<TrackId>> = p.tracks.iter().map(|t| Some(t.id)).chain([None]).collect();
    let mut inserts = Vec::new();
    for track in owners {
        if r.flag() {
            inserts.push(InsertValues {
                track,
                slot: r.below(10) as u8,
                effect: r.name(),
                values: (0..r.below(20)).map(|_| r.float(-1e6, 1e6)).collect(),
            });
        }
    }
    ProjectDocument {
        beat: (0..r.below(3))
            .map(|row| rustdaw_model::BeatRow {
                row: TrackId(row as u32),
                steps: (0..16).map(|_| r.flag()).collect(),
            })
            .collect(),
        plugins: vec![rustdaw_model::PluginState {
            instance: 7,
            state: vec![1, 2, 3].into(),
        }],
        project: p,
        assets,
        inserts,
        master_volume_db: r.db(),
    }
}

fn root() -> PathBuf {
    PathBuf::from("/proj")
}

#[cfg(unix)]
#[test]
fn random_documents_survive_the_round_trip() {
    for seed in 0..300 {
        let doc = random_document(seed);
        let text = encode(&doc, &root()).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        let loaded =
            decode(text.as_bytes(), &root()).unwrap_or_else(|e| panic!("seed {seed}: {e}"));
        assert_eq!(loaded.repairs, [], "seed {seed}");
        assert_eq!(loaded.document, doc, "seed {seed}");
    }
}

#[test]
fn files_in_the_folder_are_stored_the_same_way_on_every_system() {
    let root = std::path::absolute("/proj").unwrap();
    let doc = ProjectDocument {
        assets: vec![AssetEntry {
            id: AssetId(0),
            path: root.join("Audio Files").join("a.wav"),
        }],
        ..ProjectDocument::default()
    };
    let text = encode(&doc, &root).expect("encode");
    assert!(text.contains(r#""Audio Files/a.wav""#), "{text}");
    let loaded = decode(text.as_bytes(), &root).expect("decode");
    assert_eq!(loaded.document, doc);
}

#[test]
fn the_version_1_fixture_loads() {
    let loaded = decode(FIXTURE_V1.as_bytes(), &root()).expect("fixture");
    assert_eq!(loaded.repairs, []);
    let doc = loaded.document;
    let p = &doc.project;
    assert_eq!(p.name, "Nachtfahrt");
    assert_eq!(p.tempo_map.tempo_points().len(), 2);
    assert_eq!(p.tempo_map.time_sigs()[1].sig.num(), 7);
    assert_eq!(p.tracks.len(), 4);
    assert_eq!(p.tracks[0].output, Some(TrackId(1)));
    assert_eq!(p.tracks[0].sends[0].target, Some(TrackId(2)));
    assert_eq!(p.tracks[1].volume_db, f32::NEG_INFINITY);
    assert_eq!(p.tracks[0].clips[0].offset, Tick(120));
    assert_eq!(p.tracks[0].lanes[0].points[1].curve, PointCurve::Bend(0.5));
    assert_eq!(p.sections.len(), 1);
    let chords: Vec<_> = p
        .chords
        .iter()
        .map(|c| (c.start.0, c.length.0, c.chord.map(|s| (s.root, s.kind))))
        .collect();
    assert_eq!(
        chords,
        [(0, 3840, Some((9, 9))), (3840, 3840, Some((5, 8)))],
        "Am7 und Fmaj7"
    );
    assert_eq!(p.loop_range, Some((Tick(3840), Tick(11_520))));
    assert!(matches!(p.master_inserts[9], Slot::Plugin { .. }));
    assert_eq!(p.master_lanes.len(), 1);
    assert_eq!(
        doc.assets[0].path,
        std::path::absolute(root())
            .unwrap()
            .join("Audio Files/Gitarre_1.wav")
    );
    assert_eq!(doc.assets[1].path, Path::new("/srv/samples/kick.wav"));
    assert_eq!(doc.inserts.len(), 2);
    assert_eq!(doc.master_volume_db, -2.0);
    let mut p = doc.project.clone();
    assert_eq!(p.next_clip_id(), ClipId(3));
}

#[test]
fn missing_fields_get_defaults_and_unknown_ones_are_ignored() {
    let text = r#"{"format":"arpeo-project","version":1,"zukunft":{"a":[1]},
        "project":{"neu":true,"tracks":[{"id":7,"neu":1,
            "clips":[{"id":3,"content":{"midi":{}}}]}]}}"#;
    let doc = decode(text.as_bytes(), &root()).expect("loads").document;
    let t = &doc.project.tracks[0];
    assert_eq!(t.kind, TrackKind::Audio);
    assert_eq!((t.volume_db, t.pan, t.output), (0.0, 0.0, None));
    assert_eq!(t.clips[0].length, Tick::ZERO);
    assert_eq!(doc.project.tempo_map, TempoMap::default());
    assert_eq!(doc.master_volume_db, 0.0);
    let mut p = doc.project;
    assert_eq!(p.next_track_id(), TrackId(8), "Zähler über der höchsten");
    assert_eq!(p.next_clip_id(), ClipId(4));

    let bare = r#"{"format":"arpeo-project","version":1}"#;
    let doc = decode(bare.as_bytes(), &root()).expect("loads").document;
    assert_eq!(doc, ProjectDocument::default());
}

#[test]
fn newer_versions_and_foreign_files_are_named_clearly() {
    let newer = r#"{"format":"arpeo-project","version":3,"project":{"tracks":"anders"}}"#;
    let error = decode(newer.as_bytes(), &root()).unwrap_err();
    assert!(
        matches!(
            error,
            ProjectFileError::Newer {
                found: 3,
                supported: 2
            }
        ),
        "{error:?}"
    );
    assert!(error.to_string().contains("neueren Version"));
    for foreign in [
        "",
        "kein json",
        "[1,2]",
        "{}",
        r#"{"format":"etwas","version":1}"#,
        r#"{"format":"arpeo-project"}"#,
        r#"{"format":"arpeo-project","version":0}"#,
        r#"{"format":"arpeo-project","version":-1}"#,
        r#"{"format":"arpeo-project","version":"1"}"#,
    ] {
        let error = decode(foreign.as_bytes(), &root()).unwrap_err();
        assert!(
            matches!(error, ProjectFileError::NotAProject),
            "{foreign}: {error:?}"
        );
    }
}

fn in_project(body: &str) -> Result<Loaded, ProjectFileError> {
    let text = format!(r#"{{"format":"arpeo-project","version":1,{body}}}"#);
    decode(text.as_bytes(), &root())
}

#[test]
fn contradictions_and_damage_are_errors() {
    for body in [
        r#""project":{"tracks":[{"id":1},{"id":1}]}"#,
        r#""project":{"tracks":[{"id":1,"kind":"bus","output":2},{"id":2,"kind":"bus","output":1}]}"#,
        r#""project":{"tracks":[{"id":1,"volume_db":1e300}]}"#,
        r#""project":{"tracks":[{"id":1,"clips":[{"id":1,"start":18446744073709551615,"content":{"midi":{}}}]}]}"#,
        r#""project":{"tracks":[{"id":4294967295}]}"#,
    ] {
        let error = in_project(body).unwrap_err();
        assert!(
            matches!(error, ProjectFileError::Invalid(_)),
            "{body}: {error:?}"
        );
    }
    for body in [
        r#""project":{"tracks":[{}]}"#,
        r#""project":{"tracks":[{"id":-1}]}"#,
        r#""project":{"tracks":[{"id":1,"volume_db":NaN}]}"#,
        r#""project":{"tracks":[{"id":1,"volume_db":1e999}]}"#,
        r#""project":{"tracks":[{"id":1,"volume_db":"laut"}]}"#,
        r#""project":{"tracks":[{"id":1,"sends":[1,2,3]}]}"#,
        r#""project":{"tracks":[{"id":1,"inserts":["empty","empty","empty","empty","empty","empty","empty","empty","empty","empty","empty"]}]}"#,
        r#""project":{"tempo_map":{"sigs":[{"bar":1,"sig":{"num":0,"den":3}}]}}"#,
        r#""assets":[{"id":0,"path":"../../etc/passwd"}]"#,
    ] {
        let error = in_project(body).unwrap_err();
        assert!(
            matches!(error, ProjectFileError::Damaged(_)),
            "{body}: {error:?}"
        );
    }
}

#[test]
fn dangling_references_are_repaired_and_reported() {
    let loaded = in_project(r#""project":{"tracks":[{"id":1,"output":5,"sends":[{"target":6}]}]}"#)
        .expect("loads");
    assert_eq!(loaded.repairs.len(), 2);
    assert_eq!(loaded.document.project.tracks[0].output, None);
    assert_eq!(loaded.document.project.tracks[0].sends[0], Send::default());
}

#[test]
fn an_instrument_of_a_newer_version_plays_the_default_and_is_reported() {
    let loaded =
        in_project(r#""project":{"tracks":[{"id":1,"kind":"midi","instrument":{"kind":"x"}}]}"#)
            .expect("loads");
    assert_eq!(loaded.repairs, [Repair::Instrument(TrackId(1))]);
    assert_eq!(loaded.document.project.tracks[0].instrument, None);
}

#[test]
fn recording_lane_modes_load_as_read() {
    let loaded = in_project(
        r#""project":{"master_lanes":[{"id":0,"target":"master_volume","mode":"write"}]}"#,
    )
    .expect("loads");
    assert_eq!(loaded.document.project.master_lanes[0].mode, AutoMode::Read);
}

#[test]
fn unsorted_tempo_points_are_sorted() {
    let loaded = in_project(
        r#""project":{"tempo_map":{"tempos":[{"tick":960,"bpm":90},{"tick":480,"bpm":1},
            {"tick":960,"bpm":100}]}}"#,
    )
    .expect("loads");
    let points = loaded.document.project.tempo_map.tempo_points().to_vec();
    let got: Vec<(u64, f64)> = points.iter().map(|p| (p.tick.0, p.bpm)).collect();
    assert_eq!(got, [(0, 120.0), (480, 20.0), (960, 100.0)]);
}

#[test]
fn damaged_files_never_panic() {
    let bytes = FIXTURE_V1.as_bytes();
    for end in (0..bytes.len()).step_by(7) {
        let _ = decode(&bytes[..end], &root());
    }
    let r = &mut Rng(1);
    let pool = b"0123456789-.e\"{}[]:,anulif ";
    for _ in 0..3000 {
        let mut copy = bytes.to_vec();
        for _ in 0..1 + r.below(4) {
            let at = r.below(copy.len() as u64) as usize;
            copy[at] = pool[r.below(pool.len() as u64) as usize];
        }
        if let Ok(loaded) = decode(&copy, &root()) {
            let _ = encode(&loaded.document, &root()).expect("geladen heißt speicherbar");
        }
    }
    let deep = format!("{}{}", "[".repeat(100_000), "]".repeat(100_000));
    let _ = in_project(&format!(r#""x":{deep}"#));
    let _ = decode(deep.as_bytes(), &root());
}

#[cfg(unix)]
#[test]
fn saving_sanitizes_numbers_and_writes_paths_relative_to_the_folder() {
    let mut doc = ProjectDocument {
        assets: vec![
            AssetEntry {
                id: AssetId(0),
                path: "/proj/Audio Files/a.wav".into(),
            },
            AssetEntry {
                id: AssetId(1),
                path: "/anderswo/b.wav".into(),
            },
            AssetEntry {
                id: AssetId(2),
                path: "/proj/../proj2/c.wav".into(),
            },
        ],
        master_volume_db: f32::NAN,
        ..ProjectDocument::default()
    };
    let text = encode(&doc, &root()).expect("encode");
    assert!(text.contains(r#""Audio Files/a.wav""#), "{text}");
    assert!(text.contains(r#""/anderswo/b.wav""#));
    assert!(text.contains(r#""/proj/../proj2/c.wav""#), "bleibt extern");
    let loaded = decode(text.as_bytes(), Path::new("/neu")).expect("decode");
    assert_eq!(
        loaded.document.assets[0].path,
        Path::new("/neu/Audio Files/a.wav")
    );
    doc.master_volume_db = 0.0;
    assert_eq!(loaded.document.master_volume_db, 0.0);
}

#[test]
fn a_contradicting_document_is_never_written() {
    let mut p = Project::new("x");
    for _ in 0..2 {
        p.tracks
            .push(Track::new(TrackId(1), "a", Rgb(0, 0, 0), TrackKind::Audio));
    }
    let doc = ProjectDocument {
        project: p,
        ..ProjectDocument::default()
    };
    assert!(matches!(
        encode(&doc, &root()),
        Err(ProjectFileError::Invalid(_))
    ));
}

#[test]
fn save_and_load_go_through_the_file_system() {
    let dir = std::env::temp_dir().join(format!("arpeo-projectfile-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("Lied.rustdaw");
    let doc = ProjectDocument {
        project: Project::new("Lied"),
        assets: vec![AssetEntry {
            id: AssetId(0),
            path: dir.join("Audio Files/a.wav"),
        }],
        ..ProjectDocument::default()
    };
    save(&path, &doc).expect("save");
    assert_eq!(load(&path).expect("load").document, doc);
    let big = std::fs::File::create(&path).expect("open");
    big.set_len(MAX_BYTES + 1).expect("len");
    assert!(matches!(load(&path), Err(ProjectFileError::TooLarge)));
    assert!(matches!(
        load(&dir.join("fehlt.rustdaw")),
        Err(ProjectFileError::Io(_))
    ));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn older_versions_run_through_every_step() {
    fn one(v: &mut Value) -> Result<Vec<Repair>, String> {
        v["eins"] = Value::from(true);
        Ok(vec![Repair::Chords])
    }
    fn two(v: &mut Value) -> Result<Vec<Repair>, String> {
        if v["eins"] != true {
            return Err("Reihenfolge".into());
        }
        v["zwei"] = Value::from(true);
        Ok(vec![Repair::Keys])
    }
    let mut value = serde_json::json!({});
    let repairs = migrate(&mut value, 1, &[one, two]).expect("migrate");
    assert_eq!(repairs, [Repair::Chords, Repair::Keys]);
    assert_eq!(value, serde_json::json!({"eins": true, "zwei": true}));
    let mut value = serde_json::json!({});
    assert!(matches!(
        migrate(&mut value, 2, &[one, two]),
        Err(ProjectFileError::Damaged(_))
    ));
}

#[cfg(unix)]
#[test]
fn markers_input_and_frozen_state_survive_the_round_trip() {
    let mut p = Project::new("x");
    let mut track = Track::new(p.next_track_id(), "a", Rgb(0, 0, 0), TrackKind::Audio);
    track.input = Some(rustdaw_model::InputChannels::Mono(1));
    track.frozen = Some(rustdaw_model::FrozenTrack {
        path: "/proj/Audio Files/a_frozen.wav".into(),
        hash: u64::MAX,
        bpm: 96.3,
        frames: 48_000,
        sample_rate: 48_000,
    });
    p.tracks.push(track);
    p.markers.add(Tick(960));
    p.markers.add(Tick(0));
    let doc = ProjectDocument {
        project: p,
        ..ProjectDocument::default()
    };
    let text = encode(&doc, &root()).expect("encode");
    assert!(text.contains(r#""Audio Files/a_frozen.wav""#), "{text}");
    let loaded = decode(text.as_bytes(), &root()).expect("decode");
    assert_eq!(loaded.repairs, []);
    assert_eq!(loaded.document, doc);
    let escaping = text.replace("Audio Files/a_frozen.wav", "../a_frozen.wav");
    assert!(matches!(
        decode(escaping.as_bytes(), &root()),
        Err(ProjectFileError::Damaged(_))
    ));
}

#[test]
fn a_version_1_file_without_the_new_fields_still_loads() {
    let doc = decode(FIXTURE_V1.as_bytes(), &root())
        .expect("fixture")
        .document;
    assert!(doc.project.markers.all().is_empty());
    for t in &doc.project.tracks {
        assert_eq!((t.input, &t.frozen), (None, &None));
    }
}

#[test]
fn take_groups_survive_the_round_trip() {
    use rustdaw_model::{CompSegment, Take, TakeGroup};
    let mut p = Project::new("x");
    let mut track = Track::new(p.next_track_id(), "a", Rgb(0, 0, 0), TrackKind::Audio);
    let group = p.next_take_group_id();
    let take = p.next_take_id();
    let take_group = TakeGroup {
        id: group,
        start: Tick(960),
        length: Tick(3840),
        takes: vec![Take {
            id: take,
            name: "Take 1".into(),
            asset: AssetId(0),
            offset: Tick(0),
            lead: Tick(120),
            length: Tick(3840),
            gain_db: f32::NEG_INFINITY,
        }],
        comp: vec![CompSegment {
            take,
            start: Tick(1080),
            length: Tick(3720),
            fade_in: Tick(10),
            fade_out: Tick(20),
        }],
    };
    track.clips = take_group.materialize(|| p.next_clip_id());
    track.take_groups = vec![take_group];
    p.tracks.push(track);
    let doc = ProjectDocument {
        project: p,
        ..ProjectDocument::default()
    };
    let text = encode(&doc, &root()).expect("encode");
    let loaded = decode(text.as_bytes(), &root()).expect("decode");
    assert_eq!(loaded.repairs, []);
    assert_eq!(loaded.document, doc);
    assert_eq!(doc.project.tracks[0].clips[0].comp_of, Some(group));

    // Eine Datei von vor dem Feld `lead` lädt: das Material beginnt mit der Gruppe.
    let mut old = serde_json::from_str::<serde_json::Value>(&text).expect("json");
    let take = &mut old["project"]["tracks"][0]["take_groups"][0]["takes"][0];
    assert_eq!(
        take.as_object_mut().expect("Take").remove("lead"),
        Some(120.into())
    );
    let loaded = decode(old.to_string().as_bytes(), &root()).expect("alte Datei");
    let take = &loaded.document.project.tracks[0].take_groups[0].takes[0];
    assert_eq!(take.lead, Tick::ZERO);
}

#[test]
fn version_1_chord_names_become_chords_and_unreadable_ones_are_named() {
    let text = r#"{"format":"arpeo-project","version":1,"project":{"chords":[
        {"at":7680,"name":"H7b9"},{"at":0,"name":"Bbmaj7/D"},{"at":1920,"name":"Zauber"},
        {"at":3840,"name":"C6/9"},{"at":5760,"name":"F#m"},{"at":5760,"name":"Gbdim"}]}}"#;
    let loaded = decode(text.as_bytes(), &root()).expect("loads");
    assert_eq!(loaded.repairs, [Repair::ChordName(Tick(1920))]);
    let chords: Vec<_> = loaded
        .document
        .project
        .chords
        .iter()
        .map(|c| {
            let s = c.chord.expect("chord");
            (c.start.0, c.length.0, s.root, s.kind, s.bass)
        })
        .collect();
    assert_eq!(
        chords,
        [
            (0, 1920, 10, 8, Some(2)),
            (3840, 1920, 0, 19, None),
            (5760, 1920, 6, 2, None),
            (7680, 3840, 11, 23, None),
        ]
    );
}

#[test]
fn damaged_version_1_chords_are_an_error_not_a_panic() {
    for chords in ["5", r#"{"at":0}"#] {
        let text =
            format!(r#"{{"format":"arpeo-project","version":1,"project":{{"chords":{chords}}}}}"#);
        assert!(matches!(
            decode(text.as_bytes(), &root()),
            Err(ProjectFileError::Damaged(_))
        ));
    }
}

#[test]
fn scratch_pads_survive_the_round_trip() {
    use rustdaw_model::{PadItem, ScratchPad, Section};
    let mut p = Project::new("x");
    let section = p.next_section_id();
    p.sections.push(Section {
        id: section,
        name: "Refrain".into(),
        start: Tick(0),
        length: Tick(3840),
        color: Rgb(1, 2, 3),
    });
    let pad = p.next_pad_id();
    p.pads.push(ScratchPad {
        id: pad,
        name: "Idee".into(),
        items: vec![PadItem { section, repeat: 2 }],
    });
    p.active_pad = Some(pad);
    let doc = ProjectDocument {
        project: p,
        ..ProjectDocument::default()
    };
    let text = encode(&doc, &root()).expect("encode");
    let loaded = decode(text.as_bytes(), &root()).expect("decode");
    assert_eq!(loaded.repairs, []);
    assert_eq!(loaded.document, doc);
    let old = decode(FIXTURE_V1.as_bytes(), &root()).expect("fixture");
    assert!(old.document.project.pads.is_empty());
    assert_eq!(old.document.project.active_pad, None);
}

#[test]
fn the_source_tempo_survives_the_round_trip_and_defaults_to_none() {
    let old = decode(FIXTURE_V1.as_bytes(), &root())
        .expect("fixture")
        .document;
    let audio: Vec<_> = old
        .project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter_map(|c| match c.content {
            ClipContent::Audio { warp, .. } => Some(warp),
            ClipContent::Midi { .. } => None,
        })
        .collect();
    assert!(!audio.is_empty() && audio.iter().all(Option::is_none));

    let mut doc = old;
    for clip in doc.project.tracks.iter_mut().flat_map(|t| &mut t.clips) {
        if let ClipContent::Audio { warp, .. } = &mut clip.content {
            *warp = Warp::new(93.5, true, WarpQuality::Tonal);
        }
    }
    let text = encode(&doc, &root()).expect("encode");
    let loaded = decode(text.as_bytes(), &root()).expect("decode");
    assert_eq!(loaded.repairs, []);
    assert_eq!(loaded.document, doc);
}

/// Eine eingefrorene Spur gilt nur, solange der Hash über ihren Inhalt stimmt. Er darf sich
/// durch Schreiben und Lesen nicht ändern, sonst taute sie bei jedem Öffnen auf.
#[cfg(feature = "gui")]
#[test]
fn the_hash_of_a_frozen_track_survives_the_round_trip() {
    for seed in 1..60 {
        let doc = random_document(seed);
        let text = encode(&doc, &root()).expect("encode");
        let first = decode(text.as_bytes(), &root()).expect("decode").document;
        let again = encode(&first, &root()).expect("encode");
        let second = decode(again.as_bytes(), &root()).expect("decode").document;
        let leads = rustdaw_ui::tune_melody::Leads::default();
        for t in &first.project.tracks {
            assert_eq!(
                rustdaw_ui::song::freeze::track_hash(&first.project, t.id, &leads),
                rustdaw_ui::song::freeze::track_hash(&second.project, t.id, &leads),
                "Lauf {seed}"
            );
        }
    }
}
