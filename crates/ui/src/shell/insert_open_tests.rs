//! Die Auswahl eines Effekts mit Ordnern und Suche, und das Fenster, das danach aufgeht.

use std::cell::RefCell;
use std::sync::Arc;

use gpui::{Modifiers, TestAppContext, VisualTestContext, point};
use rustdaw_model::{PluginRef, PluginState, Project};

use super::*;
use crate::fxdrop::{FxDrag, FxOwner, FxSource, FxTarget};
use crate::link::RecordingLink;
use crate::mock::demo_rows;
use crate::plugin_instances::{PluginHealth, PluginView};
use crate::plugin_settings::EntryKind;
use crate::song::inserts::EFFECTS;
use crate::song::plugin_choice::{set_plugins, tests::entry};

/// Plugins mit einem gestellten Zustand.
#[derive(Default)]
struct FakePlugins {
    view: RefCell<Option<PluginView>>,
    opened: RefCell<Vec<u64>>,
}

impl PluginInstances for FakePlugins {
    fn revision(&self) -> u64 {
        0
    }
    fn state_revision(&self) -> u64 {
        0
    }
    fn view(&self, _: u64) -> Option<PluginView> {
        self.view.borrow().clone()
    }
    fn set_param(&self, _: u64, _: u32, _: f64) {}
    fn load_preset(&self, _: u64, _: usize) {}
    fn open_window(&self, instance: u64, _: &str) {
        self.opened.borrow_mut().push(instance);
    }
    fn close_window(&self, _: u64) {}
    fn reload(&self, _: u64) {}
    fn states(&self) -> Vec<PluginState> {
        Vec::new()
    }
    fn refresher(&self) -> Box<dyn FnOnce() + Send> {
        Box::new(|| {})
    }
    fn replace(&self, _: &Project, _: &[PluginState]) {}
    fn copy_state(&self, _: u64, _: &PluginRef) {}
}

struct Setup<'a> {
    shell: Entity<Shell>,
    probe: RecordingLink,
    plugins: Rc<FakePlugins>,
    track: TrackId,
    cx: &'a mut VisualTestContext,
}

/// Demo Projekt mit leeren Plätzen, die erste Spur ist gewählt.
fn setup(cx: &mut TestAppContext) -> Setup<'_> {
    cx.update(|cx| {
        cx.bind_keys(crate::global_key_bindings());
        crate::song::track_actions::bind_keys(cx);
    });
    let probe = RecordingLink::new();
    let link = Box::new(probe.clone());
    let plugins = Rc::new(FakePlugins::default());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(gpui::size(px(1280.0), px(800.0)));
    let track = shell.update(cx, |shell, cx| {
        shell.set_plugin_instances(plugins.clone());
        shell.song_page.update(cx, |page, cx| {
            let id = page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
                for track in &mut project.tracks {
                    track.inserts.fill(Slot::Empty);
                }
                project.master_inserts.fill(Slot::Empty);
                project.tracks[0].id
            });
            page.select_track(Some(id), cx);
            id
        })
    });
    cx.run_until_parked();
    Setup {
        shell,
        probe,
        plugins,
        track,
        cx,
    }
}

fn index(short: &str) -> usize {
    EFFECTS.iter().position(|e| e.short == short).unwrap()
}

impl Setup<'_> {
    fn key(&self, slot: usize) -> Key {
        (InsertOwner::Track(self.track), slot)
    }

    fn act(&mut self, act: impl FnOnce(&mut Shell, &mut Context<Shell>)) {
        self.shell.update(self.cx, |s, cx| {
            act(s, cx);
            cx.notify();
        });
        self.cx.run_until_parked();
    }

    fn menu(&mut self, slot: usize) {
        let (track, at) = (self.track, point(px(300.0), px(200.0)));
        self.act(|s, cx| {
            s.song_page
                .update(cx, |page, cx| page.open_insert_menu(track, slot, at, cx))
        });
    }

    fn sees(&mut self, id: &str) -> bool {
        let id: &'static str = Box::leak(id.to_owned().into_boxed_str());
        self.cx.debug_bounds(id).is_some()
    }

    fn click(&mut self, id: &str) {
        let id: &'static str = Box::leak(id.to_owned().into_boxed_str());
        let at = self.cx.debug_bounds(id).expect(id).center();
        self.cx.simulate_click(at, Modifiers::default());
        self.cx.run_until_parked();
    }

    fn keys(&mut self, keys: &str) {
        self.cx.simulate_keystrokes(keys);
        self.cx.run_until_parked();
    }

    fn windows(&mut self) -> Vec<Key> {
        self.shell
            .read_with(self.cx, |s, _| s.effects.keys().to_vec())
    }

    fn name(&mut self, key: Key) -> Option<String> {
        self.shell.read_with(self.cx, |s, cx| {
            effect_logic::info(s.song_page.read(cx).project(), key).map(|i| i.effect)
        })
    }

    fn event(&mut self, event: MixerEvent) {
        self.act(|s, cx| s.apply_mixer(&event, cx));
    }

    fn status(&mut self) -> String {
        self.shell.read_with(self.cx, |s, _| {
            s.status
                .as_ref()
                .map_or(String::new(), |(t, _)| t.to_string())
        })
    }
}

#[gpui::test]
fn a_folder_opens_with_a_click_and_its_effect_goes_into_the_slot(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.menu(2);
    let eq = format!("effect-menu-effect-{}", index("Lin EQ"));
    assert!(t.sees("effect-menu-folder-EQ") && !t.sees(&eq));
    t.click("effect-menu-folder-EQ");
    assert!(t.sees(&eq));
    t.click("effect-menu-folder-Dynamik");
    assert!(!t.sees(&eq), "nur ein Ordner ist offen");
    t.click("effect-menu-folder-EQ");
    t.click(&eq);
    let key = t.key(2);
    assert_eq!(t.name(key).as_deref(), Some("Lin EQ"));
    assert!(!t.sees("effect-menu"));
    assert_eq!(t.windows(), [key]);
}

#[gpui::test]
fn typing_searches_at_once_and_enter_takes_the_first_hit(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.menu(0);
    let sent = t.probe.sent().len();
    // Umschalt+M, Leertaste und Pfeile gehören der Suche, nicht der Spur.
    t.cx.simulate_input("Soft C");
    t.cx.run_until_parked();
    assert_eq!(t.probe.sent().len(), sent, "die Leertaste spielt nicht");
    assert!(!t.sees("effect-menu-folder-EQ"));
    let caret = t.cx.debug_bounds("caret").expect("Schreibmarke");
    assert!(caret.size.height > px(8.0) && caret.size.width < px(3.0));
    t.keys("enter");
    let key = t.key(0);
    assert_eq!(t.name(key).as_deref(), Some("Soft Clip"));
}

#[gpui::test]
fn arrows_open_a_folder_and_escape_gives_the_keys_back(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.menu(0);
    // Dynamik, EQ, darin Dyn EQ und EQ.
    t.keys("down down right down down enter");
    let key = t.key(0);
    assert_eq!(t.name(key).as_deref(), Some("EQ"));
    t.menu(1);
    t.keys("x escape");
    assert!(t.sees("effect-menu-folder-EQ"), "erst geht die Suche");
    t.keys("escape");
    assert!(!t.sees("effect-menu"));
    let sent = t.probe.sent().len();
    t.keys("space");
    assert!(t.probe.sent().len() > sent, "die Leertaste spielt wieder");
}

#[gpui::test]
fn the_menu_stays_inside_a_small_window(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.cx.simulate_resize(gpui::size(px(700.0), px(320.0)));
    t.menu(0);
    t.click("effect-menu-folder-Dynamik");
    let menu = t.cx.debug_bounds("effect-menu").unwrap();
    assert!(
        menu.top() >= px(0.0) && menu.bottom() <= px(320.0),
        "{menu:?}"
    );
}

#[gpui::test]
fn an_inserted_effect_opens_everywhere(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    let (track, owner) = (t.track, InsertOwner::Track(t.track));
    let choice = InsertChoice::Effect(index("Comp"));
    t.event(MixerEvent::Insert {
        track,
        slot: 4,
        choice,
    });
    assert_eq!(t.windows().last(), Some(&(owner, 4)));
    t.event(MixerEvent::MasterInsert { slot: 1, choice });
    assert_eq!(t.windows().last(), Some(&(InsertOwner::Master, 1)));
    t.act(|s, cx| {
        s.browser
            .update(cx, |_, cx| cx.emit(PickEffect(index("Gate"))))
    });
    assert_eq!(t.windows().last(), Some(&(owner, 0)));
    t.act(|s, cx| s.set_advanced_effects(true, cx));
    t.menu(6);
    t.cx.simulate_input("vintage");
    t.keys("enter");
    assert!(t.shell.read_with(t.cx, |s, _| s.prefs.advanced_effects()));
    assert_eq!(t.windows().last(), Some(&(owner, 6)));
}

#[gpui::test]
fn undo_closes_the_window_and_redo_does_not_open_it(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.menu(0);
    t.cx.simulate_input("maxi");
    t.keys("enter");
    assert_eq!(t.windows().len(), 1);
    t.act(|s, cx| s.undo(cx));
    let key = t.key(0);
    assert_eq!((t.name(key), t.windows().len()), (None, 0), "ein Schritt");
    t.act(|s, cx| s.redo(cx));
    assert_eq!(t.name(key).as_deref(), Some("Maxi"));
    assert!(t.windows().is_empty());
}

#[gpui::test]
fn copies_moves_and_chains_open_nothing(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    let track = t.track;
    t.act(|s, cx| {
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| p.tracks[0].inserts[0] = Slot::built_in("EQ"))
        })
    });
    let drag = FxDrag {
        source: FxSource::Slot {
            owner: FxOwner::Track(track),
            slot: 0,
        },
        label: "EQ".into(),
    };
    let target = FxTarget::MasterSlot(0);
    for ctrl in [false, true] {
        let drag = drag.clone();
        t.event(MixerEvent::FxDrop { target, drag, ctrl });
    }
    let master = |slot| (InsertOwner::Master, slot);
    assert!(t.name(master(0)).is_some() && t.name(master(1)).is_some());
    assert!(t.windows().is_empty());
    let at = point(px(300.0), px(200.0));
    t.act(|s, cx| s.request_chains(InsertOwner::Track(track), at, cx));
    t.click("preset-factory-0");
    let key = t.key(0);
    assert!(t.name(key).is_some());
    assert!(t.windows().is_empty());
}

/// Setzt das Plugin "Fremd" in Platz 0, die Ansicht dazu ist `health` mit oder ohne Fenster.
fn plugin(t: &mut Setup, health: PluginHealth, has_window: bool) {
    t.plugins.view.replace(Some(view(health, has_window)));
    set_plugins(&[entry("Fremd", EntryKind::AudioEffect)]);
    let choice = InsertChoice::Effect(EFFECTS.len());
    t.event(MixerEvent::Insert {
        track: t.track,
        slot: 0,
        choice,
    });
    t.act(|s, cx| s.poll_waiting_plugin(cx));
}

fn view(health: PluginHealth, has_window: bool) -> PluginView {
    PluginView {
        sidechain: false,
        outputs: 0,
        health,
        has_window,
        window_open: false,
        params: Vec::new(),
        presets: Arc::new([]),
        preset: None,
        latency: 0,
        misses: 0,
        note: None,
    }
}

#[gpui::test]
fn a_plugin_opens_once_it_is_ready(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    plugin(&mut t, PluginHealth::Loading, false);
    assert!(t.plugins.opened.borrow().is_empty() && t.windows().is_empty());
    t.plugins
        .view
        .replace(Some(view(PluginHealth::Ready, true)));
    t.act(|s, cx| s.poll_waiting_plugin(cx));
    t.act(|s, cx| s.poll_waiting_plugin(cx));
    assert_eq!(t.plugins.opened.borrow().len(), 1, "sein eigenes, einmal");
    assert!(t.windows().is_empty());
}

#[gpui::test]
fn a_plugin_without_a_window_shows_its_knobs(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    plugin(&mut t, PluginHealth::Ready, false);
    assert!(t.plugins.opened.borrow().is_empty());
    assert_eq!(t.windows(), [t.key(0)]);
}

#[gpui::test]
fn a_plugin_that_fails_or_is_undone_opens_nothing(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    plugin(&mut t, PluginHealth::Failed("fehlt".into()), true);
    assert_eq!(t.status(), "Fremd startet nicht: fehlt");
    t.act(|s, cx| s.undo(cx));
    plugin(&mut t, PluginHealth::Loading, true);
    t.act(|s, cx| s.undo(cx));
    t.plugins
        .view
        .replace(Some(view(PluginHealth::Ready, true)));
    t.act(|s, cx| s.poll_waiting_plugin(cx));
    assert!(t.plugins.opened.borrow().is_empty() && t.windows().is_empty());
}

#[gpui::test]
fn the_browser_shows_the_same_folders(cx: &mut TestAppContext) {
    let mut t = setup(cx);
    t.act(|s, _| s.docks.left.visible = true);
    let eq = format!("browser-effect-{}", index("Lin EQ"));
    assert!(t.sees("browser-folder-Dynamik") && !t.sees(&eq));
    t.click("browser-folder-EQ");
    assert!(t.sees(&eq));
    t.keys("down down down enter");
    let key = t.key(0);
    assert_eq!(t.name(key).as_deref(), Some("Lin EQ"));
    assert_eq!(t.windows(), [key]);
}
