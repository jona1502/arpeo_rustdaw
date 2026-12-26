//! Der Rechtsklick "MIDI zuweisen" in jeder Ansicht der Effektfenster (ADR 0070, 0071).

use gpui::{Bounds, Modifiers, Pixels, TestAppContext, VisualTestContext};

use super::*;
use crate::fx_look::Plan;
use crate::link::RecordingLink;
use crate::midi_learn::ControlTarget;
use crate::mock::demo_rows;
use crate::tune::TuneMap;

const KEY: Key = (InsertOwner::Track(TrackId(0)), 0);

/// Eine Shell mit dem Fenster des Effekts `name`.
fn open<'a>(
    name: &str,
    advanced: bool,
    cx: &'a mut TestAppContext,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let link = Box::new(RecordingLink::new());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(gpui::size(px(1280.0), px(800.0)));
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |project| {
                *project = crate::song::demo::demo_project();
                project.tracks[0].id = TrackId(0);
                project.tracks[0].inserts[0] = Slot::built_in(name);
            });
        });
        shell.set_advanced_effects(advanced, cx);
        shell.effects.request(KEY);
        cx.notify();
    });
    cx.run_until_parked();
    (shell, cx)
}

/// Die Auswahl "Sidechain" steht in beiden Ansichten neben "Entfernen", und Undo nimmt sie zurück.
#[gpui::test]
fn a_built_in_compressor_offers_a_sidechain_in_both_views(cx: &mut TestAppContext) {
    for name in ["Comp", "Gate", "Vintage"] {
        for advanced in [false, true] {
            let (shell, cx) = open(name, advanced, cx);
            let (pick, remove) = (bounds(cx, "effect-sidechain"), bounds(cx, "effect-remove"));
            assert!(pick.right() < remove.left(), "{name} {advanced}");
            let source = |cx: &mut VisualTestContext| {
                shell.read_with(cx, |s, cx| {
                    let page = s.song_page.read(cx);
                    let cables = page.project().tracks[0].inserts[0].cables();
                    cables.and_then(|c| c.sidechain)
                })
            };
            assert_eq!(source(cx), None);
            let other = shell.read_with(cx, |s, cx| s.song_page.read(cx).project().tracks[1].id);
            shell.update(cx, |s, cx| s.pick_sidechain(KEY, 1, cx));
            cx.run_until_parked();
            assert_eq!(source(cx), Some(other), "{name}");
            shell.update(cx, |s, cx| s.pick_sidechain(KEY, 0, cx));
            cx.run_until_parked();
            assert_eq!(source(cx), None, "Aus");
            shell.update(cx, |s, cx| s.undo(cx));
            cx.run_until_parked();
            assert_eq!(source(cx), Some(other), "Undo");
        }
    }
    let (_, cx) = open("EQ", true, cx);
    assert!(cx.debug_bounds("effect-sidechain").is_none());
}

fn bounds(cx: &mut VisualTestContext, id: &str) -> Bounds<Pixels> {
    let id: &'static str = Box::leak(id.to_owned().into_boxed_str());
    cx.debug_bounds(id).expect(id)
}

/// Der Rahmen um den Regler `index`, den [`ControlTarget::Effect`] meint.
fn frame(kind: FxKind, index: usize) -> String {
    format!(
        "Shell:{:?}",
        ControlTarget::Effect {
            key: KEY,
            kind,
            index
        }
    )
}

/// Rechtsklick auf jedes der `ids`: das Menü gehört zu seinem Regler, und nichts verschiebt sich.
fn every_menu_opens(
    shell: &Entity<Shell>,
    kind: FxKind,
    ids: &[(usize, String)],
    cx: &mut VisualTestContext,
) {
    let places = |cx: &mut VisualTestContext| -> Vec<Bounds<Pixels>> {
        ids.iter().map(|(_, id)| bounds(cx, id)).collect()
    };
    let before = places(cx);
    for ((index, id), place) in ids.iter().zip(&before) {
        let none = Modifiers::default();
        cx.simulate_mouse_down(place.center(), MouseButton::Right, none);
        cx.simulate_mouse_up(place.center(), MouseButton::Right, none);
        cx.run_until_parked();
        assert!(cx.debug_bounds("midi-assign").is_some(), "{id}");
        let open = shell.read_with(cx, |s, _| s.midi_menu_target());
        let index = *index;
        assert_eq!(
            open,
            Some(ControlTarget::Effect {
                key: KEY,
                kind,
                index
            }),
            "{id}"
        );
        assert_eq!(places(cx), before, "{id}");
        cx.simulate_keystrokes("escape");
        assert!(cx.debug_bounds("midi-assign").is_none(), "{id}");
    }
}

#[gpui::test]
fn the_simple_view_offers_midi_on_every_control(cx: &mut TestAppContext) {
    let (shell, cx) = open("Vintage", false, cx);
    let kind = FxKind::from_name("Vintage").unwrap();
    let plan = Plan::of(kind);
    let knobs = plan.simple.as_ref().unwrap().knobs.iter().map(|k| k.0);
    let ids: Vec<_> = knobs
        .chain(plan.choice)
        .map(|i| (i, frame(kind, i)))
        .collect();
    assert_eq!(ids.len(), 5);
    every_menu_opens(&shell, kind, &ids, cx);
}

#[gpui::test]
fn the_full_view_offers_midi_on_every_control(cx: &mut TestAppContext) {
    // Zusammen mit Hauptwahl, Listen, Segmenten und Schaltern.
    let (shell, cx) = open("Comp", true, cx);
    for name in ["Comp", "Vintage", "Sat"] {
        shell.update(cx, |shell, cx| {
            shell.song_page.update(cx, |page, cx| {
                let slot = Slot::built_in(name);
                page.edit_project(cx, |p| p.tracks[0].inserts[0] = slot);
            });
            cx.notify();
        });
        cx.run_until_parked();
        let kind = FxKind::from_name(name).unwrap();
        let plan = Plan::of(kind);
        let ids: Vec<_> = (0..kind.param_count())
            .map(|i| (i, frame(kind, i)))
            .collect();
        for (index, id) in &ids {
            // Der Rahmen ist so groß wie der Platz, den der Aufbau dem Regler gibt.
            if let Some(item) = plan.item(*index) {
                let size = bounds(cx, id).size;
                assert_eq!(size, gpui::size(px(item.size.0), px(item.size.1)), "{id}");
            }
        }
        every_menu_opens(&shell, kind, &ids, cx);
    }
}

#[gpui::test]
fn the_cards_of_the_eq_offer_midi_on_every_control(cx: &mut TestAppContext) {
    let (shell, cx) = open("EQ", true, cx);
    let kind = FxKind::Eq;
    let ids: Vec<_> = (0..kind.param_count())
        .map(|i| (i, frame(kind, i)))
        .collect();
    every_menu_opens(&shell, kind, &ids, cx);
}

#[gpui::test]
fn the_tune_window_offers_midi_on_every_control(cx: &mut TestAppContext) {
    let (shell, cx) = open("Tune", true, cx);
    let kind = FxKind::from_name("Tune").unwrap();
    let map = TuneMap::of(kind);
    let id = |index: usize| {
        let note = map.notes.iter().position(|n| *n == Some(index));
        match (Some(index), note) {
            (_, Some(note)) => format!("tune-note-{note}"),
            (i, _) if i == map.key_mode => "tune-key-mode".to_owned(),
            (i, _) if i == map.root => "tune-root-all".to_owned(),
            (i, _) if i == map.scale => "tune-scale-all".to_owned(),
            (i, _) if i == map.goal => "tune-goal".to_owned(),
            _ => frame(kind, index),
        }
    };
    // Die Oktave steht nur bei einer Melodie da, die Wahl der Spur gehört nicht auf einen Regler.
    let apart = [map.octave, map.source];
    let ids: Vec<_> = (0..kind.param_count())
        .filter(|i| !apart.contains(&Some(*i)))
        .map(|i| (i, id(i)))
        .collect();
    every_menu_opens(&shell, kind, &ids, cx);
    shell.update(cx, |shell, cx| shell.set_advanced_effects(false, cx));
    cx.run_until_parked();
    let plan = Plan::of(kind);
    let knobs = plan.simple.as_ref().unwrap().knobs.iter().map(|k| k.0);
    let own = knobs.chain(plan.choice).chain(map.live);
    let mut ids: Vec<_> = own.map(|i| (i, frame(kind, i))).collect();
    ids.push((map.root.unwrap(), "tune-root".into()));
    ids.push((map.scale.unwrap(), "tune-scale".into()));
    every_menu_opens(&shell, kind, &ids, cx);
}
