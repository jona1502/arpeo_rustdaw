//! Die Zeitleiste ist auf Song und Beat dieselbe: Ablage, Verschieben, Undo, Tasten und Zustand
//! gelten auf beiden Seiten.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use gpui::{
    ExternalPaths, FileDropEvent, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, Pixels,
    Point, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, size,
};
use rustdaw_model::{ClipId, TrackKind};

use super::*;
use crate::beat::editor::EditorTab;
use crate::bpm_ask::BpmAnswer;
use crate::layout_tests::{SMALLEST, assert_apart, assert_inside, bounds, window};
use crate::mock::{MockEngine, demo_rows};
use crate::song::demo::demo_project;
use crate::song::import::{AudioInfo, AudioProbe, ProbeError};
use crate::song::lane_rows::LanesShown;
use crate::song::midi_files::{MidiFiles, MidiPart, MidiSong, MidiWritten};
use crate::song::track_layout::{Collapsed, row_layout};
use crate::timeline::rows::RowHeights;

/// Jede Datei ist zwei Sekunden lang, jede MIDI Datei hat eine Note.
struct Port;

impl AudioProbe for Port {
    fn probe(&self, _path: &Path) -> Result<AudioInfo, ProbeError> {
        Ok(AudioInfo {
            duration_seconds: 2.0,
            peaks: vec![1.0; 4],
            detail: None,
        })
    }
}

impl MidiFiles for Port {
    fn read(&self, _path: &Path) -> Result<MidiSong, String> {
        let note = rustdaw_model::Note {
            start: Tick(0),
            length: Tick(960),
            pitch: 60,
            velocity: 100,
        };
        Ok(MidiSong {
            parts: vec![MidiPart {
                name: "Bass".into(),
                notes: vec![note],
            }],
            ..MidiSong::default()
        })
    }

    fn write(&self, _path: &Path, _project: &Project) -> Result<MidiWritten, String> {
        Err("nur lesen".into())
    }
}

/// Ein Fenster mit allen Kürzeln und leerem Projekt.
fn open(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    cx.update(|cx| {
        cx.bind_keys(crate::global_key_bindings());
        crate::timeline::actions::bind_keys(cx);
        crate::song::track_actions::bind_keys(cx);
    });
    let link = Box::new(MockEngine::new(demo_rows()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, demo_rows(), cx));
    cx.simulate_resize(size(px(1600.0), px(1200.0)));
    shell.update(cx, |shell, cx| {
        shell.prefs.set_bpm_answer(Some(BpmAnswer::Skip));
        shell.set_audio_probe(Arc::new(Port), cx);
        shell.set_midi_files(Arc::new(Port), cx);
    });
    cx.run_until_parked();
    (shell, cx)
}

/// Wie [`open`] mit den Spuren und Clips des Demo Projekts.
fn open_demo(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext) {
    let (shell, cx) = open(cx);
    on_song(&shell, cx, |page, cx| {
        page.edit_project(cx, |p| *p = demo_project())
    });
    (shell, cx)
}

fn on_song<R>(
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
    f: impl FnOnce(&mut SongPage, &mut Context<SongPage>) -> R,
) -> R {
    let page = shell.read_with(cx, |shell, _| shell.song_page.clone());
    let out = page.update(cx, f);
    cx.run_until_parked();
    out
}

fn go(shell: &Entity<Shell>, page: Page, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| shell.set_page(page, cx));
    cx.run_until_parked();
}

fn run(shell: &Entity<Shell>, command: CommandId, cx: &mut VisualTestContext) {
    shell.update(cx, |shell, cx| shell.run_command(command, cx));
    cx.run_until_parked();
}

fn project(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Project {
    shell.read_with(cx, |shell, cx| shell.song_page.read(cx).project().clone())
}

fn clip_count(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    let project = project(shell, cx);
    project.tracks.iter().map(|t| t.clips.len()).sum()
}

fn undo_len(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |shell, _| shell.state.history().undo_len())
}

/// Der erste Clip der ersten Spur der Art `kind`.
fn first_clip(shell: &Entity<Shell>, kind: TrackKind, cx: &mut VisualTestContext) -> ClipId {
    let project = project(shell, cx);
    let track = project.tracks.iter().find(|t| t.kind == kind);
    track.expect("Spur").clips[0].id
}

/// Ein Punkt im Clip, wie er gerade gezeichnet ist.
fn clip_point(shell: &Entity<Shell>, clip: ClipId, cx: &mut VisualTestContext) -> Point<Pixels> {
    let project = project(shell, cx);
    let find = |t: &rustdaw_model::Track| t.clips.iter().find(|c| c.id == clip).cloned();
    let (row, found) = project
        .tracks
        .iter()
        .enumerate()
        .find_map(|(ix, t)| Some((ix, find(t)?)))
        .expect("Clip");
    let rows = row_layout(&project, &Collapsed::default(), &LanesShown::default());
    let origin = bounds(cx, "song-timeline").origin;
    on_song(shell, cx, |page, cx| {
        let view = page.timeline().read(cx);
        let x = view.viewport().tick_to_x(found.start) as f32 + 30.0;
        let y = view.header_h() + rows.top(row) + rows.height(row) / 2.0 - view.scroll_y();
        origin + point(px(x), px(y))
    })
}

fn drag(from: Point<Pixels>, by: f32, cx: &mut VisualTestContext) {
    let to = from + point(px(by), px(0.0));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_move(
        from + point(px(by / 2.0), px(0.0)),
        MouseButton::Left,
        Modifiers::default(),
    );
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::default());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::default());
    cx.run_until_parked();
}

fn double_click(at: Point<Pixels>, cx: &mut VisualTestContext) {
    for click_count in [1, 2] {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            click_count,
            ..Default::default()
        });
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            click_count,
            ..Default::default()
        });
    }
    cx.run_until_parked();
}

/// Zieht Dateien aus dem Dateimanager auf den Punkt `at`.
fn drop_files(files: &[&str], at: Point<Pixels>, cx: &mut VisualTestContext) {
    let mut paths = ExternalPaths::default();
    paths.0.extend(files.iter().map(PathBuf::from));
    cx.simulate_event(FileDropEvent::Entered {
        position: at,
        paths,
    });
    cx.simulate_event(FileDropEvent::Pending { position: at });
    cx.simulate_event(FileDropEvent::Submit { position: at });
    cx.run_until_parked();
}

// ---- Ablage ----

#[gpui::test]
fn files_dropped_on_the_timeline_become_clips_once_on_both_pages(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    for (ix, page) in Page::ALL.into_iter().enumerate() {
        go(&shell, page, cx);
        let at = bounds(cx, "song-timeline").center();
        drop_files(&["/m/kick.wav"], at, cx);
        assert_eq!(clip_count(&shell, cx), ix + 1, "{page:?}");
    }
    while undo_len(&shell, cx) > 0 {
        run(&shell, EDIT_UNDO, cx);
    }
    assert_eq!(clip_count(&shell, cx), 0);
}

#[gpui::test]
fn files_dropped_on_the_beat_editor_open_new_tracks(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    go(&shell, Page::Beat, cx);
    let at = bounds(cx, "beat-editor").center();
    drop_files(&["/m/kick.wav", "/m/riff.mid"], at, cx);
    let project = project(&shell, cx);
    let kinds: Vec<_> = project.tracks.iter().map(|t| t.kind).collect();
    assert!(kinds.contains(&TrackKind::Audio), "{kinds:?}");
    assert!(kinds.contains(&TrackKind::Midi), "{kinds:?}");
    assert_eq!(kinds.len(), 2);
}

#[gpui::test]
fn a_folder_lands_on_the_beat_page_too(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("arpeo-beat-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    for name in ["Bass.wav", "Drums.wav", "notiz.txt"] {
        std::fs::write(dir.join(name), b"").unwrap();
    }
    let (shell, cx) = open(cx);
    go(&shell, Page::Beat, cx);
    shell.update(cx, |shell, cx| {
        shell.drop_on_arrangement(std::slice::from_ref(&dir), cx)
    });
    cx.run_until_parked();
    let _ = std::fs::remove_dir_all(&dir);
    let names: Vec<_> = project(&shell, cx)
        .tracks
        .iter()
        .map(|t| t.name.clone())
        .collect();
    assert_eq!(names, ["Bass", "Drums"]);
}

// ---- Verschieben und Undo ----

#[gpui::test]
fn a_clip_moved_on_one_page_is_moved_on_the_other(cx: &mut TestAppContext) {
    let (shell, cx) = open_demo(cx);
    let clip = first_clip(&shell, TrackKind::Audio, cx);
    let start = |shell: &Entity<Shell>, cx: &mut VisualTestContext| {
        let project = project(shell, cx);
        let mut clips = project.tracks.iter().flat_map(|t| &t.clips);
        clips.find(|c| c.id == clip).expect("Clip").start
    };
    let before = start(&shell, cx);
    for (page, other) in [(Page::Beat, Page::Song), (Page::Song, Page::Beat)] {
        go(&shell, page, cx);
        let at = clip_point(&shell, clip, cx);
        drag(at, 120.0, cx);
        let moved = start(&shell, cx);
        assert!(moved > before, "{page:?}: {moved:?}");
        assert_eq!(undo_len(&shell, cx), 1, "{page:?}");
        go(&shell, other, cx);
        assert_eq!(start(&shell, cx), moved, "{page:?}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(start(&shell, cx), before, "{page:?}");
    }
}

// ---- Tasten und Befehle ----

#[gpui::test]
fn clipboard_keys_work_on_both_pages(cx: &mut TestAppContext) {
    let (shell, cx) = open_demo(cx);
    let clip = first_clip(&shell, TrackKind::Audio, cx);
    for page in Page::ALL {
        go(&shell, page, cx);
        let before = clip_count(&shell, cx);
        let at = clip_point(&shell, clip, cx);
        cx.simulate_click(at, Modifiers::default());
        cx.simulate_keystrokes("ctrl-c ctrl-v");
        assert_eq!(clip_count(&shell, cx), before + 1, "{page:?}");
        cx.simulate_keystrokes("ctrl-z");
        assert_eq!(clip_count(&shell, cx), before, "{page:?}");
    }
}

#[gpui::test]
fn clip_and_track_commands_work_on_both_pages(cx: &mut TestAppContext) {
    let (shell, cx) = open_demo(cx);
    let clip = first_clip(&shell, TrackKind::Audio, cx);
    for page in Page::ALL {
        go(&shell, page, cx);
        let at = clip_point(&shell, clip, cx);
        cx.simulate_click(at, Modifiers::default());
        let clips = clip_count(&shell, cx);
        run(&shell, EDIT_CUT, cx);
        assert_eq!(clip_count(&shell, cx), clips - 1, "{page:?}");
        run(&shell, EDIT_UNDO, cx);
        let tracks = project(&shell, cx).tracks.len();
        on_song(&shell, cx, |p, cx| {
            let first = p.project().tracks[0].id;
            p.select_track(Some(first), cx);
        });
        run(&shell, TRACK_DUPLICATE, cx);
        assert_eq!(project(&shell, cx).tracks.len(), tracks + 1, "{page:?}");
        run(&shell, TRACK_DELETE, cx);
        assert_eq!(project(&shell, cx).tracks.len(), tracks, "{page:?}");
    }
}

#[gpui::test]
fn the_editor_gets_the_keys_while_it_has_the_focus(cx: &mut TestAppContext) {
    let (shell, cx) = open_demo(cx);
    let clip = first_clip(&shell, TrackKind::Audio, cx);
    go(&shell, Page::Beat, cx);
    let at = clip_point(&shell, clip, cx);
    cx.simulate_click(at, Modifiers::default());
    let track = on_song(&shell, cx, |p, cx| {
        let first = p.project().tracks[0].id;
        p.select_track(Some(first), cx);
        first
    });
    shell.update_in(cx, |shell, window, cx| {
        let grid = shell.grid.read(cx).focus_handle().clone();
        window.focus(&grid, cx);
    });
    cx.run_until_parked();
    let before = clip_count(&shell, cx);
    cx.simulate_keystrokes("down ctrl-c ctrl-v delete ctrl-x");
    assert_eq!(clip_count(&shell, cx), before);
    shell.read_with(cx, |shell, cx| {
        assert_eq!(shell.grid.read(cx).state().cursor().0, 1);
        assert_eq!(shell.song_page.read(cx).selected_track(), Some(track));
    });
}

// ---- Zustand nach dem Wechsel ----

#[gpui::test]
fn view_selection_grid_and_loop_survive_the_switch(cx: &mut TestAppContext) {
    let (shell, cx) = open_demo(cx);
    cx.simulate_resize(size(px(1280.0), px(720.0)));
    let clip = first_clip(&shell, TrackKind::Audio, cx);
    let at = clip_point(&shell, clip, cx);
    cx.simulate_click(at, Modifiers::default());
    shell.update(cx, |shell, cx| {
        shell.pick_grid(Snap::Div(8), cx);
        shell.set_looping(true, cx);
    });
    on_song(&shell, cx, |page, cx| {
        page.timeline().clone().update(cx, |t, cx| {
            t.zoom(crate::timeline::toolstrip::ZoomDir::In, cx);
            t.scroll_to_tick(9600.0, cx);
            t.set_scroll_y(40.0, cx);
        });
    });
    let state = |cx: &mut VisualTestContext| {
        on_song(&shell, cx, |page, cx| {
            let t = page.timeline().read(cx);
            let v = t.viewport();
            (
                (v.px_per_tick(), v.scroll_ticks(), t.scroll_y()),
                (page.selected(), page.snap(cx), page.loop_range(cx)),
            )
        })
    };
    let before = state(cx);
    assert!(before.0.1 > 0.0 && before.0.2 > 0.0, "{before:?}");
    assert!(before.1.0.is_some() && before.1.2.is_some(), "{before:?}");
    for page in [Page::Beat, Page::Song] {
        go(&shell, page, cx);
        assert_eq!(state(cx), before, "{page:?}");
        // Der Fokus blieb in der Zeitleiste, die Tasten gehen ohne neuen Klick.
        shell.update_in(cx, |shell, window, cx| {
            assert!(shell.song_page.read(cx).has_focus(window, cx), "{page:?}");
        });
    }
}

#[gpui::test]
fn inserts_and_sends_are_folded_on_beat_and_come_back_on_song(cx: &mut TestAppContext) {
    let (shell, cx) = open_demo(cx);
    let widths = |cx: &mut VisualTestContext| on_song(&shell, cx, |p, _| p.column_widths());
    let view = |cx: &mut VisualTestContext| on_song(&shell, cx, |p, _| p.track_view());
    let (song, chosen) = (widths(cx), view(cx));
    assert!(song.inserts > 0.0 && song.sends > 0.0);
    go(&shell, Page::Beat, cx);
    let beat = widths(cx);
    assert_eq!((beat.inserts, beat.sends), (0.0, 0.0));
    // Nur Anzeige: weder die Wahl noch die Einstellung ändert sich.
    assert_eq!(view(cx), chosen);
    shell.read_with(cx, |shell, _| {
        assert_eq!(shell.prefs.track_view(), chosen);
    });
    go(&shell, Page::Song, cx);
    assert_eq!(widths(cx), song);
}

// ---- Editor ----

#[gpui::test]
fn a_midi_clip_opens_in_the_editor_of_the_beat_page(cx: &mut TestAppContext) {
    let (shell, cx) = open_demo(cx);
    let clip = first_clip(&shell, TrackKind::Midi, cx);
    go(&shell, Page::Beat, cx);
    let at = clip_point(&shell, clip, cx);
    double_click(at, cx);
    shell.update_in(cx, |shell, window, cx| {
        assert_eq!(shell.beat_page.read(cx).tab(), EditorTab::PianoRoll);
        assert!(!shell.docks.bottom.visible);
        assert!(shell.piano.read(cx).has_focus(window, cx));
    });
    // Auf der Song Seite bleibt es beim unteren Dock.
    go(&shell, Page::Song, cx);
    let at = clip_point(&shell, clip, cx);
    double_click(at, cx);
    shell.read_with(cx, |shell, _| {
        assert!(shell.docks.bottom.visible);
        assert_eq!(shell.bottom_tab, BottomTab::PianoRoll);
    });
}

#[gpui::test]
fn a_maximized_editor_hides_the_timeline_and_its_commands(cx: &mut TestAppContext) {
    let (shell, cx) = open_demo(cx);
    go(&shell, Page::Beat, cx);
    let clip = first_clip(&shell, TrackKind::Audio, cx);
    let at = clip_point(&shell, clip, cx);
    cx.simulate_click(at, Modifiers::default());
    let before = clip_count(&shell, cx);
    let button = bounds(cx, "beat-maximize").center();
    cx.simulate_click(button, Modifiers::default());
    cx.run_until_parked();
    assert!(cx.debug_bounds("song-timeline").is_none());
    run(&shell, EDIT_CUT, cx);
    cx.simulate_keystrokes("delete");
    assert_eq!(clip_count(&shell, cx), before);
    // Der Fokus ging an die Shell, ihre Kürzel wirken weiter.
    cx.simulate_keystrokes("ctrl-tab");
    shell.read_with(cx, |shell, _| assert!(shell.page == Page::Song));
}

// ---- Kleine Fenster ----

#[gpui::test]
fn timeline_and_editor_share_small_windows(cx: &mut TestAppContext) {
    let (shell, cx) = open_demo(cx);
    go(&shell, Page::Beat, cx);
    for (w, h) in [(1280.0, 720.0), SMALLEST] {
        cx.simulate_resize(size(px(w), px(h)));
        cx.run_until_parked();
        let parts = ["beat-song", "beat-editor", "beat-sidebar"].map(str::to_owned);
        assert_apart(cx, &parts);
        let all = window(cx);
        for id in parts.iter().map(String::as_str).chain(["beat-maximize"]) {
            assert_inside(cx, id, all);
        }
        // Mindestens eine Spurzeile unter dem Kopf der Zeitleiste.
        let timeline = bounds(cx, "song-timeline");
        let rows = on_song(&shell, cx, |p, cx| p.timeline().read(cx).rows_view_h());
        assert!(rows >= crate::design::TRACK_ROW_H, "{w}x{h}: {rows}");
        let half = bounds(cx, "beat-song");
        assert_inside(cx, "song-timeline", half);
        assert!(timeline.size.width >= px(500.0), "{w}x{h}: {timeline:?}");
    }
}

#[gpui::test]
fn all_steps_can_be_reached_in_a_small_window(cx: &mut TestAppContext) {
    let (shell, cx) = open(cx);
    cx.simulate_resize(size(px(1280.0), px(720.0)));
    go(&shell, Page::Beat, cx);
    let editor = bounds(cx, "beat-editor");
    assert!(bounds(cx, "beat-grid").right() > editor.right());
    cx.simulate_event(ScrollEvent {
        position: editor.center(),
        delta: ScrollDelta::Pixels(point(px(-1.0e5), px(0.0))),
        ..Default::default()
    });
    cx.run_until_parked();
    let end = bounds(cx, "beat-grid").right();
    assert!((end - editor.right()).abs() < px(1.0), "{end:?} {editor:?}");
}
