use gpui::{Modifiers, TestAppContext, VisualTestContext, point};
use rustdaw_model::{PluginRef, Slot};

use super::*;
use crate::fx_presets::SaveError;
use crate::link::RecordingLink;
use crate::mock::demo_rows;

const EQ: FxKind = FxKind::Eq;

struct Setup<'a> {
    shell: Entity<Shell>,
    probe: RecordingLink,
    store: Arc<MemoryStore<Chain>>,
    owner: InsertOwner,
    cx: &'a mut VisualTestContext,
}

/// Demo Projekt, dessen erste Spur `slots` ab Platz A trägt.
fn setup<'a>(cx: &'a mut TestAppContext, slots: &[Slot]) -> Setup<'a> {
    cx.update(|cx| cx.bind_keys(crate::global_key_bindings()));
    let probe = RecordingLink::new();
    let store = Arc::new(MemoryStore::default());
    let (link, port) = (Box::new(probe.clone()), store.clone());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    let track = shell.update(cx, |shell, cx| {
        shell.set_chain_store(port);
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
                let track = &mut project.tracks[0];
                track.inserts.fill(Slot::Empty);
                track.inserts[..slots.len()].clone_from_slice(slots);
                track.id
            })
        })
    });
    cx.run_until_parked();
    Setup {
        shell,
        probe,
        store,
        owner: InsertOwner::Track(track),
        cx,
    }
}

fn external(name: &str) -> Slot {
    Slot::Plugin {
        name: name.into(),
        bypass: false,
        external: Some(PluginRef {
            id: "org.x".into(),
            path: "/p/x.clap".into(),
            instance: 7,
            instrument: false,
            cables: Default::default(),
        }),
        sidechain: None,
    }
}

impl Setup<'_> {
    fn act(&mut self, act: impl FnOnce(&mut Shell, &mut Context<Shell>)) {
        self.shell.update(self.cx, |s, cx| {
            act(s, cx);
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    fn open(&mut self) {
        let owner = self.owner;
        self.act(|s, cx| s.request_chains(owner, point(px(100.0), px(100.0)), cx));
    }

    fn click(&mut self, what: &'static str) {
        self.cx.run_until_parked();
        let at = self.cx.debug_bounds(what).expect(what).center();
        self.cx.simulate_click(at, Modifiers::default());
        self.cx.run_until_parked();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn is_open(&self) -> bool {
        self.shell
            .read_with(self.cx, |s, _| s.chains.open.is_some())
    }

    fn panel<R>(&self, read: impl FnOnce(&ChainPanel) -> R) -> R {
        self.shell.read_with(self.cx, |s, cx| {
            read(s.chains.open.as_ref().expect("Liste").panel.read(cx))
        })
    }

    fn message(&self) -> Option<(String, bool)> {
        self.panel(|p| p.message().map(|(m, bad)| (m.to_owned(), bad)))
    }

    fn slots(&self) -> Vec<String> {
        self.shell.read_with(self.cx, |s, cx| {
            let track = &s.song_page.read(cx).project().tracks[0];
            let name = |slot: &Slot| match slot {
                Slot::Plugin { name, .. } => Some(name.clone()),
                Slot::Empty => None,
            };
            track.inserts.iter().filter_map(name).collect()
        })
    }

    fn values(&self, slot: usize, kind: FxKind) -> Vec<f32> {
        let key = (self.owner, slot);
        self.shell
            .read_with(self.cx, |s, _| s.effects.values().values(key, kind))
    }

    /// Was die Engine zuletzt für alle Regler des Platzes bekam.
    fn engine(&self, slot: usize, kind: FxKind) -> Vec<Option<f32>> {
        let sent = self.probe.insert_params();
        let InsertOwner::Track(track) = self.owner else {
            unreachable!()
        };
        let last = |index: usize| {
            let mut all = sent.iter().rev();
            all.find(|p| (p.0, p.1, p.2, p.3) == (track, slot, kind, index))
                .map(|p| p.4)
        };
        (0..kind.param_count()).map(last).collect()
    }

    fn undo_label(&self) -> Option<String> {
        self.shell.read_with(self.cx, |s, _| {
            s.state.history().undo_label().as_deref().map(str::to_owned)
        })
    }
}

fn effects(chain: &Chain) -> Vec<&str> {
    chain.effects.iter().map(|e| e.effect.as_str()).collect()
}

fn some(values: &[f32]) -> Vec<Option<f32>> {
    values.iter().copied().map(Some).collect()
}

#[gpui::test]
fn a_chain_on_a_free_track_loads_at_once_and_reaches_the_engine(cx: &mut TestAppContext) {
    let mut t = setup(cx, &[]);
    t.open();
    t.click("preset-factory-1");
    assert!(!t.is_open(), "geladen, die Liste ist zu");
    let chain = factory()[1].chain();
    assert_eq!(t.slots(), effects(&chain));
    for (slot, effect) in chain.effects.iter().enumerate() {
        let kind = FxKind::from_name(&effect.effect).unwrap();
        let want = crate::fx_presets::values_of(kind, &effect.values);
        assert_eq!(t.values(slot, kind), want, "{}", effect.effect);
        assert_eq!(t.engine(slot, kind), some(&want), "{}", effect.effect);
    }
    // Ein Schritt für alles.
    t.act(|s, cx| s.undo(cx));
    assert!(t.slots().is_empty());
    assert_eq!(t.undo_label(), None);
    t.act(|s, cx| s.redo(cx));
    assert_eq!(t.slots(), effects(&chain));
    let comp = FxKind::from_name("V Comp").unwrap();
    assert_eq!(t.values(2, comp)[0], 0.5);
}

#[gpui::test]
fn occupied_slots_ask_first_and_undo_restores_effects_and_knobs(cx: &mut TestAppContext) {
    let mut t = setup(cx, &["Comp", "EQ"].map(Slot::built_in));
    let owner = t.owner;
    t.act(|s, cx| {
        s.set_effect_param((owner, 0), FxKind::Compressor, 0, -41.0, cx);
        s.set_effect_param((owner, 1), EQ, 2, 7.0, cx);
    });
    let old = (t.values(0, FxKind::Compressor), t.values(1, EQ));
    t.open();
    t.click("preset-factory-0");
    let text = "Ersetzt Comp und EQ.".to_owned();
    let choice = Choice::Factory(0);
    assert_eq!(
        t.panel(|p| p.question().cloned()),
        Some(Question::Replace { choice, text })
    );
    t.click("preset-no");
    assert_eq!(t.slots(), ["Comp", "EQ"], "Nein ändert nichts");
    assert_eq!(t.undo_label(), None);
    t.click("preset-factory-0");
    t.click("preset-yes");
    assert!(!t.is_open());
    let chain = factory()[0].chain();
    assert_eq!(t.slots(), effects(&chain));
    // Platz B trägt wieder einen EQ, jetzt mit den Werten der Kette.
    let eq = crate::fx_presets::values_of(EQ, &chain.effects[1].values);
    assert_eq!(t.values(1, EQ), eq);

    t.act(|s, cx| s.undo(cx));
    assert_eq!(t.slots(), ["Comp", "EQ"]);
    assert_eq!((t.values(0, FxKind::Compressor), t.values(1, EQ)), old);
    assert_eq!(t.engine(0, FxKind::Compressor), some(&old.0));
    assert_eq!(t.engine(1, EQ), some(&old.1));
    t.act(|s, cx| s.redo(cx));
    assert_eq!(t.slots(), effects(&chain));
    assert_eq!(t.values(1, EQ), eq);
    assert_eq!(t.engine(1, EQ), some(&eq));
}

/// Ein Controller geht in sechs Schritten von 0 auf `to`, so holt er jeden Regler darunter ab.
fn sweep(t: &mut Setup, control: MidiControl, to: f32) {
    for step in 0..=5 {
        t.probe.turn(control, to * step as f32 / 5.0);
        t.act(|s, cx| s.midi_tick(Instant::now(), cx));
    }
}

fn first_track(t: &Setup) -> rustdaw_model::Track {
    t.shell.read_with(t.cx, |s, cx| {
        s.song_page.read(cx).project().tracks[0].clone()
    })
}

#[gpui::test]
fn loading_ends_a_running_move_as_its_own_step(cx: &mut TestAppContext) {
    let mut t = setup(cx, &["Comp"].map(Slot::built_in));
    let before = first_track(&t);
    let fader = MidiControl::new(0, 7).unwrap();
    let target = ControlTarget::TrackVolume(before.id);
    t.act(|s, cx| s.start_midi_learn(target, cx));
    sweep(&mut t, fader, 0.3);
    sweep(&mut t, fader, 1.0);
    let moved = first_track(&t);
    assert_ne!(moved.volume_db, before.volume_db, "die Bewegung läuft");
    assert_eq!(t.undo_label(), None, "und steht noch nicht im Verlauf");

    t.open();
    t.click("preset-factory-0");
    t.click("preset-yes");
    assert_eq!(first_track(&t).volume_db, moved.volume_db);
    t.act(|s, cx| s.undo(cx));
    assert_eq!(first_track(&t), moved, "nur die Kette ist zurück");
    t.act(|s, cx| s.undo(cx));
    assert_eq!(first_track(&t), before, "dann die Bewegung");
    assert_eq!(t.undo_label(), None);
}

#[gpui::test]
fn undo_brings_back_bypass_automation_and_knobs(cx: &mut TestAppContext) {
    let mut comp = Slot::built_in("Comp");
    if let Slot::Plugin { bypass, .. } = &mut comp {
        *bypass = true;
    }
    let mut t = setup(cx, &[comp, Slot::built_in("EQ")]);
    let owner = t.owner;
    t.act(|s, cx| {
        s.set_effect_param((owner, 0), FxKind::Compressor, 0, -41.0, cx);
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| {
                let id = p.next_lane_id();
                let target = rustdaw_model::AutoTarget::Insert {
                    track: p.tracks[0].id,
                    slot: 0,
                    param: rustdaw_model::ParamId(0),
                };
                let lane = rustdaw_model::AutoLane::new(id, target);
                p.tracks[0].lanes.push(lane);
            })
        });
    });
    let (before, knobs) = (first_track(&t), t.values(0, FxKind::Compressor));
    t.open();
    t.click("preset-factory-0");
    t.click("preset-yes");
    let loaded = first_track(&t);
    assert_eq!(loaded.lanes.len() + 1, before.lanes.len());
    t.act(|s, cx| s.undo(cx));
    assert_eq!(first_track(&t), before);
    assert_eq!(t.values(0, FxKind::Compressor), knobs);
    assert_eq!(t.engine(0, FxKind::Compressor), some(&knobs));
    t.act(|s, cx| s.redo(cx));
    assert_eq!(first_track(&t), loaded);
}

/// ADR 0071: eine Zuweisung gilt für Platz und Art. Liegt etwas anderes dort, ruht sie.
#[gpui::test]
fn the_controller_of_a_replaced_effect_rests_until_undo(cx: &mut TestAppContext) {
    let mut t = setup(cx, &["Comp"].map(Slot::built_in));
    let knob = MidiControl::new(0, 21).unwrap();
    let kind = FxKind::Compressor;
    let target = ControlTarget::Effect {
        key: (t.owner, 0),
        kind,
        index: 0,
    };
    t.act(|s, cx| s.start_midi_learn(target, cx));
    sweep(&mut t, knob, 0.3);
    sweep(&mut t, knob, 1.0);
    let turned = t.values(0, kind);
    let max = kind.param(0).unwrap().value_at(1.0);
    assert_eq!(turned[0], max, "der Controller führt");

    t.open();
    t.click("preset-factory-0");
    t.click("preset-yes");
    let first = FxKind::from_name(&t.slots()[0]).unwrap();
    let loaded = t.values(0, first);
    sweep(&mut t, knob, 0.5);
    assert_eq!(t.values(0, first), loaded, "der neue Effekt bleibt");

    t.act(|s, cx| s.undo(cx));
    assert_eq!(t.values(0, kind), turned, "nichts ging in den alten");
    sweep(&mut t, knob, 1.0);
    sweep(&mut t, knob, 0.5);
    assert_ne!(t.values(0, kind), turned, "nach dem Abholen führt er");
}

#[gpui::test]
fn an_external_plugin_is_named_before_it_goes_and_comes_back(cx: &mut TestAppContext) {
    let mut t = setup(cx, &[external("Vital")]);
    t.open();
    t.click("preset-factory-4");
    assert_eq!(t.slots(), ["Vital"]);
    let text = t.panel(|p| match p.question() {
        Some(Question::Replace { text, .. }) => text.clone(),
        other => panic!("{other:?}"),
    });
    assert_eq!(text, "Entfernt das Plugin Vital.");
    t.keys("enter");
    assert_eq!(t.slots(), ["EQ", "V Comp", "DeEss", "Limiter"]);
    t.act(|s, cx| s.undo(cx));
    let back = t.shell.read_with(t.cx, |s, cx| {
        s.song_page.read(cx).project().tracks[0].inserts[0].clone()
    });
    assert_eq!(back, external("Vital"));
}

#[gpui::test]
fn an_own_chain_is_saved_loaded_overwritten_and_deleted(cx: &mut TestAppContext) {
    let mut t = setup(cx, &[Slot::built_in("EQ"), external("Vital")]);
    let owner = t.owner;
    t.act(|s, cx| s.set_effect_param((owner, 0), EQ, 2, 7.0, cx));
    t.open();
    t.cx.simulate_input("Meine Kette");
    t.keys("enter");
    let text = "„Meine Kette“ gespeichert, ohne Vital".to_owned();
    assert_eq!(t.message(), Some((text, false)));
    let stored = |t: &Setup| t.store.list().unwrap().presets;
    assert_eq!(effects(&stored(&t)[0]), ["EQ"]);
    assert_eq!(stored(&t)[0].effects[0].values[2].1, 7.0);

    // Überschreiben fragt.
    t.act(|s, cx| s.set_effect_param((owner, 0), EQ, 2, 3.0, cx));
    t.click("preset-save");
    assert_eq!(stored(&t)[0].effects[0].values[2].1, 7.0);
    t.click("preset-yes");
    assert_eq!(stored(&t)[0].effects[0].values[2].1, 3.0);

    // Auf eine leere Spur laden.
    let other = t.shell.read_with(t.cx, |s, cx| {
        InsertOwner::Track(s.song_page.read(cx).project().tracks[1].id)
    });
    t.act(|s, cx| s.request_chains(other, point(px(100.0), px(100.0)), cx));
    t.click("preset-own-0");
    let values = t
        .shell
        .read_with(t.cx, |s, _| s.effects.values().values((other, 0), EQ));
    assert_eq!(values[2], 3.0);

    t.open();
    t.click("preset-own-0-delete");
    t.click("preset-yes");
    assert!(stored(&t).is_empty());
}

#[gpui::test]
fn saving_only_foreign_plugins_or_nothing_says_why(cx: &mut TestAppContext) {
    let mut t = setup(cx, &[external("Vital")]);
    t.open();
    t.cx.simulate_input("A");
    t.keys("enter");
    let why = "Eine Kette kann nur eingebaute Effekte, nicht Vital".to_owned();
    assert_eq!(t.message(), Some((why, true)));
    assert!(t.store.list().unwrap().presets.is_empty());
}

#[gpui::test]
fn escape_and_a_click_beside_close_the_list_and_give_the_keys_back(cx: &mut TestAppContext) {
    let mut t = setup(cx, &[]);
    t.open();
    t.keys("a");
    assert!(t.is_open());
    t.keys("escape");
    assert!(!t.is_open());
    let sent = t.probe.sent().len();
    t.keys("space");
    assert!(t.probe.sent().len() > sent, "die Leertaste spielt wieder");
    t.open();
    let beside = point(px(4.0), px(4.0));
    t.cx.simulate_click(beside, Modifiers::default());
    t.cx.run_until_parked();
    assert!(!t.is_open());
}

#[gpui::test]
fn the_list_closes_with_its_track(cx: &mut TestAppContext) {
    let mut t = setup(cx, &[]);
    t.open();
    let InsertOwner::Track(track) = t.owner else {
        unreachable!()
    };
    t.act(|s, cx| {
        s.song_page
            .update(cx, |page, cx| page.delete_track(track, cx))
    });
    assert!(!t.is_open());
}

/// Alle Werksketten und die Überschrift der eigenen passen ohne Rollen in die Liste.
#[gpui::test]
fn the_list_shows_every_factory_chain(cx: &mut TestAppContext) {
    let mut t = setup(cx, &[]);
    t.cx.simulate_resize(gpui::size(px(1280.0), px(800.0)));
    t.open();
    let bottom = |t: &mut Setup, what| t.cx.debug_bounds(what).expect(what).bottom();
    let last = bottom(&mut t, "preset-factory-8");
    let list = bottom(&mut t, "preset-list");
    assert!(last + px(40.0) <= list, "{last:?} {list:?}");
    // In einem kleinen Fenster rollt sie, der Fuß bleibt erreichbar.
    t.cx.simulate_resize(gpui::size(px(800.0), px(400.0)));
    t.act(|_, _| {});
    assert!(bottom(&mut t, "preset-save") <= px(400.0));
}

/// Der Weg über die Menüs: Spurliste, Master Zeile und beide Mixer, an freien und belegten Plätzen.
#[gpui::test]
fn every_slot_menu_opens_the_list(cx: &mut TestAppContext) {
    let mut t = setup(cx, &[Slot::built_in("EQ")]);
    let InsertOwner::Track(track) = t.owner else {
        unreachable!()
    };
    let at = point(px(300.0), px(200.0));
    let owner = |t: &Setup| {
        t.shell
            .read_with(t.cx, |s, _| s.chains.open.as_ref().map(|o| o.owner))
    };
    for slot in [0, 1] {
        t.act(|s, cx| {
            s.song_page
                .update(cx, |page, cx| page.open_insert_menu(track, slot, at, cx))
        });
        t.click(["insert-menu-chains", "effect-menu-chains"][slot]);
        assert_eq!(owner(&t), Some(t.owner), "Spurliste {slot}");
        t.keys("escape");
    }
    t.act(|s, cx| {
        s.song_page
            .update(cx, |page, cx| page.open_master_menu(0, at, cx))
    });
    t.click("effect-menu-chains");
    assert_eq!(owner(&t), Some(InsertOwner::Master));
    t.keys("escape");

    t.act(|s, cx| s.show_bottom_tab(BottomTab::Mixer, cx));
    t.act(|s, cx| {
        s.mixer
            .update(cx, |mixer, cx| mixer.open_slot_menu(None, 0, at, cx))
    });
    t.click("effect-menu-chains");
    assert_eq!(owner(&t), Some(InsertOwner::Master));
    t.keys("escape");

    for (slot, chains) in [(0, "full-mixer-menu-0"), (1, "effect-menu-chains")] {
        t.act(|s, cx| s.toggle_full_mixer(cx));
        t.act(|s, cx| {
            s.full_mixer
                .update(cx, |mixer, cx| mixer.open_insert_menu(track, slot, at, cx))
        });
        t.click(chains);
        assert_eq!(owner(&t), Some(t.owner), "Vollbild Mixer {slot}");
        t.keys("escape");
        t.act(|s, cx| s.toggle_full_mixer(cx));
    }
}

#[test]
fn the_memory_store_replaces_only_on_demand() {
    let store = MemoryStore::default();
    let chain = factory()[0].chain();
    store.save(&chain, false).unwrap();
    assert_eq!(store.save(&chain, false), Err(SaveError::Exists));
    store.save(&chain, true).unwrap();
    assert_eq!(store.list().unwrap().presets, [chain]);
}
