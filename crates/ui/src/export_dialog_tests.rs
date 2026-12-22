use std::cell::RefCell;
use std::rc::Rc;

use gpui::{Entity, TestAppContext, VisualTestContext};
use rustdaw_model::{Clip, ClipContent, Rgb, Tick, Track, TrackKind};

use super::*;

fn project() -> Arc<Project> {
    let mut p = Project::new("t");
    let id = p.next_track_id();
    let mut track = Track::new(id, "m", Rgb(0, 0, 0), TrackKind::Midi);
    track.clips.push(Clip {
        comp_of: None,
        id: p.next_clip_id(),
        start: Tick(0),
        length: Tick(960),
        offset: Tick(0),
        name: "c".into(),
        color: None,
        content: ClipContent::Midi { notes: Vec::new() },
    });
    p.tracks.push(track);
    Arc::new(p)
}

type Events = Rc<RefCell<Vec<ExportDialogEvent>>>;

fn dialog<'a>(
    cx: &'a mut TestAppContext,
    dir: &str,
) -> (Entity<ExportDialog>, Events, &'a mut VisualTestContext) {
    let settings = ExportSettings::new(dir.into(), "Lied".into(), 48_000);
    let (view, cx) =
        cx.add_window_view(|_, cx| ExportDialog::new(settings, project(), Theme::dark(), cx));
    let events = Events::default();
    let sink = events.clone();
    cx.update(|window, cx| {
        cx.subscribe(&view, move |_, event: &ExportDialogEvent, _| {
            sink.borrow_mut().push(event.clone())
        })
        .detach();
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
    });
    (view, events, cx)
}

#[gpui::test]
fn enter_starts_with_the_typed_name_and_escape_aborts(cx: &mut TestAppContext) {
    let (view, events, cx) = dialog(cx, "/x");
    cx.simulate_keystrokes("backspace space 2");
    cx.simulate_keystrokes("enter");
    let started = events.borrow().clone();
    let [ExportDialogEvent::Start(settings)] = &started[..] else {
        panic!("{started:?}");
    };
    assert_eq!(settings.name, "Lie 2");
    view.read_with(cx, |d, _| {
        assert_eq!(*d.phase(), ExportPhase::Running(0.0));
    });
    // Ein zweites Enter startet nichts, die Angaben stehen fest.
    cx.simulate_keystrokes("enter x");
    assert_eq!(events.borrow().len(), 1);
    cx.simulate_keystrokes("escape escape");
    assert_eq!(events.borrow()[1..], [ExportDialogEvent::Abort]);
    view.update(cx, |d, cx| d.set_progress(0.9, cx));
    view.read_with(cx, |d, _| {
        assert_eq!(*d.phase(), ExportPhase::Aborting);
        assert_eq!(d.settings().name, "Lie 2");
    });
}

#[gpui::test]
fn without_a_folder_nothing_starts_until_one_is_chosen(cx: &mut TestAppContext) {
    let (view, events, cx) = dialog(cx, "");
    cx.simulate_keystrokes("enter");
    assert!(events.borrow().is_empty());
    view.read_with(cx, |d, _| {
        assert_eq!(d.blockers(), ["Bitte einen Zielordner wählen"]);
    });
    view.update(cx, |d, cx| d.set_dir("/y".into(), cx));
    cx.simulate_keystrokes("enter");
    assert_eq!(events.borrow().len(), 1);
}

#[gpui::test]
fn a_failure_returns_to_the_form_and_escape_closes(cx: &mut TestAppContext) {
    let (view, events, cx) = dialog(cx, "/x");
    cx.simulate_keystrokes("enter");
    view.update(cx, |d, cx| d.set_failed("Platte voll".into(), cx));
    view.read_with(cx, |d, _| {
        assert_eq!(*d.phase(), ExportPhase::Form);
        assert_eq!(d.error(), Some("Platte voll"));
    });
    cx.simulate_keystrokes("escape");
    assert_eq!(events.borrow().last(), Some(&ExportDialogEvent::Close));
}
