//! Tests der Zuweisungen, der weichen Übernahme und der Bewegungen.

use super::*;
use rustdaw_model::{PluginRef, Project, Rgb, Slot, Track, TrackKind};

const T: TrackId = TrackId(4);
const EQ: ControlTarget = ControlTarget::Effect {
    key: (InsertOwner::Track(T), 2),
    kind: FxKind::Eq,
    index: 0,
};

fn cc(number: u8) -> MidiControl {
    MidiControl::new(0, number).unwrap()
}

fn slot(name: &str, external: Option<PluginRef>) -> Slot {
    Slot::Plugin {
        name: name.into(),
        bypass: false,
        external,
        sidechain: None,
    }
}

fn project() -> Project {
    let mut p = Project::new("T");
    p.tracks
        .push(Track::new(T, "Bass", Rgb(1, 2, 3), TrackKind::Audio));
    p.tracks[0].inserts[2] = slot("EQ", None);
    p
}

#[test]
fn only_real_controllers_exist_and_channels_count_from_one() {
    assert_eq!(cc(21).to_string(), "CC 21, Kanal 1");
    let pitch = MidiControl::new(15, PITCH).unwrap();
    assert_eq!(pitch.to_string(), "Pitch Rad, Kanal 16");
    assert!(MidiControl::new(16, 1).is_none());
    assert!(MidiControl::new(0, 123).is_none());
    assert!(MidiControl::new(0, 128).is_none());
}

#[test]
fn one_controller_leads_one_target_and_the_other_way_round() {
    let mut map = MidiMap::default();
    let (volume, pan) = (ControlTarget::TrackVolume(T), ControlTarget::TrackPan(T));
    map.assign(cc(9), volume);
    map.assign(cc(7), pan);
    assert_eq!(map.entries(), [(cc(7), pan), (cc(9), volume)]);
    map.assign(cc(7), volume);
    assert_eq!(map.entries(), [(cc(7), volume)]);
    assert_eq!(map.control_of(volume), Some(cc(7)));
    assert_eq!(map.target_of(cc(9)), None);
    assert!(map.release(volume));
    assert!(!map.release(volume));
    assert!(map.is_empty());
}

#[test]
fn a_target_exists_only_with_its_track_and_the_same_effect() {
    let mut p = project();
    assert!(EQ.exists(&p));
    assert!(ControlTarget::TrackPan(T).exists(&p));
    assert!(!ControlTarget::TrackVolume(TrackId(5)).exists(&p));
    let beyond = ControlTarget::Effect {
        key: (InsertOwner::Track(T), 2),
        kind: FxKind::Eq,
        index: 9999,
    };
    assert!(!beyond.exists(&p));
    let mut map = MidiMap::default();
    map.assign(cc(1), EQ);
    map.assign(cc(2), ControlTarget::MasterVolume);
    p.tracks[0].inserts[2] = slot("Comp", None);
    assert!(!EQ.exists(&p));
    assert_eq!(map.existing(&p).entries().len(), 1);
    assert_eq!(map.entries().len(), 2, "ruht nur");
}

#[test]
fn a_plugin_is_found_by_its_instance_in_any_slot() {
    let target = ControlTarget::Plugin {
        instance: 77,
        param: 3,
    };
    let mut p = project();
    assert!(!target.exists(&p));
    let plugin = PluginRef {
        id: "hall".into(),
        path: "/hall.clap".into(),
        instance: 77,
        instrument: false,
        cables: Default::default(),
    };
    p.master_inserts[4] = slot("Hall", Some(plugin));
    assert!(target.exists(&p));
    p.master_inserts.swap(4, 1);
    assert!(target.exists(&p), "der Platz zählt nicht");
    assert_eq!(
        target.label(&p, |_, _| None).unwrap(),
        "Master · Insert B · Hall · Parameter 3"
    );
    let named = target.label(&p, |i, id| Some(format!("{i}/{id}"))).unwrap();
    assert!(named.ends_with("· 77/3"), "{named}");
}

#[test]
fn labels_name_track_effect_and_knob() {
    let p = project();
    let label = |t: ControlTarget| t.label(&p, |_, _| None);
    assert_eq!(
        label(ControlTarget::TrackVolume(T)).unwrap(),
        "Bass · Lautstärke"
    );
    assert_eq!(
        label(ControlTarget::MasterVolume).unwrap(),
        "Master · Lautstärke"
    );
    let eq = label(EQ).unwrap();
    assert!(eq.starts_with("Bass · Insert C · EQ · "), "{eq}");
    assert_eq!(label(ControlTarget::TrackPan(TrackId(9))), None);
}

const NO_LAG: Duration = Duration::ZERO;

#[test]
fn a_controller_takes_over_only_after_crossing_the_value() {
    let now = Instant::now();
    let mut p = Pickup::default();
    assert!(!p.follow(0.1, 0.5, now, NO_LAG), "springt nicht");
    assert!(!p.follow(0.4, 0.5, now, NO_LAG));
    assert!(p.follow(0.6, 0.5, now, NO_LAG), "gekreuzt");
    p.wrote(0.6, now);
    assert!(p.follow(0.9, 0.6, now, NO_LAG), "führt weiter");
    p.wrote(0.9, now);
    // Die Maus hat den Regler bewegt.
    assert!(!p.follow(0.8, 0.2, now, NO_LAG));
    assert!(p.follow(0.2, 0.2, now, NO_LAG), "getroffen");
}

#[test]
fn a_learned_controller_starts_from_its_position() {
    let now = Instant::now();
    let mut p = Pickup::at(0.9);
    assert!(!p.follow(0.7, 0.5, now, NO_LAG));
    assert!(p.follow(0.3, 0.5, now, NO_LAG), "von oben gekreuzt");
}

#[test]
fn a_stepped_target_does_not_lose_its_controller() {
    let now = Instant::now();
    let mut p = Pickup::at(0.0);
    assert!(p.follow(0.3, 0.0, now, NO_LAG));
    p.wrote(0.5, now);
    assert!(p.follow(0.35, 0.5, now, NO_LAG));
}

#[test]
fn a_late_answer_of_a_plugin_is_no_foreign_move() {
    let now = Instant::now();
    let lag = Duration::from_millis(300);
    let mut p = Pickup::at(0.5);
    p.wrote(0.5, now);
    assert!(p.follow(0.7, 0.4, now + lag / 2, lag));
    p.wrote(0.7, now);
    assert!(!p.follow(0.8, 0.4, now + lag * 2, lag));
}

#[test]
fn fader_and_pan_share_the_curve_of_the_sliders() {
    assert!((level_frac(level_at(0.4)) - 0.4).abs() < 1.0e-4);
    assert_eq!(level_at(0.0), f32::NEG_INFINITY);
    assert_eq!((pan_at(0.0), pan_at(0.5), pan_at(1.0)), (-1.0, 0.0, 1.0));
    assert_eq!(pan_frac(0.0), 0.5);
}

#[test]
fn each_movement_is_one_gesture_even_with_two_hands() {
    let t0 = Instant::now();
    let (a, b) = (ControlTarget::TrackVolume(T), ControlTarget::TrackPan(T));
    let mut g = Gestures::default();
    g.note(a, "Bass", 0.0, -1.0, t0);
    g.note(b, "Bass", 0.0, 0.2, t0);
    g.note(a, "Bass", -1.0, -2.0, t0 + GESTURE_IDLE / 2);
    let done = g.take_idle(t0 + GESTURE_IDLE);
    assert_eq!(done.len(), 1, "nur Pan ruht");
    assert_eq!((done[0].target, done[0].from, done[0].to), (b, 0.0, 0.2));
    let rest = g.take_all();
    assert_eq!((rest[0].from, rest[0].to), (0.0, -2.0));
    assert!(g.take_all().is_empty());
    g.note(a, "Bass", -2.0, -3.0, t0);
    g.note(a, "Bass", -3.0, -2.0, t0);
    assert!(g.take_all().is_empty(), "am Ende wie am Anfang");
}

#[test]
fn learning_takes_the_first_clear_move() {
    let cc = |n| MidiControl::new(0, n).unwrap();
    let at = |n, step: u8| ControlMove {
        control: cc(n),
        value: f32::from(step) / 127.0,
    };
    // CC 7 stand zuletzt bei 50.
    let start = || Learn::new([(cc(7), 50.0 / 127.0)]);
    let mut learn = start();
    assert_eq!(learn.pick(&[at(7, 52), at(9, 80), at(9, 82)]), None);
    assert_eq!(learn.pick(&[at(9, 83), at(7, 53)]), Some(at(9, 83)));
    assert_eq!(start().pick(&[at(7, 47)]), Some(at(7, 47)), "Stand bekannt");
    // Langsam geht auch: es zählt der Weg seit dem Anfang.
    let mut learn = start();
    assert_eq!(learn.pick(&[at(9, 10)]), None);
    assert_eq!(learn.pick(&[at(9, 11)]), None);
    assert_eq!(learn.pick(&[at(9, 12)]), None);
    assert_eq!(learn.pick(&[at(9, 13)]), Some(at(9, 13)));
}

#[test]
fn learning_takes_buttons_with_their_first_press() {
    let control = MidiControl::new(0, 20).unwrap();
    let press = ControlMove {
        control,
        value: 1.0,
    };
    assert_eq!(Learn::default().pick(&[press]), Some(press), "unbekannt");
    // Eine Taste, die nur 127 sendet, stand schon dort.
    let mut learn = Learn::new([(control, 1.0)]);
    assert_eq!(learn.pick(&[press]), Some(press));
    let mut learn = Learn::new([(control, 0.0)]);
    assert_eq!(learn.pick(&[press]), Some(press));
    // Ein Fader, der oben zittert, ist keine Taste.
    let mut learn = Learn::new([(control, 1.0)]);
    let below = ControlMove {
        control,
        value: 126.0 / 127.0,
    };
    for _ in 0..3 {
        assert_eq!(learn.pick(&[below]), None);
        assert_eq!(learn.pick(&[press]), None);
    }
}
