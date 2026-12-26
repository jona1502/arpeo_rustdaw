//! Die Piano Roll in der Shell mit echter Maus und Tastatur: Noten über das Clip Ende hinaus,
//! Lineal, Abspielkopf, Mitlaufen und das Anhören der Noten.

use gpui::{Modifiers, MouseButton, Pixels, Point, TestAppContext, VisualTestContext};
use rustdaw_model::{Clip, ClipContent, Note, Rgb, Track, TrackKind};

use super::*;
use crate::link::{LiveMsg, RecordingLink};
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

/// Meldet der Shell den Stand des Transports und lässt einen Takt der Uhr laufen.
fn transport(
    shell: &Entity<Shell>,
    probe: &RecordingLink,
    cx: &mut VisualTestContext,
    playing: bool,
    tick: u64,
) {
    probe.push_event(Event::Transport {
        playing,
        bpm: 120.0,
    });
    shell.update(cx, |s, cx| {
        s.state.poll(0.0);
        s.forward_events(cx);
        s.song_page
            .update(cx, |page, cx| page.set_playhead(Tick(tick), cx));
        s.sync_typing(cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_click_in_the_ruler_moves_the_song_to_the_grid(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(vec![clip(1, 2 * BAR, BAR, quarters())], cx);
    let top = at(&shell, cx, 975, 127);
    let grid = shell.read_with(cx, |s, cx| s.piano.read(cx).ruler_y());
    cx.simulate_click(gpui::point(top.x, grid), Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        probe.sent().last(),
        Some(&Command::Seek {
            tick: 2 * BAR + 960
        })
    );
    shell.update(cx, |s, cx| {
        s.sync_typing(cx);
        assert_eq!(s.piano.read(cx).playhead_in_clip(), Some(Tick(960)));
        assert_eq!(stored_len(s, cx), BAR, "der Clip bleibt");
    });
}

fn stored_len(s: &Shell, cx: &App) -> u64 {
    s.song_page.read(cx).project().tracks[1].clips[0].length.0
}

#[gpui::test]
fn the_playhead_shows_only_from_the_clip_start(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(vec![clip(1, 2 * BAR, BAR, quarters())], cx);
    transport(&shell, &probe, cx, false, BAR);
    let head = |s: &Shell, cx: &App| s.piano.read(cx).playhead_in_clip();
    assert_eq!(shell.read_with(cx, head), None);
    transport(&shell, &probe, cx, false, 2 * BAR + 500);
    assert_eq!(shell.read_with(cx, head), Some(Tick(500)));
}

#[gpui::test]
fn the_view_follows_the_playhead_like_the_timeline(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(vec![clip(1, 0, 16 * BAR, quarters())], cx);
    let zoom = |cx: &mut VisualTestContext| {
        shell.update(cx, |s, cx| {
            s.piano.update(cx, |p, cx| p.show_ticks(Tick(4 * BAR), cx));
        });
    };
    let left =
        |cx: &mut VisualTestContext| shell.read_with(cx, |s, cx| s.piano.read(cx).left_tick());
    zoom(cx);
    transport(&shell, &probe, cx, false, 6 * BAR);
    assert_eq!(left(cx), Tick::ZERO, "im Stillstand bleibt der Ausschnitt");
    transport(&shell, &probe, cx, true, 6 * BAR);
    let shown = left(cx).0;
    assert!((5 * BAR..6 * BAR).contains(&shown), "{shown}");
    // Der Schalter ist der der Song Seite.
    shell.update(cx, |s, cx| {
        s.song_page.update(cx, |page, cx| page.toggle_follow(cx));
    });
    zoom(cx);
    transport(&shell, &probe, cx, true, 7 * BAR);
    assert_eq!(left(cx), Tick::ZERO);
    shell.update(cx, |s, cx| s.piano.update(cx, |p, cx| p.toggle_follow(cx)));
    cx.run_until_parked();
    assert!(shell.read_with(cx, |s, cx| s.song_page.read(cx).follow_enabled(cx)));
}

/// Was die Engine bisher an Live Noten bekam, kurz geschrieben: `+60` und `-60` auf Spur 1.
fn live(probe: &RecordingLink) -> Vec<String> {
    let msgs = probe.live();
    msgs.iter()
        .map(|msg| match msg {
            LiveMsg::On { track, pitch, .. } => format!("{track}+{pitch}"),
            LiveMsg::Off { track, pitch } => format!("{track}-{pitch}"),
            LiveMsg::AllOff { track } => format!("{track}aus"),
        })
        .collect()
}

/// Wartet, bis ein kurzer Anschlag sicher verklungen ist, und lässt die Uhr einmal laufen.
fn ring_out(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    std::thread::sleep(crate::piano_roll::audition::MIN_SOUND + Duration::from_millis(20));
    shell.update(cx, |s, cx| s.sync_typing(cx));
    cx.run_until_parked();
}

/// Fensterpunkt auf der Klaviatur links.
fn key(shell: &Entity<Shell>, cx: &mut VisualTestContext, pitch: u8) -> Point<Pixels> {
    let grid = at(shell, cx, 0, pitch);
    gpui::point(grid.x - px(40.0), grid.y)
}

#[gpui::test]
fn a_click_on_a_key_plays_the_track_and_changes_nothing(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(vec![clip(1, 0, BAR, quarters())], cx);
    let before = undo_len(&shell, cx);
    let spot = key(&shell, cx, 62);
    cx.simulate_mouse_down(spot, MouseButton::Left, Modifiers::default());
    assert_eq!(live(&probe), ["1+62"]);
    cx.simulate_mouse_up(spot, MouseButton::Left, Modifiers::default());
    ring_out(&shell, cx);
    assert_eq!(live(&probe), ["1+62", "1-62"]);
    assert_eq!(undo_len(&shell, cx), before);
    // Angehört ist nicht gespielt: "MIDI erfassen" bekommt davon nichts.
    assert!(shell.read_with(cx, |s, _| s.capture.is_empty()));
}

#[gpui::test]
fn sweeping_over_the_keys_and_letting_go_outside_leaves_no_note(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(vec![clip(1, 0, BAR, quarters())], cx);
    let spots: Vec<_> = [60, 61, 62].map(|p| key(&shell, cx, p)).to_vec();
    cx.simulate_mouse_down(spots[0], MouseButton::Left, Modifiers::default());
    for spot in &spots[1..] {
        cx.simulate_mouse_move(*spot, MouseButton::Left, Modifiers::default());
    }
    let outside = gpui::point(px(5.0), px(5.0));
    cx.simulate_mouse_up(outside, MouseButton::Left, Modifiers::default());
    ring_out(&shell, cx);
    assert_eq!(
        live(&probe),
        ["1+60", "1-60", "1+61", "1-61", "1+62", "1-62"]
    );
}

#[gpui::test]
fn placing_and_moving_a_note_plays_each_pitch_once(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(vec![clip(1, 0, BAR, vec![])], cx);
    let spot = at(&shell, cx, 1000, 60);
    double_click(cx, spot);
    ring_out(&shell, cx);
    assert_eq!(live(&probe), ["1+60", "1-60"]);
    let path: Vec<_> = [(1000, 60), (1400, 60), (1400, 61), (1900, 61), (1900, 62)]
        .map(|(tick, pitch)| at(&shell, cx, tick, pitch))
        .to_vec();
    cx.simulate_mouse_down(path[0], MouseButton::Left, Modifiers::default());
    for spot in &path[1..] {
        cx.simulate_mouse_move(*spot, MouseButton::Left, Modifiers::default());
    }
    cx.simulate_mouse_up(path[4], MouseButton::Left, Modifiers::default());
    ring_out(&shell, cx);
    assert_eq!(
        live(&probe)[2..],
        ["1+60", "1-60", "1+61", "1-61", "1+62", "1-62"]
    );
    assert_eq!(stored(&shell, cx, 0).1[0].pitch, 62);
}

#[gpui::test]
fn hiding_the_roll_or_leaving_the_clip_ends_a_held_note(cx: &mut TestAppContext) {
    let clips = vec![clip(1, 0, BAR, quarters()), clip(2, 2 * BAR, BAR, vec![])];
    let (shell, probe, cx) = open(clips, cx);
    let spot = key(&shell, cx, 60);
    // Reiter weg, während die Maustaste noch gedrückt ist.
    cx.simulate_mouse_down(spot, MouseButton::Left, Modifiers::default());
    shell.update(cx, |s, cx| {
        s.show_bottom_tab(BottomTab::Mixer, cx);
        s.sync_typing(cx);
    });
    cx.run_until_parked();
    assert_eq!(live(&probe), ["1+60", "1-60"]);
    shell.update(cx, |s, cx| s.open_piano_roll(cx));
    draw(cx);
    cx.simulate_mouse_down(spot, MouseButton::Left, Modifiers::default());
    shell.update(cx, |s, cx| {
        let track = s.song_page.read(cx).project().tracks[1].id;
        s.song_page
            .update(cx, |page, cx| page.select_clip(track, ClipId(2), cx));
    });
    cx.run_until_parked();
    assert_eq!(live(&probe).last().map(String::as_str), Some("1-60"));
    // Ein neues Projekt hat die Spur nicht mehr, sein Plan beendet alle Stimmen in der Engine.
    cx.simulate_mouse_down(spot, MouseButton::Left, Modifiers::default());
    shell.update(cx, |s, cx| {
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| *p = Project::new("Neu"))
        });
    });
    cx.run_until_parked();
    assert!(!shell.read_with(cx, |s, cx| s.piano.read(cx).is_auditioning()));
}

#[gpui::test]
fn the_switch_silences_the_roll_and_is_remembered(cx: &mut TestAppContext) {
    let (shell, probe, cx) = open(vec![clip(1, 0, BAR, quarters())], cx);
    let button = cx
        .debug_bounds("piano-audition")
        .expect("Schalter")
        .center();
    assert!(
        shell.read_with(cx, |s, _| s.prefs.note_audition()),
        "Vorgabe an"
    );
    cx.simulate_click(button, Modifiers::default());
    cx.run_until_parked();
    assert!(!shell.read_with(cx, |s, _| s.prefs.note_audition()));
    let spot = key(&shell, cx, 60);
    cx.simulate_click(spot, Modifiers::default());
    assert!(live(&probe).is_empty());
    let prefs = Rc::new(crate::prefs::MemoryPreferences::default());
    shell.update(cx, |s, cx| s.set_preferences(prefs, cx));
    cx.simulate_click(spot, Modifiers::default());
    assert_eq!(live(&probe), ["1+60"], "die Einstellung gilt beim Start");
}

#[gpui::test]
fn the_new_plan_waits_until_the_note_has_sounded(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(vec![clip(1, 0, BAR, vec![])], cx);
    let spot = at(&shell, cx, 0, 60);
    double_click(cx, spot);
    // Der Tausch des Plans beendet in der Engine alle Stimmen, auch die der neuen Note.
    let current = |s: &mut Shell, cx: &mut Context<Shell>| {
        s.publish_song(Instant::now() + Duration::from_secs(1), cx);
        let key = s.song_key(cx);
        s.song_feed.is_current(key)
    };
    assert!(!shell.update(cx, current));
    ring_out(&shell, cx);
    assert!(shell.update(cx, current));
}

#[gpui::test]
fn in_a_narrow_window_every_button_of_the_header_stays_in_view(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(vec![clip(1, 0, BAR, quarters())], cx);
    for width in [1100.0, 1280.0, 1900.0] {
        cx.simulate_resize(gpui::size(px(width), px(900.0)));
        draw(cx);
        let last = cx.debug_bounds("piano-names").expect("letzter Knopf");
        assert!(last.right() <= px(width), "{width}: {last:?}");
        // Und die Leiste verdeckt das Raster nicht.
        let ruler = shell.read_with(cx, |s, cx| s.piano.read(cx).ruler_y());
        assert!(last.bottom() <= ruler, "{width}: {last:?} über {ruler:?}");
    }
}

#[gpui::test]
fn transposing_a_shortened_clip_leaves_its_length_and_hidden_notes(cx: &mut TestAppContext) {
    // Zwei Takte Noten in einem auf einen Takt gekürzten Clip, der neben dem Raster beginnt.
    let notes = vec![n(0, 480, 60), n(1000, 480, 62), n(BAR + 960, 480, 64)];
    let (shell, _, cx) = open(vec![clip(1, 100, BAR, notes)], cx);
    keys("ctrl-a up", cx);
    let want = vec![n(0, 480, 61), n(1000, 480, 63), n(BAR + 960, 480, 64)];
    assert_eq!(stored(&shell, cx, 0), (BAR, want));
    // Auch mit ihnen in der Auswahl ändert Transponieren nichts an der Länge.
    shell.update(cx, |s, cx| {
        s.piano.update(cx, |p, _| p.select_every_note());
    });
    keys("up", cx);
    let (length, notes) = stored(&shell, cx, 0);
    assert_eq!((length, notes[2]), (BAR, n(BAR + 960, 480, 65)));
}

#[gpui::test]
fn a_clip_that_overlaps_the_next_has_room_up_to_its_own_end(cx: &mut TestAppContext) {
    let clips = vec![
        clip(1, 0, BAR, vec![n(0, 960, 60)]),
        clip(2, BAR / 2, BAR, vec![]),
    ];
    let (shell, _, cx) = open(clips, cx);
    keys("ctrl-a ctrl-d ctrl-d", cx);
    assert_eq!(stored(&shell, cx, 0).1.len(), 3);
    assert_eq!(status(&shell, cx), None);
}

#[gpui::test]
fn a_new_note_survives_a_change_of_the_project_while_held(cx: &mut TestAppContext) {
    let clips = vec![clip(1, 0, BAR, vec![]), clip(2, 2 * BAR, BAR, vec![])];
    let (shell, _, cx) = open(clips, cx);
    let hold = |cx: &mut VisualTestContext, spot| {
        cx.simulate_event(gpui::MouseDownEvent {
            position: spot,
            modifiers: Modifiers::default(),
            button: MouseButton::Left,
            click_count: 2,
            first_mouse: false,
        });
    };
    let spot = at(&shell, cx, 1000, 60);
    hold(cx, spot);
    // Eine Aufnahme oder Erkennung ändert das Projekt, hier sogar diesen Clip.
    shell.update(cx, |s, cx| {
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| {
                p.tracks[1].clips[0].content = ClipContent::Midi {
                    notes: vec![n(0, 240, 50)],
                };
            });
        });
    });
    cx.run_until_parked();
    let to = at(&shell, cx, 1000, 61);
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        stored(&shell, cx, 0).1,
        vec![n(0, 240, 50), n(960, 240, 61)]
    );
    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!(stored(&shell, cx, 0).1, vec![n(0, 240, 50)]);
    // Wechselt dabei der Clip, bleibt die Note in ihrem.
    hold(cx, spot);
    shell.update(cx, |s, cx| {
        let track = s.song_page.read(cx).project().tracks[1].id;
        s.song_page
            .update(cx, |page, cx| page.select_clip(track, ClipId(2), cx));
    });
    cx.run_until_parked();
    cx.simulate_mouse_up(spot, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(
        stored(&shell, cx, 0).1,
        vec![n(0, 240, 50), n(960, 240, 60)]
    );
    assert!(stored(&shell, cx, 1).1.is_empty());
}

#[gpui::test]
fn a_new_note_in_a_deleted_clip_leaves_no_undo_step(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(vec![clip(1, 0, BAR, vec![])], cx);
    let before = undo_len(&shell, cx);
    let spot = at(&shell, cx, 1000, 60);
    cx.simulate_event(gpui::MouseDownEvent {
        position: spot,
        modifiers: Modifiers::default(),
        button: MouseButton::Left,
        click_count: 2,
        first_mouse: false,
    });
    shell.update(cx, |s, cx| {
        s.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| p.tracks[1].clips.clear());
        });
    });
    cx.run_until_parked();
    cx.simulate_mouse_up(spot, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
    assert_eq!(undo_len(&shell, cx), before);
}
