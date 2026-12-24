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

/// Eine Shell mit Tune im ersten Platz der ersten Spur, das Fenster ist offen.
fn open(cx: &mut TestAppContext) -> (Entity<Shell>, RecordingLink, &mut VisualTestContext) {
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

#[gpui::test]
fn the_reading_reaches_only_the_open_window(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(cx);
    probe.set_pitch(Some(sung()));
    tick(&shell, cx);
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
