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
        id: p.next_clip_id(),
        start: Tick(0),
        length: Tick(960),
        offset: Tick(0),
        name: "c".into(),
        color: None,
        content: ClipContent::Midi { notes: Vec::new() },
        comp_of: None,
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
        assert_eq!(*d.phase(), ExportPhase::Running(0.0, String::new()));
    });
    // Ein zweites Enter startet nichts, die Angaben stehen fest.
    cx.simulate_keystrokes("enter x");
    assert_eq!(events.borrow().len(), 1);
    cx.simulate_keystrokes("escape escape");
    assert_eq!(events.borrow()[1..], [ExportDialogEvent::Abort]);
    view.update(cx, |d, cx| d.set_progress(0.9, "Song".into(), cx));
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

fn click(cx: &mut VisualTestContext, id: &'static str) {
    let at = cx.debug_bounds(id).expect(id).center();
    cx.simulate_click(at, gpui::Modifiers::default());
    cx.run_until_parked();
}

#[gpui::test]
fn mp3_offers_bitrates_and_only_its_sample_rates(cx: &mut TestAppContext) {
    let (view, _, cx) = dialog(cx, "/x");
    click(cx, "export-rate-2");
    click(cx, "export-format-2");
    assert!(cx.debug_bounds("export-rate-2").is_none(), "kein 96 kHz");
    assert!(cx.debug_bounds("export-depth-0").is_none());
    click(cx, "export-bitrate-2");
    view.read_with(cx, |d, _| {
        assert_eq!(d.settings().file_name(), "Lied 48kHz 192kbit.mp3");
    });
    click(cx, "export-format-0");
    assert!(cx.debug_bounds("export-bitrate-0").is_none());
    assert!(cx.debug_bounds("export-depth-0").is_some());
}

#[gpui::test]
fn a_missing_format_is_shown_but_cannot_be_chosen(cx: &mut TestAppContext) {
    let (view, _, cx) = dialog(cx, "/x");
    assert!(cx.debug_bounds("export-missing").is_none());
    view.update(cx, |d, cx| {
        d.missing = vec![(ExportFormat::Mp3, "MP3 braucht lame".into())];
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("export-missing").is_some());
    click(cx, "export-format-2");
    view.read_with(cx, |d, _| {
        assert_eq!(d.settings().format, ExportFormat::Wav);
    });
}

/// Vier Spuren: hörbar, stumm, Bus und leer.
fn tracks() -> Vec<StemChoice> {
    let states = [
        ("Kick", StemState::Heard, true),
        ("Alt", StemState::Muted, true),
        ("Bus", StemState::Heard, false),
        ("Leer", StemState::Empty, false),
    ];
    let tracks = states.into_iter().enumerate();
    tracks
        .map(|(i, (name, state, own))| StemChoice {
            track: TrackId(i as u32),
            name: name.into(),
            state,
            own,
            frozen: false,
            in_song: true,
            in_loop: true,
        })
        .collect()
}

#[gpui::test]
fn stems_offer_the_tracks_with_the_audible_ones_ticked(cx: &mut TestAppContext) {
    let settings = ExportSettings::new("/x".into(), "Lied".into(), 48_000);
    let (view, cx) = cx.add_window_view(|_, cx| {
        ExportDialog::new(settings, project(), Theme::dark(), cx).with_tracks(tracks())
    });
    cx.simulate_resize(gpui::size(px(1280.0), px(800.0)));
    assert!(cx.debug_bounds("export-stems").is_none());
    click(cx, "export-content-2");
    let chosen = |cx: &mut VisualTestContext| -> Vec<u32> {
        view.read_with(cx, |d, _| d.chosen().iter().map(|t| t.0).collect())
    };
    assert_eq!(chosen(cx), [0, 2]);
    click(cx, "export-track-1");
    assert_eq!(chosen(cx), [0, 1, 2]);
    // Eine leere Spur lässt sich nicht wählen.
    click(cx, "export-track-3");
    assert_eq!(chosen(cx), [0, 1, 2]);
    // Ein Bus geht nur mit Effekten, die Wahl bleibt aber gemerkt.
    click(cx, "export-dry-1");
    assert_eq!(chosen(cx), [0, 1]);
    click(cx, "export-dry-0");
    assert_eq!(chosen(cx), [0, 1, 2]);
    click(cx, "export-tracks-none");
    view.read_with(cx, |d, _| {
        let want = "Bitte mindestens eine Spur für die Stems wählen";
        assert_eq!(d.blockers(), [want]);
    });
    click(cx, "export-tracks-all");
    assert_eq!(chosen(cx), [0, 1, 2]);
}

/// Vorgewählt ist, was im Bereich klingt. Eine eigene Wahl bleibt beim Wechsel des Bereichs.
#[gpui::test]
fn the_range_decides_which_tracks_are_ticked(cx: &mut TestAppContext) {
    let mut settings = ExportSettings::new("/x".into(), "Lied".into(), 48_000);
    settings.content = ExportContent::Stems;
    let mut tracks = tracks();
    tracks[0].in_loop = false;
    let (view, cx) = cx.add_window_view(|_, cx| {
        ExportDialog::new(settings, project(), Theme::dark(), cx).with_tracks(tracks)
    });
    cx.simulate_resize(gpui::size(px(1280.0), px(800.0)));
    let chosen = |cx: &mut VisualTestContext| -> Vec<u32> {
        view.read_with(cx, |d, _| d.chosen().iter().map(|t| t.0).collect())
    };
    assert_eq!(chosen(cx), [0, 2]);
    click(cx, "export-range-1");
    assert_eq!(chosen(cx), [2]);
    click(cx, "export-range-0");
    assert_eq!(chosen(cx), [0, 2]);
    click(cx, "export-range-1");
    click(cx, "export-track-0");
    assert_eq!(chosen(cx), [0, 2]);
    click(cx, "export-range-0");
    click(cx, "export-range-1");
    assert_eq!(chosen(cx), [0, 2]);
}

/// Das längste Formular passt in ein niedriges Fenster, die Knöpfe bleiben sichtbar.
#[gpui::test]
fn the_buttons_stay_visible_in_a_low_window(cx: &mut TestAppContext) {
    let mut settings = ExportSettings::new("/x".into(), "Lied".into(), 48_000);
    settings.content = ExportContent::SongAndStems;
    let (_, cx) = cx.add_window_view(|_, cx| {
        ExportDialog::new(settings, project(), Theme::dark(), cx).with_tracks(tracks())
    });
    for height in [420.0, 800.0] {
        cx.simulate_resize(gpui::size(px(900.0), px(height)));
        cx.run_until_parked();
        let ok = cx.debug_bounds("export-ok").expect("Knopf");
        assert!(ok.bottom() < px(height), "{height}: {ok:?}");
    }
}
