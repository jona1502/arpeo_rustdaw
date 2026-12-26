//! Projekt anlegen, öffnen und speichern in der Shell (ADR 0051, ADR 0056).
//!
//! Die Shell besitzt, was neben dem Projekt der Song Seite in die Datei gehört (Reglerwerte,
//! Master, Tempo), deshalb laufen die Abläufe hier. Dateien liest und schreibt nur der
//! [`ProjectStore`] der app, immer in einem Hintergrund Task.
//!
//! "Ungespeichert" ist ein Vergleich des aktuellen Stands mit dem gespeicherten. Vor allem, was
//! das Projekt wegwirft (Neu, Öffnen, Demo, Fenster schließen), fragt die Shell dann nach.
//!
//! Alle fünf Minuten geht ein geänderter Stand als Sicherung an den Store, nach einem Absturz
//! bietet die Shell beim Start die neueste an (ADR 0051).

use std::path::{Path, PathBuf};

use gpui::{AsyncWindowContext, PathPromptOptions, PromptButton, PromptLevel, WeakEntity};
use rustdaw_model::{BeatRow, ProjectDocument};

use super::*;
use crate::fx_values::defaults;
use crate::midi_learn::MidiMap;
use crate::persist::document::{asset_table, changed, effect_slots, fx_values};
use crate::persist::recent::with_recent;
use crate::persist::{NoStore, Opened, ProjectStore, Release, SaveRequest, Saved};
use crate::song::demo::{demo_project, empty_project, loaded};
use crate::song::import::{Probed, probe_files};
use crate::step_grid::diff_steps;

/// So lange nach einem Projektwechsel oder dem Umzug eines Effekts gehen die Reglerwerte noch einmal an die Engine: erst
/// dann kennt die app die neuen Spuren sicher.
const RESEND_AFTER: Duration = Duration::from_millis(400);
/// So oft schaut das Schließen, ob ein abgebrochener Export fertig ist.
const EXPORT_POLL: Duration = Duration::from_millis(20);

/// So lange nach dem Verschieben bleiben die alten Dateien, nachdem die app den neuen Stand hat.
const RELEASE_AFTER: Duration = Duration::from_secs(2);

/// Abstand der automatischen Sicherungen.
const AUTOSAVE_EVERY: Duration = Duration::from_secs(300);

/// Ein Befehl aus dem Menü "Datei" oder vom Fenster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FileCommand {
    /// Neues, leeres Projekt.
    New,
    /// Das Demo Projekt laden.
    Demo,
    /// Ein Projekt öffnen, ohne Pfad fragt ein Dialog.
    Open(Option<PathBuf>),
    /// Speichern.
    Save,
    /// Speichern unter.
    SaveAs,
    /// Das Fenster schließen.
    Close,
    /// Beim Start: nach einem Absturz die Sicherung anbieten.
    Recover,
}

/// Woran sich billig erkennen lässt, ob der Stand neu zu vergleichen ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct DirtyKey {
    page: u64,
    history: u64,
    effects: u64,
    plugins: u64,
    master: u32,
    bpm: u32,
    loop_range: Option<(Tick, Tick)>,
    midi: u64,
}

/// Gelesene MIDI Zuweisungen und was dabei nicht ging.
type Controllers = (MidiMap, Option<String>);

/// Was die Shell über die Projektdatei weiß.
pub(super) struct ProjectFiles {
    store: Arc<dyn ProjectStore>,
    /// Die Projektdatei, `None` solange nie gespeichert.
    file: Option<PathBuf>,
    /// Der gespeicherte (oder frisch geladene) Stand.
    saved: ProjectDocument,
    /// Die gespeicherten MIDI Zuweisungen.
    midi_saved: MidiMap,
    /// Ob die Datei der Zuweisungen genau das enthält, was hier zuletzt gelesen oder
    /// geschrieben wurde. Nur dann darf Speichern sie ersetzen oder löschen.
    midi_own: bool,
    /// Stand der Historie beim letzten Wechsel des Projekts.
    history_base: u64,
    /// Der Schlüssel, für den `chrome.unsaved` gilt.
    checked: Option<DirtyKey>,
    /// Ein Ablauf läuft (Dialog oder Dateizugriff).
    busy: bool,
    /// Gerade wird geschrieben, dabei beginnt keine Aufnahme.
    saving: bool,
    /// Ein Befehl wartet auf das nächste Zeichnen, dort gibt es das Fenster.
    request: Option<FileCommand>,
    /// Alte Dateien eines Verschiebens, und seit wann die app den neuen Stand hat.
    release: Option<(Release, Option<Instant>)>,
    /// Ab wann die Reglerwerte noch einmal an die Engine gehen.
    resend: Option<Instant>,
    /// Ob das Schließen beim Fenster angemeldet ist.
    close_hooked: bool,
    /// Wann die nächste automatische Sicherung fällig ist.
    autosave_due: Option<Instant>,
    /// Der zuletzt gesicherte Stand, derselbe wird nicht noch einmal gesichert.
    autosaved: Option<ProjectDocument>,
    /// Aus einer Sicherung wiederhergestellt und noch nicht gespeichert.
    restored: bool,
}

impl ProjectFiles {
    /// Der Zustand beim Start: nie gespeichert und ohne Store. Den Stand, gegen den verglichen
    /// wird, setzt [`Shell::reset_saved_state`].
    pub(super) fn new() -> Self {
        Self {
            store: Arc::new(NoStore),
            file: None,
            saved: ProjectDocument {
                project: Project::new(PLACEHOLDER_PROJECT_NAME),
                assets: Vec::new(),
                inserts: Vec::new(),
                beat: Vec::new(),
                plugins: Vec::new(),
                master_volume_db: 0.0,
            },
            midi_saved: MidiMap::default(),
            midi_own: false,
            history_base: 0,
            checked: None,
            busy: false,
            saving: false,
            request: None,
            release: None,
            resend: None,
            close_hooked: false,
            autosave_due: None,
            autosaved: None,
            restored: false,
        }
    }
}

/// Die Zeilen des Step Grids für die Projektdatei, nur solche mit einem Step.
fn beat_rows(rows: &[TrackRow]) -> Vec<BeatRow> {
    rows.iter()
        .filter(|r| r.steps.contains(&true))
        .map(|r| BeatRow {
            row: r.id,
            steps: r.steps.clone(),
        })
        .collect()
}

/// Der Name eines Projekts zu seiner Datei.
fn project_name(file: &Path) -> String {
    file.file_stem().map_or_else(
        || PLACEHOLDER_PROJECT_NAME.to_owned(),
        |s| s.to_string_lossy().into_owned(),
    )
}

/// Die ersten Zeilen einer Liste für eine Meldung, der Rest als Zahl.
fn listing(lines: &[String]) -> String {
    const SHOWN: usize = 8;
    let mut text = lines
        .iter()
        .take(SHOWN)
        .cloned()
        .collect::<Vec<_>>()
        .join("\n");
    if lines.len() > SHOWN {
        text.push_str(&format!("\n… und {} weitere", lines.len() - SHOWN));
    }
    text
}

impl Shell {
    /// Setzt die Dateizugriffe für Projekte (siehe [`ProjectStore`]). Ohne sie meldet Speichern,
    /// dass nichts angebunden ist.
    pub fn set_project_store(&mut self, store: Arc<dyn ProjectStore>) {
        self.files.store = store;
    }

    /// Der Stand der Oberfläche gilt als gespeichert.
    pub(super) fn reset_saved_state(&mut self, cx: &App) {
        self.files.saved = self.current_document(cx);
        self.files.history_base = self.state.history().revision();
        self.files.checked = None;
        self.chrome.unsaved = false;
    }

    /// Die Datei des laufenden Projekts.
    pub fn project_file(&self) -> Option<&Path> {
        self.files.file.as_deref()
    }

    /// Führt einen Befehl aus dem Menü "Datei" beim nächsten Zeichnen aus.
    pub(crate) fn file_command(&mut self, command: FileCommand, cx: &mut Context<Self>) {
        self.files.request = Some(command);
        cx.notify();
    }

    /// Teil von `render`: meldet das Schließen an und beginnt einen wartenden Befehl.
    pub(super) fn run_file_requests(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::replace(&mut self.files.close_hooked, true) {
            let shell = cx.weak_entity();
            window.on_window_should_close(cx, move |_, cx| {
                shell
                    .update(cx, |shell, cx| shell.may_close(cx))
                    .unwrap_or(true)
            });
            self.files.request.get_or_insert(FileCommand::Recover);
        }
        let Some(command) = self.files.request.take() else {
            return;
        };
        if self.files.busy {
            self.say("Bitte warten, ein Dateivorgang läuft noch", cx);
            return;
        }
        if let Some(reason) = self.blocked(&command, cx) {
            self.say(reason, cx);
            return;
        }
        self.files.busy = true;
        cx.spawn_in(window, async move |this, cx| {
            run(&this, command, cx).await;
            // Schlägt das fehl, ist das Fenster zu.
            this.update(cx, |shell, cx| {
                shell.files.busy = false;
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    /// Ob das Fenster jetzt zugehen darf. Sonst läuft der Ablauf "Schließen" an.
    fn may_close(&mut self, cx: &mut Context<Self>) -> bool {
        if self.files.busy {
            self.say("Bitte warten, ein Dateivorgang läuft noch", cx);
            return false;
        }
        let waits = self.capturing || self.is_rendering_export() || self.files.release.is_some();
        if waits || self.is_unsaved(cx) {
            self.file_command(FileCommand::Close, cx);
            return false;
        }
        self.files.store.closed();
        true
    }

    pub(super) fn say(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        self.status = Some((text.into(), Instant::now()));
        cx.notify();
    }

    /// Warum der Befehl gerade nicht geht, `None` wenn er geht.
    fn blocked(&self, command: &FileCommand, cx: &App) -> Option<&'static str> {
        // Ein Speichern in den eigenen Ordner bewegt keine Datei, es geht immer.
        if *command == FileCommand::Save && self.files.file.is_some() {
            return None;
        }
        if self.capturing {
            return Some("Erst die Aufnahme stoppen");
        }
        if *command != FileCommand::Close && self.song_page.read(cx).is_busy() {
            return Some("Erst läuft noch ein Import, Dehnen oder Einfrieren");
        }
        // Das erste Speichern verschiebt `Bounced Files` und die Audiodateien des Exports.
        if *command != FileCommand::Close && self.is_exporting() {
            return Some("Erst den Export abschließen oder abbrechen");
        }
        None
    }

    /// Ob ein Befehl aus dem Menü "Datei" noch läuft, auch während seiner Fragen.
    pub(super) fn is_file_command_running(&self) -> bool {
        self.files.busy
    }

    /// Ob gerade geschrieben wird. Solange beginnt keine Aufnahme.
    pub(super) fn is_saving(&self) -> bool {
        self.files.saving
    }

    /// Der Stand der Oberfläche als Inhalt der Projektdatei.
    pub(super) fn current_document(&self, cx: &App) -> ProjectDocument {
        self.document_at(self.state.transport.bpm, cx)
    }

    /// Wie [`Shell::current_document`] mit dem Tempo `bpm`.
    fn document_at(&self, bpm: f32, cx: &App) -> ProjectDocument {
        let page = self.song_page.read(cx);
        ProjectDocument {
            beat: beat_rows(self.grid.read(cx).state().rows()),
            ..page.project_document(
                self.effects.values(),
                self.plugin_instances.states(),
                self.chrome.master_db,
                bpm,
                cx,
            )
        }
    }

    /// Stellt das Pattern der Beat Seite auf `beat`. Zeilen, die dort fehlen, werden leer. Kein
    /// Edit, es gehört zum Wechsel des Projekts.
    fn load_beat(&mut self, beat: &[BeatRow], cx: &mut Context<Self>) {
        let mut cmds = Vec::new();
        for row in self.grid.read(cx).state().rows() {
            let stored = beat.iter().find(|b| b.row == row.id);
            let mut steps = stored.map_or_else(Vec::new, |b| b.steps.clone());
            steps.resize(row.steps.len(), false);
            cmds.extend(diff_steps(row.id, &row.steps, &steps));
        }
        self.state.send_all(&cmds);
        self.mirror(&cmds, cx);
    }

    fn dirty_key(&self, cx: &App) -> DirtyKey {
        let page = self.song_page.read(cx);
        DirtyKey {
            page: page.revision(),
            history: self.state.history().revision(),
            effects: self.effects.values().revision(),
            plugins: self.plugin_instances.state_revision(),
            master: self.chrome.master_db.to_bits(),
            bpm: self.state.transport.bpm.to_bits(),
            loop_range: page.loop_range(cx),
            midi: self.midi_revision(),
        }
    }

    /// Ob sich seit dem letzten Speichern etwas geändert hat.
    pub(super) fn is_unsaved(&self, cx: &App) -> bool {
        if self.files.restored {
            return true;
        }
        if self.midi_map(cx) != self.files.midi_saved {
            return true;
        }
        let now = self.current_document(cx);
        let saved = &self.files.saved;
        // Ein nie gespeichertes, unberührtes Projekt ist nichts wert: die Engine meldet etwa
        // erst nach dem Start ihr Tempo.
        if self.files.file.is_none()
            && self.state.history().revision() == self.files.history_base
            && saved.inserts == now.inserts
            && saved.plugins == now.plugins
            && saved.beat == now.beat
            && saved.master_volume_db == now.master_volume_db
        {
            return false;
        }
        changed(saved, &now)
    }

    /// Führt die Marke "ungespeichert" der Titelleiste nach. `true`, wenn sie sich ändert.
    fn refresh_unsaved(&mut self, cx: &App) -> bool {
        // Während eines Zugs ändert sich der Stand in jedem Bild, danach reicht einmal.
        if self.chrome.volume_dragging || self.song_page.read(cx).is_dragging(cx) {
            return false;
        }
        let key = self.dirty_key(cx);
        if self.files.checked == Some(key) {
            return false;
        }
        self.files.checked = Some(key);
        let unsaved = self.is_unsaved(cx);
        std::mem::replace(&mut self.chrome.unsaved, unsaved) != unsaved
    }

    /// Sichert einen geänderten Stand, wenn es wieder Zeit ist.
    fn autosave_tick(&mut self, now: Instant, cx: &mut Context<Self>) {
        let due = *self.files.autosave_due.get_or_insert(now + AUTOSAVE_EVERY);
        if now < due || self.files.busy || self.files.saving {
            return;
        }
        self.files.autosave_due = Some(now + AUTOSAVE_EVERY);
        if !self.is_unsaved(cx) {
            return;
        }
        let document = self.current_document(cx);
        if self.files.autosaved.as_ref() == Some(&document) {
            return;
        }
        let file = self.files.file.as_deref();
        let Some(job) = self.files.store.autosave(file, document.clone()) else {
            return;
        };
        self.files.autosaved = Some(document);
        let writing = cx.background_spawn(async move { job() });
        cx.spawn(async move |this, cx| {
            let Err(e) = writing.await else {
                return;
            };
            this.update(cx, |shell, cx| {
                shell.files.autosaved = None;
                shell.say(format!("Automatische Sicherung fehlgeschlagen: {e}"), cx);
            })
            .ok();
        })
        .detach();
    }

    /// Ein Takt des Timers: Marke, automatische Sicherung, Reglerwerte nach einem Wechsel und
    /// das Aufräumen nach einem Verschieben. `true`, wenn neu zu zeichnen ist.
    pub(super) fn project_tick(&mut self, now: Instant, cx: &mut Context<Self>) -> bool {
        let settled = self.song_feed.is_current(self.song_key(cx));
        if settled && self.files.resend.is_some_and(|at| now >= at) {
            self.files.resend = None;
            self.send_all_params(cx);
        }
        let loading = self.clip_loads.loads().any_loading();
        if let Some((_, since)) = &mut self.files.release {
            if !settled || loading {
                *since = None;
            } else if since.get_or_insert(now).elapsed() >= RELEASE_AFTER
                && let Some((release, _)) = self.files.release.take()
            {
                let store = self.files.store.clone();
                cx.background_spawn(async move { store.release(&release) })
                    .detach();
            }
        }
        self.autosave_tick(now, cx);
        self.refresh_unsaved(cx)
    }

    /// Schickt die Reglerwerte noch einmal, wenn der Song angekommen ist: die app verwirft Werte,
    /// deren Effekt in einem älteren Stand noch nicht im Platz liegt.
    pub(super) fn resend_params(&mut self) {
        self.files.resend = Some(Instant::now() + RESEND_AFTER);
    }

    /// Gibt alle Reglerwerte aller eingebauten Effekte an die Engine, auch die Standardwerte:
    /// die app merkt sie je Spur, und Kennungen kommen in jedem Projekt wieder vor.
    fn send_all_params(&mut self, cx: &mut Context<Self>) {
        for (key, kind) in effect_slots(self.song_page.read(cx).project()) {
            self.send_params(key, kind);
        }
    }

    /// Gibt alle Reglerwerte eines Platzes an die Engine.
    pub(super) fn send_params(&mut self, key: Key, kind: FxKind) {
        let mut values = self.effects.values().values(key, kind);
        values.resize(defaults(kind).len(), 0.0);
        for (index, value) in values.into_iter().enumerate() {
            self.state.set_insert_param(key, kind, index, value);
        }
    }

    /// Ersetzt das laufende Projekt durch `document`. `file` ist seine Datei.
    fn apply_document(
        &mut self,
        document: &ProjectDocument,
        probed: Vec<Probed>,
        file: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop(cx);
        self.rec_tick(cx);
        self.close_project_windows(window, cx);
        // Vor der Historie: offene Bewegungen gehören zum alten Projekt.
        self.set_midi_map(MidiMap::default(), cx);
        self.files.midi_saved = MidiMap::default();
        self.files.midi_own = false;
        let assets = asset_table(document, probed);
        self.plugin_instances
            .replace(&document.project, &document.plugins);
        self.song_page
            .update(cx, |page, cx| page.replace_document(document, assets, cx));
        self.state.clear_history();
        self.load_beat(&document.beat, cx);
        let values = fx_values(self.song_page.read(cx).project(), &document.inserts);
        self.effects.set_values(values);
        let bpm = self
            .song_page
            .read(cx)
            .project()
            .tempo_map
            .tempo_at(Tick::ZERO) as f32;
        let bpm = self.state.load_tempo(bpm);
        // Die Engine steht sonst noch dort, wo die Wiedergabe des alten Projekts begann.
        self.seek(Tick::ZERO, cx);
        self.chrome.looping = false;
        self.song_page
            .update(cx, |page, cx| page.set_looping(false, cx));
        self.set_master_db(document.master_volume_db, cx);
        self.monitor.clear();
        self.sync_monitor(cx);
        self.capture = CaptureRing::new();
        self.punch_take = None;
        self.loop_take = None;
        self.rec = Recorder::new();
        // Die Instanzen zählen je Projekt, die Namen des alten gälten sonst weiter.
        self.lane_params_of = None;
        self.set_lane_params(Arc::default(), cx);
        self.chord_flow = ChordFlow::new();
        self.piano_key = None;
        self.mixer_revision = None;
        self.full_mixer_fx = None;
        self.history_revealed = None;
        self.history_list = HistoryListCache::default();
        self.chrome.project_name = file
            .as_deref()
            .map_or_else(|| PLACEHOLDER_PROJECT_NAME.to_owned(), project_name);
        self.sync_mixer(cx);
        self.sync_full_mixer_selection(cx);
        self.send_all_params(cx);
        self.resend_params();
        self.files.file = file;
        self.files.restored = false;
        self.files.autosaved = None;
        self.reset_saved_state(cx);
        // Die Engine bestätigt das Tempo erst später, gespeichert ist das verlangte.
        self.files.saved = self.document_at(bpm, cx);
        cx.notify();
    }

    /// Die MIDI Zuweisungen zum gerade geöffneten Projekt.
    fn load_midi(&mut self, (map, problem): Controllers, cx: &mut Context<Self>) {
        self.files.midi_own = problem.is_none() && !map.is_empty();
        self.set_midi_map(map, cx);
        self.files.midi_saved = self.midi_map(cx);
        self.files.checked = None;
        self.refresh_unsaved(cx);
        if let Some(problem) = problem {
            self.say(problem, cx);
        }
    }

    /// Die Zuweisungen, die mit dem Projekt nach `file` zu schreiben sind, `None` wenn ihre
    /// Datei schon stimmt, und ob die Datei dort die eigene ist. Eine unlesbare Datei bleibt so
    /// liegen, bis es etwas Neues gibt.
    fn midi_to_save(&self, file: &Path, cx: &App) -> Option<(MidiMap, bool)> {
        let map = self.midi_map(cx);
        let elsewhere = self.files.file.as_deref() != Some(file);
        (elsewhere || map != self.files.midi_saved)
            .then_some((map, !elsewhere && self.files.midi_own))
    }

    /// Schließt alle Fenster, die zum alten Projekt gehören.
    fn close_project_windows(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.focus.clone();
        for key in self.effects.keys().to_vec() {
            self.effects.close(key, &focus, window, cx);
        }
        for track in self.track_settings.tracks().to_vec() {
            self.track_settings.close(track, &focus, window, cx);
        }
        self.close_chains(window, cx);
        self.bpm_request = None;
        self.stretch_request = None;
        let asked = self.bpm_dialog.take().is_some();
        if self.stretch_dialog.take().is_some() || asked {
            self.restore_focus(window, cx);
        }
    }

    /// Was zu speichern ist, für die Datei `file`.
    fn save_request(&self, file: PathBuf, cx: &App) -> SaveRequest {
        let mut document = self.current_document(cx);
        document.project.name = project_name(&file);
        SaveRequest {
            file,
            previous: self.files.file.clone(),
            document,
            files: self.song_page.read(cx).known_files(),
        }
    }

    /// Übernimmt ein gelungenes Speichern nach `file`.
    fn finish_save(&mut self, saved: Saved, file: PathBuf, cx: &mut Context<Self>) {
        let other_folder = self.files.file.as_deref().and_then(Path::parent) != file.parent();
        let name = project_name(&file);
        self.song_page.update(cx, |page, cx| {
            page.set_project_name(&name);
            if other_folder {
                page.forget_stretched_files();
            }
            page.relocate_files(&saved.moved, cx);
        });
        self.chrome.project_name = name.clone();
        self.files.saved = saved.document;
        self.files.restored = false;
        self.files.autosaved = None;
        self.files.history_base = self.state.history().revision();
        self.files.file = Some(file.clone());
        self.files.release = saved.release.map(|r| (r, None));
        self.files.checked = None;
        self.refresh_unsaved(cx);
        self.remember_recent(&file);
        self.say(format!("Projekt {name} gespeichert"), cx);
    }

    /// Setzt `file` an den Anfang der zuletzt geöffneten Projekte.
    fn remember_recent(&mut self, file: &Path) {
        let recent = with_recent(&self.prefs.recent_projects(), file);
        self.prefs.set_recent_projects(&recent);
        self.chrome.recent = recent;
    }
}

/// Der Ablauf zu einem Befehl.
async fn run(this: &WeakEntity<Shell>, command: FileCommand, cx: &mut AsyncWindowContext) {
    match command {
        FileCommand::Save => {
            save(this, false, cx).await;
        }
        FileCommand::SaveAs => {
            save(this, true, cx).await;
        }
        FileCommand::New => replace_with(this, &command, loaded(empty_project()), cx).await,
        FileCommand::Demo => replace_with(this, &command, loaded(demo_project()), cx).await,
        FileCommand::Open(path) => open(this, path, cx).await,
        FileCommand::Close => {
            if stop_export(this, cx).await && confirm_leave(this, cx).await {
                this.update_in(cx, |shell, window, cx| {
                    // Während der Frage kann eine Aufnahme begonnen haben.
                    match shell.blocked(&FileCommand::Close, cx) {
                        Some(reason) => shell.say(reason, cx),
                        None => {
                            shell.files.store.closed();
                            window.remove_window();
                        }
                    }
                })
                .ok();
            }
        }
        FileCommand::Recover => recover(this, cx).await,
    }
}

/// Fragt, ob ein laufender Export enden soll, und wartet, bis er seine halben Dateien weggeräumt
/// hat. `false`, wenn er weiterlaufen soll.
async fn stop_export(this: &WeakEntity<Shell>, cx: &mut AsyncWindowContext) -> bool {
    let running = |cx: &mut AsyncWindowContext| {
        this.read_with(cx, |shell, _| shell.is_rendering_export())
            .unwrap_or(false)
    };
    if !running(cx) {
        return true;
    }
    let answer = cx.prompt(
        PromptLevel::Warning,
        "Der Export läuft noch",
        Some("Beim Schließen wird er abgebrochen, es bleibt keine Datei zurück."),
        &[
            PromptButton::ok("Abbrechen und schließen"),
            PromptButton::cancel("Weiter exportieren"),
        ],
    );
    if !matches!(answer.await, Ok(0)) {
        return false;
    }
    this.update(cx, |shell, _| shell.abort_export()).ok();
    while running(cx) {
        cx.background_executor().timer(EXPORT_POLL).await;
    }
    true
}

/// Meldet einen Fehler in einem Fenster und wartet, bis es zu ist.
async fn alert(cx: &mut AsyncWindowContext, level: PromptLevel, message: &str, detail: &str) {
    cx.prompt(level, message, Some(detail), &[PromptButton::ok("OK")])
        .await
        .ok();
}

/// Fragt bei ungespeicherten Änderungen: speichern, verwerfen oder abbrechen. Gibt den Stand
/// zurück, der weg darf, `None` wenn er bleiben soll.
async fn confirm_discard(
    this: &WeakEntity<Shell>,
    cx: &mut AsyncWindowContext,
) -> Option<ProjectDocument> {
    loop {
        let (unsaved, name, now) = this
            .update(cx, |shell, cx| {
                (
                    shell.is_unsaved(cx),
                    shell.chrome.project_name.clone(),
                    shell.current_document(cx),
                )
            })
            .ok()?;
        if !unsaved {
            return Some(now);
        }
        let answer = cx
            .prompt(
                PromptLevel::Warning,
                &format!("Änderungen an „{name}“ speichern?"),
                Some("Ohne Speichern gehen sie verloren."),
                &[
                    PromptButton::ok("Speichern"),
                    PromptButton::new("Verwerfen"),
                    PromptButton::cancel("Abbrechen"),
                ],
            )
            .await;
        match answer {
            // Was sich während des Schreibens geändert hat, fragt die nächste Runde ab.
            Ok(0) => {
                if !save(this, false, cx).await {
                    return None;
                }
            }
            Ok(1) => return this.update(cx, |shell, cx| shell.current_document(cx)).ok(),
            _ => return None,
        }
    }
}

/// Fragt und entfernt die alten Dateien eines Verschiebens, bis sich seit der Antwort nichts
/// mehr geändert hat. Bei `true` darf der Aufrufer ohne weiteres `await` ersetzen oder
/// schließen.
async fn confirm_leave(this: &WeakEntity<Shell>, cx: &mut AsyncWindowContext) -> bool {
    loop {
        let Some(agreed) = confirm_discard(this, cx).await else {
            return false;
        };
        flush_release(this, cx).await;
        match this.update(cx, |shell, cx| shell.current_document(cx) == agreed) {
            Ok(true) => return true,
            Ok(false) => {}
            Err(_) => return false,
        }
    }
}

/// Entfernt die alten Dateien eines Verschiebens sofort.
async fn flush_release(this: &WeakEntity<Shell>, cx: &mut AsyncWindowContext) {
    let Ok(Some((store, release))) = this.update(cx, |shell, _| {
        let release = shell.files.release.take();
        release.map(|(release, _)| (shell.files.store.clone(), release))
    }) else {
        return;
    };
    cx.background_spawn(async move { store.release(&release) })
        .await;
}

/// Neues Projekt oder Demo.
async fn replace_with(
    this: &WeakEntity<Shell>,
    command: &FileCommand,
    project: Project,
    cx: &mut AsyncWindowContext,
) {
    if !confirm_leave(this, cx).await {
        return;
    }
    let document = ProjectDocument {
        project,
        assets: Vec::new(),
        inserts: Vec::new(),
        beat: Vec::new(),
        plugins: Vec::new(),
        master_volume_db: 0.0,
    };
    this.update_in(cx, |shell, window, cx| {
        // Während der Frage kann eine Aufnahme oder ein Import begonnen haben.
        if let Some(reason) = shell.blocked(command, cx) {
            shell.say(reason, cx);
            return;
        }
        // Ohne `await` dazwischen: zwischen neuem Ordner und neuem Projekt beginnt nichts.
        shell.files.store.start_new();
        shell.apply_document(&document, Vec::new(), None, window, cx);
    })
    .ok();
}

/// Öffnet ein Projekt: erst lesen, dann erst fragen, ob der alte Stand weg darf.
async fn open(this: &WeakEntity<Shell>, path: Option<PathBuf>, cx: &mut AsyncWindowContext) {
    let chosen = match path {
        Some(path) => path,
        None => {
            let Ok(paths) = cx.update(|_, cx| {
                cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Öffnen".into()),
                })
            }) else {
                return;
            };
            match paths.await {
                Ok(Ok(Some(paths))) => match paths.into_iter().next() {
                    Some(path) => path,
                    None => return,
                },
                Ok(Err(e)) => {
                    let detail = e.to_string();
                    alert(cx, PromptLevel::Critical, "Keine Dateiauswahl", &detail).await;
                    return;
                }
                _ => return,
            }
        }
    };
    let Ok((store, probe)) = this.update(cx, |shell, cx| {
        (
            shell.files.store.clone(),
            shell.song_page.read(cx).audio_probe(),
        )
    }) else {
        return;
    };
    let reading = cx.background_spawn(async move {
        let opened = store.load(&chosen)?;
        let paths: Vec<PathBuf> = opened
            .document
            .assets
            .iter()
            .map(|a| a.path.clone())
            .collect();
        let probed = probe_files(probe.as_ref(), &paths);
        let controllers = store.load_controllers(&opened.file);
        Ok::<_, String>((opened, probed, controllers))
    });
    let (opened, probed, controllers) = match reading.await {
        Ok(read) => read,
        Err(e) => {
            alert(cx, PromptLevel::Critical, "Öffnen fehlgeschlagen", &e).await;
            return;
        }
    };
    if !confirm_leave(this, cx).await {
        return;
    }
    let Opened {
        file,
        document,
        repairs,
        missing,
    } = opened;
    let applied = this.update_in(cx, |shell, window, cx| {
        // Während des Dialogs kann eine Aufnahme oder ein Import begonnen haben.
        if let Some(reason) = shell.blocked(&FileCommand::Open(None), cx) {
            shell.say(reason, cx);
            return false;
        }
        shell.files.store.adopt(&file);
        shell.apply_document(&document, probed, Some(file.clone()), window, cx);
        shell.load_midi(controllers, cx);
        shell.remember_recent(&file);
        true
    });
    if !matches!(applied, Ok(true)) {
        return;
    }
    report(&missing, &repairs, cx).await;
}

/// Meldet, was beim Lesen fehlte oder repariert wurde.
async fn report(missing: &[PathBuf], repairs: &[String], cx: &mut AsyncWindowContext) {
    if !missing.is_empty() {
        let lines: Vec<String> = missing.iter().map(|p| p.display().to_string()).collect();
        let detail = format!(
            "Die Clips bleiben im Projekt, sind aber stumm:\n{}",
            listing(&lines)
        );
        alert(cx, PromptLevel::Warning, "Audiodateien fehlen", &detail).await;
    }
    if !repairs.is_empty() {
        let detail = listing(repairs);
        let message = "Beim Öffnen wurde die Datei repariert";
        alert(cx, PromptLevel::Warning, message, &detail).await;
    }
}

/// Bietet nach einem Absturz die Sicherung an und macht sie zum laufenden Projekt.
async fn recover(this: &WeakEntity<Shell>, cx: &mut AsyncWindowContext) {
    let Ok((store, probe)) = this.update(cx, |shell, cx| {
        (
            shell.files.store.clone(),
            shell.song_page.read(cx).audio_probe(),
        )
    }) else {
        return;
    };
    let looking = store.clone();
    let found = cx.background_spawn(async move { looking.recovery() }).await;
    let Some(recovery) = found else {
        return;
    };
    let answer = cx
        .prompt(
            PromptLevel::Warning,
            "Nach einem Absturz: ungespeicherten Stand wiederherstellen?",
            Some(&recovery.label),
            &[
                PromptButton::ok("Wiederherstellen"),
                PromptButton::new("Verwerfen"),
            ],
        )
        .await;
    match answer {
        Ok(0) => {}
        Ok(1) => {
            cx.background_spawn(async move { store.dismiss(&recovery) })
                .await;
            return;
        }
        // Ohne Antwort fragt der nächste Start wieder.
        _ => return,
    }
    let reading = {
        let store = store.clone();
        let recovery = recovery.clone();
        cx.background_spawn(async move {
            let opened = store.restore(&recovery)?;
            let paths: Vec<PathBuf> = opened
                .document
                .assets
                .iter()
                .map(|a| a.path.clone())
                .collect();
            let probed = probe_files(probe.as_ref(), &paths);
            // Die Sicherung enthält sie nicht, es gelten die zuletzt gespeicherten.
            let controllers = recovery
                .file
                .as_deref()
                .map_or_else(Controllers::default, |file| store.load_controllers(file));
            Ok::<_, String>((opened, probed, controllers))
        })
    };
    let (opened, probed, controllers) = match reading.await {
        Ok(read) => read,
        Err(e) => {
            let message = "Wiederherstellen fehlgeschlagen";
            alert(cx, PromptLevel::Critical, message, &e).await;
            return;
        }
    };
    if !confirm_leave(this, cx).await {
        return;
    }
    let Opened {
        document,
        repairs,
        missing,
        ..
    } = opened;
    let applied = this.update_in(cx, |shell, window, cx| {
        if let Some(reason) = shell.blocked(&FileCommand::Recover, cx) {
            shell.say(reason, cx);
            return false;
        }
        store.resume(&recovery);
        let file = recovery.file.clone();
        shell.apply_document(&document, probed, file.clone(), window, cx);
        shell.load_midi(controllers, cx);
        if let Some(file) = &file {
            shell.remember_recent(file);
        }
        shell.files.restored = true;
        shell.files.checked = None;
        shell.refresh_unsaved(cx);
        true
    });
    if matches!(applied, Ok(true)) {
        report(&missing, &repairs, cx).await;
    }
}

/// Speichert, mit Dialog bei `save_as` oder wenn es noch keine Datei gibt. `true`, wenn der
/// Stand jetzt auf der Platte ist.
async fn save(this: &WeakEntity<Shell>, save_as: bool, cx: &mut AsyncWindowContext) -> bool {
    let Ok((store, current, name)) = this.update(cx, |shell, _| {
        (
            shell.files.store.clone(),
            shell.files.file.clone(),
            shell.chrome.project_name.clone(),
        )
    }) else {
        return false;
    };
    let file = match current.clone() {
        Some(file) if !save_as => file,
        current => {
            let blocked = this.update(cx, |shell, cx| {
                let reason = shell.blocked(&FileCommand::SaveAs, cx);
                if let Some(reason) = reason {
                    shell.say(reason, cx);
                }
                reason.is_some()
            });
            if !matches!(blocked, Ok(false)) {
                return false;
            }
            // Der Projekt Ordner liegt neben dem bisherigen, nicht darin.
            let folder = current
                .as_deref()
                .and_then(Path::parent)
                .and_then(Path::parent)
                .map_or_else(|| store.folder(), Path::to_path_buf);
            let Ok(chosen) = cx.update(|_, cx| cx.prompt_for_new_path(&folder, Some(&name))) else {
                return false;
            };
            let chosen = match chosen.await {
                Ok(Ok(Some(chosen))) => chosen,
                Ok(Err(e)) => {
                    let detail = e.to_string();
                    alert(cx, PromptLevel::Critical, "Keine Dateiauswahl", &detail).await;
                    return false;
                }
                _ => return false,
            };
            let checking = store.clone();
            let target = cx
                .background_spawn(async move { checking.target(&chosen, current.as_deref()) })
                .await;
            let target = match target {
                Ok(target) => target,
                Err(e) => {
                    alert(cx, PromptLevel::Critical, "Speichern geht dort nicht", &e).await;
                    return false;
                }
            };
            if let Some(question) = &target.question {
                let answer = cx
                    .prompt(
                        PromptLevel::Warning,
                        question,
                        Some(&target.file.display().to_string()),
                        &[
                            PromptButton::new("Überschreiben"),
                            PromptButton::cancel("Abbrechen"),
                        ],
                    )
                    .await;
                if !matches!(answer, Ok(0)) {
                    return false;
                }
            }
            target.file
        }
    };
    // Ein älteres Verschieben erst abschließen.
    flush_release(this, cx).await;
    // Was in den Fenstern der Plugins verstellt wurde, kennt die Shell erst danach.
    let Ok(refresh) = this.update(cx, |shell, _| shell.plugin_instances.refresher()) else {
        return false;
    };
    cx.background_spawn(async move { refresh() }).await;
    let request = this.update(cx, |shell, cx| {
        // Während Dialog und Rückfrage kann eine Aufnahme oder ein Import begonnen haben. Nur
        // das Speichern in die eigene Datei bewegt nichts.
        if shell.files.file.as_deref() != Some(file.as_path())
            && let Some(reason) = shell.blocked(&FileCommand::SaveAs, cx)
        {
            shell.say(reason, cx);
            return None;
        }
        shell.files.saving = true;
        let midi = shell.midi_to_save(&file, cx);
        Some((shell.save_request(file.clone(), cx), midi))
    });
    let Ok(Some((request, midi))) = request else {
        return false;
    };
    let writing = store.clone();
    let result = cx
        .background_spawn(async move {
            let saved = writing.save(&request)?;
            // Erst danach: den neuen Ordner gibt es sonst noch nicht.
            let midi = midi.map(|(map, own)| {
                let result = writing.save_controllers(&request.file, &map, own);
                (result, map, own)
            });
            Ok::<_, String>((saved, midi))
        })
        .await;
    let done = this.update(cx, |shell, cx| {
        shell.files.saving = false;
        match result {
            Ok((saved, midi)) => {
                let note = match midi {
                    Some((Ok(note), map, _)) => {
                        shell.files.midi_own = !map.is_empty();
                        shell.files.midi_saved = map;
                        note
                    }
                    Some((Err(e), _, own)) => {
                        shell.files.midi_own = own;
                        shell.files.midi_saved = MidiMap::default();
                        Some(format!("MIDI Zuweisungen nicht gespeichert: {e}"))
                    }
                    None => None,
                };
                shell.finish_save(saved, file, cx);
                if let Some(note) = note {
                    shell.say(note, cx);
                }
                Ok(())
            }
            Err(e) => Err(e),
        }
    });
    match done {
        Ok(Ok(())) => true,
        Ok(Err(e)) => {
            alert(cx, PromptLevel::Critical, "Speichern fehlgeschlagen", &e).await;
            false
        }
        Err(_) => false,
    }
}

#[cfg(test)]
pub(super) mod tests;
