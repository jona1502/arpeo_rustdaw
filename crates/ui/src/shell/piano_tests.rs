//! Die Piano Roll in der Shell mit echter Maus und Tastatur: Noten über das Clip Ende hinaus,
//! Lineal, Abspielkopf, Mitlaufen und das Anhören der Noten.

use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext};
use rustdaw_model::{Clip, ClipContent, Note, Rgb, Track, TrackKind};

use super::*;
use crate::link::RecordingLink;
use crate::mock::demo_rows;

const BAR: u64 = 3840;
const STEP: u64 = 240;

fn n(start: u64, length: u64, pitch: u8) -> Note {
    Note {
        start: Tick(start),
        length: Tick(length),
        pitch,
        velocity: 100,
    }
}

fn clip(id: u32, start: u64, length: u64, notes: Vec<Note>) -> Clip {
    Clip {
        comp_of: None,
        id: ClipId(id),
        start: Tick(start),
        length: Tick(length),
        offset: Tick::ZERO,
        name: "C".into(),
        color: None,
        content: ClipContent::Midi { notes },
    }
}

/// Eine Audio und eine MIDI Spur mit `clips`, der erste davon ist in der Piano Roll offen.
fn open(
    clips: Vec<Clip>,
    cx: &mut TestAppContext,
) -> (Entity<Shell>, RecordingLink, &mut VisualTestContext) {
    let probe = RecordingLink::new();
    let link = Box::new(probe.clone());
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(gpui::size(px(1600.0), px(1000.0)));
    shell.update(cx, |shell, cx| {
        let first = clips[0].id;
        shell.song_page.update(cx, |page, cx| {
            let keys = page.edit_project(cx, |p| {
                *p = Project::new("T");
                let audio = p.next_track_id();
                p.tracks
                    .push(Track::new(audio, "Audio", Rgb(1, 2, 3), TrackKind::Audio));
                let keys = p.next_track_id();
                let mut track = Track::new(keys, "Keys", Rgb(1, 2, 3), TrackKind::Midi);
                track.clips = clips;
                p.tracks.push(track);
                keys
            });
            page.select_clip(keys, first, cx);
        });
        shell.open_piano_roll(cx);
    });
    draw(cx);
    (shell, probe, cx)
}

/// Zeichnet, bis die Ansicht ihre Fläche kennt und auf den Clip gezoomt hat.
fn draw(cx: &mut VisualTestContext) {
    for _ in 0..3 {
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
    }
}

fn keys(text: &str, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes(text);
    cx.run_until_parked();
}

/// Fensterpunkt einer Stelle im Notenraster.
fn at(shell: &Entity<Shell>, cx: &mut VisualTestContext, tick: u64, pitch: u8) -> Point<Pixels> {
    shell.read_with(cx, |s, cx| s.piano.read(cx).spot(Tick(tick), pitch))
}

fn double_click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    for click_count in [1, 2] {
        cx.simulate_event(gpui::MouseDownEvent {
            position: at,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
            first_mouse: false,
        });
        cx.simulate_event(gpui::MouseUpEvent {
            position: at,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count,
        });
    }
    cx.run_until_parked();
}

/// Länge und Noten des Clips `index` der MIDI Spur.
fn stored(shell: &Entity<Shell>, cx: &mut VisualTestContext, index: usize) -> (u64, Vec<Note>) {
    shell.read_with(cx, |s, cx| {
        let clip = &s.song_page.read(cx).project().tracks[1].clips[index];
        let ClipContent::Midi { notes } = &clip.content else {
            panic!("MIDI Clip erwartet");
        };
        (clip.length.0, notes.clone())
    })
}

fn status(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Option<String> {
    shell.read_with(cx, |s, _| s.status.as_ref().map(|(t, _)| t.to_string()))
}

fn undo_len(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |s, _| s.state.history().undo_len())
}

/// Vier Viertel in einem Takt.
fn quarters() -> Vec<Note> {
    (0..4).map(|i| n(i * 960, 480, 60 + i as u8)).collect()
}

#[gpui::test]
fn duplicating_a_full_clip_grows_it_in_one_undo_step(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(vec![clip(1, BAR, BAR, quarters())], cx);
    let before = undo_len(&shell, cx);
    keys("ctrl-a ctrl-d", cx);
    let (length, notes) = stored(&shell, cx, 0);
    assert_eq!((length, notes.len()), (2 * BAR, 8));
    // Der Block endet auf dem Raster nach seiner letzten Note, dort setzt die Kopie an.
    assert_eq!(notes[4], n(3 * 960 + 480, 480, 60));
    assert_eq!(undo_len(&shell, cx), before + 1);
    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!(stored(&shell, cx, 0), (BAR, quarters()));
    shell.update(cx, |s, cx| s.redo(cx));
    assert_eq!(stored(&shell, cx, 0).0, 2 * BAR);
}

#[gpui::test]
fn the_next_clip_stops_the_growth_and_the_status_says_so(cx: &mut TestAppContext) {
    let next = clip(2, BAR + BAR / 2, BAR, vec![n(0, 10, 60)]);
    let (shell, _, cx) = open(vec![clip(1, 0, BAR, quarters()), next], cx);
    keys("ctrl-a ctrl-d", cx);
    let (length, notes) = stored(&shell, cx, 0);
    // Kopien ab 3360, 4320 und 5280, die vierte läge bei 6240 im nächsten Clip.
    assert_eq!((length, notes.len()), (BAR + BAR / 2, 7));
    let text = status(&shell, cx).expect("Hinweis");
    assert!(text.contains("nächsten Clip"), "{text}");
    assert_eq!(stored(&shell, cx, 1).1, vec![n(0, 10, 60)]);
}

#[gpui::test]
fn without_any_room_nothing_changes_but_the_status_explains(cx: &mut TestAppContext) {
    let full = vec![n(0, BAR, 60)];
    let next = clip(2, BAR, BAR, vec![]);
    let (shell, _, cx) = open(vec![clip(1, 0, BAR, full.clone()), next], cx);
    let before = undo_len(&shell, cx);
    keys("ctrl-a ctrl-d", cx);
    assert_eq!(stored(&shell, cx, 0), (BAR, full));
    assert_eq!(undo_len(&shell, cx), before);
    assert!(status(&shell, cx).is_some_and(|t| t.contains("nächsten Clip")));
}

#[gpui::test]
fn pasting_grows_the_clip_too(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(vec![clip(1, 0, BAR, vec![n(0, BAR, 60)])], cx);
    keys("ctrl-a ctrl-c ctrl-v ctrl-v", cx);
    let (length, notes) = stored(&shell, cx, 0);
    assert_eq!((length, notes.len()), (3 * BAR, 3));
}

#[gpui::test]
fn a_note_drawn_behind_the_end_grows_the_clip_to_its_bar(cx: &mut TestAppContext) {
    // Zwei Takte sichtbar: der Clip ist kurz, die Ansicht zoomt auf ihn, also hinausscrollen.
    let (shell, _, cx) = open(vec![clip(1, BAR / 2, BAR, vec![])], cx);
    shell.update(cx, |s, cx| {
        s.piano.update(cx, |p, cx| p.show_ticks(Tick(4 * BAR), cx));
    });
    draw(cx);
    let spot = at(&shell, cx, BAR + STEP + 10, 60);
    double_click(cx, spot);
    let (length, notes) = stored(&shell, cx, 0);
    assert_eq!(notes, vec![n(BAR + STEP, STEP, 60)]);
    // Der Clip beginnt in der Mitte des ersten Takts, sein neues Ende liegt auf einer Taktgrenze.
    assert_eq!(length, BAR + BAR / 2);
    assert!(status(&shell, cx).is_none());
}

#[gpui::test]
fn dragging_a_note_over_the_end_grows_the_clip(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(vec![clip(1, 0, BAR, vec![n(0, 960, 60)])], cx);
    shell.update(cx, |s, cx| {
        s.piano.update(cx, |p, cx| p.show_ticks(Tick(4 * BAR), cx));
    });
    draw(cx);
    let (from, to) = (at(&shell, cx, 400, 60), at(&shell, cx, 400 + BAR, 62));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    assert_eq!(stored(&shell, cx, 0).0, BAR, "erst beim Loslassen");
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(stored(&shell, cx, 0), (2 * BAR, vec![n(BAR, 960, 62)]));
}

#[gpui::test]
fn alt_and_a_digit_cut_the_selection_in_one_undo_step(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(vec![clip(1, 0, BAR, vec![n(0, 960, 42)])], cx);
    let before = undo_len(&shell, cx);
    keys("ctrl-a alt-4", cx);
    let cut: Vec<Note> = (0..4).map(|i| n(i * 240, 240, 42)).collect();
    assert_eq!(stored(&shell, cx, 0).1, cut);
    assert_eq!(undo_len(&shell, cx), before + 1);
}
