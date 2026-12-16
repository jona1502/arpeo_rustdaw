//! Offline Render Tests fuer die Live Werte der Plan Spuren (ADR 0019, Nachtrag "Live Mixer der
//! Plan Spuren").
//!
//! Die Quellen sind Gleichspannung, so ist der Pegel jedes Frames direkt ablesbar. Die Tempo
//! Tabelle ist `constant(1.0)`, ein Tick ist ein Sample. Alle Pegel bleiben unter der Decke des
//! Begrenzers, der Ausgang entspricht also nach dessen Latenz dem Signal.

use rustdaw_engine::{
    AudioRegion, ClipAudio, Command, CommandSender, Engine, NoteEvent, PARAM_RAMP_MS,
    PLAN_FADE_FRAMES, PLAN_MIX_TRACKS, Plan, PlanTrack, PlanTrackValue, PositionReader, TempoTable,
    demo_engine,
};
use std::sync::Arc;

const SR: u32 = 48_000;
const TOL: f32 = 1e-4;
/// Frames der Rampe, mit etwas Spielraum.
const RAMP: usize = (PARAM_RAMP_MS * SR as f32 / 1000.0) as usize + 2;
const LONG: u64 = 2_000_000;

/// Eine Gleichspannung `level` auf beiden Kanaelen ueber den ganzen Test.
fn dc(track: usize, level: f32) -> AudioRegion {
    AudioRegion {
        start_sample: 0,
        len_samples: LONG,
        source_offset_samples: 0,
        gain: 1.0,
        track,
        audio: Arc::new(ClipAudio::mono(vec![level; LONG as usize])),
    }
}

fn left() -> PlanTrack {
    PlanTrack {
        pan: -1.0,
        ..PlanTrack::default()
    }
}

fn right() -> PlanTrack {
    PlanTrack {
        pan: 1.0,
        ..PlanTrack::default()
    }
}

fn plan(id: u32, tracks: Vec<PlanTrack>, regions: Vec<AudioRegion>) -> Box<Plan> {
    let mut p = Plan::new(id, SR);
    p.tempo = TempoTable::constant(1.0);
    p.tracks = tracks;
    p.regions = regions;
    Box::new(p)
}

/// Demo Engine mit Master 1, Plan gesetzt, laeuft und ist ueber Latenz und Einblendung hinweg.
fn playing(p: Box<Plan>) -> (Engine, CommandSender, PositionReader) {
    let (mut e, mut tx) = demo_engine(SR as f32);
    let pos = e.position();
    tx.send(Command::SetMaster(1.0)).unwrap();
    tx.set_plan(p).unwrap();
    tx.send(Command::Play).unwrap();
    let settle = e.latency_samples() + PLAN_FADE_FRAMES as usize + 10;
    render(&mut e, settle, 128);
    (e, tx, pos)
}

fn render(e: &mut Engine, frames: usize, block: usize) -> Vec<[f32; 2]> {
    let mut out = vec![0.0f32; 2 * frames];
    for b in out.chunks_mut(2 * block) {
        e.render(b);
    }
    out.as_chunks::<2>().0.to_vec()
}

fn set(tx: &mut CommandSender, track: usize, value: PlanTrackValue) {
    tx.send(Command::SetPlanTrack { track, value }).unwrap();
}

fn last(out: &[[f32; 2]]) -> [f32; 2] {
    *out.last().unwrap()
}

fn close(a: f32, b: f32) -> bool {
    (a - b).abs() <= TOL
}

/// Groesster Sprung zwischen zwei Nachbarn in einem Kanal.
fn max_step(out: &[[f32; 2]], ch: usize) -> f32 {
    out.windows(2)
        .map(|w| (w[1][ch] - w[0][ch]).abs())
        .fold(0.0, f32::max)
}

#[test]
fn a_fader_move_is_heard_within_the_ramp_without_a_plan_swap() {
    for block in [1usize, 37, 256, 1000] {
        let (mut e, mut tx, pos) = playing(plan(1, vec![left()], vec![dc(0, 0.4)]));
        let before = render(&mut e, 64, block);
        assert!(close(last(&before)[0], 0.4), "{block}: {:?}", last(&before));
        set(&mut tx, 0, PlanTrackValue::Gain(0.5));
        let lat = e.latency_samples();
        let out = render(&mut e, RAMP + lat, block);
        assert!(close(last(&out)[0], 0.2), "{block}: {:?}", last(&out));
        // Kein Sprung: der groesste Schritt ist die Aenderung geteilt durch die Rampe.
        let bound = 0.2 / (RAMP as f32 - 4.0) * 1.5;
        assert!(max_step(&out, 0) <= bound, "{block}: {}", max_step(&out, 0));
        assert_eq!(pos.read().plan, 1, "kein neuer Plan");
    }
}

#[test]
fn pan_moves_live() {
    let (mut e, mut tx, _) = playing(plan(1, vec![left()], vec![dc(0, 0.4)]));
    set(&mut tx, 0, PlanTrackValue::Pan(1.0));
    let lat = e.latency_samples();
    let out = render(&mut e, RAMP + lat, 128);
    let [l, r] = last(&out);
    assert!(close(l, 0.0) && close(r, 0.4), "{l} {r}");
    assert!(max_step(&out, 1) < 0.01);
}

#[test]
fn mute_and_solo_apply_live_and_fade() {
    let (mut e, mut tx, _) = playing(plan(1, vec![left(), right()], vec![dc(0, 0.3), dc(1, 0.2)]));
    let lat = e.latency_samples();
    let wait = RAMP + lat;

    set(&mut tx, 0, PlanTrackValue::Mute(true));
    let out = render(&mut e, wait, 100);
    let [l, r] = last(&out);
    assert!(close(l, 0.0) && close(r, 0.2), "mute links: {l} {r}");
    assert!(max_step(&out, 0) < 0.01, "Mute blendet aus");

    set(&mut tx, 0, PlanTrackValue::Mute(false));
    set(&mut tx, 1, PlanTrackValue::Solo(true));
    let [l, r] = last(&render(&mut e, wait, 100));
    assert!(close(l, 0.0) && close(r, 0.2), "solo rechts: {l} {r}");

    set(&mut tx, 0, PlanTrackValue::Solo(true));
    let [l, r] = last(&render(&mut e, wait, 100));
    assert!(close(l, 0.3) && close(r, 0.2), "beide solo: {l} {r}");

    set(&mut tx, 0, PlanTrackValue::Solo(false));
    set(&mut tx, 1, PlanTrackValue::Solo(false));
    set(&mut tx, 1, PlanTrackValue::Mute(true));
    let [l, r] = last(&render(&mut e, wait, 100));
    assert!(close(l, 0.3) && close(r, 0.0), "rechts stumm: {l} {r}");
}

#[test]
fn a_track_muted_by_the_plan_can_be_unmuted_live() {
    let muted = PlanTrack {
        mute: true,
        ..left()
    };
    let (mut e, mut tx, _) = playing(plan(1, vec![muted], vec![dc(0, 0.3)]));
    assert!(close(last(&render(&mut e, 64, 64))[0], 0.0));
    set(&mut tx, 0, PlanTrackValue::Mute(false));
    let lat = e.latency_samples();
    assert!(close(last(&render(&mut e, RAMP + lat, 64))[0], 0.3));
}

#[test]
fn a_new_plan_brings_its_own_start_values() {
    // Die app schickt jeden Plan mit den aktuellen Werten des Modells (sie traegt Live Werte
    // auch in einen noch wartenden Plan ein). Mit dem Tausch gelten deshalb die Werte des Plans.
    let (mut e, mut tx, pos) = playing(plan(1, vec![left()], vec![dc(0, 0.4)]));
    set(&mut tx, 0, PlanTrackValue::Gain(0.5));
    let lat = e.latency_samples();
    assert!(close(last(&render(&mut e, RAMP + lat, 128))[0], 0.2));

    // Der neue Plan traegt denselben Wert: er bleibt, ohne Sprung.
    let same = PlanTrack {
        gain: 0.5,
        ..left()
    };
    tx.set_plan(plan(2, vec![same], vec![dc(0, 0.4)])).unwrap();
    let out = render(&mut e, RAMP + lat, 128);
    assert_eq!(pos.read().plan, 2);
    assert!(close(last(&out)[0], 0.2), "{:?}", last(&out));
    assert!(max_step(&out, 0) < 0.01);

    // Ein Plan mit anderem Wert faehrt per Rampe dorthin, Live Werte gelten danach weiter.
    let louder = PlanTrack {
        gain: 0.75,
        ..left()
    };
    tx.set_plan(plan(3, vec![louder], vec![dc(0, 0.4)]))
        .unwrap();
    let out = render(&mut e, RAMP + lat, 128);
    assert!(close(last(&out)[0], 0.3), "{:?}", last(&out));
    assert!(max_step(&out, 0) < 0.01);
    set(&mut tx, 0, PlanTrackValue::Gain(0.25));
    assert!(close(last(&render(&mut e, RAMP + lat, 128))[0], 0.1));
}

#[test]
fn live_values_reach_the_notes_of_a_track() {
    let mut p = plan(1, vec![left()], vec![]);
    p.notes = vec![
        NoteEvent {
            sample: 0,
            on: true,
            pitch: 69,
            velocity: 1.0,
            track: 0,
        },
        NoteEvent {
            sample: LONG,
            on: false,
            pitch: 69,
            velocity: 0.0,
            track: 0,
        },
    ];
    let (mut e, mut tx, _) = playing(p);
    let loud = render(&mut e, 4800, 128);
    let peak = |o: &[[f32; 2]]| o.iter().map(|f| f[0].abs()).fold(0.0, f32::max);
    assert!(peak(&loud) > 0.01, "die Note klingt");
    set(&mut tx, 0, PlanTrackValue::Gain(0.0));
    let lat = e.latency_samples();
    render(&mut e, RAMP + lat, 128);
    assert!(
        peak(&render(&mut e, 4800, 128)) < 1e-6,
        "Pegel 0 macht die Note still"
    );
    set(&mut tx, 0, PlanTrackValue::Gain(1.0));
    render(&mut e, RAMP + lat, 128);
    assert!(
        peak(&render(&mut e, 4800, 128)) > 0.01,
        "die gehaltene Note klingt wieder"
    );
}

#[test]
fn bad_values_and_unknown_tracks_change_nothing() {
    let (mut e, mut tx, _) = playing(plan(1, vec![left()], vec![dc(0, 0.4)]));
    set(&mut tx, 0, PlanTrackValue::Gain(f32::NAN));
    set(&mut tx, 0, PlanTrackValue::Pan(f32::INFINITY));
    set(&mut tx, 1, PlanTrackValue::Mute(true));
    set(&mut tx, usize::MAX, PlanTrackValue::Gain(0.0));
    let lat = e.latency_samples();
    let [l, r] = last(&render(&mut e, RAMP + lat, 128));
    assert!(close(l, 0.4) && close(r, 0.0), "{l} {r}");
    // Gain wird begrenzt wie im Plan.
    set(&mut tx, 0, PlanTrackValue::Gain(-3.0));
    assert!(close(last(&render(&mut e, RAMP + lat, 128))[0], 0.0));
}

#[test]
fn live_values_without_a_plan_do_nothing() {
    let (mut e, mut tx) = demo_engine(SR as f32);
    set(&mut tx, 0, PlanTrackValue::Gain(0.0));
    set(&mut tx, 3, PlanTrackValue::Solo(true));
    tx.send(Command::Play).unwrap();
    let out = render(&mut e, 2000, 256);
    assert!(out.iter().all(|f| f[0].is_finite() && f[1].is_finite()));
}

#[test]
fn tracks_past_the_mixer_play_with_their_plan_values() {
    let n = PLAN_MIX_TRACKS + 1;
    let mut tracks = vec![PlanTrack::default(); n];
    tracks[n - 1] = left();
    let (mut e, mut tx, _) = playing(plan(1, tracks, vec![dc(n - 1, 0.4)]));
    assert!(close(last(&render(&mut e, 64, 64))[0], 0.4));
    // Ohne Fader wirken Live Werte dort nicht.
    set(&mut tx, n - 1, PlanTrackValue::Gain(0.0));
    let lat = e.latency_samples();
    assert!(close(last(&render(&mut e, RAMP + lat, 64))[0], 0.4));
}

#[test]
fn every_plan_track_up_to_the_mixer_size_has_a_meter() {
    let (e, _tx) = demo_engine(SR as f32);
    let meters = e.meters();
    assert_eq!(meters.plan_track_count(), PLAN_MIX_TRACKS);
    assert!(meters.plan_track(PLAN_MIX_TRACKS - 1).is_some());
    assert!(meters.plan_track(PLAN_MIX_TRACKS).is_none());
    assert!(meters.take_plan_track(PLAN_MIX_TRACKS).is_none());
    // Die Spuren des Testmusters behalten ihre Plaetze.
    assert_eq!(meters.track_count(), 3);
}

#[test]
fn plan_track_meters_are_post_fader_and_follow_live_values() {
    let (mut e, mut tx, _) = playing(plan(
        1,
        vec![PlanTrack::default(), left(), right()],
        vec![dc(1, 0.4), dc(2, 0.2)],
    ));
    let meters = e.meters();
    render(&mut e, 48_000, 256);
    let one = meters.take_plan_track(1).unwrap();
    assert!(close(one.peak_l, 0.4) && close(one.peak_r, 0.0), "{one:?}");
    assert!((one.rms_l - 0.4).abs() < 0.01, "{one:?}");
    let two = meters.take_plan_track(2).unwrap();
    assert!(close(two.peak_l, 0.0) && close(two.peak_r, 0.2), "{two:?}");
    let zero = meters.take_plan_track(0).unwrap();
    assert_eq!(zero.peak_l, 0.0, "Spur ohne Inhalt");
    assert_eq!(
        meters.take_track(0).unwrap().peak_l,
        0.0,
        "Testmuster schweigt"
    );
    // Post Fader: halber Pegel live halbiert die Anzeige.
    set(&mut tx, 1, PlanTrackValue::Gain(0.5));
    render(&mut e, RAMP, 256);
    meters.take_plan_track(1);
    render(&mut e, 4800, 256);
    let half = meters.take_plan_track(1).unwrap();
    assert!(close(half.peak_l, 0.2), "{half:?}");
    // Stumm: die Anzeige faellt auf 0.
    set(&mut tx, 1, PlanTrackValue::Mute(true));
    render(&mut e, RAMP, 256);
    meters.take_plan_track(1);
    render(&mut e, 4800, 256);
    assert_eq!(meters.take_plan_track(1).unwrap().peak_l, 0.0);
}

#[test]
fn plan_track_meters_do_not_depend_on_block_size() {
    let run = |block: usize| {
        let (mut e, _tx, _) = playing(plan(1, vec![left()], vec![dc(0, 0.3)]));
        let meters = e.meters();
        render(&mut e, 10_000, block);
        meters.take_plan_track(0).unwrap()
    };
    let a = run(64);
    for block in [1usize, 37, 1000] {
        let b = run(block);
        assert!(close(a.peak_l, b.peak_l), "{block}: {a:?} {b:?}");
        assert!((a.rms_l - b.rms_l).abs() < 1e-3, "{block}: {a:?} {b:?}");
    }
}

#[test]
#[ignore = "implemented in next commit"]
fn a_note_off_while_muted_still_ends_the_note() {
    let mut p = plan(1, vec![left()], vec![]);
    p.notes = vec![
        NoteEvent {
            sample: 0,
            on: true,
            pitch: 69,
            velocity: 1.0,
            track: 0,
        },
        NoteEvent {
            sample: 20_000,
            on: false,
            pitch: 69,
            velocity: 0.0,
            track: 0,
        },
    ];
    let (mut e, mut tx, _) = playing(p);
    let peak = |o: &[[f32; 2]]| o.iter().map(|f| f[0].abs()).fold(0.0, f32::max);
    assert!(peak(&render(&mut e, 4800, 128)) > 0.01, "die Note klingt");
    set(&mut tx, 0, PlanTrackValue::Mute(true));
    // Das Aus bei 20000 faellt in die stumme Zeit, danach klingt die Note aus.
    render(&mut e, 30_000, 128);
    set(&mut tx, 0, PlanTrackValue::Mute(false));
    let lat = e.latency_samples();
    render(&mut e, RAMP + lat, 128);
    assert!(
        peak(&render(&mut e, 4800, 128)) < 1e-6,
        "die Note ist zu Ende, auch nach dem Einschalten"
    );
}

#[test]
#[ignore = "implemented in next commit"]
fn unmuting_a_playing_region_ramps_without_a_click() {
    let (mut e, mut tx, _) = playing(plan(1, vec![left(), right()], vec![dc(0, 0.4)]));
    let lat = e.latency_samples();
    let bound = 0.4 / (RAMP as f32 - 4.0) * 1.5;
    // Stumm, dann Solo einer anderen Spur, jeweils lange genug, dass der Fader auf 0 steht.
    let silence: [&[PlanTrackValue]; 2] = [&[PlanTrackValue::Mute(true)], &[]];
    for (round, quiet) in silence.iter().enumerate() {
        for &v in *quiet {
            set(&mut tx, 0, v);
        }
        if round == 1 {
            set(&mut tx, 1, PlanTrackValue::Solo(true));
        }
        let still = render(&mut e, 3 * RAMP + lat, 128);
        assert!(close(last(&still)[0], 0.0), "{round}: {:?}", last(&still));
        set(&mut tx, 0, PlanTrackValue::Mute(false));
        set(&mut tx, 1, PlanTrackValue::Solo(false));
        let out = render(&mut e, RAMP + lat, 128);
        assert!(close(last(&out)[0], 0.4), "{round}: {:?}", last(&out));
        assert!(
            max_step(&out, 0) <= bound,
            "{round}: Sprung {}",
            max_step(&out, 0)
        );
    }
}
