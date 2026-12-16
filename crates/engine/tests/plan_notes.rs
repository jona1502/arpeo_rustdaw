//! Offline Render Tests fuer die Noten eines Plans (ADR 0019 Schritt 6).
//!
//! Die Tempo Tabelle ist `constant(1.0)`: ein Tick ist genau ein Sample. Jede Plan Spur spielt
//! ihre Noten ueber das eingebaute Instrument der Engine. Die Pegel bleiben unter der Decke des
//! Begrenzers, der Ausgang entspricht also nach dessen Latenz dem Signal.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, NOTE_RELEASE_SECONDS, NoteEvent,
    PLAN_FADE_FRAMES, PLAN_NOTE_TRACKS, Plan, PlanTrack, TempoTable, demo_engine,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const FADE: usize = PLAN_FADE_FRAMES as usize;
/// Frames, nach denen eine losgelassene Note sicher still ist (Release plus Rundung).
const RELEASE: usize = (NOTE_RELEASE_SECONDS * SR as f32) as usize + 8;
/// Spielraum nach einem Abbruch aller Noten: die kurze Ausblendung plus Rundung.
const CUT: usize = FADE + 8;

fn on(sample: u64, pitch: u8, track: usize) -> NoteEvent {
    NoteEvent {
        sample,
        on: true,
        pitch,
        velocity: 1.0,
        track,
    }
}

fn off(sample: u64, pitch: u8, track: usize) -> NoteEvent {
    NoteEvent {
        sample,
        on: false,
        pitch,
        velocity: 0.0,
        track,
    }
}

fn plan(id: u32, tracks: Vec<PlanTrack>, notes: Vec<NoteEvent>) -> Box<Plan> {
    let mut p = Plan::new(id, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = tracks;
    p.notes = notes;
    Box::new(p)
}

/// Ein stiller Bereich weit hinten: Inhalt, damit das Testmuster schweigt, ohne Klang.
fn far_region(track: usize) -> AudioRegion {
    AudioRegion {
        start_sample: 100_000_000,
        len_samples: 10,
        source_offset_samples: 0,
        gain: 1.0,
        track,
        audio: Arc::new(ClipAudio::mono(vec![0.0; 10])),
    }
}

fn hard_left() -> PlanTrack {
    PlanTrack {
        pan: -1.0,
        ..PlanTrack::default()
    }
}

/// Demo Engine mit Master 1, Plan gesetzt, noch nicht gestartet.
fn setup(p: Box<Plan>) -> (Engine, CommandSender) {
    let (e, mut tx) = demo_engine(SR as f32);
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(p).unwrap();
    (e, tx)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.to_vec()
}

fn silent(out: &[[f32; 2]]) -> bool {
    out.iter().all(|f| *f == [0.0, 0.0])
}

fn energy(out: &[[f32; 2]]) -> f32 {
    out.iter().map(|f| f[0] * f[0] + f[1] * f[1]).sum()
}

/// Erster Frame mit Klang.
fn onset(out: &[[f32; 2]]) -> Option<usize> {
    out.iter().position(|f| *f != [0.0, 0.0])
}

/// Groesster Sprung zwischen zwei Nachbarn, beide Kanaele.
fn max_step(out: &[[f32; 2]]) -> f32 {
    out.windows(2)
        .map(|w| (w[1][0] - w[0][0]).abs().max((w[1][1] - w[0][1]).abs()))
        .fold(0.0, f32::max)
}

#[test]
#[ignore = "implemented in next commit"]
fn a_note_sounds_from_its_sample_and_ends_within_the_release() {
    let mut reference: Option<Vec<[f32; 2]>> = None;
    for block in [4096usize, 1, 37, 256, 300] {
        let p = plan(
            1,
            vec![PlanTrack::default()],
            vec![on(1000, 57, 0), off(3000, 57, 0)],
        );
        let (mut e, mut tx) = setup(p);
        tx.send(Command::Play).unwrap();
        let lat = e.latency_samples();
        let total = 3000 + RELEASE + 2000 + lat;
        let out = render(&mut e, total, block);
        let start = onset(&out).expect("die Note klingt");
        assert!(
            (1000 + lat..1000 + lat + 3).contains(&start),
            "Block {block}: Beginn bei {start}, erwartet {}",
            1000 + lat
        );
        assert!(energy(&out[1000 + lat..3000 + lat]) > 1.0, "Block {block}");
        // Kein hartes Ende beim Loslassen, die Note klingt aus.
        assert!(
            energy(&out[3000 + lat..3100 + lat]) > 0.01,
            "Block {block}: kein Ausklingen"
        );
        assert!(
            silent(&out[3000 + RELEASE + lat..]),
            "Block {block}: Note haengt"
        );
        // Unabhaengig von der Blockgroesse.
        match &reference {
            None => reference = Some(out),
            Some(r) => {
                for (t, (a, b)) in r.iter().zip(out.iter()).enumerate() {
                    assert!(
                        (a[0] - b[0]).abs() < 1e-6 && (a[1] - b[1]).abs() < 1e-6,
                        "Block {block}, Frame {t}: {a:?} statt {b:?}"
                    );
                }
            }
        }
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn notes_follow_gain_pan_mute_and_solo_of_their_track() {
    let notes = |track| vec![on(0, 60, track), off(20_000, 60, track)];
    let run = |tracks: Vec<PlanTrack>, notes: Vec<NoteEvent>| {
        let (mut e, mut tx) = setup(plan(1, tracks, notes));
        tx.send(Command::Play).unwrap();
        render(&mut e, 10_000, 512)
    };
    let full = run(vec![hard_left()], notes(0));
    assert!(energy(&full) > 1.0);
    assert!(full.iter().all(|f| f[1] == 0.0), "ganz links");
    let half = run(
        vec![PlanTrack {
            gain: 0.5,
            ..hard_left()
        }],
        notes(0),
    );
    for (t, (a, b)) in full.iter().zip(half.iter()).enumerate() {
        assert!((a[0] * 0.5 - b[0]).abs() < 1e-5, "Frame {t}");
    }
    let muted = run(
        vec![PlanTrack {
            mute: true,
            ..PlanTrack::default()
        }],
        notes(0),
    );
    assert!(silent(&muted));
    // Spur 1 ist solo: die Noten von Spur 0 schweigen.
    let solo = run(
        vec![
            hard_left(),
            PlanTrack {
                solo: true,
                ..hard_left()
            },
        ],
        notes(0),
    );
    assert!(silent(&solo));
}

#[test]
#[ignore = "implemented in next commit"]
fn notes_and_regions_play_into_the_same_mix() {
    let region = AudioRegion {
        start_sample: 0,
        len_samples: 10_000,
        source_offset_samples: 0,
        gain: 1.0,
        track: 1,
        audio: Arc::new(ClipAudio::mono(
            (0..10_000)
                .map(|i| 0.1 * ((i % 50) as f32 / 50.0))
                .collect(),
        )),
    };
    let tracks = vec![hard_left(), hard_left()];
    let notes = vec![on(500, 64, 0), off(6000, 64, 0)];
    let run = |notes: Vec<NoteEvent>, regions: Vec<AudioRegion>| {
        let mut p = plan(1, tracks.clone(), notes);
        p.regions = regions;
        let (mut e, mut tx) = setup(p);
        tx.send(Command::Play).unwrap();
        render(&mut e, 10_000, 256)
    };
    let both = run(notes.clone(), vec![region.clone()]);
    let only_notes = run(notes, vec![]);
    let only_region = run(vec![], vec![region]);
    assert!(energy(&only_notes) > 1.0 && energy(&only_region) > 1.0);
    for t in 0..10_000 {
        let want = only_notes[t][0] + only_region[t][0];
        assert!((both[t][0] - want).abs() < 1e-5, "Frame {t}");
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn seek_releases_sounding_notes_quickly_without_a_click() {
    let p = plan(
        1,
        vec![PlanTrack::default()],
        vec![
            on(0, 57, 0),
            on(0, 64, 0),
            off(100_000, 57, 0),
            off(100_000, 64, 0),
            on(50_500, 60, 0),
            off(52_000, 60, 0),
        ],
    );
    let (mut e, mut tx) = setup(p);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let mut out = render(&mut e, 4800, 128);
    assert!(energy(&out[2000..4800]) > 1.0);
    tx.send(Command::Seek { tick: 50_000 }).unwrap();
    out.extend(render(&mut e, 4800, 128));
    // Der Akkord verstummt kurz nach dem Sprung, die Note bei 50_500 beginnt dort.
    assert!(
        silent(&out[4800 + CUT + lat..4800 + 500 + lat]),
        "Noten haengen nach dem Seek"
    );
    let start = onset(&out[4800 + 500 + lat..]).expect("Note nach dem Seek");
    assert!(start < 3, "Beginn {start} nach 50_500");
    let step = max_step(&out);
    assert!(step < 0.03, "groesster Sprung {step}");
}

#[test]
#[ignore = "implemented in next commit"]
fn loop_wrap_releases_notes_and_plays_them_again_from_the_start() {
    for block in [37usize, 512, 4096] {
        // Die Note laeuft ueber das Ende der Schleife hinaus. Das Ende liegt so, dass die Welle
        // dort nahe ihrer Spitze ist: hart geschnitten waere der Sprung gross.
        const END: usize = 5164;
        let mut p = plan(
            1,
            vec![PlanTrack::default()],
            vec![on(2000, 57, 0), off(9000, 57, 0)],
        );
        p.loop_range = Some((1000, END as u64));
        let (mut e, mut tx) = setup(p);
        tx.send(Command::SetLoop { on: true }).unwrap();
        tx.send(Command::Play).unwrap();
        let lat = e.latency_samples();
        let out = render(&mut e, END + 4000 + lat, block);
        assert!(energy(&out[2000 + lat..END + lat]) > 1.0, "Block {block}");
        // Nach der Naht kurz still, dann beginnt die Note wieder bei 2000.
        let again = END + 1000;
        assert!(
            silent(&out[END + CUT + lat..again + lat]),
            "Block {block}: Note haengt ueber die Naht"
        );
        let start = onset(&out[again + lat..]).expect("Note nach der Naht");
        assert!(
            start < 3,
            "Block {block}: Beginn {start} nach Frame {again}"
        );
        let step = max_step(&out);
        assert!(step < 0.03, "Block {block}: groesster Sprung {step}");
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn stop_releases_notes_and_play_does_not_restart_a_note_already_begun() {
    let p = plan(
        1,
        vec![PlanTrack::default()],
        vec![on(0, 57, 0), off(100_000, 57, 0)],
    );
    let (mut e, mut tx) = setup(p);
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 4800, 256);
    assert!(energy(&out[lat..]) > 1.0);
    tx.send(Command::Stop).unwrap();
    let out = render(&mut e, 4800, 256);
    assert!(silent(&out[CUT + lat..]), "Note haengt nach Stop");
    assert!(max_step(&out) < 0.03);
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 4800, 256);
    assert!(silent(&out), "die Note begann vor der Position");
}

#[test]
#[ignore = "implemented in next commit"]
fn plan_swap_mid_note_leaves_no_hanging_note() {
    let note = || vec![on(0, 57, 0), off(100_000, 57, 0)];
    let (mut e, mut tx) = setup(plan(1, vec![PlanTrack::default()], note()));
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let mut out = render(&mut e, 4800, 256);
    assert!(energy(&out[lat..]) > 1.0);
    // Der neue Plan hat dieselbe Note: sie begann vor der Position und startet nicht neu.
    tx.set_plan(plan(2, vec![PlanTrack::default()], note()))
        .unwrap();
    out.extend(render(&mut e, 4800, 256));
    assert!(
        silent(&out[4800 + CUT + lat..]),
        "Note haengt nach dem Tausch"
    );
    // Tausch auf einen Plan ohne Noten, waehrend eine neue Note nahe ihrer Spitze klingt.
    let mut p = plan(3, vec![PlanTrack::default()], vec![]);
    p.regions = vec![far_region(0)];
    tx.set_plan(plan(
        4,
        vec![PlanTrack::default()],
        vec![on(9700, 60, 0), off(90_000, 60, 0)],
    ))
    .unwrap();
    let before = render(&mut e, 2027, 256);
    assert!(energy(&before[300 + lat..]) > 1.0, "neue Note klingt");
    tx.set_plan(p).unwrap();
    let after = render(&mut e, 4800, 64);
    assert!(silent(&after[CUT + lat..]), "Note haengt nach dem Tausch");
    let mut all = before;
    all.extend(after);
    assert!(max_step(&all) < 0.03, "groesster Sprung {}", max_step(&all));
}

#[test]
#[ignore = "implemented in next commit"]
fn a_note_on_without_note_off_does_not_hang() {
    // Kein Aus: der Plan endet bei der Note, sie klingt mit ihrer Release aus.
    let (mut e, mut tx) = setup(plan(1, vec![PlanTrack::default()], vec![on(1000, 57, 0)]));
    tx.send(Command::Play).unwrap();
    let lat = e.latency_samples();
    let out = render(&mut e, 1000 + RELEASE + 4000 + lat, 512);
    assert!(onset(&out).is_some());
    assert!(silent(&out[1001 + RELEASE + lat..]), "Note haengt");
    // Zwei Ein derselben Tonhoehe ohne Aus dazwischen, das letzte Aus beendet beide.
    let (mut e, mut tx) = setup(plan(
        1,
        vec![PlanTrack::default()],
        vec![on(0, 57, 0), on(2000, 57, 0), off(4000, 57, 0)],
    ));
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 4000 + RELEASE + 4000 + lat, 512);
    assert!(silent(&out[4000 + RELEASE + lat..]), "Note haengt");
}

#[test]
#[ignore = "implemented in next commit"]
fn unknown_tracks_other_rates_and_many_notes_stay_safe() {
    // Spur ausserhalb des Plans und ausserhalb der Instrumente: still, ohne Panic.
    let tracks = vec![PlanTrack::default(); PLAN_NOTE_TRACKS + 2];
    let (mut e, mut tx) = setup(plan(
        1,
        tracks,
        vec![
            on(0, 60, PLAN_NOTE_TRACKS + 1),
            on(0, 61, PLAN_NOTE_TRACKS + 5),
            off(5000, 60, PLAN_NOTE_TRACKS + 1),
        ],
    ));
    tx.send(Command::Play).unwrap();
    assert!(silent(&render(&mut e, 4800, 512)));
    // Plan fuer eine andere Rate: Noten schweigen.
    let mut p = plan(1, vec![PlanTrack::default()], vec![on(0, 60, 0)]);
    p.sample_rate = 44_100;
    let (mut e, mut tx) = setup(p);
    tx.send(Command::Play).unwrap();
    assert!(silent(&render(&mut e, 4800, 512)));
    // Viele Noten in einem Block auf vielen Spuren, Tonhoehen ausserhalb von MIDI.
    let mut notes = Vec::new();
    for i in 0..2000u64 {
        let track = (i % 4) as usize;
        let pitch = (i % 200) as u8;
        notes.push(on(i, pitch, track));
        notes.push(off(i + 3, pitch, track));
    }
    let tracks = vec![
        PlanTrack {
            gain: 0.1,
            ..PlanTrack::default()
        };
        4
    ];
    let (mut e, mut tx) = setup(plan(1, tracks, notes));
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 2000 + RELEASE + 4000, 4096);
    assert!(out.iter().all(|f| f[0].is_finite() && f[1].is_finite()));
    assert!(silent(&out[2003 + RELEASE + e.latency_samples()..]));
}
