use std::sync::Mutex;

use gpui::{Modifiers, TestAppContext, VisualTestContext};
use rustdaw_model::Slot;

use super::*;
use crate::fx_presets::PresetList;
use crate::link::RecordingLink;
use crate::mock::demo_rows;

/// Wie [`MemoryPresets`], meldet dazu eingestellte übersprungene Dateien und Fehler.
#[derive(Default)]
struct Fake {
    inner: MemoryPresets,
    skipped: Mutex<Vec<String>>,
    fail: Mutex<Option<String>>,
}

impl EffectPresets for Fake {
    fn list(&self, effect: &str) -> Result<PresetList, String> {
        let mut list = self.inner.list(effect)?;
        list.skipped = self.skipped.lock().unwrap().clone();
        Ok(list)
    }

    fn save(&self, effect: &str, preset: &Preset, overwrite: bool) -> Result<(), SaveError> {
        match self.fail.lock().unwrap().clone() {
            Some(why) => Err(SaveError::Failed(why)),
            None => self.inner.save(effect, preset, overwrite),
        }
    }

    fn delete(&self, effect: &str, name: &str) -> Result<(), String> {
        self.inner.delete(effect, name)
    }
}

const COMP: FxKind = FxKind::Compressor;

struct Setup<'a> {
    shell: Entity<Shell>,
    probe: RecordingLink,
    port: Arc<Fake>,
    key: Key,
    cx: &'a mut VisualTestContext,
}

/// Eine Spur mit Kompressor im ersten Platz, sein Fenster ist offen, die Liste noch nicht.
fn setup(cx: &mut TestAppContext) -> Setup<'_> {
    cx.update(|cx| cx.bind_keys(crate::global_key_bindings()));
    let probe = RecordingLink::new();
    let port = Arc::new(Fake::default());
    let (link, store) = (Box::new(probe.clone()), port.clone());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    let key = shell.update(cx, |shell, cx| {
        shell.set_effect_presets(store);
        let track = shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
                put(project, "Comp");
                project.tracks[0].id
            })
        });
        let key = (InsertOwner::Track(track), 0);
        shell.effects.request(key);
        cx.notify();
        key
    });
    cx.run_until_parked();
    Setup {
        shell,
        probe,
        port,
        key,
        cx,
    }
}

fn put(project: &mut Project, effect: &str) {
    project.tracks[0].inserts[0] = Slot::Plugin {
        name: effect.to_owned(),
        bypass: false,
        external: None,
        sidechain: None,
    };
}

impl Setup<'_> {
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

    fn values(&mut self) -> Vec<f32> {
        let key = self.key;
        self.shell
            .read_with(self.cx, |s, _| s.effects.values().values(key, COMP))
    }

    fn panel<R>(&mut self, read: impl FnOnce(&PresetPanel) -> R) -> R {
        let key = self.key;
        self.shell.read_with(self.cx, |s, cx| {
            read(s.effects.preset_panel(key).expect("Liste offen").read(cx))
        })
    }

    fn panel_entity(&mut self) -> Entity<PresetPanel> {
        let key = self.key;
        self.shell.read_with(self.cx, |s, _| {
            s.effects.preset_panel(key).expect("Liste offen").clone()
        })
    }

    fn is_open(&mut self) -> bool {
        let key = self.key;
        self.shell
            .read_with(self.cx, |s, _| s.effects.preset_panel(key).is_some())
    }

    fn names(&mut self) -> Vec<String> {
        let list = self.port.list("Comp").unwrap();
        list.presets.into_iter().map(|p| p.name).collect()
    }
}

#[gpui::test]
fn loading_a_preset_reaches_the_engine_and_is_one_undo_step(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    let key = t.key;
    t.shell
        .update(t.cx, |s, cx| s.set_effect_param(key, COMP, 5, 7.0, cx));
    let before = t.values();
    t.click("effect-presets");
    t.click("preset-factory-0");
    let want = factory(COMP)[0].resolve(COMP, &before);
    assert_ne!(want, before);
    assert_eq!(t.values(), want);
    assert_eq!(t.panel(|p| p.loaded().cloned()), Some(Choice::Factory(0)));
    let last = |probe: &RecordingLink, index: usize| {
        let sent = probe.insert_params();
        sent.iter().rev().find(|p| p.3 == index).map(|p| p.4)
    };
    for (index, value) in want.iter().enumerate() {
        if *value != before[index] {
            assert_eq!(last(&t.probe, index), Some(*value), "Regler {index}");
        }
    }
    t.shell.update(t.cx, |s, cx| {
        assert_eq!(
            s.state.history().undo_label().as_deref(),
            Some("Preset „Stimme gleichmäßig“ laden")
        );
        s.undo(cx);
    });
    assert_eq!(t.values(), before);
    assert_eq!(t.panel(|p| p.loaded().cloned()), None, "nicht mehr geladen");
    assert_eq!(last(&t.probe, 5), Some(7.0), "auch die Engine");
    t.shell.update(t.cx, |s, cx| {
        assert!(!s.state.history().can_undo(), "genau ein Schritt");
        s.redo(cx);
    });
    assert_eq!(t.values(), want);
}

#[gpui::test]
fn the_factory_setting_restores_the_defaults_and_nothing_changes_twice(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    let key = t.key;
    t.click("effect-presets");
    t.click("preset-default");
    let undo = |t: &mut Setup| t.shell.read_with(t.cx, |s, _| s.state.history().can_undo());
    assert!(!undo(&mut t), "ohne Änderung kein Schritt");
    t.shell
        .update(t.cx, |s, cx| s.set_effect_param(key, COMP, 0, -40.0, cx));
    t.click("preset-default");
    assert_eq!(t.values(), defaults(COMP));
    assert!(undo(&mut t));
}

#[gpui::test]
fn typing_a_name_saves_and_overwriting_asks(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    let key = t.key;
    t.click("effect-presets");
    let sent = t.probe.sent().len();
    t.cx.simulate_input("Mein Klang");
    t.keys("enter");
    assert_eq!(t.names(), ["Mein Klang"]);
    assert_eq!(t.probe.sent().len(), sent, "die Leertaste ist hier Text");
    assert_eq!(t.panel(|p| p.own().unwrap().presets.len()), 1);

    t.shell
        .update(t.cx, |s, cx| s.set_effect_param(key, COMP, 0, -40.0, cx));
    let stored = |t: &Setup| t.port.list("Comp").unwrap().presets[0].values[0].1;
    t.keys("enter");
    let question = Question::Overwrite("Mein Klang".into());
    assert_eq!(t.panel(|p| p.question().cloned()), Some(question));
    t.keys("escape");
    assert_eq!(t.panel(|p| p.question().cloned()), None);
    assert_eq!(stored(&t), -18.0, "Nein lässt das alte stehen");
    t.keys("enter");
    t.click("preset-yes");
    assert_eq!(stored(&t), -40.0);

    // Laden bringt die gespeicherten Werte zurück.
    t.shell
        .update(t.cx, |s, cx| s.set_effect_param(key, COMP, 0, -3.0, cx));
    t.click("preset-own-0");
    assert_eq!(t.values()[0], -40.0);
}

#[gpui::test]
fn a_preset_that_appeared_meanwhile_is_not_overwritten_silently(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.click("effect-presets");
    let other = Preset {
        name: "X".into(),
        values: vec![("Schwelle".into(), -1.0)],
    };
    t.port.save("Comp", &other, false).unwrap();
    t.cx.simulate_input("X");
    t.click("preset-save");
    assert_eq!(
        t.panel(|p| p.question().cloned()),
        Some(Question::Overwrite("X".into()))
    );
    assert_eq!(t.port.list("Comp").unwrap().presets, [other]);
}

#[gpui::test]
fn deleting_asks_first(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    let preset = Preset {
        name: "Weg".into(),
        values: Vec::new(),
    };
    t.port.save("Comp", &preset, false).unwrap();
    t.click("effect-presets");
    t.click("preset-own-0-delete");
    assert_eq!(
        t.panel(|p| p.question().cloned()),
        Some(Question::Delete("Weg".into()))
    );
    t.click("preset-no");
    assert_eq!(t.names(), ["Weg"]);
    t.click("preset-own-0-delete");
    t.click("preset-yes");
    assert!(t.names().is_empty());
    assert!(t.panel(|p| p.own().unwrap().presets.is_empty()));
    let undo = t.shell.read_with(t.cx, |s, _| s.state.history().can_undo());
    assert!(!undo, "der Klick auf das Kreuz lädt nichts");
}

#[gpui::test]
fn errors_and_skipped_files_are_shown(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    *t.port.skipped.lock().unwrap() = vec!["Halb.json: beschädigt".into()];
    *t.port.fail.lock().unwrap() = Some("Platte voll".into());
    t.click("effect-presets");
    assert_eq!(t.panel(|p| p.own().unwrap().skipped.len()), 1);
    t.keys("enter");
    assert!(t.panel(|p| p.message().unwrap().1), "ohne Namen");
    t.cx.simulate_input("A");
    t.keys("enter");
    assert_eq!(
        t.panel(|p| p.message().map(|(m, bad)| (m.to_owned(), bad))),
        Some(("Nicht gespeichert: Platte voll".to_owned(), true))
    );
}

#[gpui::test]
fn escape_closes_the_list_before_the_window(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.click("effect-presets");
    assert!(t.is_open());
    t.keys("escape");
    assert!(!t.is_open());
    let windows = |t: &mut Setup| t.shell.read_with(t.cx, |s, _| s.effects.keys().len());
    assert_eq!(windows(&mut t), 1);
    t.click("effect-presets");
    t.click("effect-presets");
    assert!(!t.is_open(), "die Schaltfläche schließt sie auch");
    t.keys("escape");
    assert_eq!(windows(&mut t), 0, "das Fenster hat den Fokus wieder");
}

#[gpui::test]
fn another_effect_in_the_slot_closes_the_list_and_ignores_the_undo(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    let key = t.key;
    t.click("effect-presets");
    t.click("preset-factory-1");
    t.shell.update(t.cx, |s, cx| {
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| put(project, "Limiter"))
        });
        cx.notify();
    });
    t.cx.run_until_parked();
    assert!(!t.is_open());
    let sent = t.probe.insert_params().len();
    t.shell.update(t.cx, |s, cx| s.undo(cx));
    assert_eq!(t.probe.insert_params().len(), sent);
    let limiter = t
        .shell
        .read_with(t.cx, |s, _| s.effects.values().values(key, FxKind::Limiter));
    assert_eq!(limiter, defaults(FxKind::Limiter));
    t.keys("escape");
    let windows = t.shell.read_with(t.cx, |s, _| s.effects.keys().len());
    assert_eq!(windows, 0, "der Fokus liegt wieder auf dem Fenster");
}

/// Öffnet ein zweites Fenster mit Limiter im nächsten Platz, es liegt vor dem ersten.
fn open_second(t: &mut Setup) -> Key {
    let second = (t.key.0, 1);
    t.shell.update(t.cx, |s, cx| {
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                project.tracks[0].inserts[1] = Slot::Plugin {
                    name: "Limiter".to_owned(),
                    bypass: false,
                    external: None,
                    sidechain: None,
                };
            });
        });
        s.effects.request(second);
        cx.notify();
    });
    t.cx.run_until_parked();
    second
}

#[gpui::test]
fn opening_the_list_of_a_window_behind_brings_it_to_the_front(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    let first = t.key;
    t.cx.run_until_parked();
    let button = t.cx.debug_bounds("effect-presets").unwrap().center();
    let second = open_second(&mut t);
    let keys = |t: &mut Setup| t.shell.read_with(t.cx, |s, _| s.effects.keys().to_vec());
    assert_eq!(keys(&mut t), [first, second]);
    // Das vordere Fenster liegt versetzt, die Titelleiste des hinteren schaut heraus.
    t.cx.simulate_click(button, Modifiers::default());
    t.cx.run_until_parked();
    assert!(t.is_open(), "die Liste des hinteren Fensters");
    assert_eq!(keys(&mut t), [second, first]);
    t.cx.simulate_input("Da");
    t.keys("enter");
    assert_eq!(t.names(), ["Da"], "das Feld hat den Fokus");
}

#[gpui::test]
fn after_loading_the_space_key_plays_again(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.click("effect-presets");
    t.click("preset-factory-0");
    assert!(t.is_open(), "die Liste bleibt zum Vergleichen offen");
    let plays = |t: &Setup| {
        let sent = t.probe.sent();
        sent.iter().filter(|c| matches!(c, Command::Play)).count()
    };
    assert_eq!(plays(&t), 0);
    t.keys("space");
    assert_eq!(plays(&t), 1, "die Leertaste gehört wieder der Wiedergabe");
    // Ein Klick in das Feld holt die Tasten zurück.
    t.click("preset-name");
    t.cx.simulate_input("A b");
    t.keys("enter");
    assert_eq!(t.names(), ["A b"]);
    assert_eq!(plays(&t), 1);
}

#[gpui::test]
fn after_loading_escape_still_closes_the_list_first(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.click("effect-presets");
    t.click("preset-factory-0");
    t.keys("escape");
    assert!(!t.is_open());
    let windows = |t: &mut Setup| t.shell.read_with(t.cx, |s, _| s.effects.keys().len());
    assert_eq!(windows(&mut t), 1);
    t.keys("escape");
    assert_eq!(windows(&mut t), 0);
}

#[gpui::test]
fn the_reduction_of_the_engine_arrives_in_every_open_window(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    let first = t.key;
    let second = open_second(&mut t);
    let master = (InsertOwner::Master, 0);
    t.shell.update(t.cx, |s, cx| {
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                project.master_inserts[0] = project.tracks[0].inserts[0].clone();
            });
        });
        s.effects.request(master);
        cx.notify();
    });
    t.cx.run_until_parked();
    for (key, db) in [(first, 6.0), (second, 3.0), (master, 9.0)] {
        t.probe.set_reduction(key, db);
    }
    t.shell.update(t.cx, |s, cx| s.tick(cx));
    for (key, db) in [(first, 6.0), (second, 3.0), (master, 9.0)] {
        let shown = t
            .shell
            .read_with(t.cx, |s, cx| s.effects.shown_reduction(key, cx));
        assert_eq!(shown, Some(db), "{key:?}");
    }
}

#[gpui::test(iterations = 30)]
fn quick_jobs_run_in_the_order_they_were_given(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.click("effect-presets");
    let panel = t.panel_entity();
    let save = |t: &mut Setup, name: &str, threshold: f32| {
        let key = t.key;
        let name = name.to_owned();
        t.shell.update(t.cx, |s, cx| {
            s.set_effect_param(key, COMP, 0, threshold, cx)
        });
        panel.update(t.cx, |_, cx| {
            cx.emit(PresetPanelEvent::Save {
                name,
                overwrite: true,
            });
        });
    };
    save(&mut t, "X", -10.0);
    save(&mut t, "X", -20.0);
    save(&mut t, "Y", -30.0);
    t.cx.run_until_parked();
    let stored = t.port.list("Comp").unwrap();
    assert_eq!(stored.presets[0].values[0].1, -20.0, "das letzte gewinnt");
    assert_eq!(t.panel(|p| p.own().cloned()), Some(stored));
}

#[gpui::test]
fn a_failed_save_is_reported_after_the_list_was_closed(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    *t.port.fail.lock().unwrap() = Some("Platte voll".into());
    t.click("effect-presets");
    let panel = t.panel_entity();
    let key = t.key;
    // Speichern und die Liste schließen, bevor der Hintergrund fertig ist.
    t.cx.update(|window, cx| {
        panel.update(cx, |_, cx| {
            cx.emit(PresetPanelEvent::Save {
                name: "A".into(),
                overwrite: false,
            });
        });
        cx.defer({
            let shell = t.shell.clone();
            let handle = window.window_handle();
            move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    shell.update(cx, |s, cx| s.effects.close_presets(window, cx));
                });
            }
        });
    });
    drop(panel);
    t.cx.run_until_parked();
    assert!(
        t.shell
            .read_with(t.cx, |s, _| s.effects.preset_panel(key).is_none())
    );
    let status = t.shell.read_with(t.cx, |s, _| {
        s.status.as_ref().map(|(text, _)| text.to_string())
    });
    assert_eq!(status.as_deref(), Some("Nicht gespeichert: Platte voll"));
}
