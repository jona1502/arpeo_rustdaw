//! Live Werte der Spuren für die Engine (ADR 0019, Nachtrag "Live Mixer der Plan Spuren").
//!
//! Der Mixer ändert Lautstärke, Pan, Mute und Solo einer Spur im Projekt, das Fenster des
//! Instruments seinen Klang (ADR 0077), die Oberfläche meldet
//! danach einen neuen Stand. Die Insert Plätze brauchen ebenfalls keinen neuen Plan, sie gehen
//! eigene Wege an die Engine ([`crate::insert_sync`]) und zählen hier nicht als Änderung, bis auf
//! die Kabel ihrer Plugins. Unterscheidet sich der nur in diesen Werten vom zuletzt gemeldeten,
//! braucht die Engine keinen neuen Plan (ein Tausch beendet gehaltene Noten): [`mix_changes`]
//! liefert stattdessen die geänderten Werte als `PlanTrackValue` je Plan Spur, die Brücke reicht
//! sie als `SetPlanTrack` an die Engine.
//!
//! Plan Spuren sind die Spuren des Projekts in derselben Reihenfolge wie im Plan Bauer
//! ([`crate::plan_build::build_plan`]), der Index im Plan ist der Index in `Project::tracks`.
//! [`plan_track_ids`] liefert dazu die `TrackId` je Index, für die Pegel der Clip Spuren.

use crate::insert_params::kind_from_name;
use crate::plan_build::{plan_cables, plan_instrument, plan_sends};
use rustdaw_engine::{InsertKind, PlanTrackValue};
use rustdaw_model::{AutoLane, AutoTarget, Project, Slot, TrackId};

/// Die `TrackId` jeder Plan Spur, Index wie `Plan::tracks`.
pub fn plan_track_ids(project: &Project) -> Vec<TrackId> {
    project.tracks.iter().map(|t| t.id).collect()
}

/// Die Live Werte, die von `old` zu `new` geändert sind, je Plan Spur, wenn sich die beiden
/// Projekte nur in Lautstärke, Pan, Mute, Solo, Klang des Instruments und Insert Plätzen von
/// Spuren unterscheiden
/// (Inserts ergeben keinen Wert). Was man nicht hört ([`Project::adopt_silent`]), zählt
/// ebenfalls nicht. `None`, wenn sich
/// noch etwas anderes geändert hat, dann braucht die Engine einen neuen Plan. Je Spur in der
/// Reihenfolge Pegel, Pan, Mute, Solo, Pegel linear wie im Plan Bauer.
///
/// Automation Lanes (ADR 0040) hängen am Plan: wechselt die Art eines Effekts unter einer Insert
/// Lane, oder schaltet ein Send um, dessen Pegel eine Lane führt (sie ersetzt den Pegel, auch
/// den Wert 0 des Stumm), braucht die Engine einen neuen Plan (`None`).
pub fn mix_changes(old: &Project, new: &Project) -> Option<Vec<(usize, PlanTrackValue)>> {
    if old.tracks.len() != new.tracks.len() {
        return None;
    }
    // Alles außer den Mixer Werten muss gleich sein, auch Felder, die später dazukommen.
    let mut rest = new.clone();
    for (t, o) in rest.tracks.iter_mut().zip(&old.tracks) {
        t.volume_db = o.volume_db;
        t.pan = o.pan;
        t.mute = o.mute;
        t.solo = o.solo;
        t.inserts.clone_from(&o.inserts);
        // Sends vergleicht die Schleife unten über ihre Plan Sends (Pegel, Mute und Panorama sind
        // Live Werte, Sends ohne Wirkung brauchen nichts).
        t.sends = o.sends;
        // Der Klang des Instruments ist ein Live Wert, die Noten laufen dabei weiter.
        t.instrument.clone_from(&o.instrument);
    }
    // Was man nicht hört (Marker, Eingangswahl, Einfrieren, Takes), braucht keinen Plan.
    rest.adopt_silent(old);
    // Die Master Plätze gehen eigene Wege (`master_sync`), sie brauchen keinen Plan, solange
    // keine Master Lane an der Art ihres Effekts hängt.
    rest.master_inserts.clone_from(&old.master_inserts);
    if rest != *old || kinds_under_lane(&old.master_lanes, &old.master_inserts, &new.master_inserts)
    {
        return None;
    }
    // Kabel der Plugins stehen im Plan.
    if plan_cables(old) != plan_cables(new) {
        return None;
    }
    let mut values = Vec::new();
    for (i, (o, n)) in old.tracks.iter().zip(&new.tracks).enumerate() {
        if o.volume_db != n.volume_db {
            values.push((i, PlanTrackValue::Gain(db_to_gain(n.volume_db))));
        }
        if o.pan != n.pan {
            values.push((i, PlanTrackValue::Pan(n.pan)));
        }
        if o.mute != n.mute {
            values.push((i, PlanTrackValue::Mute(n.mute)));
        }
        if kinds_under_lane(&o.lanes, &o.inserts, &n.inserts) {
            return None;
        }
        if o.sends
            .iter()
            .zip(&n.sends)
            .enumerate()
            .any(|(slot, (a, b))| a.mute != b.mute && send_lane(&o.lanes, slot))
        {
            return None;
        }
        if o.solo != n.solo {
            values.push((i, PlanTrackValue::Solo(n.solo)));
        }
        let instrument = plan_instrument(n);
        if plan_instrument(o) != instrument {
            values.push((i, PlanTrackValue::Instrument(instrument)));
        }
        // Gleiche Plan Sends bis auf den Pegel: ein Live Wert je Platz. Ändert sich, welche
        // Sends es im Plan gibt (Ziel, Abgriff, angelegt, entfernt), braucht die Engine einen
        // neuen Plan.
        let (os, ns) = (plan_sends(old, o), plan_sends(new, n));
        for (slot, (a, b)) in os.iter().zip(&ns).enumerate() {
            match (a, b) {
                (Some(a), Some(b)) if a.target == b.target && a.pre_fader == b.pre_fader => {
                    if a.level != b.level {
                        values.push((i, PlanTrackValue::SendLevel(slot, b.level)));
                    }
                    if a.pan != b.pan {
                        values.push((i, PlanTrackValue::SendPan(slot, b.pan)));
                    }
                }
                (None, None) => {}
                _ => return None,
            }
        }
    }
    Some(values)
}

/// Ob die Art eines Effekts in einem Platz wechselt, auf den eine Insert Lane aus `lanes` zielt.
fn kinds_under_lane(lanes: &[AutoLane], old: &[Slot], new: &[Slot]) -> bool {
    let kind = |s: &Slot| -> Option<InsertKind> {
        match s {
            Slot::Plugin {
                external: Some(plugin),
                ..
            } => Some(InsertKind::External(plugin.instance)),
            Slot::Plugin { name, .. } => kind_from_name(name),
            Slot::Empty => None,
        }
    };
    lanes.iter().any(|l| {
        let slot = match l.target {
            AutoTarget::Insert { slot, .. } | AutoTarget::MasterInsert { slot, .. } => {
                usize::from(slot)
            }
            _ => return false,
        };
        old.get(slot).map(kind) != new.get(slot).map(kind)
    })
}

/// Ob eine Lane aus `lanes` den Pegel des Sends auf dem Platz `slot` führt.
fn send_lane(lanes: &[AutoLane], slot: usize) -> bool {
    lanes
        .iter()
        .any(|l| matches!(l.target, AutoTarget::Send { slot: s, .. } if usize::from(s) == slot))
}

/// Dezibel in lineare Verstärkung, dieselbe Rechnung wie im Plan Bauer (ein Test vergleicht).
fn db_to_gain(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plan_build::build_plan;
    use rustdaw_model::{Clip, ClipContent, ClipId, Rgb, Slot, Tick, Track, TrackKind};

    fn project() -> Project {
        let mut p = Project::new("t");
        for (id, name) in [(4, "a"), (1, "b"), (7, "c")] {
            p.tracks.push(Track::new(
                TrackId(id),
                name,
                Rgb(1, 2, 3),
                TrackKind::Audio,
            ));
        }
        p
    }

    /// Kabel stehen im Plan, die anderen Insert Änderungen nicht.
    #[test]
    fn a_plugin_cable_needs_a_new_plan() {
        let wired = |slot: usize, sidechain| {
            let mut p = project();
            p.tracks[1].inserts[slot] = Slot::Plugin {
                name: "P".to_owned(),
                bypass: false,
                external: Some(rustdaw_model::PluginRef {
                    id: "a.b".to_owned(),
                    path: "/x.clap".into(),
                    instance: 1,
                    instrument: false,
                    cables: Box::new(rustdaw_model::PluginCables {
                        sidechain,
                        ..Default::default()
                    }),
                }),
            };
            p
        };
        let (plain, keyed) = (wired(2, None), wired(2, Some(TrackId(4))));
        assert_eq!(mix_changes(&project(), &plain), Some(vec![]));
        assert_eq!(mix_changes(&plain, &keyed), None);
        assert_eq!(mix_changes(&keyed, &wired(3, Some(TrackId(4)))), None);
        assert_eq!(mix_changes(&keyed, &project()), None, "entfernt");
        assert_eq!(
            mix_changes(&plain, &wired(2, Some(TrackId(99)))),
            Some(vec![])
        );
    }

    #[test]
    fn ids_follow_the_order_of_the_plan_tracks() {
        let mut p = project();
        p.tracks[1].volume_db = -6.0;
        let plan = build_plan(1, 48_000, &p, &[], |_| None);
        let ids = plan_track_ids(&p);
        assert_eq!(ids, vec![TrackId(4), TrackId(1), TrackId(7)]);
        assert_eq!(ids.len(), plan.tracks.len());
    }

    #[test]
    fn a_mixer_change_gives_the_values_of_the_plan_builder() {
        let old = project();
        let mut new = old.clone();
        new.tracks[1].volume_db = -6.0;
        new.tracks[2].pan = -0.5;
        new.tracks[0].mute = true;
        new.tracks[2].solo = true;
        let changes = mix_changes(&old, &new).expect("nur Mixer Werte");
        let plan = build_plan(1, 48_000, &new, &[], |_| None);
        assert_eq!(
            changes,
            vec![
                (0, PlanTrackValue::Mute(true)),
                (1, PlanTrackValue::Gain(plan.tracks[1].gain)),
                (2, PlanTrackValue::Pan(-0.5)),
                (2, PlanTrackValue::Solo(true)),
            ]
        );
    }

    #[test]
    fn a_turned_knob_of_the_instrument_is_a_live_value() {
        use rustdaw_model::{Instrument, InstrumentKind};
        let mut old = project();
        old.tracks[2].kind = TrackKind::Midi;
        let mut new = old.clone();
        let saw = Instrument {
            kind: InstrumentKind::Synth,
            values: vec![2.0],
        };
        new.tracks[2].instrument = Some(saw.clone());
        let plan = build_plan(1, 48_000, &new, &[], |_| None);
        let sound = plan.tracks[2].instrument;
        assert!(sound.is_some());
        assert_eq!(
            mix_changes(&old, &new),
            Some(vec![(2, PlanTrackValue::Instrument(sound))])
        );
        assert_eq!(
            mix_changes(&new, &old),
            Some(vec![(2, PlanTrackValue::Instrument(None))]),
            "zurück zur Vorgabe"
        );
        // Eine Audio Spur spielt keines.
        new.tracks[2].instrument = None;
        new.tracks[0].instrument = Some(saw);
        assert_eq!(mix_changes(&old, &new), Some(Vec::new()));
    }

    #[test]
    fn a_marker_edit_needs_no_new_plan() {
        let old = project();
        let mut new = old.clone();
        new.markers.add(Tick(960));
        assert_eq!(mix_changes(&old, &new), Some(Vec::new()), "gesetzt");
        let mut moved = new.clone();
        let id = moved.markers.all()[0].id;
        assert!(moved.markers.move_to(id, Tick(1920)));
        assert_eq!(mix_changes(&new, &moved), Some(Vec::new()), "verschoben");
        assert!(moved.markers.rename(id, "Refrain"));
        assert_eq!(mix_changes(&new, &moved), Some(Vec::new()), "umbenannt");
        assert_eq!(mix_changes(&new, &old), Some(Vec::new()), "gelöscht");
    }

    #[test]
    fn an_input_choice_needs_no_new_plan() {
        let old = project();
        let mut new = old.clone();
        new.tracks[1].input = Some(rustdaw_model::InputChannels::Mono(1));
        assert_eq!(mix_changes(&old, &new), Some(Vec::new()));
    }

    #[test]
    fn the_frozen_state_needs_no_new_plan() {
        let old = project();
        let mut new = old.clone();
        new.tracks[1].frozen = Some(rustdaw_model::FrozenTrack {
            path: "/a.wav".into(),
            hash: 1,
            bpm: 120.0,
            frames: 10,
            sample_rate: 48_000,
        });
        assert_eq!(mix_changes(&old, &new), Some(Vec::new()));
        new.tracks[1].clips.push(Clip {
            comp_of: None,
            id: ClipId(1),
            start: Tick(0),
            length: Tick(960),
            offset: Tick(0),
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        });
        assert_eq!(mix_changes(&old, &new), None, "Klang geändert");
    }

    #[test]
    fn takes_need_no_new_plan_but_their_clips_do() {
        use rustdaw_model::{Take, TakeGroup};
        let mut old = project();
        let id = old.next_clip_id();
        old.tracks[0].clips.push(Clip {
            id,
            start: Tick(0),
            length: Tick(960),
            offset: Tick(0),
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
            comp_of: None,
        });
        let mut new = old.clone();
        let group = new.next_take_group_id();
        let take = new.next_take_id();
        new.tracks[0].take_groups.push(TakeGroup {
            id: group,
            start: Tick(0),
            length: Tick(960),
            takes: vec![Take {
                id: take,
                name: "Take 1".into(),
                asset: rustdaw_model::AssetId(1),
                offset: Tick(0),
                lead: Tick(0),
                length: Tick(960),
                gain_db: 0.0,
            }],
            comp: Vec::new(),
        });
        new.tracks[0].clips[0].comp_of = Some(group);
        assert_eq!(mix_changes(&old, &new), Some(Vec::new()));
        new.tracks[0].clips[0].length = Tick(480);
        assert_eq!(mix_changes(&old, &new), None);
    }

    #[test]
    fn chords_and_keys_need_no_new_plan() {
        use rustdaw_model::{KeyChange, KeyMode};
        let old = project();
        let mut new = old.clone();
        new.insert_chord(Tick(0), Tick(960), None);
        new.set_key(KeyChange {
            at: Tick(0),
            tonic: 2,
            mode: KeyMode::Minor,
        });
        assert!(!new.chords.is_empty() && !new.keys.is_empty());
        assert_eq!(mix_changes(&old, &new), Some(Vec::new()));
    }

    #[test]
    fn sections_and_idle_pads_need_no_new_plan_but_the_played_one_does() {
        use rustdaw_model::{PadItem, ScratchPad, Section};
        let old = project();
        let mut new = old.clone();
        let section = new.next_section_id();
        new.sections.push(Section {
            id: section,
            name: "Refrain".into(),
            start: Tick(0),
            length: Tick(960),
            color: rustdaw_model::Rgb(0, 0, 0),
        });
        let pad = new.next_pad_id();
        new.pads.push(ScratchPad {
            id: pad,
            name: "Idee".into(),
            items: Vec::new(),
        });
        assert_eq!(mix_changes(&old, &new), Some(Vec::new()));

        new.active_pad = Some(pad);
        assert_eq!(mix_changes(&old, &new), None, "Pad gewählt");
        let playing = new.clone();
        new.pads[0].name = "Anders".into();
        new.pads[0].items.push(PadItem { section, repeat: 1 });
        assert_eq!(mix_changes(&playing, &new), None, "gespieltes Pad geändert");
        let mut other = playing.clone();
        let idle = other.next_pad_id();
        other.pads.push(ScratchPad {
            id: idle,
            name: "Zweite".into(),
            items: Vec::new(),
        });
        assert_eq!(mix_changes(&playing, &other), Some(Vec::new()));
        other.sections[0].length = Tick(480);
        assert_eq!(
            mix_changes(&playing, &other),
            None,
            "Quelle des Pads geändert"
        );
    }

    #[test]
    fn a_new_source_tempo_needs_a_new_plan() {
        use rustdaw_model::{Warp, WarpQuality};
        let mut old = project();
        let id = old.next_clip_id();
        old.tracks[0].clips.push(Clip {
            id,
            start: Tick(0),
            length: Tick(960),
            offset: Tick(0),
            name: String::new(),
            color: None,
            content: ClipContent::Audio {
                asset: rustdaw_model::AssetId(1),
                gain_db: 0.0,
                fades: rustdaw_model::Fades::default(),
                warp: None,
            },
            comp_of: None,
        });
        let mut new = old.clone();
        if let ClipContent::Audio { warp, .. } = &mut new.tracks[0].clips[0].content {
            *warp = Warp::new(100.0, true, WarpQuality::Beats);
        }
        assert_eq!(mix_changes(&old, &new), None);
    }

    #[test]
    fn an_unchanged_project_gives_no_values() {
        let p = project();
        assert_eq!(mix_changes(&p, &p.clone()), Some(Vec::new()));
    }

    #[test]
    fn an_insert_change_needs_no_new_plan_and_gives_no_values() {
        let old = project();
        let mut new = old.clone();
        new.tracks[1].inserts[3] = rustdaw_model::Slot::Plugin {
            name: "EQ".into(),
            bypass: true,
            external: None,
        };
        assert_eq!(mix_changes(&old, &new), Some(Vec::new()));
        new.tracks[0].pan = 0.5;
        assert_eq!(
            mix_changes(&old, &new),
            Some(vec![(0, PlanTrackValue::Pan(0.5))])
        );
    }

    #[test]
    fn any_other_change_needs_a_new_plan() {
        let old = project();
        let mut clip = old.clone();
        clip.tracks[0].clips.push(Clip {
            comp_of: None,
            id: ClipId(1),
            start: Tick(0),
            length: Tick(960),
            offset: Tick::ZERO,
            name: "c".into(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        });
        let mut added = old.clone();
        added
            .tracks
            .push(Track::new(TrackId(9), "d", Rgb(0, 0, 0), TrackKind::Audio));
        let mut moved = old.clone();
        moved.tracks.swap(0, 1);
        let mut looped = old.clone();
        looped.loop_range = Some((Tick(0), Tick(960)));
        let mut both = old.clone();
        both.tracks[0].volume_db = -3.0;
        both.loop_range = Some((Tick(0), Tick(960)));
        let mut routed = old.clone();
        routed.tracks[0].output = Some(TrackId(1));
        for (what, new) in [
            ("Ausgang", routed),
            ("Clip", clip),
            ("Spur", added),
            ("Reihenfolge", moved),
            ("Schleife", looped),
            ("Mixer und Schleife", both),
        ] {
            assert_eq!(mix_changes(&old, &new), None, "{what}");
        }
    }

    #[test]
    fn send_level_and_mute_are_live_values_and_structure_needs_a_plan() {
        use rustdaw_model::Send;
        let mut old = project();
        old.tracks[2].kind = TrackKind::Bus;
        let bus = old.tracks[2].id;
        old.tracks[0].sends[1] = Send {
            target: Some(bus),
            level_db: -6.0,
            ..Send::default()
        };
        let plan_of = |p: &Project| build_plan(1, 48_000, p, &[], |_| None);
        // Pegel und Mute: ein Wert je Platz, linear wie im Plan Bauer.
        let mut new = old.clone();
        new.tracks[0].sends[1].level_db = -12.0;
        let plan = plan_of(&new);
        assert_eq!(
            mix_changes(&old, &new),
            Some(vec![(
                0,
                PlanTrackValue::SendLevel(1, plan.tracks[0].sends[1].unwrap().level)
            )])
        );
        new.tracks[0].sends[1].mute = true;
        assert_eq!(
            mix_changes(&old, &new),
            Some(vec![(0, PlanTrackValue::SendLevel(1, 0.0))])
        );
        // Das Panorama ist ein Live Wert je Platz.
        let mut panned = old.clone();
        panned.tracks[0].sends[1].pan = 0.5;
        assert_eq!(
            mix_changes(&old, &panned),
            Some(vec![(0, PlanTrackValue::SendPan(1, 0.5))])
        );
        // Anlegen, Entfernen, Ziel und Abgriff ändern den Plan.
        let mut created = old.clone();
        created.tracks[0].sends[2] = old.tracks[0].sends[1];
        let mut removed = old.clone();
        removed.tracks[0].sends[1] = Send::default();
        let mut pre = old.clone();
        pre.tracks[0].sends[1].pre_fader = true;
        for (what, p) in [("anlegen", created), ("entfernen", removed), ("Pre", pre)] {
            assert_eq!(mix_changes(&old, &p), None, "{what}");
        }
        // Ein Send auf eine Spur, die kein Bus ist, kommt nie in den Plan: kein Wert, kein Plan.
        let mut dead = old.clone();
        dead.tracks[0].sends[3] = Send {
            target: Some(dead.tracks[1].id),
            ..Send::default()
        };
        assert_eq!(mix_changes(&old, &dead), Some(Vec::new()));
    }

    #[test]
    fn master_inserts_alone_need_neither_a_plan_nor_live_values() {
        // Die Master Plätze gehen eigene Wege (`master_sync`), ein neuer Plan wäre nur ein
        // Tausch ohne Grund.
        let old = project();
        let mut new = old.clone();
        new.master_inserts[0] = rustdaw_model::Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: None,
        };
        assert_eq!(mix_changes(&old, &new), Some(Vec::new()));
        new.tracks[1].pan = 0.5;
        assert_eq!(
            mix_changes(&old, &new),
            Some(vec![(1, PlanTrackValue::Pan(0.5))])
        );
    }

    #[test]
    fn lanes_on_sends_and_inserts_need_a_plan_when_their_ground_moves() {
        use rustdaw_model::{AutoLane, AutoTarget, LaneId, ParamId, Send};
        let mut old = project();
        old.tracks[2].kind = TrackKind::Bus;
        let bus = old.tracks[2].id;
        old.tracks[0].sends[1] = Send {
            target: Some(bus),
            ..Send::default()
        };
        old.tracks[0].inserts[2] = Slot::Plugin {
            name: "Limiter".into(),
            bypass: false,
            external: None,
        };
        // Ohne Lanes sind Stumm und Effektwechsel Live Sache.
        let mut muted = old.clone();
        muted.tracks[0].sends[1].mute = true;
        let mut swapped = old.clone();
        swapped.tracks[0].inserts[2] = Slot::Plugin {
            name: "Comp".into(),
            bypass: false,
            external: None,
        };
        assert!(mix_changes(&old, &muted).is_some());
        assert!(mix_changes(&old, &swapped).is_some());
        // Mit Lanes auf dem Send und dem Platz braucht die Engine einen Plan.
        let id = old.tracks[0].id;
        old.tracks[0].lanes = vec![
            AutoLane::new(LaneId(1), AutoTarget::Send { track: id, slot: 1 }),
            AutoLane::new(
                LaneId(2),
                AutoTarget::Insert {
                    track: id,
                    slot: 2,
                    param: ParamId(0),
                },
            ),
        ];
        let (mut muted, mut swapped) = (muted, swapped);
        muted.tracks[0].lanes = old.tracks[0].lanes.clone();
        swapped.tracks[0].lanes = old.tracks[0].lanes.clone();
        assert_eq!(mix_changes(&old, &muted), None);
        assert_eq!(mix_changes(&old, &swapped), None);
        // Bypass ändert die Art nicht, der Pegel des Sends bleibt ein Live Wert (ohne Wirkung,
        // solange die Lane ihn ersetzt).
        let mut bypass = old.clone();
        bypass.tracks[0].inserts[2] = Slot::Plugin {
            name: "Limiter".into(),
            bypass: true,
            external: None,
        };
        bypass.tracks[0].sends[1].level_db = -3.0;
        assert!(mix_changes(&old, &bypass).is_some());
        // Eine Lane auf einen anderen Platz hält die Plätze nicht fest.
        let mut other = old.clone();
        other.tracks[0].inserts[5] = swapped.tracks[0].inserts[2].clone();
        assert!(mix_changes(&old, &other).is_some());
        // Master: ein Effektwechsel unter einer Master Lane braucht einen Plan.
        let mut master_old = project();
        master_old.master_lanes = vec![AutoLane::new(
            LaneId(3),
            AutoTarget::MasterInsert {
                slot: 4,
                param: ParamId(0),
            },
        )];
        let mut master_new = master_old.clone();
        master_new.master_inserts[4] = Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: None,
        };
        assert_eq!(mix_changes(&master_old, &master_new), None);
        master_new.master_inserts[4] = Slot::Empty;
        master_new.master_inserts[1] = Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: None,
        };
        assert!(mix_changes(&master_old, &master_new).is_some());
    }
}
