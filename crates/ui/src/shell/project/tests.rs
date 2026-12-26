//! Speichern, Öffnen und Neu durch die ganze Shell, mit einem Store im Arbeitsspeicher.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gpui::{TestAppContext, VisualTestContext};
use rustdaw_model::{
    AssetEntry, AssetId, Clip, ClipContent, ClipId, Fades, InsertValues, PluginState, Project, Rgb,
    TempoMap, TimeSig, Track,
};

use super::*;
use crate::mock::MockEngine;
use crate::persist::{AutosaveJob, Recovery, Target, document::effect_slots};
use crate::song::import::{AudioInfo as FileInfo, ProbeError};

#[derive(Default)]
struct FakeState {
    saves: Vec<SaveRequest>,
    /// Grund, mit dem das nächste Speichern scheitert.
    fail: Option<String>,
    /// Rückfrage für [`ProjectStore::target`].
    question: Option<String>,
    projects: HashMap<PathBuf, (ProjectDocument, Vec<PathBuf>)>,
    adopted: Vec<PathBuf>,
    started: usize,
    /// Ob das Speichern alte Dateien zum späteren Entfernen zurückgibt.
    moves: bool,
    released: usize,
    autosaves: Vec<ProjectDocument>,
    /// Grund, mit dem jede automatische Sicherung scheitert.
    autosave_fail: Option<String>,
    recovery: Option<crate::persist::Recovery>,
    resumed: usize,
    dismissed: usize,
    closed: usize,
    controllers: HashMap<PathBuf, MidiMap>,
    /// Meldung beim Lesen und Grund des Scheiterns beim Schreiben der Zuweisungen.
    controllers_fail: Option<String>,
    controllers_written: usize,
    /// Ob die zuletzt geschriebene Datei als die eigene galt.
    controllers_own: Option<bool>,
}

#[derive(Default)]
struct FakeStore(Mutex<FakeState>);

impl FakeStore {
    fn state(&self) -> std::sync::MutexGuard<'_, FakeState> {
        self.0.lock().unwrap()
    }
}

impl ProjectStore for FakeStore {
    fn folder(&self) -> PathBuf {
        PathBuf::from("/projects")
    }

    fn target(&self, chosen: &Path, _current: Option<&Path>) -> Result<Target, String> {
        let name = chosen.file_name().unwrap().to_string_lossy();
        Ok(Target {
            file: chosen.join(format!("{name}.rustdaw")),
            question: self.state().question.clone(),
        })
    }

    fn save(&self, request: &SaveRequest) -> Result<Saved, String> {
        let mut state = self.state();
        if let Some(reason) = state.fail.clone() {
            return Err(reason);
        }
        state.saves.push(request.clone());
        let release = state.moves.then(|| Release {
            moved: Vec::new(),
            folder: PathBuf::from("/sitzung"),
        });
        Ok(Saved {
            document: request.document.clone(),
            moved: Vec::new(),
            release,
        })
    }

    fn save_controllers(
        &self,
        file: &Path,
        map: &MidiMap,
        own: bool,
    ) -> Result<Option<String>, String> {
        let mut state = self.state();
        if let Some(reason) = state.controllers_fail.clone() {
            return Err(reason);
        }
        state.controllers_written += 1;
        state.controllers_own = Some(own);
        state.controllers.insert(file.to_path_buf(), map.clone());
        Ok((!own).then(|| "beiseite".to_owned()))
    }

    fn load_controllers(&self, file: &Path) -> (MidiMap, Option<String>) {
        let state = self.state();
        let map = state.controllers.get(file).cloned().unwrap_or_default();
        (map, state.controllers_fail.clone())
    }

    fn release(&self, _release: &Release) {
        self.state().released += 1;
    }

    fn load(&self, chosen: &Path) -> Result<Opened, String> {
        let state = self.state();
        let (document, missing) = state
            .projects
            .get(chosen)
            .ok_or_else(|| "Datei nicht gefunden".to_owned())?;
        Ok(Opened {
            file: chosen.to_path_buf(),
            document: document.clone(),
            repairs: Vec::new(),
            missing: missing.clone(),
        })
    }

    fn adopt(&self, file: &Path) {
        self.state().adopted.push(file.to_path_buf());
    }

    fn start_new(&self) {
        self.state().started += 1;
    }

    fn autosave(&self, _file: Option<&Path>, document: ProjectDocument) -> Option<AutosaveJob> {
        let mut state = self.state();
        state.autosaves.push(document);
        let result = state.autosave_fail.clone().map_or(Ok(()), Err);
        Some(Box::new(move || result))
    }

    fn recovery(&self) -> Option<Recovery> {
        self.state().recovery.clone()
    }

    fn restore(&self, recovery: &Recovery) -> Result<Opened, String> {
        let mut opened = self.load(&recovery.backup)?;
        if let Some(file) = &recovery.file {
            opened.file = file.clone();
        }
        Ok(opened)
    }

    fn resume(&self, _recovery: &Recovery) {
        self.state().resumed += 1;
    }

    fn dismiss(&self, _recovery: &Recovery) {
        self.state().dismissed += 1;
    }

    fn closed(&self) {
        self.state().closed += 1;
    }
}

/// Jede Datei ist zwei Sekunden lang, außer sie heißt `weg.wav`.
struct FakeProbe;

impl AudioProbe for FakeProbe {
    fn probe(&self, path: &Path) -> Result<FileInfo, ProbeError> {
        if path.ends_with("weg.wav") {
            return Err(ProbeError::Unreadable("fehlt".to_owned()));
        }
        Ok(FileInfo {
            duration_seconds: 2.0,
            peaks: vec![0.5],
            detail: None,
        })
    }
}

fn shell(cx: &mut TestAppContext) -> (Entity<Shell>, &mut VisualTestContext, Arc<FakeStore>) {
    let store = Arc::new(FakeStore::default());
    let (shell, cx) = shell_with(cx, &store);
    (shell, cx, store)
}

/// Eine Shell über `store`, wie nach dem Start gezeichnet.
fn shell_with<'a>(
    cx: &'a mut TestAppContext,
    store: &Arc<FakeStore>,
) -> (Entity<Shell>, &'a mut VisualTestContext) {
    let port = store.clone();
    let (shell, cx) = cx.add_window_view(|_, cx| {
        let rows = crate::mock::demo_rows();
        let mut shell = Shell::new(Box::new(MockEngine::new(rows.clone())), rows, cx);
        shell.set_project_store(port);
        shell.set_audio_probe(Arc::new(FakeProbe), cx);
        shell
    });
    cx.run_until_parked();
    (shell, cx)
}

fn command(shell: &Entity<Shell>, cx: &mut VisualTestContext, command: FileCommand) {
    shell.update(cx, |s, cx| s.file_command(command, cx));
    cx.run_until_parked();
}

fn add_track(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |s, cx| s.run_command(TRACK_ADD_AUDIO, cx));
    cx.run_until_parked();
}

fn track_count(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> usize {
    shell.read_with(cx, |s, cx| s.song_page.read(cx).project().tracks.len())
}

fn unsaved(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    shell.read_with(cx, |s, cx| s.is_unsaved(cx))
}

fn pick(cx: &mut VisualTestContext, path: &str) {
    let path = PathBuf::from(path);
    cx.simulate_new_path_selection(move |_| Some(path));
    cx.run_until_parked();
}

fn answer(cx: &mut VisualTestContext, button: &str) {
    cx.simulate_prompt_answer(button);
    cx.run_until_parked();
}

fn prompt_text(cx: &mut VisualTestContext) -> String {
    let (message, detail) = cx.pending_prompt().expect("eine Frage");
    format!("{message}\n{detail}")
}

/// Ein Projekt mit einem Audio Clip, Master Effekt, Tempo und Schleife.
fn stored(file: &str) -> ProjectDocument {
    let mut project = Project::new("Lied");
    project.tempo_map = TempoMap::new(98.0, TimeSig::COMMON);
    project.loop_range = Some((Tick(960), Tick(3840)));
    let id = project.next_track_id();
    let mut track = Track::new(id, "Gesang", Rgb(1, 2, 3), TrackKind::Audio);
    track.clips.push(Clip {
        id: ClipId(1),
        name: "take".to_owned(),
        color: None,
        comp_of: None,
        start: Tick::ZERO,
        length: Tick(960),
        offset: Tick::ZERO,
        content: ClipContent::Audio {
            asset: AssetId(7),
            gain_db: 0.0,
            fades: Fades::default(),
            warp: None,
        },
    });
    project.tracks.push(track);
    project.master_inserts[0] = Slot::Plugin {
        name: "EQ".to_owned(),
        bypass: false,
        external: None,
    };
    let mut values = defaults(FxKind::Eq);
    values[2] = 3.0;
    ProjectDocument {
        beat: Vec::new(),
        plugins: Vec::new(),
        project,
        assets: vec![AssetEntry {
            id: AssetId(7),
            path: PathBuf::from(file),
        }],
        inserts: vec![InsertValues {
            track: None,
            slot: 0,
            effect: "EQ".to_owned(),
            values,
        }],
        master_volume_db: -6.0,
    }
}

fn put(store: &FakeStore, path: &str, document: ProjectDocument, missing: &[&str]) {
    store.state().projects.insert(
        PathBuf::from(path),
        (document, missing.iter().map(PathBuf::from).collect()),
    );
}

#[gpui::test]
fn an_untouched_project_is_saved_and_closes_without_asking(cx: &mut TestAppContext) {
    let (shell, cx, _) = shell(cx);
    assert!(!unsaved(&shell, cx));
    command(&shell, cx, FileCommand::New);
    assert!(!cx.has_pending_prompt());
    assert!(cx.simulate_close());
}

#[gpui::test]
fn saving_asks_for_a_place_once_and_clears_the_mark(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    assert!(unsaved(&shell, cx));

    command(&shell, cx, FileCommand::Save);
    pick(cx, "/projects/Song");
    assert!(!unsaved(&shell, cx));
    shell.read_with(cx, |s, _| {
        assert_eq!(s.chrome.project_name, "Song");
        assert!(!s.chrome.unsaved);
        assert_eq!(
            s.project_file(),
            Some(Path::new("/projects/Song/Song.rustdaw"))
        );
        assert_eq!(
            s.chrome.recent,
            vec![PathBuf::from("/projects/Song/Song.rustdaw")]
        );
    });
    {
        let state = store.state();
        assert_eq!(state.saves.len(), 1);
        assert_eq!(state.saves[0].previous, None);
        assert_eq!(state.saves[0].document.project.name, "Song");
        assert_eq!(state.saves[0].document.project.tracks.len(), 1);
    }

    add_track(&shell, cx);
    assert!(unsaved(&shell, cx));
    command(&shell, cx, FileCommand::Save);
    assert!(!cx.did_prompt_for_new_path());
    assert_eq!(store.state().saves.len(), 2);
    assert!(!unsaved(&shell, cx));
}

#[gpui::test]
fn a_failed_save_stays_unsaved_and_says_why(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    store.state().fail = Some("Datenträger voll".to_owned());
    command(&shell, cx, FileCommand::Save);
    pick(cx, "/projects/Song");
    assert!(prompt_text(cx).contains("Datenträger voll"));
    answer(cx, "OK");
    assert!(unsaved(&shell, cx));
    shell.read_with(cx, |s, _| assert_eq!(s.project_file(), None));
}

#[gpui::test]
fn an_existing_target_is_only_overwritten_after_asking(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    store.state().question = Some("„Song“ gibt es schon. Überschreiben?".to_owned());
    command(&shell, cx, FileCommand::Save);
    pick(cx, "/projects/Song");
    assert!(prompt_text(cx).contains("gibt es schon"));
    answer(cx, "Abbrechen");
    assert!(store.state().saves.is_empty());
    assert!(unsaved(&shell, cx));

    command(&shell, cx, FileCommand::Save);
    pick(cx, "/projects/Song");
    answer(cx, "Überschreiben");
    assert_eq!(store.state().saves.len(), 1);
}

#[gpui::test]
fn new_with_changes_asks_and_cancel_keeps_everything(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    command(&shell, cx, FileCommand::New);
    assert!(prompt_text(cx).contains("speichern"));
    answer(cx, "Abbrechen");
    assert_eq!(track_count(&shell, cx), 1);
    assert!(unsaved(&shell, cx));
    assert_eq!(store.state().started, 0);
}

#[gpui::test]
fn discarding_starts_an_empty_project_without_history(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    command(&shell, cx, FileCommand::New);
    answer(cx, "Verwerfen");
    assert_eq!(track_count(&shell, cx), 0);
    assert!(!unsaved(&shell, cx));
    assert_eq!(store.state().started, 1);
    assert!(store.state().saves.is_empty());
    shell.update(cx, |s, cx| s.undo(cx));
    assert_eq!(
        track_count(&shell, cx),
        0,
        "Undo holt das alte Projekt nicht"
    );
}

#[gpui::test]
fn saving_from_the_question_saves_first_and_then_replaces(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    command(&shell, cx, FileCommand::Demo);
    answer(cx, "Speichern");
    pick(cx, "/projects/Song");
    assert_eq!(store.state().saves.len(), 1);
    assert!(track_count(&shell, cx) > 1, "das Demo ist geladen");
    shell.read_with(cx, |s, _| {
        assert_eq!(s.project_file(), None);
        assert_eq!(s.chrome.project_name, PLACEHOLDER_PROJECT_NAME);
    });
}

#[gpui::test]
fn a_failed_save_from_the_question_keeps_the_project(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    store.state().fail = Some("nur lesbar".to_owned());
    command(&shell, cx, FileCommand::New);
    answer(cx, "Speichern");
    pick(cx, "/projects/Song");
    answer(cx, "OK");
    assert_eq!(track_count(&shell, cx), 1);
    assert!(unsaved(&shell, cx));
}

#[gpui::test]
fn opening_restores_everything_and_starts_without_history(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    let file = "/p/Lied/Lied.rustdaw";
    put(&store, file, stored("/p/Lied/Audio Files/take.wav"), &[]);

    command(&shell, cx, FileCommand::Open(Some(file.into())));
    assert!(!cx.has_pending_prompt());
    shell.read_with(cx, |s, cx| {
        let page = s.song_page.read(cx);
        assert_eq!(page.project().tracks.len(), 1);
        assert_eq!(page.loop_range(cx), Some((Tick(960), Tick(3840))));
        assert_eq!(s.chrome.master_db, -6.0);
        assert_eq!(s.state.transport.bpm, 98.0);
        assert_eq!(s.chrome.project_name, "Lied");
        assert_eq!(s.project_file(), Some(Path::new(file)));
        assert_eq!(s.state.history().revision(), s.files.history_base);
        let (key, kind) = effect_slots(page.project())[0];
        assert_eq!(s.effects.values().values(key, kind)[2], 3.0);
        let document = s.current_document(cx);
        assert_eq!(
            document.assets,
            stored("/p/Lied/Audio Files/take.wav").assets
        );
        assert_eq!(document.next_asset_id(), AssetId(8));
    });
    assert!(!unsaved(&shell, cx));
    assert_eq!(store.state().adopted, vec![PathBuf::from(file)]);
}

#[gpui::test]
fn a_missing_file_is_reported_and_the_clip_stays(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    let file = "/p/Lied/Lied.rustdaw";
    let missing = "/p/Lied/Audio Files/weg.wav";
    put(&store, file, stored(missing), &[missing]);

    command(&shell, cx, FileCommand::Open(Some(file.into())));
    assert!(prompt_text(cx).contains("weg.wav"));
    answer(cx, "OK");
    shell.read_with(cx, |s, cx| {
        let document = s.current_document(cx);
        assert_eq!(document.project.tracks[0].clips.len(), 1);
        assert_eq!(
            document.assets.len(),
            1,
            "der Pfad bleibt beim Speichern erhalten"
        );
    });
}

#[gpui::test]
fn a_file_that_cannot_be_read_leaves_the_project(cx: &mut TestAppContext) {
    let (shell, cx, _) = shell(cx);
    add_track(&shell, cx);
    command(
        &shell,
        cx,
        FileCommand::Open(Some("/nichts.rustdaw".into())),
    );
    assert!(prompt_text(cx).contains("nicht gefunden"));
    answer(cx, "OK");
    assert_eq!(track_count(&shell, cx), 1);
}

#[gpui::test]
fn closing_the_window_with_changes_asks(cx: &mut TestAppContext) {
    let (shell, cx, _) = shell(cx);
    add_track(&shell, cx);
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    assert!(prompt_text(cx).contains("speichern"));
    answer(cx, "Abbrechen");
    assert_eq!(track_count(&shell, cx), 1);
}

#[gpui::test]
fn recording_blocks_replacing_the_project(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    shell.update(cx, |s, _| s.capturing = true);
    command(&shell, cx, FileCommand::New);
    assert!(!cx.has_pending_prompt());
    assert_eq!(track_count(&shell, cx), 1);
    assert_eq!(store.state().started, 0);
}

#[gpui::test]
fn another_project_starts_at_the_beginning(cx: &mut TestAppContext) {
    let (shell, cx, _) = shell(cx);
    shell.update(cx, |s, cx| s.seek(Tick(1920), cx));
    command(&shell, cx, FileCommand::New);
    shell.read_with(cx, |s, _| assert_eq!(s.state.position, Tick::ZERO));
}

#[gpui::test]
fn saving_while_recording_only_writes_into_the_own_folder(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    shell.update(cx, |s, _| s.capturing = true);
    // Das erste Speichern zöge Dateien um, während die Aufnahme in sie schreibt.
    command(&shell, cx, FileCommand::Save);
    assert!(!cx.did_prompt_for_new_path());
    assert!(store.state().saves.is_empty());

    shell.update(cx, |s, _| s.capturing = false);
    command(&shell, cx, FileCommand::Save);
    pick(cx, "/projects/Song");
    add_track(&shell, cx);
    shell.update(cx, |s, _| s.capturing = true);
    command(&shell, cx, FileCommand::Save);
    assert_eq!(store.state().saves.len(), 2);
    command(&shell, cx, FileCommand::SaveAs);
    assert!(!cx.did_prompt_for_new_path());
}

// Was sich ändert, während ein Dialog oder ein Zugriff läuft.

fn capture(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    shell.update(cx, |s, _| s.capturing = true);
}

/// Führt Tasks einzeln aus, bis `done` gilt: was danach kommt, steht noch aus.
fn run_until(cx: &mut VisualTestContext, done: impl Fn() -> bool) {
    while !done() {
        assert!(cx.executor().tick(), "nichts mehr zu tun");
    }
}

#[gpui::test]
fn a_recording_begun_during_the_dialogs_stops_the_first_save(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    command(&shell, cx, FileCommand::Save);
    capture(&shell, cx);
    pick(cx, "/projects/Song");
    assert!(store.state().saves.is_empty(), "nach dem Dateidialog");

    shell.update(cx, |s, _| s.capturing = false);
    store.state().question = Some("Überschreiben?".to_owned());
    command(&shell, cx, FileCommand::Save);
    pick(cx, "/projects/Song");
    capture(&shell, cx);
    answer(cx, "Überschreiben");
    assert!(store.state().saves.is_empty(), "nach der Rückfrage");
    assert!(unsaved(&shell, cx));
}

#[gpui::test]
fn a_recording_begun_during_the_question_keeps_the_project(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    command(&shell, cx, FileCommand::New);
    capture(&shell, cx);
    answer(cx, "Verwerfen");
    assert_eq!(track_count(&shell, cx), 1);
    assert_eq!(store.state().started, 0);
}

#[gpui::test]
fn a_recording_begun_during_the_question_keeps_the_window(cx: &mut TestAppContext) {
    let (shell, cx, _) = shell(cx);
    add_track(&shell, cx);
    assert!(!cx.simulate_close());
    cx.run_until_parked();
    capture(&shell, cx);
    answer(cx, "Verwerfen");
    assert_eq!(cx.update(|_, cx| cx.windows().len()), 1);
}

#[gpui::test]
fn the_new_folder_and_the_new_project_start_together(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    command(&shell, cx, FileCommand::New);
    cx.simulate_prompt_answer("Verwerfen");
    run_until(cx, || store.state().started == 1);
    assert_eq!(track_count(&shell, cx), 0, "kein Spalt für eine Aufnahme");
}

#[gpui::test]
fn edits_made_while_the_question_saves_are_asked_about_again(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    command(&shell, cx, FileCommand::Save);
    pick(cx, "/projects/Song");
    add_track(&shell, cx);

    command(&shell, cx, FileCommand::New);
    cx.simulate_prompt_answer("Speichern");
    run_until(cx, || store.state().saves.len() == 2);
    add_track(&shell, cx);
    assert_eq!(track_count(&shell, cx), 2, "noch nicht ersetzt");
    assert!(prompt_text(cx).contains("speichern"));
    answer(cx, "Verwerfen");
    assert_eq!(track_count(&shell, cx), 0);
}

#[gpui::test]
fn edits_made_while_old_files_are_removed_are_asked_about_again(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    store.state().moves = true;
    add_track(&shell, cx);
    command(&shell, cx, FileCommand::New);
    cx.simulate_prompt_answer("Speichern");
    cx.run_until_parked();
    cx.simulate_new_path_selection(|_| Some(PathBuf::from("/projects/Song")));
    run_until(cx, || store.state().released == 1);
    add_track(&shell, cx);
    assert_eq!(track_count(&shell, cx), 2, "noch nicht ersetzt");
    assert!(prompt_text(cx).contains("speichern"));
}

#[gpui::test]
fn an_open_export_blocks_moving_and_replacing_the_project(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    add_track(&shell, cx);
    shell.update(cx, |s, cx| s.run_command(FILE_EXPORT, cx));
    cx.run_until_parked();
    for blocked in [FileCommand::New, FileCommand::SaveAs, FileCommand::Save] {
        command(&shell, cx, blocked.clone());
        assert!(!cx.has_pending_prompt(), "{blocked:?}");
        assert!(!cx.did_prompt_for_new_path(), "{blocked:?}");
    }
    assert_eq!(track_count(&shell, cx), 1);
    assert_eq!(store.state().started, 0);
    assert!(store.state().saves.is_empty());
}

#[gpui::test]
fn the_export_waits_until_a_file_command_is_done(cx: &mut TestAppContext) {
    let (shell, cx, _) = shell(cx);
    add_track(&shell, cx);
    command(&shell, cx, FileCommand::New);
    assert!(cx.has_pending_prompt());
    shell.update(cx, |s, cx| s.run_command(FILE_EXPORT, cx));
    cx.run_until_parked();
    assert!(!shell.read_with(cx, |s, _| s.is_exporting()));
    answer(cx, "Abbrechen");
    shell.update(cx, |s, cx| s.run_command(FILE_EXPORT, cx));
    cx.run_until_parked();
    assert!(shell.read_with(cx, |s, _| s.is_exporting()));
}

/// Schließen während eines Exports fragt nach und wartet, bis er seine Dateien weggeräumt hat.
#[gpui::test]
fn closing_during_an_export_asks_and_lets_it_clean_up(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    let progress = crate::song::export::ExportProgress::new();
    shell.update(cx, |s, _| s.pretend_exporting(Some(progress.clone())));
    assert!(!shell.update(cx, |s, cx| s.may_close(cx)));
    cx.run_until_parked();
    assert!(prompt_text(cx).contains("Export"));
    answer(cx, "Weiter exportieren");
    assert!(!progress.is_cancelled());
    assert_eq!(store.state().closed, 0);

    assert!(!shell.update(cx, |s, cx| s.may_close(cx)));
    cx.run_until_parked();
    answer(cx, "Abbrechen und schließen");
    assert!(progress.is_cancelled());
    assert_eq!(store.state().closed, 0, "wartet auf das Aufräumen");
    shell.update(cx, |s, _| s.pretend_exporting(None));
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(50));
    cx.run_until_parked();
    assert_eq!(store.state().closed, 1);
}

mod autosave;

/// Eine laufende Instanz, deren neuester Zustand erst nach dem Abholen bekannt ist.
#[derive(Default)]
struct FakePlugins {
    known: Arc<Mutex<Vec<PluginState>>>,
    newest: Arc<Mutex<Vec<PluginState>>>,
    replaced: Mutex<Vec<PluginState>>,
}

impl crate::plugin_instances::PluginInstances for FakePlugins {
    fn revision(&self) -> u64 {
        0
    }
    fn state_revision(&self) -> u64 {
        0
    }
    fn view(&self, _instance: u64) -> Option<crate::plugin_instances::PluginView> {
        None
    }
    fn set_param(&self, _instance: u64, _id: u32, _value: f64) {}
    fn load_preset(&self, _instance: u64, _index: usize) {}
    fn open_window(&self, _instance: u64, _title: &str) {}
    fn close_window(&self, _instance: u64) {}
    fn reload(&self, _instance: u64) {}
    fn states(&self) -> Vec<PluginState> {
        self.known.lock().unwrap().clone()
    }
    fn refresher(&self) -> Box<dyn FnOnce() + Send> {
        let (known, newest) = (self.known.clone(), self.newest.clone());
        Box::new(move || known.lock().unwrap().clone_from(&newest.lock().unwrap()))
    }
    fn replace(&self, _project: &Project, states: &[PluginState]) {
        *self.replaced.lock().unwrap() = states.to_vec();
        *self.known.lock().unwrap() = states.to_vec();
    }
    fn copy_state(&self, _from: u64, _to: &rustdaw_model::PluginRef) {}
}

fn plugin_state(instance: u64, byte: u8) -> PluginState {
    PluginState {
        instance,
        state: vec![byte].into(),
    }
}

#[gpui::test]
fn plugin_states_open_and_save_with_the_project(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    let plugins = Rc::new(FakePlugins::default());
    let port = plugins.clone();
    shell.update(cx, |s, _| s.set_plugin_instances(port));
    let file = "/projects/Lied/Lied.rustdaw";
    let mut document = stored("/a/take.wav");
    document.project.master_inserts[1] = Slot::Plugin {
        name: "Fremd".to_owned(),
        bypass: false,
        external: Some(rustdaw_model::PluginRef {
            id: "org.test.x".to_owned(),
            path: "/p/x.clap".into(),
            instance: 7,
            instrument: false,
            cables: Default::default(),
        }),
    };
    document.plugins = vec![plugin_state(7, 1)];
    put(&store, file, document, &[]);
    command(&shell, cx, FileCommand::Open(Some(PathBuf::from(file))));
    assert_eq!(*plugins.replaced.lock().unwrap(), [plugin_state(7, 1)]);
    assert!(!unsaved(&shell, cx));

    // Im Fenster des Plugins gedreht: die app meldet einen neuen Zustand.
    *plugins.known.lock().unwrap() = vec![plugin_state(7, 2)];
    assert!(unsaved(&shell, cx));

    // Gespeichert wird der neueste, ohne die Instanzen, die nur Rückgängig noch kennt.
    *plugins.newest.lock().unwrap() = vec![plugin_state(9, 9), plugin_state(7, 3)];
    command(&shell, cx, FileCommand::Save);
    assert_eq!(
        store.state().saves[0].document.plugins,
        [plugin_state(7, 3)]
    );
    assert!(!unsaved(&shell, cx));
}

fn steps(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<Vec<bool>> {
    shell.read_with(cx, |s, cx| {
        let rows = s.grid.read(cx).state().rows().to_vec();
        rows.into_iter().map(|r| r.steps).collect()
    })
}

/// Das Pattern der Beat Seite wird gespeichert, geladen und bei einem neuen Projekt leer.
#[gpui::test]
fn the_beat_pattern_belongs_to_the_project(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    command(&shell, cx, FileCommand::New);
    assert!(steps(&shell, cx).iter().flatten().all(|on| !on));
    assert!(!unsaved(&shell, cx));

    let row = shell.read_with(cx, |s, cx| s.grid.read(cx).state().rows()[1].id);
    shell.update(cx, |s, cx| {
        let cmd = Command::ToggleStep {
            track: row,
            step: 4,
        };
        s.state.send_command(cmd);
        s.mirror(&[cmd], cx);
    });
    assert!(unsaved(&shell, cx));
    command(&shell, cx, FileCommand::Save);
    pick(cx, "/projects/Beat");
    assert!(!unsaved(&shell, cx));
    let document = store.state().saves[0].document.clone();
    assert_eq!(document.beat.len(), 1);
    assert_eq!(
        (document.beat[0].row, document.beat[0].steps[4]),
        (row, true)
    );
    let played = steps(&shell, cx);

    command(&shell, cx, FileCommand::New);
    assert!(steps(&shell, cx).iter().flatten().all(|on| !on));
    put(&store, "/projects/Beat/Beat.rustdaw", document, &[]);
    let file = PathBuf::from("/projects/Beat/Beat.rustdaw");
    command(&shell, cx, FileCommand::Open(Some(file)));
    assert_eq!(steps(&shell, cx), played);
    assert!(!unsaved(&shell, cx));
}

/// Ein laufendes Plugin mit der Instanz 5 und einem Regler von -10 bis 10.
#[derive(Default)]
pub(in crate::shell) struct OnePlugin(
    pub std::cell::RefCell<Vec<(u32, f64)>>,
    std::cell::Cell<Option<usize>>,
);

impl crate::plugin_instances::PluginInstances for OnePlugin {
    fn revision(&self) -> u64 {
        1
    }
    fn state_revision(&self) -> u64 {
        0
    }
    fn view(&self, instance: u64) -> Option<crate::plugin_instances::PluginView> {
        use crate::plugin_instances::{PluginHealth, PluginParam, PluginView};
        let value = self.0.borrow().last().map_or(5.0, |v| v.1);
        (instance == 5).then(|| PluginView {
            health: PluginHealth::Ready,
            has_window: false,
            window_open: false,
            params: vec![PluginParam {
                id: 700,
                name: "Drive".to_owned(),
                min: -10.0,
                max: 10.0,
                default: 0.0,
                value,
                stepped: false,
                automatable: true,
                text: String::new(),
            }],
            presets: Arc::from(["Weich".to_owned(), "Hart".to_owned()]),
            preset: self.1.get(),
            sidechain: true,
            outputs: 1,
            latency: 0,
            misses: 0,
            note: None,
        })
    }
    fn set_param(&self, _instance: u64, id: u32, value: f64) {
        self.0.borrow_mut().push((id, value));
    }
    fn load_preset(&self, _instance: u64, index: usize) {
        self.1.set(Some(index));
    }
    fn open_window(&self, _instance: u64, _title: &str) {}
    fn close_window(&self, _instance: u64) {}
    fn reload(&self, _instance: u64) {}
    fn states(&self) -> Vec<PluginState> {
        Vec::new()
    }
    fn refresher(&self) -> Box<dyn FnOnce() + Send> {
        Box::new(|| {})
    }
    fn replace(&self, _project: &Project, _states: &[PluginState]) {}
    fn copy_state(&self, _from: u64, _to: &rustdaw_model::PluginRef) {}
}

/// Eine Lane auf den Regler eines Plugins: benannt, sobald es läuft, und im Modus Write folgt sie
/// dem Regler im Fenster.
#[gpui::test]
fn a_plugin_parameter_can_be_automated_and_recorded(cx: &mut TestAppContext) {
    use rustdaw_model::{AutoLane, AutoMode, AutoTarget, LaneId, ParamId, PluginRef};
    let (shell, cx, store) = shell(cx);
    let mut document = stored("/a.wav");
    let track = &mut document.project.tracks[0];
    track.inserts[3] = Slot::Plugin {
        name: "EQ".to_owned(),
        bypass: false,
        external: Some(PluginRef {
            id: "a.b".to_owned(),
            path: "/x.clap".into(),
            instance: 5,
            instrument: false,
            cables: Default::default(),
        }),
    };
    let target = AutoTarget::Insert {
        track: track.id,
        slot: 3,
        param: ParamId(700),
    };
    let read = AutoLane::new(LaneId(1), target);
    let mut write = read.clone();
    write.mode = AutoMode::Write;
    track.lanes.push(read.clone());
    let owner = crate::timeline::lane_target::LaneOwner::Track(track.id);
    put(&store, "/p.rustdaw", document, &[]);
    command(
        &shell,
        cx,
        FileCommand::Open(Some(PathBuf::from("/p.rustdaw"))),
    );
    let lanes = |s: &Shell, cx: &gpui::App| {
        let project = s.song_page.read(cx).project().clone();
        crate::timeline::lane_target::describe(&project, &s.lane_params, target)
    };
    shell.read_with(cx, |s, cx| assert!(lanes(s, cx).missing));
    let plugin = std::rc::Rc::new(OnePlugin::default());
    shell.update(cx, |s, cx| {
        s.set_plugin_instances(plugin.clone());
        s.lane_params_of = None;
        s.plugin_tick(cx);
        let info = lanes(s, cx);
        assert_eq!(info.label, "D EQ \u{b7} Drive");
        // Write beginnt mit dem Wert, den der Regler zeigt, und gibt ihn dem Plugin, denn bisher
        // führte die Lane. Danach folgt es dem Regler.
        // Eine Datei öffnet jede Lane im Modus Read, Write wählt der Nutzer danach.
        let edit = crate::timeline::autolane_edit::LaneEdit {
            owner,
            before: read,
            after: write,
        };
        s.song_page
            .update(cx, |page, cx| page.apply_recorded_lane(edit, cx));
        s.state.transport.playing = true;
        s.rec_tick(cx);
        assert!(s.rec.is_recording());
        s.set_plugin_param(5, 700, -10.0, cx);
        assert_eq!(*plugin.0.borrow(), [(700, 5.0), (700, -10.0)]);
        s.state.transport.playing = false;
        s.rec_tick(cx);
        assert!(!s.rec.is_recording());
    });
}

/// Die Schaltfläche im Effektfenster tauscht die Regler gegen die Presets, ein Klick lädt eines.
#[gpui::test]
fn a_preset_is_picked_in_the_effect_window(cx: &mut TestAppContext) {
    use crate::popup::effect_logic::InsertOwner;
    let (shell, cx, store) = shell(cx);
    let mut document = stored("/a.wav");
    let track = &mut document.project.tracks[0];
    let id = track.id;
    track.inserts[3] = Slot::Plugin {
        name: "Hall".to_owned(),
        bypass: false,
        external: Some(rustdaw_model::PluginRef {
            id: "a.b".to_owned(),
            path: "/x.vst3".into(),
            instance: 5,
            instrument: false,
            cables: Default::default(),
        }),
    };
    let mut second = document.project.tracks[0].clone();
    second.id = document.project.next_track_id();
    second.clips.clear();
    second.inserts[3] = Slot::Empty;
    document.project.tracks.push(second);
    put(&store, "/p.rustdaw", document, &[]);
    let file = PathBuf::from("/p.rustdaw");
    command(&shell, cx, FileCommand::Open(Some(file)));
    let plugin = std::rc::Rc::new(OnePlugin::default());
    shell.update(cx, |s, cx| {
        s.set_plugin_instances(plugin.clone());
        s.effects.request((InsertOwner::Track(id), 3));
        cx.notify();
    });
    let mut click = |what: &'static str| {
        cx.run_until_parked();
        let at = cx.debug_bounds(what).expect(what).center();
        cx.simulate_click(at, gpui::Modifiers::default());
    };
    click("plugin-presets");
    click("plugin-preset-1");
    assert_eq!(plugin.1.get(), Some(1));
    // Der Sidechain auf die andere Spur, danach zeigt das Fenster wieder die Regler.
    click("plugin-sidechain");
    click("plugin-cable-1");
    click("plugin-outputs");
    click("plugin-cable-0");
    shell.read_with(cx, |s, cx| {
        let tracks = &s.song_page.read(cx).project().tracks;
        let cables = &tracks[0].inserts[3].external().expect("Plugin").cables;
        assert_eq!(cables.sidechain, Some(tracks[1].id));
    });
}

fn midi_map(track: TrackId, more: bool) -> MidiMap {
    use crate::midi_learn::{ControlTarget, MidiControl};
    let mut map = MidiMap::default();
    let control = MidiControl::new(0, 7).unwrap();
    map.assign(control, ControlTarget::TrackVolume(track));
    if more {
        let control = MidiControl::new(0, 8).unwrap();
        map.assign(control, ControlTarget::MasterVolume);
    }
    map
}

/// Die Zuweisungen kommen mit dem Projekt, eine neue macht es ungespeichert, Speichern schreibt
/// sie einmal, und ein neues Projekt beginnt ohne.
#[gpui::test]
fn midi_assignments_belong_to_the_project(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    let document = stored("/a.wav");
    let track = document.project.tracks[0].id;
    put(&store, "/p.rustdaw", document, &[]);
    let file = PathBuf::from("/p.rustdaw");
    store
        .state()
        .controllers
        .insert(file.clone(), midi_map(track, false));
    command(&shell, cx, FileCommand::Open(Some(file.clone())));
    shell.read_with(cx, |s, cx| {
        assert_eq!(s.midi_map(cx), midi_map(track, false));
    });
    assert!(!unsaved(&shell, cx));
    command(&shell, cx, FileCommand::Save);
    assert_eq!(store.state().controllers_written, 0, "unverändert");

    shell.update(cx, |s, cx| s.set_midi_map(midi_map(track, true), cx));
    assert!(unsaved(&shell, cx));
    command(&shell, cx, FileCommand::Save);
    assert!(!unsaved(&shell, cx));
    assert_eq!(store.state().controllers[&file], midi_map(track, true));

    command(&shell, cx, FileCommand::New);
    shell.read_with(cx, |s, cx| assert!(s.midi_map(cx).is_empty()));
    assert!(!unsaved(&shell, cx));
}

/// Lassen sich die Zuweisungen nicht lesen oder schreiben, sagt es die Statuszeile, das Projekt
/// selbst öffnet und speichert trotzdem.
#[gpui::test]
fn broken_midi_assignments_never_block_the_project(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    let document = stored("/a.wav");
    let track = document.project.tracks[0].id;
    put(&store, "/p.rustdaw", document, &[]);
    store.state().controllers_fail = Some("kaputt".to_owned());
    let file = PathBuf::from("/p.rustdaw");
    command(&shell, cx, FileCommand::Open(Some(file)));
    let status = |cx: &mut VisualTestContext| {
        shell.read_with(cx, |s, _| s.status.as_ref().unwrap().0.to_string())
    };
    assert_eq!(status(cx), "kaputt");
    assert_eq!(track_count(&shell, cx), 1);
    assert!(!unsaved(&shell, cx));

    shell.update(cx, |s, cx| s.set_midi_map(midi_map(track, false), cx));
    command(&shell, cx, FileCommand::Save);
    assert_eq!(store.state().saves.len(), 1);
    assert_eq!(status(cx), "MIDI Zuweisungen nicht gespeichert: kaputt");
    assert!(unsaved(&shell, cx), "noch zu speichern");
}

/// Nur was dieses Projekt las oder schrieb, darf es ersetzen oder löschen.
#[gpui::test]
fn only_its_own_midi_assignments_are_replaced(cx: &mut TestAppContext) {
    let (shell, cx, store) = shell(cx);
    let document = stored("/a.wav");
    let track = document.project.tracks[0].id;
    put(&store, "/p.rustdaw", document, &[]);
    let file = PathBuf::from("/p.rustdaw");
    let save = |cx: &mut VisualTestContext, map: MidiMap| {
        shell.update(cx, |s, cx| s.set_midi_map(map, cx));
        command(&shell, cx, FileCommand::Save);
        store.state().controllers_own.take()
    };
    // Beim Öffnen gab es keine Datei: liegt beim Speichern doch eine da, ist sie fremd.
    command(&shell, cx, FileCommand::Open(Some(file.clone())));
    assert_eq!(save(cx, midi_map(track, false)), Some(false));
    let status = shell.read_with(cx, |s, _| s.status.as_ref().unwrap().0.to_string());
    assert_eq!(status, "beiseite");
    assert_eq!(save(cx, midi_map(track, true)), Some(true), "geschrieben");
    assert_eq!(save(cx, MidiMap::default()), Some(true), "gelöscht");
    assert_eq!(save(cx, midi_map(track, false)), Some(false), "keine da");

    command(&shell, cx, FileCommand::New);
    command(&shell, cx, FileCommand::Open(Some(file)));
    assert_eq!(save(cx, midi_map(track, true)), Some(true), "gelesen");

    // Speichern unter: neben der neuen Datei kann eine fremde liegen.
    command(&shell, cx, FileCommand::SaveAs);
    pick(cx, "/projects/Song");
    assert_eq!(store.state().controllers_own.take(), Some(false));
}
