use rustdaw_model::{LaneId, ParamId, PluginRef, Rgb, Track, TrackId, TrackKind};

use super::*;
use crate::fx_presets::{clean_name, values_of};
use crate::fx_values::{defaults, normalize};

const T: InsertOwner = InsertOwner::Track(TrackId(0));

fn plugin(name: &str, instrument: bool) -> Slot {
    Slot::Plugin {
        name: name.into(),
        bypass: false,
        external: Some(PluginRef {
            id: "org.x".into(),
            path: "/p/x.clap".into(),
            instance: 7,
            instrument,
            cables: Default::default(),
        }),
        sidechain: None,
    }
}

fn project(slots: &[Slot]) -> Project {
    let mut p = Project::new("T");
    let id = p.next_track_id();
    let mut track = Track::new(id, "Lead", Rgb(1, 2, 3), TrackKind::Midi);
    track.inserts[..slots.len()].clone_from_slice(slots);
    p.tracks.push(track);
    p
}

fn names(p: &Project) -> Vec<&str> {
    let slots = p.tracks[0].inserts.iter();
    slots.map(|s| name_of(s).unwrap_or("-")).take(6).collect()
}

type Effects<'a> = &'a [(&'a str, &'a [(&'a str, f32)])];

fn chain(effects: Effects) -> Chain {
    let effect = |(effect, values): &(&str, &[(&str, f32)])| ChainEffect {
        effect: (*effect).into(),
        bypass: false,
        values: values.iter().map(|(n, v)| ((*n).into(), *v)).collect(),
    };
    Chain {
        name: "Meine".into(),
        effects: effects.iter().map(effect).collect(),
    }
}

fn lane(p: &mut Project, slot: u8) -> LaneId {
    let id = p.next_lane_id();
    let target = AutoTarget::Insert {
        track: TrackId(0),
        slot,
        param: ParamId(0),
    };
    p.tracks[0].lanes.push(AutoLane::new(id, target));
    id
}

fn plan(p: &Project, values: &FxValues, chain: &Chain) -> LoadChainEdit {
    LoadChainEdit::plan(p, values, T, chain).expect("Edit")
}

#[test]
fn loading_fills_the_slots_from_a_and_undo_brings_everything_back() {
    let mut p = project(&["EQ", "Comp", "Sat", "Gate"].map(Slot::built_in));
    let before = p.clone();
    let mut values = FxValues::default();
    values.set((T, 1), FxKind::Compressor, 0, -40.0);
    let edit = plan(
        &p,
        &values,
        &chain(&[("Comp", &[("Ratio", 9.0)]), ("Limiter", &[])]),
    );
    assert_eq!(
        edit.question().as_deref(),
        Some("Ersetzt EQ, Comp, Sat und Gate.")
    );
    assert_eq!(edit.label(), "Kette „Meine“ in Lead laden");
    edit.apply_project(&mut p);
    assert_eq!(names(&p), ["Comp", "Limiter", "-", "-", "-", "-"]);
    let to = edit.insert_values(true);
    assert_eq!(to.len(), 2);
    assert_eq!((to[0].key, to[0].values[1]), ((T, 0), 9.0));
    edit.revert_project(&mut p);
    assert_eq!(p, before);
    let from = edit.insert_values(false);
    assert_eq!(from.len(), 4);
    assert_eq!((from[1].key, from[1].values[0]), ((T, 1), -40.0));
}

#[test]
fn free_slots_need_no_question_and_plugins_are_named() {
    let values = FxValues::default();
    let new = chain(&[("EQ", &[])]);
    assert_eq!(plan(&project(&[]), &values, &new).question(), None);
    let p = project(&[Slot::built_in("EQ"), plugin("Vital", false)]);
    assert_eq!(
        plan(&p, &values, &new).question().as_deref(),
        Some("Ersetzt EQ. Entfernt das Plugin Vital.")
    );
    let p = project(&[plugin("A", false), plugin("B", false)]);
    assert_eq!(
        plan(&p, &values, &new).question().as_deref(),
        Some("Entfernt die Plugins A und B.")
    );
}

#[test]
fn an_instrument_stays_and_the_chain_follows_it() {
    let mut p = project(&[Slot::Empty, plugin("Synth", true), Slot::built_in("EQ")]);
    let edit = plan(
        &p,
        &FxValues::default(),
        &chain(&[("Comp", &[]), ("Limiter", &[])]),
    );
    assert_eq!(edit.question().as_deref(), Some("Ersetzt EQ."));
    edit.apply_project(&mut p);
    assert_eq!(names(&p), ["-", "Synth", "Comp", "Limiter", "-", "-"]);
    assert_eq!(edit.states()[0].key, (T, 2));
    let effect = ChainEffect {
        effect: "EQ".into(),
        ..ChainEffect::default()
    };
    let long = Chain {
        name: "Lang".into(),
        effects: vec![effect; 9],
    };
    let error = LoadChainEdit::plan(&p, &FxValues::default(), T, &long).unwrap_err();
    assert_eq!(error, "Die Kette braucht 9 Plätze, frei sind 8");
}

#[test]
fn lanes_never_move_to_a_foreign_knob() {
    let mut p = project(&["EQ", "Comp", "Sat"].map(Slot::built_in));
    let volume = p.next_lane_id();
    let volume_lane = AutoLane::new(volume, AutoTarget::TrackVolume(TrackId(0)));
    p.tracks[0].lanes.push(volume_lane);
    let (eq, comp, sat) = (lane(&mut p, 0), lane(&mut p, 1), lane(&mut p, 2));
    let before = p.clone();
    // A bekommt einen anderen Effekt, B denselben, C wird leer.
    let edit = plan(
        &p,
        &FxValues::default(),
        &chain(&[("Gate", &[]), ("Comp", &[])]),
    );
    assert_eq!(
        edit.question().as_deref(),
        Some("Ersetzt EQ, Comp und Sat. Eine Automation entfällt.")
    );
    edit.apply_project(&mut p);
    let ids = |p: &Project| -> Vec<LaneId> { p.tracks[0].lanes.iter().map(|l| l.id).collect() };
    assert_eq!(ids(&p), [volume, comp, sat]);
    assert!(!ids(&p).contains(&eq));
    edit.revert_project(&mut p);
    assert_eq!(p, before);
}

#[test]
fn the_master_takes_a_chain_with_its_lanes() {
    let mut p = project(&[]);
    p.master_inserts[0] = Slot::built_in("EQ");
    let id = p.next_lane_id();
    let target = AutoTarget::MasterInsert {
        slot: 0,
        param: ParamId(0),
    };
    p.master_lanes.push(AutoLane::new(id, target));
    let before = p.clone();
    let edit = LoadChainEdit::plan(
        &p,
        &FxValues::default(),
        InsertOwner::Master,
        &chain(&[("Maxi", &[])]),
    )
    .unwrap();
    edit.apply_project(&mut p);
    assert_eq!(p.master_inserts[0], Slot::built_in("Maxi"));
    assert!(p.master_lanes.is_empty());
    edit.revert_project(&mut p);
    assert_eq!(p, before);
}

#[test]
fn a_missing_track_or_effect_gives_a_reason() {
    let p = project(&[]);
    let values = FxValues::default();
    let gone = InsertOwner::Track(TrackId(9));
    assert!(LoadChainEdit::plan(&p, &values, gone, &chain(&[])).is_err());
    let error = LoadChainEdit::plan(&p, &values, T, &chain(&[("Neu", &[])])).unwrap_err();
    assert_eq!(error, "Den Effekt Neu gibt es nicht");
}

#[test]
fn capturing_keeps_bypass_and_values_and_names_what_is_missing() {
    let mut bypassed = Slot::built_in("Comp");
    if let Slot::Plugin { bypass, .. } = &mut bypassed {
        *bypass = true;
    }
    let p = project(&[Slot::Empty, bypassed, plugin("Vital", false)]);
    let mut values = FxValues::default();
    values.set((T, 1), FxKind::Compressor, 0, -40.0);
    let (saved, missing) = capture(&p, &values, T, "Meine").unwrap();
    assert_eq!(missing, ["Vital"]);
    assert_eq!(saved.effects.len(), 1);
    assert!(saved.effects[0].bypass);
    assert_eq!(saved.effects[0].values[0].1, -40.0);
    // Und wieder zurück in eine leere Spur.
    let mut empty = project(&[]);
    let edit = plan(&empty, &FxValues::default(), &saved);
    edit.apply_project(&mut empty);
    assert_eq!(edit.states()[0].values[0], -40.0);
    assert!(matches!(
        empty.tracks[0].inserts[0],
        Slot::Plugin { bypass: true, .. }
    ));

    let nothing = capture(&project(&[]), &values, T, "X").unwrap_err();
    assert_eq!(nothing, "Hier ist kein Effekt zum Speichern");
    let only = capture(&project(&[plugin("Vital", false)]), &values, T, "X").unwrap_err();
    assert_eq!(only, "Eine Kette kann nur eingebaute Effekte, nicht Vital");
}

/// Tonart und Stimmlage gehören zum Song: keine Kette speichert oder setzt sie, und eine Tonart im
/// Projekt übernimmt das Laden nicht.
#[test]
fn a_chain_never_sets_the_key() {
    let tune = FxKind::from_name("Tune").unwrap();
    let song: Vec<usize> = (0..tune.param_count())
        .filter(|i| of_the_song(tune.param(*i).unwrap().name))
        .collect();
    assert!(song.len() >= 4);
    let mut p = project(&[]);
    p.keys.push(rustdaw_model::KeyChange {
        at: rustdaw_model::Tick::ZERO,
        tonic: 9,
        mode: rustdaw_model::KeyMode::Minor,
    });
    for f in factory() {
        for (_, values) in f.effects {
            assert!(values.iter().all(|(n, _)| !of_the_song(n)), "{}", f.name);
        }
    }
    let wrong = chain(&[("Tune", &[("Grundton", 5.0), ("Tonleiter", 2.0)])]);
    let edit = plan(&p, &FxValues::default(), &wrong);
    let unset = defaults(tune);
    for i in &song {
        assert_eq!(edit.states()[0].values[*i], unset[*i]);
    }

    // Was in Tune schon eingestellt ist, bleibt beim Wechsel der Kette.
    let p = project(&["EQ", "Tune"].map(Slot::built_in));
    let mut values = FxValues::default();
    let root = song[0];
    values.set((T, 1), tune, root, 1.0);
    let edit = plan(&p, &values, &factory()[2].chain());
    assert_eq!(edit.states()[0].values[root], 1.0);
    let (saved, _) = capture(&p, &values, T, "X").unwrap();
    assert!(saved.effects[1].values.iter().all(|(n, _)| !of_the_song(n)));
}

#[test]
fn factory_chains_use_real_effects_and_knobs_within_their_range() {
    let mut seen = std::collections::BTreeSet::new();
    for f in factory() {
        assert_eq!(clean_name(f.name).as_deref(), Some(f.name));
        assert!(seen.insert(f.name), "{} doppelt", f.name);
        assert!((1..=8).contains(&f.effects.len()), "{}", f.name);
        for (effect, values) in f.effects {
            let kind = FxKind::from_name(effect).unwrap_or_else(|| panic!("{effect}"));
            let mut names = std::collections::BTreeSet::new();
            for (label, value) in *values {
                assert!(names.insert(label), "{} {effect}: {label}", f.name);
                let index = (0..kind.param_count())
                    .find(|i| kind.param_label(*i).as_deref() == Some(label));
                let index = index.unwrap_or_else(|| panic!("{} {effect}: {label}", f.name));
                let param = kind.param(index).unwrap();
                assert_eq!(normalize(&param, *value), *value, "{} {label}", f.name);
            }
        }
    }
    assert_eq!(seen.len(), 9);
}

/// Nur "Gesang hart" rastet die Noten ein.
#[test]
fn the_hard_vocal_chain_switches_tune_to_hard() {
    let tune = FxKind::from_name("Tune").unwrap();
    let mode = |name: &str| {
        let chain = factory().iter().find(|f| f.name == name).unwrap().chain();
        let edit = plan(&project(&[]), &FxValues::default(), &chain);
        let states = edit.states();
        let state = states.iter().find(|s| s.kind == tune).unwrap();
        let params = (0..tune.param_count()).filter_map(|i| tune.param(i));
        let (index, param) = (params.enumerate())
            .find(|(_, p)| p.name == "Modus")
            .unwrap();
        let crate::fx_params::Control::Choice { labels, .. } = param.control else {
            panic!("keine Wahl");
        };
        labels[param.control.choice_index(state.values[index])]
    };
    assert_eq!(mode("Gesang hart"), "Hart");
    assert_eq!(mode("Gesang Pop"), "Natürlich");
}

#[test]
fn vocal_chains_start_with_tune_and_stay_dry() {
    for f in factory() {
        let effects: Vec<&str> = f.effects.iter().map(|(e, _)| *e).collect();
        let vocal = f.name.starts_with("Gesang") || f.name == "Rap";
        let tune = effects.iter().position(|e| *e == "Tune");
        assert_eq!(tune, vocal.then_some(0), "{}", f.name);
        if vocal || f.name == "Sprache" {
            for slow in ["Atem", "Lin EQ", "Pitch"] {
                assert!(!effects.contains(&slow), "{} {slow}", f.name);
            }
        }
        for (effect, values) in f.effects {
            if ["Delay", "Bandecho", "Reverb", "Plate", "Raum"].contains(effect) {
                let kind = FxKind::from_name(effect).unwrap();
                let named: Vec<_> = values.iter().map(|(n, v)| ((*n).to_owned(), *v)).collect();
                let mix = (0..kind.param_count()).find(|i| kind.param(*i).unwrap().name == "Mix");
                assert!(values_of(kind, &named)[mix.unwrap()] < 0.2, "{}", f.name);
            }
        }
    }
}
