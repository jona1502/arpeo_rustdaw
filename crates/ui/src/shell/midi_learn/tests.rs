//! MIDI Learn durch die ganze Shell, mit einem gemerkten MIDI Eingang.

use gpui::{Modifiers, TestAppContext, VisualTestContext};
use rustdaw_model::{Project, Track};

use super::*;
use crate::link::RecordingLink;
use crate::mock::demo_rows;
use crate::song::demo::loaded;

const EQ: ControlTarget = ControlTarget::Effect {
    key: (InsertOwner::Track(TrackId(1)), 0),
    kind: FxKind::Eq,
    index: 0,
};
const VOLUME: ControlTarget = ControlTarget::TrackVolume(TrackId(1));
const PAN: ControlTarget = ControlTarget::TrackPan(TrackId(1));

fn cc(number: u8) -> MidiControl {
    MidiControl::new(0, number).unwrap()
}

/// Eine Shell mit einer Spur "Bass", auf Platz A ein EQ.
fn shell(cx: &mut TestAppContext) -> (Entity<Shell>, RecordingLink, &mut VisualTestContext) {
    let link = RecordingLink::new();
    let port = Box::new(link.clone());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(port, demo_rows(), cx));
    cx.simulate_resize(gpui::size(px(1600.0), px(1000.0)));
    shell.update_in(cx, |shell, window, cx| {
        window.focus(&shell.focus, cx);
        let mut project: Project = loaded(crate::song::demo::empty_project());
        let color = rustdaw_model::Rgb(1, 2, 3);
        let mut track = Track::new(TrackId(1), "Bass", color, TrackKind::Audio);
        track.inserts[0] = Slot::built_in("EQ");
        project.tracks = vec![track];
        shell
            .song_page
            .update(cx, |page, cx| page.edit_project(cx, |p| *p = project));
        shell.set_master_db(0.0, cx);
    });
    cx.run_until_parked();
    (shell, link, cx)
}

/// Dreht `control` und lässt die Shell einmal laufen.
fn turn(
    shell: &Entity<Shell>,
    link: &RecordingLink,
    cx: &mut VisualTestContext,
    control: MidiControl,
    value: f32,
) {
    link.turn(control, value);
    tick(shell, cx, Duration::ZERO);
}

fn tick(shell: &Entity<Shell>, cx: &mut VisualTestContext, later: Duration) {
    shell.update(cx, |s, cx| s.midi_tick(Instant::now() + later, cx));
    cx.run_until_parked();
}

fn learn(
    shell: &Entity<Shell>,
    link: &RecordingLink,
    cx: &mut VisualTestContext,
    target: ControlTarget,
    control: MidiControl,
    value: f32,
) {
    shell.update(cx, |s, cx| s.start_midi_learn(target, cx));
    // Deutlich bewegt: von etwas daneben nach `value`.
    let from = if value > 0.5 {
        value - 0.1
    } else {
        value + 0.1
    };
    turn(shell, link, cx, control, from);
    turn(shell, link, cx, control, value);
    assert!(!learning(shell, cx), "{control} nicht gelernt");
}

fn learning(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |s, _| s.midi_learn.learning.is_some())
}

fn frac(shell: &Entity<Shell>, cx: &mut VisualTestContext, target: ControlTarget) -> f32 {
    shell
        .read_with(cx, |s, cx| s.midi_frac(target, cx))
        .unwrap()
}

fn status(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |s, _| s.status.as_ref().unwrap().0.to_string())
}

fn undo_steps(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    let mut steps = 0;
    while shell.read_with(cx, |s, _| s.state.history().undo_label().is_some()) {
        shell.update(cx, |s, cx| s.undo(cx));
        steps += 1;
    }
    steps
}

fn right_click(cx: &mut VisualTestContext, what: String) {
    let at = cx
        .debug_bounds(Box::leak(what.clone().into_boxed_str()))
        .expect(&what)
        .center();
    cx.simulate_mouse_down(at, MouseButton::Right, Modifiers::default());
    cx.simulate_mouse_up(at, MouseButton::Right, Modifiers::default());
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, what: &'static str) {
    let at = cx.debug_bounds(what).expect(what).center();
    cx.simulate_click(at, Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn right_click_learns_and_releases(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    let master = || format!("Shell:{:?}", ControlTarget::MasterVolume);
    right_click(cx, master());
    assert!(cx.debug_bounds("midi-release").is_none(), "noch nichts");
    click(cx, "midi-assign");
    assert!(cx.debug_bounds("midi-learning").is_some(), "Hinweis");
    assert_eq!(link.claims(), (vec![], true));
    turn(&shell, &link, cx, cc(21), 0.2);
    turn(&shell, &link, cx, cc(21), 0.3);
    assert!(cx.debug_bounds("midi-learning").is_none());
    assert_eq!(
        status(&shell, cx),
        "CC 21, Kanal 1 steuert Master · Lautstärke"
    );
    assert_eq!(link.claims(), (vec![cc(21)], false));
    right_click(cx, master());
    click(cx, "midi-release");
    assert_eq!(link.claims(), (vec![], false));
    assert!(!link.turn(cc(21), 0.5), "gehört wieder dem Instrument");
    assert!(cx.debug_bounds("midi-assign").is_none(), "Menü zu");
}

#[gpui::test]
fn every_kind_of_control_opens_the_menu(cx: &mut TestAppContext) {
    let (shell, _link, cx) = shell(cx);
    let check = |cx: &mut VisualTestContext, view: &str, target: ControlTarget| {
        right_click(cx, format!("{view}:{target:?}"));
        shell.update(cx, |s, cx| {
            assert_eq!(s.midi_learn.menu.map(|m| m.0), Some(target), "{view}");
            s.close_midi_menu(cx);
        });
        cx.run_until_parked();
    };
    check(cx, "SongPage", VOLUME);
    check(cx, "SongPage", ControlTarget::MasterVolume);
    shell.update(cx, |s, cx| {
        s.run_command(VIEW_MIXER, cx);
        // Sonst liegt der Fader unter dem Rand des Docks.
        s.docks.resize(DockSide::Bottom, 400.0, (1600.0, 1000.0));
    });
    cx.run_until_parked();
    check(cx, "MixerView", VOLUME);
    check(cx, "MixerView", PAN);
    shell.update(cx, |s, cx| {
        s.effects.request((InsertOwner::Track(TrackId(1)), 0));
        cx.notify();
    });
    cx.run_until_parked();
    check(cx, "Shell", EQ);
    shell.update_in(cx, |s, window, cx| {
        // Das Effektfenster läge sonst über dem Kanalzug des Masters.
        let focus = s.focus.clone();
        let key = (InsertOwner::Track(TrackId(1)), 0);
        s.effects.close(key, &focus, window, cx);
        s.run_command(VIEW_MIXER_FULL, cx);
    });
    cx.run_until_parked();
    check(cx, "FullMixerView", VOLUME);
    check(cx, "FullMixerView", PAN);
    check(cx, "FullMixerView", ControlTarget::MasterVolume);
}

#[gpui::test]
fn escape_cancels_the_learning_and_nothing_else(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    shell.update(cx, |s, cx| {
        s.run_command(VIEW_MIXER_FULL, cx);
        s.start_midi_learn(VOLUME, cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(link.claims(), (vec![], false));
    shell.read_with(cx, |s, cx| {
        assert!(s.midi_learn.learning.is_none());
        assert!(s.full_mixer_open, "Escape blieb beim Lernen");
        assert!(s.midi_map(cx).is_empty());
    });
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    shell.read_with(cx, |s, _| assert!(!s.full_mixer_open, "danach wie immer"));
}

#[gpui::test]
fn a_fader_follows_after_the_pickup_as_one_undo_step(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    let start = frac(&shell, cx, VOLUME);
    learn(&shell, &link, cx, VOLUME, cc(7), 0.0);
    turn(&shell, &link, cx, cc(7), 0.2);
    assert_eq!(frac(&shell, cx, VOLUME), start, "springt nicht");
    for value in [1.0, 0.9, 0.5, 0.4] {
        turn(&shell, &link, cx, cc(7), value);
    }
    assert!((frac(&shell, cx, VOLUME) - 0.4).abs() < 0.001);
    tick(&shell, cx, Duration::from_secs(1));
    assert_eq!(undo_steps(&shell, cx), 1);
    assert_eq!(frac(&shell, cx, VOLUME), start);
    turn(&shell, &link, cx, cc(7), 0.39);
    assert_eq!(frac(&shell, cx, VOLUME), start, "nach Undo erst kreuzen");
}

#[gpui::test]
fn two_hands_are_two_steps_and_undo_ends_a_running_move(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    learn(&shell, &link, cx, VOLUME, cc(7), 0.0);
    learn(&shell, &link, cx, PAN, cc(8), 0.0);
    for value in [1.0, 0.9, 0.8, 0.7] {
        link.turn(cc(8), value);
        turn(&shell, &link, cx, cc(7), value);
    }
    assert!((frac(&shell, cx, PAN) - 0.7).abs() < 0.001);
    // Noch in Bewegung: Undo schließt sie ab.
    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!(undo_steps(&shell, cx), 1, "je Regler ein Schritt");
    assert_eq!(frac(&shell, cx, PAN), 0.5);
}

#[gpui::test]
fn master_and_effect_follow_and_reach_the_engine(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    learn(&shell, &link, cx, ControlTarget::MasterVolume, cc(1), 0.0);
    learn(&shell, &link, cx, EQ, cc(2), 0.0);
    for value in [1.0, 0.25] {
        link.turn(cc(1), value);
        turn(&shell, &link, cx, cc(2), value);
    }
    assert!((frac(&shell, cx, ControlTarget::MasterVolume) - 0.25).abs() < 0.001);
    assert!((frac(&shell, cx, EQ) - 0.25).abs() < 0.001);
    assert!(!link.insert_params().is_empty());
    tick(&shell, cx, Duration::from_secs(1));
    assert_eq!(undo_steps(&shell, cx), 0, "wie mit der Maus");
}

#[gpui::test]
fn a_controller_learned_twice_moves_to_the_new_target(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    learn(&shell, &link, cx, VOLUME, cc(7), 0.0);
    learn(&shell, &link, cx, PAN, cc(7), 0.0);
    assert_eq!(
        status(&shell, cx),
        "CC 7, Kanal 1 steuert Bass · Pan, nicht mehr Bass · Lautstärke"
    );
    shell.read_with(cx, |s, cx| {
        assert_eq!(s.midi_map(cx).entries(), [(cc(7), PAN)]);
    });
}

#[gpui::test]
fn a_deleted_track_rests_its_controller_until_undo(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    learn(&shell, &link, cx, VOLUME, cc(7), 0.5);
    shell.update(cx, |s, cx| {
        s.apply_mixer(&MixerEvent::Delete { track: TrackId(1) }, cx);
    });
    tick(&shell, cx, Duration::ZERO);
    assert_eq!(link.claims(), (vec![], false), "zurück beim Instrument");
    shell.read_with(cx, |s, cx| assert!(s.midi_map(cx).is_empty()));
    shell.update(cx, |s, cx| s.undo(cx));
    tick(&shell, cx, Duration::ZERO);
    assert_eq!(link.claims(), (vec![cc(7)], false));
    // Verschwindet der Regler beim Lernen, endet es.
    shell.update(cx, |s, cx| {
        s.start_midi_learn(PAN, cx);
        s.apply_mixer(&MixerEvent::Delete { track: TrackId(1) }, cx);
    });
    tick(&shell, cx, Duration::ZERO);
    assert_eq!(link.claims(), (vec![], false));
}

#[gpui::test]
fn a_plugin_parameter_follows_by_its_instance(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    let plugin = Rc::new(crate::shell::project::tests::OnePlugin::default());
    shell.update(cx, |s, cx| {
        s.set_plugin_instances(plugin.clone());
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| {
                p.tracks[0].inserts[3] = Slot::Plugin {
                    name: "Hall".to_owned(),
                    bypass: false,
                    external: Some(rustdaw_model::PluginRef {
                        id: "a.b".to_owned(),
                        path: "/x.vst3".into(),
                        instance: 5,
                        instrument: false,
                        cables: Default::default(),
                    }),
                    sidechain: None,
                };
            });
        });
        s.effects.request((InsertOwner::Track(TrackId(1)), 3));
        cx.notify();
    });
    cx.run_until_parked();
    let target = ControlTarget::Plugin {
        instance: 5,
        param: 700,
    };
    right_click(cx, format!("Shell:{target:?}"));
    click(cx, "midi-assign");
    // Der Regler steht bei 5 im Bereich -10 bis 10, also bei 0,75.
    turn(&shell, &link, cx, cc(20), 0.4);
    turn(&shell, &link, cx, cc(20), 0.5);
    assert!(status(&shell, cx).ends_with("Hall · Drive"));
    turn(&shell, &link, cx, cc(20), 0.6);
    assert!(plugin.0.borrow().is_empty(), "noch nicht gekreuzt");
    turn(&shell, &link, cx, cc(20), 1.0);
    shell.update(cx, |s, cx| {
        let move_slot = |p: &mut Project| p.tracks[0].inserts.swap(3, 5);
        s.song_page
            .update(cx, |page, cx| page.edit_project(cx, move_slot));
    });
    turn(&shell, &link, cx, cc(20), 0.0);
    assert_eq!(*plugin.0.borrow(), [(700, 10.0), (700, -10.0)]);
}

/// Stellt Pan wie die Maus auf `to`, je Aufruf ein eigener Undo Schritt.
fn set_pan(shell: &Entity<Shell>, cx: &mut VisualTestContext, to: f32) {
    shell.update(cx, |s, cx| {
        let from = pan(s, cx);
        let track = TrackId(1);
        s.apply_mixer(&MixerEvent::Pan { track, from, to }, cx);
    });
    // Länger als die Zusammenfassung der Historie.
    std::thread::sleep(Duration::from_millis(550));
}

fn pan(shell: &Shell, cx: &App) -> f32 {
    let project = shell.song_page.read(cx).project();
    project.track(TrackId(1)).unwrap().pan
}

#[gpui::test]
fn a_history_jump_counts_the_running_move(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    let start = frac(&shell, cx, VOLUME);
    learn(&shell, &link, cx, VOLUME, cc(7), 0.0);
    for to in [0.2, 0.4, 0.6] {
        set_pan(&shell, cx, to);
    }
    turn(&shell, &link, cx, cc(7), 1.0);
    shell.update(cx, |s, cx| s.jump_to_history(1, cx));
    shell.read_with(cx, |s, cx| assert_eq!(pan(s, cx), 0.2));
    assert_eq!(frac(&shell, cx, VOLUME), start);
    // Vorwärts: die Bewegung ist ein neuer Schritt, das alte Redo gibt es nicht mehr.
    turn(&shell, &link, cx, cc(7), 0.9);
    turn(&shell, &link, cx, cc(7), 0.0);
    let moved = frac(&shell, cx, VOLUME);
    assert_ne!(moved, start);
    shell.update(cx, |s, cx| s.jump_to_history(3, cx));
    shell.read_with(cx, |s, cx| assert_eq!(pan(s, cx), 0.2));
    assert_eq!(frac(&shell, cx, VOLUME), moved);
}

#[gpui::test]
fn another_edit_never_swallows_the_running_move(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    let start = frac(&shell, cx, VOLUME);
    learn(&shell, &link, cx, VOLUME, cc(7), 0.0);
    turn(&shell, &link, cx, cc(7), 1.0);
    // Über die Spurliste, noch in der Bewegung.
    shell.update(cx, |s, cx| {
        s.song_page
            .update(cx, |page, cx| page.delete_track(TrackId(1), cx));
    });
    cx.run_until_parked();
    tick(&shell, cx, Duration::from_secs(1));
    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!(frac(&shell, cx, VOLUME), 1.0, "die Spur ist zurück");
    assert_eq!(undo_steps(&shell, cx), 1);
    assert_eq!(frac(&shell, cx, VOLUME), start);
}

#[gpui::test]
fn a_step_of_the_beat_page_comes_after_the_running_move(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    let start = frac(&shell, cx, VOLUME);
    learn(&shell, &link, cx, VOLUME, cc(7), 0.0);
    turn(&shell, &link, cx, cc(7), 1.0);
    shell.update(cx, |s, cx| {
        let (track, step) = (TrackId(0), 0);
        s.state.send_command(Command::ToggleStep { track, step });
        s.undo(cx);
    });
    assert_eq!(frac(&shell, cx, VOLUME), 1.0, "nur der Step ist weg");
    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!(frac(&shell, cx, VOLUME), start);
}

/// Lernt CC 7 auf die Lautstärke und führt sie auf 0,4.
fn held_at_04(shell: &Entity<Shell>, link: &RecordingLink, cx: &mut VisualTestContext) {
    learn(shell, link, cx, VOLUME, cc(7), 0.0);
    turn(shell, link, cx, cc(7), 1.0);
    turn(shell, link, cx, cc(7), 0.4);
    assert!((frac(shell, cx, VOLUME) - 0.4).abs() < 0.001);
}

/// Der Controller steht inzwischen woanders und muss den Regler neu abholen.
fn picks_up_again(shell: &Entity<Shell>, link: &RecordingLink, cx: &mut VisualTestContext) {
    turn(shell, link, cx, cc(7), 0.96);
    assert!((frac(shell, cx, VOLUME) - 0.4).abs() < 0.001, "springt");
    turn(shell, link, cx, cc(7), 0.38);
    assert!((frac(shell, cx, VOLUME) - 0.38).abs() < 0.001, "abgeholt");
}

#[gpui::test]
fn no_jump_after_the_track_was_gone(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    held_at_04(&shell, &link, cx);
    shell.update(cx, |s, cx| {
        s.apply_mixer(&MixerEvent::Delete { track: TrackId(1) }, cx);
    });
    tick(&shell, cx, Duration::ZERO);
    assert!(!link.turn(cc(7), 0.95), "gehört dem Instrument");
    shell.update(cx, |s, cx| s.undo(cx));
    tick(&shell, cx, Duration::ZERO);
    picks_up_again(&shell, &link, cx);
}

#[gpui::test]
fn no_jump_after_values_were_dropped_while_learning(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    held_at_04(&shell, &link, cx);
    shell.update(cx, |s, cx| s.start_midi_learn(PAN, cx));
    turn(&shell, &link, cx, cc(3), 0.4);
    link.turn(cc(3), 0.5);
    link.turn(cc(7), 0.95);
    tick(&shell, cx, Duration::ZERO);
    picks_up_again(&shell, &link, cx);
}

#[gpui::test]
fn no_jump_after_another_input_was_connected(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    held_at_04(&shell, &link, cx);
    link.switch_input();
    picks_up_again(&shell, &link, cx);
}

/// Solange die app ein Plugin noch nicht kennt, gehen die Werte seines Controllers verloren.
#[gpui::test]
fn no_jump_after_the_target_was_unreachable(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    let plugin = Rc::new(crate::shell::project::tests::OnePlugin::default());
    let target = ControlTarget::Plugin {
        instance: 5,
        param: 700,
    };
    shell.update(cx, |s, cx| {
        s.set_plugin_instances(plugin.clone());
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| {
                p.tracks[0].inserts[3] = Slot::Plugin {
                    name: "Hall".to_owned(),
                    bypass: false,
                    external: Some(rustdaw_model::PluginRef {
                        id: "a.b".to_owned(),
                        path: "/x.vst3".into(),
                        instance: 5,
                        instrument: false,
                        cables: Default::default(),
                    }),
                    sidechain: None,
                };
            });
        });
    });
    learn(&shell, &link, cx, target, cc(7), 0.0);
    turn(&shell, &link, cx, cc(7), 1.0);
    let none = Rc::new(crate::plugin_instances::NoInstances);
    shell.update(cx, |s, _| s.set_plugin_instances(none));
    turn(&shell, &link, cx, cc(7), 0.1);
    shell.update(cx, |s, _| s.set_plugin_instances(plugin.clone()));
    turn(&shell, &link, cx, cc(7), 0.2);
    assert_eq!(*plugin.0.borrow(), [(700, 10.0)], "springt");
}

/// Ein zitternder Regler, auch ein schon zugewiesener, drängt sich beim Lernen nicht vor.
#[gpui::test]
fn learning_waits_for_a_clear_move(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    held_at_04(&shell, &link, cx);
    shell.update(cx, |s, cx| s.start_midi_learn(PAN, cx));
    let step = 1.0 / 127.0;
    for i in 0..20 {
        let shake = if i % 2 == 0 { step } else { -step };
        link.turn(cc(7), 0.4 + shake);
        link.turn(cc(2), 0.7 + shake);
        tick(&shell, cx, Duration::ZERO);
    }
    assert!(learning(&shell, cx), "nur Zittern");
    // Im selben Takt: der zitternde kommt zuerst, der bewegte zählt.
    link.turn(cc(30), 0.2);
    tick(&shell, cx, Duration::ZERO);
    link.turn(cc(7), 0.4);
    link.turn(cc(30), 0.3);
    tick(&shell, cx, Duration::ZERO);
    assert!(!learning(&shell, cx));
    shell.read_with(cx, |s, _| {
        assert_eq!(s.midi_learn.map.control_of(PAN), Some(cc(30)));
        assert_eq!(s.midi_learn.map.control_of(VOLUME), Some(cc(7)));
    });
}

#[gpui::test]
fn an_arrow_key_in_the_history_takes_back_the_running_move_only(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    let start = frac(&shell, cx, VOLUME);
    learn(&shell, &link, cx, VOLUME, cc(7), 0.0);
    set_pan(&shell, cx, 0.2);
    turn(&shell, &link, cx, cc(7), 1.0);
    shell.update(cx, |s, cx| s.navigate_history(HistoryNav::Up, cx));
    shell.read_with(cx, |s, cx| assert_eq!(pan(s, cx), 0.2));
    assert_eq!(frac(&shell, cx, VOLUME), start);
}

/// Undo nimmt nur die laufende Bewegung zurück. Die Reglerwerte des vorher verschobenen Effekts
/// bleiben bei ihm und gehen erst mit dem nächsten Undo an den alten Platz.
#[gpui::test]
fn undo_during_a_move_leaves_a_moved_effect_alone(cx: &mut TestAppContext) {
    let (shell, link, cx) = shell(cx);
    learn(&shell, &link, cx, VOLUME, cc(7), 0.0);
    let kind = FxKind::from_name("EQ").unwrap();
    let key = |slot| (InsertOwner::Track(TrackId(1)), slot);
    let knobs = |cx: &mut VisualTestContext, slot| {
        shell.read_with(cx, |s, _| s.effects.values().values(key(slot), kind))
    };
    let start = knobs(cx, 0)[0];
    shell.update(cx, |s, cx| {
        s.set_effect_param(key(0), kind, 0, start * 0.5, cx);
        cx.notify();
    });
    cx.run_until_parked();
    let turned = knobs(cx, 0)[0];
    assert_ne!(turned, start);
    let (owner, from, to) = (crate::fxdrop::FxOwner::Track(TrackId(1)), 0, 3);
    shell.update(cx, |s, cx| {
        s.apply_mixer(&MixerEvent::MoveInsert { owner, from, to }, cx);
        cx.notify();
    });
    cx.run_until_parked();
    for value in [1.0, 0.9, 0.8, 0.7] {
        turn(&shell, &link, cx, cc(7), value);
    }
    let undo = |cx: &mut VisualTestContext| {
        shell.update(cx, |s, cx| {
            s.undo(cx);
            cx.notify();
        });
        cx.run_until_parked();
    };
    undo(cx);
    assert_eq!(knobs(cx, 3)[0], turned, "nur der Fader geht zurück");
    undo(cx);
    assert_eq!(knobs(cx, 0)[0], turned, "jetzt der Effekt");
}
