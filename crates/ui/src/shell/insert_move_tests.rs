//! Reglerwerte, Fenster und Automation wandern mit ihrem Effekt, auch über Undo und Redo.

use gpui::{TestAppContext, VisualTestContext};
use rustdaw_model::{AutoLane, ParamId, Track};

use super::*;
use crate::fx_values::defaults;
use crate::fxdrop::{FxDrag, FxOwner, FxSource, FxTarget};
use crate::link::RecordingLink;
use crate::mock::demo_rows;
use crate::song::inserts::{ChipAction, action_edit};

const COMP: FxKind = FxKind::Compressor;
const LIMITER: FxKind = FxKind::Limiter;

struct Setup<'a> {
    shell: Entity<Shell>,
    probe: RecordingLink,
    track: TrackId,
    cx: &'a mut VisualTestContext,
}

/// Demo Projekt, in dem die erste Spur (mit `bus` eine Bus Spur) die Effekte `effects` ab Platz A trägt.
fn setup<'a>(cx: &'a mut TestAppContext, bus: bool, effects: &[&str]) -> Setup<'a> {
    cx.update(|cx| cx.bind_keys(crate::global_key_bindings()));
    let probe = RecordingLink::new();
    let link = Box::new(probe.clone());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    let track = shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
                for track in &mut project.tracks {
                    track.inserts.fill(Slot::Empty);
                }
                project.master_inserts.fill(Slot::Empty);
                if bus {
                    let id = project.next_track_id();
                    let color = project.tracks[0].color;
                    let bus = Track::new(id, "Bus", color, TrackKind::Bus);
                    project.tracks.push(bus);
                }
                let is_bus = |t: &&mut Track| (t.kind == TrackKind::Bus) == bus;
                let track = project.tracks.iter_mut().find(is_bus).expect("Spur");
                for (slot, name) in track.inserts.iter_mut().zip(effects) {
                    *slot = Slot::built_in(*name);
                }
                track.id
            })
        })
    });
    cx.run_until_parked();
    Setup {
        shell,
        probe,
        track,
        cx,
    }
}

impl Setup<'_> {
    fn key(&self, slot: usize) -> Key {
        (InsertOwner::Track(self.track), slot)
    }

    /// Führt `act` aus und lässt die Shell danach zeichnen.
    fn act(&mut self, act: impl FnOnce(&mut Shell, &mut Context<Shell>)) {
        self.shell.update(self.cx, |s, cx| {
            act(s, cx);
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    fn turn(&mut self, key: Key, kind: FxKind, value: f32) {
        self.act(|s, cx| s.set_effect_param(key, kind, 0, value, cx));
    }

    fn mixer(&mut self, event: MixerEvent) {
        self.act(|s, cx| s.apply_mixer(&event, cx));
    }

    fn drag(&mut self, from: usize, to: usize) {
        let owner = FxOwner::Track(self.track);
        self.mixer(MixerEvent::MoveInsert { owner, from, to });
    }

    /// Eine Aktion aus dem Menü des Chips in der Spurliste.
    fn menu(&mut self, slot: usize, action: ChipAction) {
        let track = self.track;
        self.act(|s, cx| {
            s.song_page.update(cx, |page, cx| {
                let edit = action_edit(page.project(), track, slot, action).expect("Edit");
                page.apply_insert(edit, cx);
            });
        });
    }

    fn undo(&mut self) {
        self.act(|s, cx| s.undo(cx));
    }

    fn redo(&mut self) {
        self.act(|s, cx| s.redo(cx));
    }

    /// Der erste Regler des Platzes in der Oberfläche. Prüft, dass die Engine dasselbe hat.
    fn first(&mut self, key: Key, kind: FxKind) -> f32 {
        let there = self.shell.read_with(self.cx, |s, cx| s.effect_at(key, cx));
        assert_eq!(there.map(|(_, k)| k), Some(kind), "{key:?}");
        let value = self
            .shell
            .read_with(self.cx, |s, _| s.effects.values().values(key, kind)[0]);
        assert_eq!(self.engine(key, kind), value, "Engine, {key:?}");
        value
    }

    /// Der erste Regler, wie ihn die app nach allen Aufrufen kennt: je Platz die Werte einer Art.
    fn engine(&self, key: Key, kind: FxKind) -> f32 {
        let sent: Vec<(FxKind, usize, f32)> = match key.0 {
            InsertOwner::Track(track) => {
                let all = self.probe.insert_params().into_iter();
                all.filter(|p| (p.0, p.1) == (track, key.1))
                    .map(|p| (p.2, p.3, p.4))
                    .collect()
            }
            InsertOwner::Master => {
                let all = self.probe.master_params().into_iter();
                all.filter(|p| p.0 == key.1)
                    .map(|p| (p.1, p.2, p.3))
                    .collect()
            }
        };
        let of_kind = sent.iter().rev().take_while(|p| p.0 == kind);
        let last = of_kind.into_iter().find(|p| p.1 == 0);
        last.map_or(defaults(kind)[0], |p| p.2)
    }
}

#[gpui::test]
fn different_effects_keep_their_knobs_when_dragged(cx: &mut TestAppContext) {
    for bus in [false, true] {
        let mut t = setup(cx, bus, &["Comp", "Limiter"]);
        let (a, b) = (t.key(0), t.key(1));
        t.turn(a, COMP, -40.0);
        t.turn(b, LIMITER, -6.0);
        t.drag(0, 1);
        assert_eq!((t.first(a, LIMITER), t.first(b, COMP)), (-6.0, -40.0));
        // Was nach dem Verschieben gedreht wurde, geht mit zurück.
        t.turn(b, COMP, -30.0);
        t.undo();
        assert_eq!((t.first(a, COMP), t.first(b, LIMITER)), (-30.0, -6.0));
        t.redo();
        assert_eq!((t.first(a, LIMITER), t.first(b, COMP)), (-6.0, -30.0));
    }
}

#[gpui::test]
fn equal_effects_do_not_swap_their_knobs(cx: &mut TestAppContext) {
    let mut t = setup(cx, false, &["Comp", "Comp"]);
    let (a, b) = (t.key(0), t.key(1));
    let default = defaults(COMP)[0];
    t.turn(a, COMP, -40.0);
    t.drag(0, 1);
    assert_eq!((t.first(a, COMP), t.first(b, COMP)), (default, -40.0));
    t.undo();
    assert_eq!((t.first(a, COMP), t.first(b, COMP)), (-40.0, default));
}

#[gpui::test]
fn the_effects_in_between_take_their_knobs_along(cx: &mut TestAppContext) {
    let mut t = setup(cx, false, &["Comp", "Limiter", "Comp", "Comp"]);
    for (slot, kind, value) in [(0, COMP, -10.0), (1, LIMITER, -2.0), (2, COMP, -30.0)] {
        t.turn(t.key(slot), kind, value);
    }
    t.drag(2, 0);
    let got = [
        t.first(t.key(0), COMP),
        t.first(t.key(1), COMP),
        t.first(t.key(2), LIMITER),
        t.first(t.key(3), COMP),
    ];
    assert_eq!(got, [-30.0, -10.0, -2.0, defaults(COMP)[0]]);
}

#[gpui::test]
fn the_menu_of_the_track_list_moves_the_knobs_too(cx: &mut TestAppContext) {
    let mut t = setup(cx, false, &["Comp", "Limiter"]);
    t.turn(t.key(0), COMP, -40.0);
    t.menu(0, ChipAction::MoveRight);
    // Und weiter auf einen freien Platz.
    t.menu(1, ChipAction::MoveRight);
    assert_eq!(t.first(t.key(2), COMP), -40.0);
    t.undo();
    t.undo();
    assert_eq!(t.first(t.key(0), COMP), -40.0);
}

#[gpui::test]
fn an_open_window_and_its_presets_follow_the_effect(cx: &mut TestAppContext) {
    let mut t = setup(cx, false, &["Comp", "Limiter", "EQ"]);
    let (a, b, c) = (t.key(0), t.key(1), t.key(2));
    t.turn(a, COMP, -40.0);
    for key in [c, a] {
        t.act(|s, _| s.effects.request(key));
    }
    t.shell.update_in(t.cx, |s, window, cx| {
        s.toggle_effect_presets(a, window, cx);
    });
    t.cx.run_until_parked();
    t.drag(0, 1);
    let state = |t: &mut Setup| {
        t.shell.read_with(t.cx, |s, _| {
            let list = [a, b].map(|key| s.effects.preset_panel(key).is_some());
            (s.effects.keys().to_vec(), list)
        })
    };
    assert_eq!(state(&mut t), (vec![c, b], [false, true]));
    // Speichern und Laden aus der Liste gelten dem Effekt an seinem neuen Platz.
    t.cx.simulate_input("Mit");
    t.cx.simulate_keystrokes("enter");
    t.turn(b, COMP, -5.0);
    let at = t.cx.debug_bounds("preset-own-0").expect("Preset").center();
    t.cx.simulate_click(at, gpui::Modifiers::default());
    t.cx.run_until_parked();
    assert_eq!(t.first(b, COMP), -40.0);
    t.undo();
    t.undo();
    assert_eq!(state(&mut t), (vec![c, a], [true, false]));
    assert_eq!(t.first(a, COMP), -5.0);
}

#[gpui::test]
fn the_automation_of_a_knob_stays_with_its_effect(cx: &mut TestAppContext) {
    for menu in [false, true] {
        let mut t = setup(cx, false, &["Comp", "Limiter"]);
        let track = t.track;
        let targets = |t: &mut Setup| {
            t.shell.read_with(t.cx, |s, cx| {
                let project = s.song_page.read(cx).project();
                let lanes = &project.track(track).unwrap().lanes;
                lanes.iter().map(|l| l.target).collect::<Vec<_>>()
            })
        };
        let insert = |slot, param| AutoTarget::Insert {
            track,
            slot,
            param: ParamId(param),
        };
        t.act(|s, cx| {
            s.song_page.update(cx, |page, cx| {
                page.edit_project(cx, |project| {
                    let ids = [project.next_lane_id(), project.next_lane_id()];
                    project.track_mut(track).unwrap().lanes = vec![
                        AutoLane::new(ids[0], insert(0, 3)),
                        AutoLane::new(ids[1], insert(1, 0)),
                    ];
                });
            });
        });
        if menu {
            t.menu(0, ChipAction::MoveRight);
        } else {
            t.drag(0, 1);
        }
        assert_eq!(targets(&mut t), [insert(1, 3), insert(0, 0)]);
        t.undo();
        assert_eq!(targets(&mut t), [insert(0, 3), insert(1, 0)]);
        t.redo();
        assert_eq!(targets(&mut t), [insert(1, 3), insert(0, 0)]);
    }
}

#[gpui::test]
fn taking_back_a_removal_brings_the_knobs_back(cx: &mut TestAppContext) {
    let mut t = setup(cx, false, &["Comp", "Limiter"]);
    let (a, b) = (t.key(0), t.key(1));
    t.turn(a, COMP, -40.0);
    t.turn(b, LIMITER, -6.0);
    t.act(|s, cx| s.effect_remove(a, cx));
    assert_eq!(t.first(b, LIMITER), -6.0, "der Nachbar bleibt");
    let before = t.probe.insert_params().len();
    t.undo();
    assert_eq!((t.first(a, COMP), t.first(b, LIMITER)), (-40.0, -6.0));
    let sent = t.probe.insert_params().split_off(before);
    let want = (t.track, 0, COMP, 0, -40.0);
    assert!(sent.contains(&want), "die app hatte ihn schon verworfen");
    t.turn(a, COMP, -20.0);
    t.redo();
    t.undo();
    assert_eq!(t.first(a, COMP), -20.0, "der letzte Stand vor dem Redo");
}

#[gpui::test]
fn the_master_keeps_its_knobs_over_undo_and_redo(cx: &mut TestAppContext) {
    let mut t = setup(cx, false, &[]);
    let (a, b) = ((InsertOwner::Master, 0), (InsertOwner::Master, 1));
    let index = |name| {
        let effects = crate::song::inserts::EFFECTS.iter();
        effects.clone().position(|e| e.short == name).unwrap()
    };
    for (slot, name) in [(0, "Limiter"), (1, "Comp")] {
        let choice = InsertChoice::Effect(index(name));
        t.mixer(MixerEvent::MasterInsert { slot, choice });
    }
    t.turn(a, LIMITER, -6.0);
    t.turn(b, COMP, -40.0);
    t.act(|s, cx| s.effect_remove(a, cx));
    assert_eq!(t.first(b, COMP), -40.0);
    t.undo();
    assert_eq!((t.first(a, LIMITER), t.first(b, COMP)), (-6.0, -40.0));
    // Auch das Einsetzen: Undo nimmt den Effekt weg, Redo bringt ihn eingestellt zurück.
    t.undo();
    t.redo();
    assert_eq!(t.first(b, COMP), -40.0);
}

/// Ziehen mit Strg in Spurliste und Mixern: Werte, Bypass, Fenster und Automation wandern mit.
#[gpui::test]
fn the_master_reorders_with_everything_in_one_step(cx: &mut TestAppContext) {
    let mut t = setup(cx, false, &["Comp"]);
    let track = t.key(0);
    let key = |slot| (InsertOwner::Master, slot);
    t.act(|s, cx| {
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| {
                p.master_inserts[0] = Slot::built_in("Comp");
                p.master_inserts[1] = Slot::built_in("Limiter");
                let target = AutoTarget::MasterInsert {
                    slot: 0,
                    param: ParamId(3),
                };
                let id = p.next_lane_id();
                p.master_lanes = vec![AutoLane::new(id, target)];
            });
        });
        s.effects.request(key(0));
    });
    t.turn(track, COMP, -11.0);
    t.turn(key(0), COMP, -40.0);
    t.turn(key(1), LIMITER, -6.0);
    t.mixer(MixerEvent::MasterBypass { slot: 0 });
    let state = |t: &mut Setup| {
        t.shell.read_with(t.cx, |s, cx| {
            let p = s.song_page.read(cx).project();
            let bypass =
                [0, 1, 2].map(|i| matches!(p.master_inserts[i], Slot::Plugin { bypass: true, .. }));
            let AutoTarget::MasterInsert { slot, .. } = p.master_lanes[0].target else {
                panic!("Ziel");
            };
            (bypass, slot, s.effects.keys().to_vec())
        })
    };
    let before = ([true, false, false], 0, vec![key(0)]);
    assert_eq!(state(&mut t), before);
    let drag = FxDrag {
        source: FxSource::Slot {
            owner: FxOwner::Master,
            slot: 0,
        },
        label: "Comp".into(),
    };
    t.mixer(MixerEvent::FxDrop {
        target: FxTarget::MasterSlot(2),
        drag,
        ctrl: true,
    });
    let after = ([false, false, true], 2, vec![key(2)]);
    assert_eq!(state(&mut t), after);
    assert_eq!(
        (t.first(key(2), COMP), t.first(key(0), LIMITER)),
        (-40.0, -6.0)
    );
    t.undo();
    assert_eq!(state(&mut t), before);
    assert_eq!(
        (t.first(key(0), COMP), t.first(key(1), LIMITER)),
        (-40.0, -6.0)
    );
    t.redo();
    assert_eq!(state(&mut t), after);
    assert_eq!(t.first(key(2), COMP), -40.0);
    assert_eq!(t.first(track, COMP), -11.0, "die Spur bleibt");
}

#[gpui::test]
fn a_deleted_track_comes_back_with_its_knobs(cx: &mut TestAppContext) {
    let mut t = setup(cx, false, &["Comp"]);
    let track = t.track;
    t.turn(t.key(0), COMP, -40.0);
    t.mixer(MixerEvent::Delete { track });
    t.undo();
    assert_eq!(t.first(t.key(0), COMP), -40.0);
}

/// Zieht den Effekt im Platz `slot` der Spur auf `target`.
fn drop_on(t: &mut Setup, slot: usize, target: FxTarget, ctrl: bool) {
    let owner = FxOwner::Track(t.track);
    let drag = FxDrag {
        source: FxSource::Slot { owner, slot },
        label: String::new(),
    };
    t.mixer(MixerEvent::FxDrop { target, drag, ctrl });
}

/// Eine zweite Spur neben der ersten.
fn other_track(t: &mut Setup) -> TrackId {
    let track = t.track;
    let other = t.shell.read_with(t.cx, |s, cx| {
        let tracks = &s.song_page.read(cx).project().tracks;
        tracks.iter().map(|x| x.id).find(|id| *id != track)
    });
    other.expect("zweite Spur")
}

#[gpui::test]
fn a_bypassed_effect_stays_bypassed_on_another_track(cx: &mut TestAppContext) {
    for ctrl in [false, true] {
        let mut t = setup(cx, false, &["Comp", "Limiter"]);
        t.menu(0, ChipAction::ToggleBypass);
        let other = other_track(&mut t);
        for (slot, target, key) in [
            (0, FxTarget::Track(other), (InsertOwner::Track(other), 0)),
            (1, FxTarget::Master, (InsertOwner::Master, 0)),
        ] {
            drop_on(&mut t, slot, target, ctrl);
            let there = t.shell.read_with(t.cx, |s, cx| {
                effect_logic::info(s.song_page.read(cx).project(), key).map(|i| i.bypass)
            });
            assert_eq!(there, Some(slot == 0), "{key:?}, Strg {ctrl}");
        }
    }
}

#[gpui::test]
fn a_copy_on_another_track_starts_with_the_same_knobs(cx: &mut TestAppContext) {
    for ctrl in [false, true] {
        let mut t = setup(cx, false, &["Limiter", "Comp"]);
        t.turn(t.key(1), COMP, -40.0);
        let other = t.shell.read_with(t.cx, |s, cx| {
            let tracks = &s.song_page.read(cx).project().tracks;
            tracks.iter().map(|x| x.id).find(|id| *id != t.track)
        });
        let other = other.expect("zweite Spur");
        let drag = FxDrag {
            source: FxSource::Slot {
                owner: FxOwner::Track(t.track),
                slot: 1,
            },
            label: String::new(),
        };
        for (target, key) in [
            (FxTarget::Track(other), (InsertOwner::Track(other), 0)),
            (FxTarget::Master, (InsertOwner::Master, 0)),
        ] {
            let drag = drag.clone();
            t.mixer(MixerEvent::FxDrop { target, drag, ctrl });
            assert_eq!(t.first(key, COMP), -40.0);
            t.undo();
            // Auch das Verschieben ist ein Schritt.
            assert_eq!(t.first(t.key(1), COMP), -40.0);
            t.redo();
            assert_eq!(t.first(key, COMP), -40.0);
            t.undo();
        }
    }
}

#[gpui::test]
fn the_knobs_go_out_again_once_the_song_has_arrived(cx: &mut TestAppContext) {
    let mut t = setup(cx, false, &["Comp", "Limiter"]);
    t.turn(t.key(0), COMP, -40.0);
    t.drag(0, 1);
    let count = |t: &Setup| {
        let sent = t.probe.insert_params();
        let moved = (t.track, 1, COMP, 0, -40.0);
        sent.into_iter().filter(|p| *p == moved).count()
    };
    assert_eq!(count(&t), 1);
    // Ein älterer Stand des Songs kann den Wert in der app verworfen haben.
    t.act(|s, cx| {
        s.tick(cx);
        s.project_tick(Instant::now() + Duration::from_secs(1), cx);
    });
    assert_eq!(count(&t), 2);
}

#[gpui::test]
fn a_duplicated_track_has_the_knobs_of_the_original(cx: &mut TestAppContext) {
    for bus in [false, true] {
        let mut t = setup(cx, bus, &["Comp", "Limiter", "Comp"]);
        let track = t.track;
        t.turn(t.key(0), COMP, -40.0);
        t.turn(t.key(1), LIMITER, -6.0);
        t.mixer(MixerEvent::Duplicate { track });
        let copy = t.shell.read_with(t.cx, |s, cx| {
            let tracks = &s.song_page.read(cx).project().tracks;
            let at = tracks.iter().position(|x| x.id == track).unwrap();
            InsertOwner::Track(tracks[at + 1].id)
        });
        let knobs = |t: &mut Setup| {
            [
                t.first((copy, 0), COMP),
                t.first((copy, 1), LIMITER),
                t.first((copy, 2), COMP),
            ]
        };
        assert_eq!(knobs(&mut t), [-40.0, -6.0, defaults(COMP)[0]]);
        // Das Original geht danach eigene Wege.
        t.turn(t.key(0), COMP, -10.0);
        t.turn((copy, 1), LIMITER, -3.0);
        t.undo();
        assert_eq!(t.first(t.key(0), COMP), -10.0);
        t.redo();
        assert_eq!(knobs(&mut t), [-40.0, -3.0, defaults(COMP)[0]]);
    }
}

#[gpui::test]
fn the_automation_moves_with_its_effect_to_another_track(cx: &mut TestAppContext) {
    for ctrl in [false, true] {
        for master in [false, true] {
            let mut t = setup(cx, false, &["Comp", "Limiter"]);
            let (track, other) = (t.track, other_track(&mut t));
            let own = |track, slot, param| AutoTarget::Insert {
                track,
                slot,
                param: ParamId(param),
            };
            let there = |param| {
                let param = ParamId(param);
                match master {
                    true => AutoTarget::MasterInsert { slot: 0, param },
                    false => own(other, 0, param.0),
                }
            };
            // Der Zielplatz hat noch eine Lane eines früheren Effekts, eine mit demselben Ziel.
            t.act(|s, cx| {
                s.song_page.update(cx, |page, cx| {
                    page.edit_project(cx, |p| {
                        let mut lane = |target| AutoLane::new(p.next_lane_id(), target);
                        let source = vec![
                            lane(own(track, 0, 3)),
                            lane(own(track, 1, 0)),
                            lane(own(track, 0, 5)),
                        ];
                        let target = vec![lane(there(3)), lane(there(8))];
                        p.track_mut(track).unwrap().lanes = source;
                        if master {
                            p.master_lanes = target;
                        } else {
                            p.track_mut(other).unwrap().lanes = target;
                        }
                    });
                });
            });
            let lanes = |t: &mut Setup| {
                t.shell.read_with(t.cx, |s, cx| {
                    let p = s.song_page.read(cx).project();
                    let target = match master {
                        true => &p.master_lanes,
                        false => &p.track(other).unwrap().lanes,
                    };
                    let list = |l: &[AutoLane]| l.iter().map(|l| (l.id, l.target)).collect();
                    let both: [Vec<_>; 2] = [list(&p.track(track).unwrap().lanes), list(target)];
                    both
                })
            };
            let before = lanes(&mut t);
            let target = match master {
                true => FxTarget::Master,
                false => FxTarget::Track(other),
            };
            drop_on(&mut t, 0, target, ctrl);
            let after = lanes(&mut t);
            if ctrl {
                let (a, b, c) = (before[0][0].0, before[0][1], before[0][2].0);
                assert_eq!(after[0], [b]);
                assert_eq!(after[1], [before[1][1], (a, there(3)), (c, there(5))]);
            } else {
                assert_eq!(after, before, "eine Kopie lässt die Automation stehen");
            }
            t.undo();
            assert_eq!(lanes(&mut t), before);
            t.redo();
            assert_eq!(lanes(&mut t), after);
        }
    }
}
