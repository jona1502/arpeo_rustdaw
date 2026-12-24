//! Das Tune Fenster in der ganzen Shell: Messwerte, Klaviatur und "Übernehmen".

use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};
use rustdaw_model::{KeyChange, KeyMode};

use super::*;
use crate::link::{PitchFrame, RecordingLink, ToneFrame};
use crate::mock::demo_rows;
use crate::tune::TuneMap;

const KEY: Key = (InsertOwner::Track(TrackId(0)), 0);

fn tune() -> FxKind {
    FxKind::from_name("Tune").unwrap()
}

/// Eine Shell mit Tune im ersten Platz der ersten Spur, das Fenster zeigt alle Regler.
fn open(cx: &mut TestAppContext) -> (Entity<Shell>, RecordingLink, &mut VisualTestContext) {
    let (shell, probe, cx) = open_simple(cx);
    shell.update(cx, |shell, cx| shell.set_advanced_effects(true, cx));
    cx.run_until_parked();
    (shell, probe, cx)
}

/// Dieselbe Shell mit der einfachen Ansicht, wie beim ersten Start.
fn open_simple(cx: &mut TestAppContext) -> (Entity<Shell>, RecordingLink, &mut VisualTestContext) {
    let probe = RecordingLink::new();
    let link = Box::new(probe.clone());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(size(px(1280.0), px(800.0)));
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
                project.tracks[0].id = TrackId(0);
                project.tracks[0].inserts[0] = Slot::Plugin {
                    name: "Tune".into(),
                    bypass: false,
                    external: None,
                };
                project.keys = vec![KeyChange {
                    at: Tick::ZERO,
                    tonic: 7,
                    mode: KeyMode::Major,
                }];
            });
        });
        shell.effects.request(KEY);
        cx.notify();
    });
    cx.run_until_parked();
    (shell, probe, cx)
}

fn tick(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| shell.sync_tune(Instant::now(), 0.016, cx));
    cx.run_until_parked();
}

fn sung() -> PitchFrame {
    PitchFrame {
        tone: Some(ToneFrame {
            pitch: 57.2,
            target: 57.0,
            cents: -20.0,
        }),
        key: Some((9, KeyMode::Minor)),
        certainty: 0.9,
        notes: 0xfff,
    }
}

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).expect(id).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

/// Werte von Grundton und Tonleiter.
fn key_values(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (f32, f32) {
    let map = TuneMap::of(tune());
    let values = shell.read_with(cx, |s, _| s.effects.values().values(KEY, tune()));
    (values[map.root.unwrap()], values[map.scale.unwrap()])
}

/// Der Wert, den `adopt` für die Tonart einstellt.
fn wanted(tonic: u8, mode: KeyMode) -> (f32, f32) {
    let map = TuneMap::of(tune());
    let mut values = crate::fx_values::defaults(tune());
    for (i, value) in map.adopt(&values.clone(), tonic, mode) {
        values[i] = value;
    }
    (values[map.root.unwrap()], values[map.scale.unwrap()])
}

#[gpui::test]
fn the_window_fits_on_a_small_screen(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(cx);
    tick(&shell, cx);
    for id in ["tune-adopt", "tune-project-key", "tune-note-11"] {
        let b = cx.debug_bounds(id).expect(id);
        assert!(b.right() < px(1280.0) && b.bottom() < px(800.0), "{b:?}");
    }
}

/// Klickt im Umschalter der Titelleiste auf "Einfach" oder "Erweitert".
fn choose_view(cx: &mut VisualTestContext, advanced: bool) {
    let b = cx.debug_bounds("effect-view").unwrap();
    let part = b.size.width * if advanced { 0.75 } else { 0.25 };
    let at = gpui::point(b.origin.x + part, b.center().y);
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn the_window_starts_simple_and_the_switch_changes_no_value(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open_simple(cx);
    let all = |cx: &mut VisualTestContext| cx.debug_bounds("tune-note-0").is_some();
    assert!(!all(cx) && cx.debug_bounds("tune-root").is_some());
    let sent = probe.insert_params().len();
    choose_view(cx, true);
    assert!(all(cx) && cx.debug_bounds("tune-root").is_none());
    let remembered = |shell: &Shell| shell.prefs.advanced_effects();
    assert!(shell.read_with(cx, |s, _| remembered(s)));
    choose_view(cx, false);
    assert!(!all(cx));
    assert!(!shell.read_with(cx, |s, _| remembered(s)));
    assert_eq!(probe.insert_params().len(), sent);
}

#[gpui::test]
fn a_hidden_knob_that_is_heard_marks_the_switch(cx: &mut TestAppContext) {
    let (shell, _, cx) = open_simple(cx);
    let marked = |cx: &mut VisualTestContext| cx.debug_bounds("effect-view-mark").is_some();
    assert!(!marked(cx));
    let mix = (0..tune().param_count())
        .find(|&i| tune().param(i).unwrap().name == "Mix")
        .unwrap();
    shell.update(cx, |shell, cx| {
        shell.set_inspector_param(KEY, tune(), mix, 0.25, cx);
    });
    cx.run_until_parked();
    assert!(marked(cx));
    choose_view(cx, true);
    assert!(!marked(cx), "in Erweitert ist der Regler zu sehen");
}

#[gpui::test]
fn the_simple_view_sets_the_key_by_hand(cx: &mut TestAppContext) {
    let (shell, _, cx) = open_simple(cx);
    // Dritter Eintrag beider Listen: D und Moll.
    for id in ["tune-root", "tune-scale"] {
        click(cx, id);
        let field = cx.debug_bounds(id).unwrap();
        let row = field.bottom() + px(4.0 + 5.0 + 2.5 * 26.0);
        let at = gpui::point(field.center().x, row);
        cx.simulate_click(at, Modifiers::default());
        cx.run_until_parked();
    }
    assert_eq!(key_values(&shell, cx), wanted(2, KeyMode::Minor));
}

#[gpui::test]
fn the_reading_reaches_only_the_open_window(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    probe.set_pitch(Some(sung()));
    probe.set_delay(Some(42.7));
    tick(&shell, cx);
    let delay = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.effects.tune_view(KEY).unwrap().read(cx).live_state().1
        })
    };
    assert_eq!(delay(&shell, cx).as_deref(), Some("43 ms"));
    let voice = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, cx| {
            s.effects.tune_view(KEY).unwrap().read(cx).live().voice()
        })
    };
    assert_eq!(voice(&shell, cx).unwrap().target, 57);
    shell.update_in(cx, |shell, window, cx| {
        let focus = shell.focus.clone();
        shell.effects.close(KEY, &focus, window, cx);
    });
    tick(&shell, cx);
    assert_eq!(voice(&shell, cx), None, "geschlossen und geleert");
    assert_eq!(delay(&shell, cx), None);
}

#[gpui::test]
fn adopting_the_detected_key_is_one_undo_step(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    let before = key_values(&shell, cx);
    click(cx, "tune-adopt");
    assert_eq!(key_values(&shell, cx), before, "ohne Tonart kein Knopf");
    probe.set_pitch(Some(sung()));
    tick(&shell, cx);
    click(cx, "tune-adopt");
    let a_minor = wanted(9, KeyMode::Minor);
    assert_ne!(before, a_minor);
    assert_eq!(key_values(&shell, cx), a_minor);
    let sent = probe.insert_params().len();
    assert!(sent >= 2, "die Engine bekommt die Werte");
    // Ein später gedrehter Regler übersteht das Undo.
    let mix = (0..tune().param_count())
        .find(|&i| tune().param(i).unwrap().name == "Mix")
        .unwrap();
    shell.update(cx, |shell, cx| {
        shell.set_inspector_param(KEY, tune(), mix, 0.25, cx);
        shell.undo(cx);
    });
    assert_eq!(key_values(&shell, cx), before);
    shell.update(cx, |shell, cx| {
        assert_eq!(shell.effects.values().values(KEY, tune())[mix], 0.25);
        assert!(!shell.state.history().can_undo(), "genau ein Schritt");
        shell.redo(cx);
    });
    assert_eq!(key_values(&shell, cx), a_minor);
}

#[gpui::test]
fn the_key_of_the_project_can_be_adopted(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(cx);
    tick(&shell, cx);
    click(cx, "tune-project-key");
    assert_eq!(key_values(&shell, cx), wanted(7, KeyMode::Major));
}

#[gpui::test]
fn undo_leaves_another_effect_in_the_slot_alone(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    shell.update(cx, |shell, cx| {
        let root = TuneMap::of(tune()).root.unwrap();
        shell.set_tune_params(KEY, tune(), &[(root, 9.0)], "Tonart", cx);
        assert!(shell.state.history().can_undo());
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| {
                p.tracks[0].inserts[0] = Slot::Plugin {
                    name: "EQ".into(),
                    bypass: false,
                    external: None,
                };
            });
        });
    });
    let sent = probe.insert_params().len();
    shell.update(cx, |shell, cx| shell.undo(cx));
    assert_eq!(probe.insert_params().len(), sent);
}

/// Steht "Eigene" schon da, schaltet ein Klick nur die Note. Ändert er allein die Tonleiter, ist
/// das trotzdem ein Undo Schritt.
#[gpui::test]
fn a_changed_scale_is_always_an_undo_step(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(cx);
    let map = TuneMap::of(tune());
    // Chromatisch, aber der Schalter von C ist aus: der Klick auf C ändert nur die Tonleiter.
    let c = map.notes[0].unwrap();
    shell.update(cx, |shell, cx| {
        shell.set_inspector_param(KEY, tune(), c, 0.0, cx);
        assert!(!shell.state.history().can_undo());
    });
    cx.run_until_parked();
    let before = key_values(&shell, cx);
    click(cx, "tune-note-0");
    assert_ne!(key_values(&shell, cx), before);
    shell.update(cx, |shell, cx| {
        assert!(shell.state.history().can_undo());
        shell.undo(cx);
    });
    assert_eq!(key_values(&shell, cx), before);
}
