use std::path::Path;
use std::sync::Mutex;

use gpui::{TestAppContext, VisualTestContext};
use rustdaw_model::{ClipContent, Note, TimeSig};

use super::*;
use crate::commands::{FILE_EXPORT_MIDI, FILE_IMPORT_MIDI, FILE_LOAD_DEMO};
use crate::mock::{MockEngine, demo_rows};
use crate::song::import::{AudioInfo, AudioProbe, ProbeError};
use crate::song::midi_files::{MidiPart, MidiSong, MidiWritten};

/// Jede Datei hat eine Note und 90 BPM, außer `kaputt.mid`. Merkt sich, was geschrieben wird.
#[derive(Default)]
struct Fake(Mutex<Vec<(PathBuf, Project)>>);

impl MidiFiles for Fake {
    fn read(&self, path: &Path) -> Result<MidiSong, String> {
        if path.ends_with("kaputt.mid") {
            return Err("beschädigt".into());
        }
        let note = Note {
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
            tempos: vec![(Tick(0), 90.0)],
            time_sigs: vec![(Tick(0), TimeSig::new(3, 4).unwrap())],
            ..MidiSong::default()
        })
    }

    fn write(&self, path: &Path, project: &Project) -> Result<MidiWritten, String> {
        self.0
            .lock()
            .unwrap()
            .push((path.to_owned(), project.clone()));
        Ok(MidiWritten {
            tracks: 1,
            notes: 2,
        })
    }
}

fn open(cx: &mut TestAppContext) -> (Entity<Shell>, Arc<Fake>, &mut VisualTestContext) {
    let fake = Arc::new(Fake::default());
    let rows = demo_rows();
    let link = Box::new(MockEngine::new(rows.clone()));
    let (shell, cx) = cx.add_window_view(|_, cx| Shell::new(link, rows, cx));
    let port = fake.clone();
    shell.update(cx, |shell, cx| shell.set_midi_files(port, cx));
    cx.run_until_parked();
    (shell, fake, cx)
}

fn run(shell: &Entity<Shell>, cx: &mut VisualTestContext, command: crate::commands::CommandId) {
    shell.update(cx, |shell, cx| shell.run_command(command, cx));
    cx.run_until_parked();
}

fn status(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> String {
    shell.read_with(cx, |shell, _| {
        let (text, _) = shell.status.as_ref().expect("Meldung");
        text.to_string()
    })
}

fn tracks(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |s, cx| s.song_page.read(cx).project().tracks.len())
}

#[gpui::test]
fn the_menu_imports_into_an_empty_project_with_its_tempo(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(cx);
    run(&shell, cx, FILE_IMPORT_MIDI);
    cx.simulate_path_prompt_response(|_| Some(vec!["/x/lied.mid".into()]));
    cx.run_until_parked();
    assert_eq!(tracks(&shell, cx), 1);
    shell.read_with(cx, |shell, cx| {
        assert_eq!(shell.state.transport.bpm, 90.0);
        assert_eq!(shell.song_page.read(cx).start_tempo(), 90.0);
        assert_eq!(shell.state.history().undo_len(), 1);
    });
    run(&shell, cx, EDIT_UNDO);
    assert_eq!(tracks(&shell, cx), 0);
    shell.read_with(cx, |shell, cx| {
        assert_eq!(shell.state.transport.bpm, 120.0);
        assert_eq!(shell.song_page.read(cx).start_tempo(), 120.0);
    });
}

#[gpui::test]
fn a_dropped_file_lands_on_the_song_and_a_broken_one_is_reported(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(cx);
    let drop = |shell: &Entity<Shell>, cx: &mut VisualTestContext, name: &str| {
        let paths = [PathBuf::from(name)];
        shell.update(cx, |shell, cx| {
            shell.set_page(Page::Song, cx);
            shell.drop_on_arrangement(&paths, cx);
        });
        cx.run_until_parked();
    };
    drop(&shell, cx, "/x/kaputt.mid");
    assert_eq!(status(&shell, cx), "kaputt.mid: beschädigt");
    assert_eq!(tracks(&shell, cx), 0);
    drop(&shell, cx, "/x/a.midi");
    assert_eq!(tracks(&shell, cx), 1);
    shell.read_with(cx, |shell, cx| {
        let clip = &shell.song_page.read(cx).project().tracks[0].clips[0];
        assert!(matches!(&clip.content, ClipContent::Midi { notes } if notes.len() == 1));
    });
}

#[gpui::test]
fn audio_and_midi_of_one_drop_share_the_message(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(cx);
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            let paths = vec!["/x/a.wav".into(), "/x/b.mid".into()];
            page.import_files(paths, DropTarget::new_track(Tick::ZERO), cx);
        });
    });
    cx.run_until_parked();
    // Ohne Leseschicht für Audio bleibt nur die MIDI Spur.
    let text = status(&shell, cx);
    assert!(text.contains("Bass") && text.contains("1 Datei"), "{text}");
    assert_eq!(tracks(&shell, cx), 1);
}

/// Jede Audio Datei ist zwei Sekunden lang.
struct TwoSeconds;

impl AudioProbe for TwoSeconds {
    fn probe(&self, _: &Path) -> Result<AudioInfo, ProbeError> {
        Ok(AudioInfo {
            duration_seconds: 2.0,
            peaks: vec![0.5],
            detail: None,
        })
    }
}

#[gpui::test]
fn audio_of_a_mixed_drop_follows_the_tempo_of_the_midi_file(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(cx);
    shell.update(cx, |shell, cx| {
        shell.song_page.update(cx, |page, cx| {
            page.set_audio_probe(Arc::new(TwoSeconds));
            let paths = vec!["/x/a.wav".into(), "/x/b.mid".into()];
            // Takt 2 im leeren 4/4 Projekt.
            page.import_files(paths, DropTarget::new_track(Tick(3840)), cx);
        });
    });
    cx.run_until_parked();
    let text = status(&shell, cx);
    assert!(text.contains("Tempo 90 BPM und 3/4 übernommen"), "{text}");
    shell.read_with(cx, |shell, cx| {
        assert_eq!(shell.state.transport.bpm, 90.0);
        assert_eq!(shell.state.history().undo_len(), 2);
        let page = shell.song_page.read(cx);
        assert_eq!(page.start_tempo(), 90.0);
        let project = page.project();
        assert_eq!(project.tracks.len(), 2);
        for clip in project.tracks.iter().flat_map(|t| &t.clips) {
            // Takt 2 liegt im 3/4 der Datei bei 2880, zwei Sekunden sind bei 90 BPM drei Viertel.
            assert_eq!((clip.start, clip.length), (Tick(2880), Tick(2880)));
        }
    });
    run(&shell, cx, EDIT_UNDO);
    run(&shell, cx, EDIT_UNDO);
    assert_eq!(tracks(&shell, cx), 0);
    shell.read_with(cx, |s, _| assert_eq!(s.state.transport.bpm, 120.0));
}

#[gpui::test]
fn the_export_writes_the_song_with_the_tempo_of_the_transport(cx: &mut TestAppContext) {
    let (shell, fake, cx) = open(cx);
    run(&shell, cx, FILE_LOAD_DEMO);
    shell.update(cx, |shell, _| shell.state.set_bpm(101.0, |_| None));
    run(&shell, cx, FILE_EXPORT_MIDI);
    // Ein zweiter Dialog wartet, bis der erste zu ist.
    run(&shell, cx, FILE_IMPORT_MIDI);
    assert!(!cx.did_prompt_for_paths());
    cx.simulate_new_path_selection(|dir| Some(dir.join("arpeo-gibt-es-nicht")));
    cx.run_until_parked();
    let seen = fake.0.lock().unwrap();
    let (path, project) = seen.first().expect("geschrieben");
    assert!(path.ends_with("arpeo-gibt-es-nicht.mid"), "{path:?}");
    assert_eq!(project.tempo_map.tempo_at(Tick::ZERO), 101.0);
    assert!(!project.tracks.is_empty());
    let text = status(&shell, cx);
    assert!(text.ends_with("(1 Spur, 2 Noten)"), "{text}");
}

#[gpui::test]
fn a_file_the_dialog_did_not_ask_about_is_not_replaced(cx: &mut TestAppContext) {
    let dir = std::env::temp_dir().join(format!("arpeo-midi-ui-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("da.mid"), "alt").unwrap();
    let (shell, fake, cx) = open(cx);
    run(&shell, cx, FILE_EXPORT_MIDI);
    let chosen = dir.join("da");
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    assert!(fake.0.lock().unwrap().is_empty());
    assert!(status(&shell, cx).ends_with("gibt es schon"));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn a_cancelled_dialog_changes_nothing(cx: &mut TestAppContext) {
    let (shell, _, cx) = open(cx);
    run(&shell, cx, FILE_IMPORT_MIDI);
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert_eq!(tracks(&shell, cx), 0);
    run(&shell, cx, FILE_IMPORT_MIDI);
    assert!(cx.did_prompt_for_paths(), "wieder frei");
}
