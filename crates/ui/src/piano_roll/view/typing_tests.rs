//! Tastaturklavier: Aufnahme und Vorzähler. Während die Position steht, gehört kein Anschlag an
//! eine Stelle im Song, eine in den Start hinein gehaltene Taste beginnt dort.

use std::cell::RefCell;
use std::rc::Rc;

use gpui::{AppContext as _, Entity, TestAppContext};
use rustdaw_model::{Clip, ClipContent, ClipId, Note, Tick, TrackId};

use super::*;
use crate::theme::Theme;

/// Die Noten der Aufnahme Edits, die die Ansicht meldet.
type Edits = Rc<RefCell<Vec<Vec<Note>>>>;

fn view(cx: &mut TestAppContext) -> (Entity<PianoRollView>, Edits) {
    let view = cx.new(|_| PianoRollView::new(Theme::dark()));
    let edits = Edits::default();
    let seen = edits.clone();
    cx.update(|cx| {
        cx.subscribe(&view, move |_, event: &PianoRollEvent, _| {
            if let PianoRollEvent::Notes { after, .. } = event {
                seen.borrow_mut().push(after.clone());
            }
        })
        .detach();
    });
    view.update(cx, |view, cx| {
        let clip = Clip {
            id: ClipId(1),
            start: Tick(0),
            length: Tick(4 * 3840),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
            comp_of: None,
        };
        view.set_clip(Some((TrackId(1), clip)), cx);
        view.set_typing_mode(true, cx);
    });
    (view, edits)
}

/// Ein Takt der Shell: `held` ist der Vorzähler.
fn tick(view: &Entity<PianoRollView>, cx: &mut TestAppContext, held: bool, playhead: u64) {
    view.update(cx, |view, cx| {
        view.set_position_held(held);
        view.set_transport(!held, true, Tick(playhead), cx);
    });
}

fn starts(edits: &Edits) -> Vec<u64> {
    edits
        .borrow()
        .last()
        .map_or_else(Vec::new, |notes| notes.iter().map(|n| n.start.0).collect())
}

#[gpui::test]
fn a_key_released_during_the_count_in_is_not_recorded(cx: &mut TestAppContext) {
    let (view, edits) = view(cx);
    tick(&view, cx, true, 0);
    view.update(cx, |view, cx| {
        view.typing_key("y", cx);
        view.typing_key_up("y", cx);
    });
    tick(&view, cx, false, 0);
    tick(&view, cx, false, 960);
    view.update(cx, |view, cx| view.set_typing_mode(false, cx));
    assert!(edits.borrow().is_empty(), "{edits:?}");
}

#[gpui::test]
fn a_key_held_into_the_start_begins_there(cx: &mut TestAppContext) {
    let (view, edits) = view(cx);
    tick(&view, cx, true, 0);
    view.update(cx, |view, cx| {
        view.typing_key("y", cx);
    });
    tick(&view, cx, false, 20);
    tick(&view, cx, false, 960);
    view.update(cx, |view, cx| {
        view.typing_key_up("y", cx);
        view.set_typing_mode(false, cx);
    });
    assert_eq!(starts(&edits), [20]);
    assert_eq!(edits.borrow()[0][0].length, Tick(940));
}

#[gpui::test]
fn a_key_held_while_arming_during_playback_is_not_recorded(cx: &mut TestAppContext) {
    let (view, edits) = view(cx);
    view.update(cx, |view, cx| {
        view.set_transport(true, false, Tick(960), cx);
        view.typing_key("y", cx);
        view.set_transport(true, true, Tick(1920), cx);
        view.typing_key_up("y", cx);
        view.set_typing_mode(false, cx);
    });
    assert!(edits.borrow().is_empty(), "{edits:?}");
}
