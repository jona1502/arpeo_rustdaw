//! Fensterrahmen mit Leiste, Seitenleiste, Hauptbereich und Statusleiste.

use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::prelude::FluentBuilder;
use gpui::{
    App, AppContext, Context, Entity, ExternalPaths, FocusHandle, Focusable, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Render, ScrollHandle, SharedString, StatefulInteractiveElement,
    Styled, Subscription, Task, Window, actions, deferred, div, px,
};

use crate::audio_settings::{AudioDevices, AudioHost};
use crate::bottom_panel::{BottomTab, ensure_tab, show_tab};
use crate::bpm_ask::{BpmAnswer, Decision, answer_to_store, decide};
use crate::bpm_dialog::{BpmDialog, BpmDialogEvent};
use crate::browser::{Browser, PickEffect, StatusMessage};
use crate::capture::{CaptureRing, LiveEvent, Now, extract, plan_clip, status_text};
use crate::chrome::dropdown::HistoryLabels;
use crate::chrome::popup::TransportPopup;
use crate::chrome::state::{PLACEHOLDER_PROJECT_NAME, status_visible};
use crate::chrome::titlebar::{self, TitleBarProps};
use crate::chrome::transport_bar::{self, TransportBarProps};
use crate::chrome::{AudioInfo, ChromeState, frame};
use crate::commands::{
    AUDIO_SETTINGS, CommandId, EDIT_ALIGN_TO_BEAT, EDIT_CAPTURE_MIDI, EDIT_COPY, EDIT_CUT,
    EDIT_MODE_GRID, EDIT_MODE_SHUFFLE, EDIT_MODE_SLIP, EDIT_MODE_SPOT, EDIT_PASTE,
    EDIT_QUANTIZE_AUDIO, EDIT_REDO, EDIT_SNAP_TO_SCALE, EDIT_SPLIT_TRANSIENTS, EDIT_SPOT_CLIP,
    EDIT_TOGGLE_SCALE_LOCK, EDIT_UNDO, FILE_EXPORT, FILE_EXPORT_MIDI, FILE_IMPORT_MIDI,
    FILE_LOAD_DEMO, FILE_NEW_PROJECT, FILE_OPEN, FILE_SAVE, FILE_SAVE_AS, HELP_SHORTCUTS,
    MARKER_ADD, MARKER_NEXT, MARKER_PREV, MIXER_RESET_CLIPS, RECORD_MASTER_TOGGLE, SETTINGS_OPEN,
    TOOLS_DETECT_TEMPO, TOOLS_SAVE_AUDIO_LOG, TRACK_ADD_AUDIO, TRACK_ADD_MIDI, TRACK_ADD_SEND,
    TRACK_COLLAPSE_ALL, TRACK_DELETE, TRACK_DUPLICATE, TRACK_EXPAND_ALL, TRACK_RENAME,
    TRACK_SETTINGS, TRANSPORT_PAUSE, TRANSPORT_PLAY, TRANSPORT_STOP, TRANSPORT_TOGGLE_LOOP,
    TRANSPORT_TOGGLE_PLAY, TRANSPORT_TOGGLE_PUNCH, VIEW_CHORDS, VIEW_FIT_ALL, VIEW_FIT_SELECTION,
    VIEW_HISTORY, VIEW_METERING, VIEW_MIXER, VIEW_MIXER_FULL, VIEW_PAGE_BEAT, VIEW_PAGE_SONG,
    VIEW_PIANO_ROLL, VIEW_TOGGLE_BOTTOM_DOCK, VIEW_TOGGLE_CHORD_TRACK, VIEW_TOGGLE_FOLLOW,
    VIEW_TOGGLE_GHOSTS, VIEW_TOGGLE_LEFT_DOCK, VIEW_TOGGLE_OVERVIEW, VIEW_TOGGLE_PAGE,
    VIEW_TOGGLE_RIGHT_DOCK, VIEW_TOGGLE_TEMPO_TRACK, VIEW_TOGGLE_THEME, VIEW_TOGGLE_TRANSIENTS,
    default_registry,
};
use crate::design::{COMPACT_BELOW, FONT_LABEL, TITLEBAR_H, TRANSPORT_H};
use crate::focus_guard::{FocusIn, Restore, orphaned, restore_target};
use crate::midi_learn::{ControlMove, ControlTarget, Gesture, Gestures, MidiControl};
use crate::mixer::strip::{SetPanEdit, SetVolumeEdit};
use crate::song::freeze::{SlotValues, TrackFreezer};
use crate::song::retime::{Retime, Retimed};
use crate::song::stretch::{ClipStretcher, StretchAlgo, prefill_bpm};
use crate::song::warp::{WarpItem, WarpPlan, plan_drop, warp_message, without_stretched};
use crate::stretch_dialog::{StretchDialog, StretchDialogEvent};
use crate::timeline::editmode::EditMode;

/// Was die Piano Roll von der Song Seite braucht: Revision, gewählter Clip und Raster.
type PianoKey = (u64, Option<(TrackId, ClipId)>, Snap);

/// Höhe der Reiterleiste im unteren Dock.
const BOTTOM_TAB_H: f32 = 28.0;

/// Meldung, wenn "Tempo erkennen" keinen Audio Clip mit Datei findet.
const NO_TEMPO_SOURCE: &str = "Kein Audio Clip mit Datei gewählt";
use crate::chords::{ChordAnalyzer, ChordFlow, ChordPanel, NoAnalyzer};
use crate::chords_view::{ChordsEvent, ChordsView};
use crate::dnd::{DragPayload, DropZone, accepts, drop_message, is_song_file};
use crate::dock::{self, DockDrag, DockLayout, DockSide};
use crate::fx_params::FxKind;
use crate::history::{
    Commands, Edit, History, HistoryJump, HistoryListCache, HistoryNav, SetTempoEdit,
    ToggleStepEdit,
};
use crate::history_panel::{history_panel, reveal_current};
use crate::link::{EngineLink, Landing};
use crate::live_route::{LiveRouter, target_of};
use crate::master_loudness::{LoudnessPoll, MasterLoudness};
use crate::meter::MeterState;
use crate::metering_view::MeteringView;
use crate::mixer::InsertChoice;
use crate::mixer::full::inspector_state::FxSnapshot;
use crate::mixer::full::view::{FullMixerEvent, FullMixerView};
use crate::mixer::view::{MixerEvent, MixerView};
use crate::mixer::wiring::MixerEdit;
use crate::pages::Page;
use crate::pages::beat::BeatPage;
use crate::pages::song::TakeFiles;
use crate::pages::song::{ClipPlace, SongEvent, SongPage};
use crate::palette::{OpenCommandPalette, Palette, PaletteEvent};
use crate::piano_roll::NotesEdit;
use crate::piano_roll::ghosts;
use crate::piano_roll::view::{PianoRollEvent, PianoRollView};
use crate::piano_roll::wiring::{clip_meter, selected_clip};
use crate::plugin_instances::{NoInstances, PluginInstances};
use crate::plugin_settings::{NoPlugins, PluginPort};
use crate::popup::effect::EffectLayer;
use crate::popup::effect_cables::{PluginList, Wiring, cable_edit};
use crate::popup::effect_logic::{self, EffectInfo, InsertOwner, Key};
use crate::popup::track_settings::TrackSettingsLayer;
use crate::popup::track_settings_logic::{TrackSettingsInfo, info as settings_info};
use crate::prefs::{MemoryPreferences, Preferences};
use crate::settings::{Change, Settings};
use crate::settings_view::{SettingsEvent, SettingsWindow};
use crate::shortcuts_view::{ShortcutsEvent, ShortcutsOverlay};
use crate::song::align::{TempoAlignEdit, align_status, differing_tempi};
use crate::song::chord_import::ImportGrid;
use crate::song::clip_load::{ClipLoadFeed, ClipLoadPort, PlayWait, play_ready};
use crate::song::import::{Anchor, AudioProbe, DropTarget, armed_audio_tracks};
use crate::song::inserts::{self, InsertEdit, SetSlotEdit};
use crate::song::midi_files::ImportMidiEdit;
use crate::song::page_logic::recording_not_played_status;
use crate::song::plugin_choice;
use crate::song::publish::{PlayPoint, SongFeed, SongKey, SongSink, SongSnapshot};
use crate::song::record_place::TakeTiming;
use crate::song::track_manage_view::RenameTrack;
use crate::song::track_ops::TrackManageEdit;
use crate::step_grid::{GridEvent, StepGrid, ToggleStepsEdit, TrackRow};
use crate::system_load::{LoadPoll, SystemLoad};
use crate::tempo_detect::{
    ClipBeats, Detected, NoDetector, TempoDetector, beats_for_clips, detect_with_beats,
    detected_message, file_names, missing_message,
};
use crate::theme::{Theme, ThemeMode};
use crate::timeline::autorec::Recorder;
use crate::timeline::edit::resize_edit;
use crate::timeline::group::GroupClipEdit;
use crate::timeline::loading::LOAD_FRAME;
use crate::timeline::plugin_params::PluginParams;
use crate::timeline::tempolane::TempoEdit;
use crate::timeline::viewport::Snap;
use crate::transients::TransientDetector;
use crate::transport::{BPM_MAX, BPM_MIN, TogglePlay, TransportState};
use crate::tune_melody::Leads;
use rustdaw_model::{AutoTarget, ClipId, TrackId};
use rustdaw_model::{Project, Slot, Tick, TrackKind};
use rustdaw_protocol::{Command, Event};

actions!(
    rustdaw,
    [
        /// Nimmt die letzte Änderung zurück (Strg+Z).
        Undo,
        /// Wiederholt die zuletzt zurückgenommene Änderung (Strg+Umschalt+Z, Strg+Y).
        Redo,
        /// Schaltet zwischen hellem und dunklem Theme um (Strg+Umschalt+T).
        ToggleTheme
    ]
);

actions!(
    shell,
    [
        /// Blendet die linke Seitenleiste ein oder aus.
        ToggleLeftDock,
        /// Blendet den unteren Bereich ein oder aus.
        ToggleBottomDock,
        /// Wechselt zwischen Song und Beat Seite (Strg+Tab).
        TogglePage,
        /// Zeigt die Übersicht der Tastenkürzel oder schließt sie (F1).
        ShowShortcuts,
        /// Öffnet das Einstellungsfenster oder schließt es (Strg+,).
        OpenSettings,
        /// Schaltet die Ghost Notes der Piano Roll ein oder aus (Strg+Umschalt+G).
        ToggleGhostNotes,
        /// Erfasst die zuletzt gespielte Phrase als MIDI Clip (Strg+Umschalt+M).
        CaptureMidi,
        /// Zeigt den Mixer im unteren Bereich oder blendet ihn aus (F9).
        ShowMixer,
        /// Zeigt den Mixer im Vollbild statt des Hauptbereichs oder schließt ihn (Tab).
        ToggleMixerFull,
        /// Zeigt die Piano Roll im unteren Bereich oder blendet sie aus (F7).
        ShowPianoRoll,
        /// Öffnet ein Projekt (Strg+O).
        OpenProject,
        /// Speichert das Projekt (Strg+S).
        SaveProject,
        /// Speichert das Projekt unter einem neuen Namen (Strg+Umschalt+S).
        SaveProjectAs,
    ]
);

/// Zustand hinter der Shell ohne gpui: die Verbindung zur Engine, Transport und Pegel.
///
/// Hier laufen Befehle hinaus und Ereignisse herein. Die Ansicht liest nur die öffentlichen
/// Zustände und ruft die Methoden auf, dadurch ist alles ohne Fenster testbar.
pub struct ShellState {
    link: Box<dyn EngineLink>,
    /// Transport, wie ihn die Engine zuletzt bestätigt hat.
    pub transport: TransportState,
    /// Master Pegel mit Peak Hold.
    pub meter: MeterState,
    /// Gelesene Ereignisse, die die Shell noch an andere Ansichten weitergeben muss.
    events: Vec<Event>,
    /// Was der Nutzer geändert hat und sich rückgängig machen lässt.
    history: History,
    /// Bewegungen von Controllern, die noch laufen (ADR 0071).
    pub(crate) gestures: Gestures,
    /// Zuletzt an die Engine gegebener Schleifenbereich, `None` vor dem ersten Abgleich.
    loop_range: Option<Option<(Tick, Tick)>>,
    /// Ein Play, das auf ladende Audio Quellen wartet (siehe [`PlayWait`]).
    play_wait: PlayWait,
    /// Die Wiedergabe ist mit Pause angehalten, der Kopf steht und der Start bleibt gemerkt.
    paused: bool,
    /// Letzte Position, die die Engine gemeldet hat oder zu der die Oberfläche sprang.
    position: Tick,
    /// Position, an der die laufende Wiedergabe aus dem Stillstand begann.
    play_start: Option<Tick>,
    /// Ob Stop den Kopf an `play_start` zurückholt. Ein Schalter für eine spätere Einstellung.
    return_to_start: bool,
    /// Zurückgesetzter Kopf, den die Shell noch in die Zeitleiste übernehmen muss.
    returned: Option<Tick>,
    /// Ob das nächste Play den Vorzähler des Plans zählt (siehe [`EngineLink::set_count_in`]).
    counts_in: bool,
}

impl ShellState {
    /// Zustand mit Stille und gestopptem Transport über der gegebenen Verbindung.
    pub fn new(link: Box<dyn EngineLink>) -> Self {
        Self {
            link,
            transport: TransportState::default(),
            meter: MeterState::new(),
            events: Vec::new(),
            history: History::new(),
            gestures: Gestures::default(),
            loop_range: None,
            play_wait: PlayWait::default(),
            paused: false,
            position: Tick::ZERO,
            play_start: None,
            return_to_start: true,
            returned: None,
            counts_in: false,
        }
    }

    /// Ob ab jetzt jedes Play erst den Vorzähler zählt, auch ein schon wartendes.
    pub fn set_counts_in(&mut self, on: bool) {
        self.counts_in = on;
    }

    /// Siehe [`EngineLink::count_in_beat`].
    pub fn count_in_beat(&self) -> Option<u32> {
        self.link.count_in_beat()
    }

    /// Schaltet um, ob Stop den Kopf dorthin zurückholt, wo die Wiedergabe begann.
    pub fn set_return_to_start(&mut self, on: bool) {
        self.return_to_start = on;
    }

    /// Der Kopf, auf den Stop zurückgesprungen ist, einmalig. Die Shell setzt damit die Zeitleiste.
    pub fn take_returned_playhead(&mut self) -> Option<Tick> {
        self.returned.take()
    }

    /// Ob ein Play auf ladende Audio Quellen wartet (Anzeige "Lädt…").
    pub fn play_waiting(&self) -> bool {
        self.play_wait.waiting()
    }

    /// Play des Nutzers: schickt Play sofort, wenn `ready` (siehe
    /// [`crate::song::clip_load::play_ready`]), sonst wartet es ab `now`. Ein zweites Play
    /// während des Wartens bricht es ab.
    pub fn request_play(&mut self, now: Instant, ready: bool) {
        if self.play_wait.cancel() {
            return;
        }
        // Läuft die Wiedergabe schon, gibt es nichts zu warten, Play geht wie bisher hinaus.
        if self.transport.playing || self.play_wait.request(now, ready) {
            self.play();
        }
    }

    /// Leertaste: bricht ein wartendes Play ab, sonst Stop während der Wiedergabe, sonst wie
    /// [`ShellState::request_play`].
    pub fn request_toggle(&mut self, now: Instant, ready: bool) {
        if self.play_wait.waiting() || !self.transport.playing {
            self.request_play(now, ready);
        } else {
            self.stop();
        }
    }

    /// Wie [`ShellState::request_toggle`], beendet beim Stoppen aber vorher eine laufende
    /// Aufnahme (`take`), wie der Stop Knopf.
    pub fn request_toggle_with_take(&mut self, now: Instant, ready: bool, take: bool) {
        if self.play_wait.waiting() || !self.transport.playing {
            self.request_play(now, ready);
        } else {
            self.stop_with_take(take);
        }
    }

    /// Ein Takt für das wartende Play: schickt es, sobald `ready` oder die Wartezeit um ist.
    /// `true`, wenn sich die Anzeige ändert.
    pub fn poll_play_wait(&mut self, now: Instant, ready: bool) -> bool {
        if self.play_wait.poll(now, ready) {
            self.play();
            return true;
        }
        false
    }

    /// Springt mit der Engine an `tick` (Klick ins Lineal, Zum Anfang) und holt die Antwort
    /// sofort ab. Wird nicht aufgezeichnet.
    pub fn seek(&mut self, tick: Tick) {
        self.seek_to(tick);
        // Ein Sprung während der Wiedergabe ist ein neuer Start.
        if self.transport.playing {
            self.play_start = Some(tick);
        }
    }

    fn seek_to(&mut self, tick: Tick) {
        self.send(Command::Seek { tick: tick.0 });
        self.position = tick;
    }

    /// Schaltet die Schleife der Engine an oder aus und holt die Antwort sofort ab.
    pub fn set_engine_loop(&mut self, on: bool) {
        self.send(Command::SetLoop { on });
    }

    /// Gibt den Schleifenbereich der Zeitleiste an die Engine, nur wenn er sich geändert hat.
    pub fn sync_loop_range(&mut self, range: Option<(Tick, Tick)>) {
        if self.loop_range != Some(range) {
            self.loop_range = Some(range);
            self.link.set_loop_range(range);
        }
    }

    /// Gibt einen Reglerwert eines Insert Effekts an die Engine (siehe
    /// [`EngineLink::set_insert_param`]). Wird nicht aufgezeichnet, die Werte sind Zustand der
    /// Sitzung ([`crate::fx_values`]).
    pub fn set_insert_param(&mut self, key: Key, kind: FxKind, index: usize, value: f32) {
        match key.0 {
            InsertOwner::Track(track) => {
                self.link.set_insert_param(track, key.1, kind, index, value)
            }
            InsertOwner::Master => self.link.set_master_insert_param(key.1, kind, index, value),
        }
    }

    /// Gibt alle Standardwerte der Art `kind` an die Engine, nach dem Zurücksetzen eines Fensters.
    pub fn reset_insert_params(&mut self, key: Key, kind: FxKind) {
        for index in 0..kind.param_count() {
            if let Some(param) = kind.param(index) {
                self.set_insert_param(key, kind, index, param.default_value());
            }
        }
    }

    /// Die Historie der Änderungen des Nutzers, etwa für die Anzeige in der Statusleiste.
    pub fn history(&self) -> &History {
        &self.history
    }

    /// Setzt das Tempo eines anderen Projekts, ohne es aufzuzeichnen. Gibt das Tempo zurück, das
    /// an die Engine ging.
    pub fn load_tempo(&mut self, bpm: f32) -> f32 {
        let cmd = self.transport.set_bpm(bpm);
        self.send(cmd);
        let Command::SetTempo { bpm: sent } = cmd else {
            return bpm;
        };
        sent
    }

    /// Schickt Play oder Stop, je nach bestätigtem Zustand, und holt die Antwort sofort ab.
    pub fn toggle_play(&mut self) {
        let cmd = self.transport.toggle();
        self.send(cmd);
    }

    /// Schickt einen fertigen Befehl des Nutzers, etwa vom Step Grid, und holt die Antwort
    /// sofort ab. Ein [`Command::ToggleStep`] wird dabei als Edit aufgezeichnet.
    pub fn send_command(&mut self, cmd: Command) {
        if let Command::ToggleStep { track, step } = cmd {
            self.push(ToggleStepEdit { track, step });
        }
        self.send(cmd);
    }

    /// Schickt die Befehle einer Gruppe an die Engine und zeichnet sie als einen Schritt auf.
    pub fn send_group(&mut self, cmds: &[Command], label: String) {
        self.record_group(cmds, label);
        self.send_all(cmds);
    }

    /// Zeichnet eine Gruppe als einen Schritt auf, deren Befehle schon gesendet sind (etwa
    /// während eines Zeichenzugs).
    pub fn record_group(&mut self, cmds: &[Command], label: String) {
        match cmds {
            [] => {}
            // Ein einzelner Step bleibt der bekannte Edit mit seinem eigenen Label.
            [Command::ToggleStep { track, step }] => self.push(ToggleStepEdit {
                track: *track,
                step: *step,
            }),
            _ => self.push(ToggleStepsEdit::from_commands(cmds, label)),
        }
    }

    /// Nimmt die letzte Änderung zurück. Die Befehle gehen an die Engine und kommen zurück,
    /// damit die Shell lokale Spiegel (Step Grid) mit denselben Befehlen nachziehen kann.
    /// Das Zurücknehmen selbst wird nicht aufgezeichnet. Leer, wenn es nichts zurückzunehmen gibt.
    pub fn undo(&mut self) -> Commands {
        self.finish_gestures();
        let cmds = self.history.undo().unwrap_or_default();
        self.send_all(&cmds);
        cmds
    }

    /// Wiederholt die zuletzt zurückgenommene Änderung, sonst wie [`ShellState::undo`].
    pub fn redo(&mut self) -> Commands {
        self.finish_gestures();
        let cmds = self.history.redo().unwrap_or_default();
        self.send_all(&cmds);
        cmds
    }

    /// Wie [`ShellState::undo`], nimmt aber auch Änderungen am Projekt zurück (M, S, Rec der
    /// Spurliste). Die Befehle für die Engine kommen wie bei `undo` zurück.
    pub fn undo_in(&mut self, project: &mut Project) -> Commands {
        self.finish_gestures();
        let cmds = self.history.undo_in(project).unwrap_or_default();
        self.send_all(&cmds);
        cmds
    }

    /// Wie [`ShellState::redo`], wendet aber auch Änderungen am Projekt erneut an.
    pub fn redo_in(&mut self, project: &mut Project) -> Commands {
        self.finish_gestures();
        let cmds = self.history.redo_in(project).unwrap_or_default();
        self.send_all(&cmds);
        cmds
    }

    /// Zeichnet eine Änderung auf, die die Ansicht schon am Projekt vorgenommen hat.
    ///
    /// Eine laufende Bewegung eines Controllers kommt davor in die Historie: sie geschah zuerst.
    pub fn record(&mut self, edit: impl Edit + 'static) {
        self.push(edit);
    }

    /// Der einzige Weg in die Historie.
    fn push(&mut self, edit: impl Edit + 'static) {
        self.finish_gestures();
        self.history.push(edit);
    }

    /// Schließt alle laufenden Bewegungen ab, vor allem, was die Historie liest oder ändert.
    pub(crate) fn finish_gestures(&mut self) {
        for gesture in self.gestures.take_all() {
            self.push_gesture(gesture);
        }
    }

    /// Schließt die Bewegungen ab, die ruhen.
    pub(crate) fn finish_idle_gestures(&mut self, now: Instant) {
        for gesture in self.gestures.take_idle(now) {
            self.push_gesture(gesture);
        }
    }

    fn push_gesture(&mut self, gesture: Gesture) {
        let Gesture {
            target,
            name,
            from,
            to,
            ..
        } = gesture;
        match target {
            ControlTarget::TrackVolume(track) => self.history.push(SetVolumeEdit {
                track,
                name,
                from,
                to,
            }),
            ControlTarget::TrackPan(track) => self.history.push(SetPanEdit {
                track,
                name,
                from,
                to,
            }),
            // Wie mit der Maus: kein Undo für Master und Effekte.
            ControlTarget::MasterVolume
            | ControlTarget::Effect { .. }
            | ControlTarget::Plugin { .. } => {}
        }
    }

    /// Leert die Historie für ein anderes Projekt.
    fn clear_history(&mut self) {
        self.gestures = Gestures::default();
        self.history.clear();
    }

    /// Übergibt die seit dem letzten Aufruf gelesenen Ereignisse, damit die Shell sie an
    /// weitere Ansichten (Step Grid) weiterreicht.
    pub fn take_events(&mut self) -> Vec<Event> {
        std::mem::take(&mut self.events)
    }

    /// Schickt Play und holt die Antwort sofort ab.
    pub fn play(&mut self) {
        // Nach einer Pause setzt Play fort und behält den Start.
        let resume = std::mem::take(&mut self.paused);
        // Läuft die Wiedergabe schon, bleibt der gemerkte Start.
        if !self.transport.playing && !resume {
            self.play_start = Some(self.position);
        }
        // Im selben Zug wie das Play: so gilt die Wahl genau für dieses.
        self.link.set_count_in(self.counts_in);
        let cmd = self.transport.play();
        self.send(cmd);
    }

    /// Schickt Stop und holt die Antwort sofort ab. Ein wartendes Play ist damit abgebrochen.
    /// Danach springt der Kopf dorthin zurück, wo die Wiedergabe begann.
    pub fn stop(&mut self) {
        self.play_wait.cancel();
        self.paused = false;
        let cmd = self.transport.stop();
        self.send(cmd);
        if let Some(start) = self.play_start.take()
            && self.return_to_start
        {
            self.seek_to(start);
            self.returned = Some(start);
        }
    }

    /// Hält die Wiedergabe an, ohne den Kopf zu bewegen und ohne den gemerkten Start zu ändern.
    /// Der Transport kennt nur Stop, die Engine lässt den Kopf dabei stehen (ADR 0019). Ein
    /// wartendes Play ist abgebrochen. Steht der Transport, geschieht sonst nichts.
    pub fn pause(&mut self) {
        self.play_wait.cancel();
        if !self.transport.playing {
            return;
        }
        self.paused = true;
        let cmd = self.transport.stop();
        self.send(cmd);
    }

    /// Wie [`ShellState::pause`], beendet vorher aber eine laufende Aufnahme (`take`).
    pub fn pause_with_take(&mut self, take: bool) {
        if take && self.transport.playing {
            self.record_stop();
        }
        self.pause();
    }

    /// Ob die Wiedergabe angehalten ist (Pause), nicht gestoppt.
    pub fn paused(&self) -> bool {
        self.paused && !self.transport.playing
    }

    /// Wie [`ShellState::stop`], beendet vorher aber eine laufende Aufnahme (`take`), damit die
    /// Datei fertig ist, bevor der Kopf zurückspringt.
    pub fn stop_with_take(&mut self, take: bool) {
        if take {
            self.record_stop();
        }
        self.stop();
    }

    /// Verschiebt das Tempo um `delta` BPM, sonst wie [`ShellState::set_bpm`].
    pub fn nudge_bpm(&mut self, delta: f32, audio: impl FnOnce(f32) -> Option<Retime>) {
        self.change_bpm(self.transport.nudge_bpm(delta), audio);
    }

    /// Setzt das Tempo auf `bpm` (etwa nach der Tempo Erkennung) und holt die Antwort sofort ab.
    ///
    /// Ändert sich das Tempo (am Rand der Spanne bleibt es gleich), wird das als Edit
    /// aufgezeichnet. Das `from` ist das zuletzt bestätigte Tempo. `audio` führt vorher das
    /// Projekt auf das neue Tempo nach (siehe [`SongPage::change_tempo`]).
    pub fn set_bpm(&mut self, bpm: f32, audio: impl FnOnce(f32) -> Option<Retime>) {
        self.change_bpm(self.transport.set_bpm(bpm), audio);
    }

    fn change_bpm(&mut self, cmd: Command, audio: impl FnOnce(f32) -> Option<Retime>) {
        let from = self.transport.bpm;
        if let Command::SetTempo { bpm: to } = cmd
            && to != from
        {
            let audio = audio(to);
            let edit = SetTempoEdit { from, to };
            self.push(Retimed { audio, edit });
        }
        self.send(cmd);
    }

    /// Zeichnet eine Änderung der Tempo Karte auf (schon am Projekt angewendet). Ändert sich das
    /// Tempo bei Tick 0, bekommt die Engine es als `SetTempo`, ohne zweiten Schritt in der
    /// Historie: die Transportleiste zeigt dann dasselbe wie die Karte. Die übrigen Punkte
    /// gehen mit dem nächsten Stand des Songs an die app.
    pub fn record_tempo(&mut self, edit: Retimed<TempoEdit>) {
        let start = edit.edit.after.tempo_at(Tick::ZERO) as f32;
        self.push(edit);
        self.follow_start_tempo(start);
    }

    /// Zeichnet einen MIDI Import auf (schon am Projekt angewendet), mit dem Tempo der Datei wie
    /// bei [`ShellState::record_tempo`].
    pub fn record_midi_import(&mut self, edit: ImportMidiEdit) {
        let after = edit.tempo.as_ref().map(|t| &t.after);
        let start = after.map(|map| map.tempo_at(Tick::ZERO) as f32);
        self.push(edit);
        if let Some(start) = start {
            self.follow_start_tempo(start);
        }
    }

    /// Schickt der Engine das Tempo am Anfang der Karte, ohne Schritt in der Historie.
    fn follow_start_tempo(&mut self, start: f32) {
        if start != self.transport.bpm {
            self.send(self.transport.set_bpm(start));
        }
    }

    /// Wie [`ShellState::set_bpm`], dazu die Ausrichtung der Clips (schon am Projekt angewendet)
    /// als derselbe Schritt der Historie. Bleibt das Tempo gleich, ist es nur die Ausrichtung.
    /// `audio` ist der Tempo Wechsel davor.
    pub fn set_bpm_and_align(&mut self, bpm: f32, audio: Option<Retime>, clips: GroupClipEdit) {
        let from = self.transport.bpm;
        let cmd = self.transport.set_bpm(bpm);
        match cmd {
            Command::SetTempo { bpm: to } if to != from => {
                let tempo = SetTempoEdit { from, to };
                let edit = TempoAlignEdit { tempo, clips };
                self.push(Retimed { audio, edit });
            }
            _ => self.push(clips),
        }
        self.send(cmd);
    }

    /// Lässt den Pegel um `dt` Sekunden fallen und liest alle neuen Ereignisse der Engine.
    /// Gibt `true` zurück, wenn sich etwas Sichtbares geändert hat.
    pub fn poll(&mut self, dt: f32) -> bool {
        let before = (self.transport, self.meter);
        self.meter.tick(dt);
        let Self {
            link,
            transport,
            meter,
            events,
            position,
            ..
        } = self;
        link.poll(&mut |event| {
            if let Event::Position { tick, .. } = event {
                *position = Tick(tick);
            }
            transport.apply(event);
            meter.apply(event);
            events.push(event);
        });
        before != (self.transport, self.meter)
    }

    /// Siehe [`EngineLink::position_held`].
    pub fn position_held(&self) -> bool {
        self.link.position_held()
    }

    /// Beginnt die Aufnahme der Spuren (ADR 0027).
    pub fn record_start(&mut self, tracks: Vec<crate::link::RecordTrack>) {
        self.link.start_recording(tracks);
    }

    /// Die Spuren, deren Eingang gebraucht wird, siehe [`EngineLink::set_inputs`].
    pub fn set_inputs(&mut self, routes: &[crate::link::InputRoute]) {
        self.link.set_inputs(routes);
    }

    /// Die Eingangspegel, siehe [`EngineLink::take_input_peaks`].
    pub fn take_input_peaks(&mut self) -> Vec<crate::link::InputPeak> {
        self.link.take_input_peaks()
    }

    /// Fragt die Eingänge des Geräts neu ab.
    pub fn request_input_ports(&mut self) {
        self.link.request_input_ports();
    }

    /// Die Eingänge des Geräts, siehe [`EngineLink::input_ports`].
    pub fn input_ports(&self) -> Option<crate::link::InputPorts> {
        self.link.input_ports()
    }

    /// Beginnt die Aufnahme des Masters statt des Eingangs (ADR 0030).
    pub fn record_start_master(&mut self) {
        self.link.start_master_recording();
    }

    /// Beendet die Aufnahme.
    pub fn record_stop(&mut self) {
        self.link.stop_recording();
    }

    /// Schaltet das Mithören der Plan Spur `track` (ADR 0027).
    pub fn set_monitor(&mut self, track: usize, on: bool) {
        self.link.set_monitor(track, on);
    }

    /// Setzt die Spur, die ein MIDI Eingang spielt (ADR 0045).
    pub fn set_live_target(&mut self, track: Option<usize>) {
        self.link.set_live_target(track);
    }

    /// Die Noten, die ein MIDI Eingang gespielt hat (Tonhöhe, Anschlag, 0 beim Loslassen).
    pub fn take_played_notes(&mut self) -> Vec<(u8, u8)> {
        self.link.take_played_notes()
    }

    /// Die bewegten Controller, siehe [`EngineLink::take_controls`].
    pub fn take_controls(&mut self) -> Vec<ControlMove> {
        self.link.take_controls()
    }

    /// Zählt neu verbundene MIDI Eingänge, siehe [`EngineLink::controls_epoch`].
    pub fn controls_epoch(&self) -> u64 {
        self.link.controls_epoch()
    }

    /// Beansprucht Controller für die Oberfläche, siehe [`EngineLink::claim_controls`].
    pub fn claim_controls(&mut self, controls: &[MidiControl], learning: bool) {
        self.link.claim_controls(controls, learning);
    }

    /// Spielt eine Live Note auf dem Instrument einer Spur (ADR 0045).
    pub fn live_note(&mut self, msg: crate::link::LiveMsg) {
        self.link.live_note(msg);
    }

    /// Stellt den Audio Logger auf `minutes` (0 ist aus), siehe [`EngineLink::set_audio_log`].
    pub fn set_audio_log(&mut self, minutes: u32) {
        self.link.set_audio_log(minutes);
    }

    /// Sichert den Mitschnitt des Audio Loggers, siehe [`EngineLink::save_audio_log`].
    pub fn save_audio_log(&mut self) {
        self.link.save_audio_log();
    }

    /// Wählt den Platz, dessen Spektrum die Engine liefert, siehe [`EngineLink::set_analyzer`].
    pub fn set_analyzer(&mut self, target: Option<Key>) {
        self.link.set_analyzer(target);
    }

    /// Das neue Spektrum des gewählten Platzes, siehe [`EngineLink::poll_spectrum`].
    pub fn poll_spectrum(&mut self) -> Option<crate::link::SpectrumFrame> {
        self.link.poll_spectrum()
    }

    /// Die Absenkung des Effekts im Platz in dB, siehe [`EngineLink::insert_reduction`].
    pub fn insert_reduction(&self, key: Key) -> f32 {
        self.link.insert_reduction(key)
    }

    /// Was die Tonhöhen Korrektur im Platz hört, siehe [`EngineLink::insert_pitch`].
    pub fn insert_pitch(&self, key: Key) -> Option<crate::link::PitchFrame> {
        self.link.insert_pitch(key)
    }

    /// Die Verzögerung des Effekts im Platz in ms, siehe [`EngineLink::insert_delay`].
    pub fn insert_delay(&self, key: Key) -> Option<f32> {
        self.link.insert_delay(key)
    }

    /// Die neuen Spitzen der laufenden Aufnahme, siehe [`EngineLink::poll_live_takes`].
    pub fn poll_live_takes(&mut self) -> Vec<crate::link::LiveTake> {
        self.link.poll_live_takes()
    }

    /// Die seit dem letzten Aufruf beendeten Aufnahmen.
    pub fn take_recordings(&mut self) -> Vec<crate::link::Recorded> {
        self.link.take_recordings()
    }

    /// Schickt Befehle der Reihe nach, ohne etwas aufzuzeichnen.
    fn send_all(&mut self, cmds: &[Command]) {
        for cmd in cmds {
            self.send(*cmd);
        }
    }

    /// Schickt den Befehl und liest sofort, damit die Anzeige nicht bis zum nächsten Timer
    /// Takt auf die Bestätigung wartet. Zwei schnelle Klicks rechnen so vom neuen Tempo aus.
    fn send(&mut self, cmd: Command) {
        self.link.send(cmd);
        self.poll(0.0);
    }
}

pub(crate) mod bpm_entry;
#[cfg(test)]
mod bpm_entry_tests;
mod chains;
#[cfg(test)]
mod clip_place_tests;
#[cfg(test)]
mod clip_tempo_tests;
mod count_in;
#[cfg(test)]
mod count_in_tests;
mod export;
#[cfg(test)]
mod font_tests;
mod insert_move;
mod insert_open;
#[cfg(test)]
mod loop_record_tests;
mod midi;
pub(crate) mod midi_learn;
mod pads;
mod presets;
mod project;
mod record;
#[cfg(test)]
mod record_input_tests;
#[cfg(test)]
mod takes_tests;
mod track_input;
#[cfg(test)]
mod track_input_tests;
mod tune;

pub use project::FileCommand;
use project::ProjectFiles;

/// Takt, in dem die Shell die Verbindung zur Engine abfragt, etwa 60 Mal pro Sekunde.
pub const POLL_INTERVAL: Duration = Duration::from_millis(16);

/// Wovon eine Auswertung im Hintergrund ausging. Was der Nutzer seitdem geändert hat, gilt.
struct Begun {
    /// Tempo der Transportleiste.
    bpm: f32,
    /// Lage der Clips.
    places: Vec<ClipPlace>,
}

/// Meldung, wenn das Tempo wechselte, während die Clips ausgewertet wurden.
const TEMPO_CHANGED: &str = "Tempo inzwischen geändert, Clips bleiben, wo sie liegen";

/// Wurzelansicht des Fensters: obere Leiste mit Transport und Pegel, Step Grid im Hauptbereich.
pub struct Shell {
    /// Ob die Engine gerade vom Eingang aufnimmt (ADR 0027).
    capturing: bool,
    /// Die Aufnahme nimmt den Master statt des Eingangs auf (Resampling, ADR 0030).
    record_master: bool,
    /// Punch Bereich der laufenden Aufnahme, beim Start festgehalten.
    punch_take: Option<(Tick, Tick)>,
    /// Schleife der laufenden Aufnahme, beim Start festgehalten (ADR 0038). `None`, wenn sie
    /// aus war oder sich während der Aufnahme etwas am Lauf geändert hat.
    loop_take: Option<(Tick, Tick)>,
    /// Ring der live gespielten Noten für "MIDI erfassen" (ADR 0044).
    capture: CaptureRing,
    /// Nullpunkt der Wanduhrzeit im Ring.
    capture_epoch: Instant,
    /// Ziel der Live Noten (ADR 0045).
    live: LiveRouter,
    /// Die Spur, die der Engine zuletzt als Ziel des MIDI Eingangs gemeldet wurde.
    midi_target: Option<Option<usize>>,
    mode: ThemeMode,
    theme: Theme,
    state: ShellState,
    focus: FocusHandle,
    /// Tastaturfokus des Verlaufs im unteren Dock.
    history_focus: FocusHandle,
    /// Der Fokus vor dem Öffnen des ersten offenen Fensters (Palette, Übersicht, Einstellungen,
    /// Audio Einstellungen, BPM Frage) samt Ort, damit er beim Schließen zurückkehren kann.
    prev_focus: Option<(FocusHandle, FocusIn)>,
    /// Ob der Mixer im letzten Bild sichtbar war, damit sein Verschwinden eine offene
    /// Namenseingabe übernimmt.
    mixer_shown: bool,
    /// Scrollstand der Verlaufsliste.
    history_scroll: ScrollHandle,
    /// Die Zeile, auf die die Liste zuletzt gescrollt wurde.
    history_revealed: Option<usize>,
    /// Die Verlaufsliste für die Revision der Historie, damit sie nicht jedes Bild neu entsteht.
    history_list: HistoryListCache,
    last_poll: Instant,
    docks: DockLayout,
    /// Der sichtbare Reiter im unteren Dock.
    bottom_tab: BottomTab,
    /// Laufendes Ziehen an einem Dock Griff.
    drag: Option<DockDrag>,
    grid: Entity<StepGrid>,
    /// Aktive Seite des Hauptbereichs, beim Start Song.
    page: Page,
    pub(crate) song_page: Entity<SongPage>,
    beat_page: Entity<BeatPage>,
    browser: Entity<Browser>,
    /// Letzte Meldung (etwa nach einem Drop) mit Zeitpunkt, die Titelleiste zeigt sie kurz.
    status: Option<(SharedString, Instant)>,
    /// Zustand von Titel- und Transportleiste: offenes Menü, Audio Gerät, Knöpfe.
    pub(crate) chrome: ChromeState,
    /// Verbindung zum Audio System und das Fenster Audio Einstellungen.
    pub(crate) audio_settings: AudioHost,
    /// Hält die Verbindung zum Step Grid am Leben: dessen Befehle laufen hier in den Link.
    _grid_commands: Subscription,
    /// Hält die Verbindung zur Song Seite am Leben: deren Projekt Edits landen in der Historie.
    _song_edits: Subscription,
    /// Mixer im unteren Dock.
    mixer: Entity<MixerView>,
    /// Stand der Song Seite, den der Mixer zuletzt bekommen hat.
    mixer_revision: Option<u64>,
    /// Stand der Effektwerte, gewählte Spur und Revision, mit dem der Inspektor des Vollbild
    /// Mixers zuletzt seine Kopie der Effektwerte bekam.
    full_mixer_fx: Option<(u64, Option<TrackId>, u64)>,
    /// Stand von Effektwerten und Projekt beim letzten [`Shell::sync_leads`].
    leads_key: Option<(u64, u64)>,
    /// Mixer im Vollbild, ersetzt den Hauptbereich samt unterem Dock, solange er offen ist.
    full_mixer: Entity<FullMixerView>,
    /// Metering Panel im unteren Dock.
    metering: Entity<MeteringView>,
    /// Akkord Panel im unteren Dock.
    chords: Entity<ChordsView>,
    /// Ablauf der Akkord Analyse des gewählten Clips (Zwischenspeicher, Wartezustand).
    chord_flow: ChordFlow,
    /// Erkennt Tonart und Akkorde (die app setzt es um, siehe [`ChordAnalyzer`]).
    chord_analyzer: Arc<dyn ChordAnalyzer>,
    _chords_events: Subscription,
    /// Ob der Vollbild Mixer offen ist. Die Seite darunter bleibt gewählt, Schließen kehrt zu
    /// ihr zurück.
    full_mixer_open: bool,
    /// "I" der Spuren und was die Engine davon weiß (ADR 0027), nur Oberfläche.
    monitor: crate::monitor::MonitorState,
    /// Eingänge der scharfen und mitgehörten Spuren, siehe [`track_input`].
    inputs: track_input::InputHost,
    /// Hält das Abo auf die Ereignisse des Vollbild Mixers am Leben.
    _full_mixer_events: Subscription,
    /// Lautheit des Masters für den Vollbild Mixer, gelesen nur, solange er offen ist.
    loudness: LoudnessPoll,
    /// CPU und RAM des Prozesses für die Titelleiste.
    load: LoadPoll,
    /// Piano Roll im unteren Dock.
    piano: Entity<PianoRollView>,
    /// Stand der Song Seite (Revision, Auswahl, Raster), den die Piano Roll zuletzt bekam.
    piano_key: Option<PianoKey>,
    /// Hält die Abos auf Mixer und Piano Roll Ereignisse und Änderungen der Song Seite am Leben.
    _bottom_subscriptions: [Subscription; 3],
    /// Hält die Verbindung zum Browser am Leben: dessen Meldungen landen in der Statusleiste.
    _browser_status: Subscription,
    _browser_pick: Subscription,
    /// Die offenen Effektfenster der Insert Plätze.
    pub(crate) effects: EffectLayer,
    /// Die offenen Spur Einstellungsfenster (ADR 0011 Nachtrag).
    pub(crate) track_settings: TrackSettingsLayer,
    /// Die offene Befehlspalette samt Abo auf ihre Ereignisse, `None` wenn geschlossen.
    palette: Option<(Entity<Palette>, Subscription)>,
    /// Die offene Übersicht der Tastenkürzel samt Abo, `None` wenn geschlossen.
    shortcuts: Option<(Entity<ShortcutsOverlay>, Subscription)>,
    /// Das offene Einstellungsfenster samt Abo auf seine Meldungen.
    settings: Option<(Entity<SettingsWindow>, Subscription)>,
    /// Suche nach fremden Plugins für die Einstellungen.
    plugin_port: Rc<dyn PluginPort>,
    /// Stand der Plugin Liste, den die Auswahl der Insert Plätze zeigt.
    plugin_list: Option<u64>,
    /// Die laufenden Plugins des Projekts.
    pub(crate) plugin_instances: Rc<dyn PluginInstances>,
    /// Zuletzt gezeichneter Stand der laufenden Plugins.
    plugin_views: u64,
    /// Das zuletzt eingesetzte Plugin, solange sein Fenster noch aussteht.
    waiting_plugin: Option<insert_open::WaitingPlugin>,
    /// Ein Befehl will das Einstellungsfenster öffnen, geöffnet wird beim nächsten Zeichnen.
    settings_requested: bool,
    /// Wo die Oberfläche Einstellungen merkt (die Antwort auf "BPM automatisch erkennen?").
    prefs: Rc<dyn Preferences>,
    /// Das offene Fenster "BPM automatisch erkennen?" samt Abo, `None` wenn geschlossen.
    bpm_dialog: Option<(Entity<BpmDialog>, Subscription)>,
    /// Das Tempo wird gerade in der Transportleiste eingetippt.
    bpm_entry: Option<bpm_entry::BpmEntry>,
    /// Vom Nutzer selbst gewähltes Tempo, es gilt vor Auto BPM.
    own_tempo: Option<bpm_entry::OwnTempo>,
    /// Die Dateien, nach denen gefragt werden soll. Das Fenster öffnet beim nächsten Zeichnen
    /// (dort gibt es das Fenster für den Fokus), und es gehört zu diesen Dateien.
    bpm_request: Option<Vec<PathBuf>>,
    /// Fenster "Clip an Projekt Tempo anpassen", solange es offen ist.
    stretch_dialog: Option<(Entity<StretchDialog>, Subscription)>,
    /// Anfrage, die `render` mit Fenster als Dialog öffnet (Clip, Name, Vorgabe Tempo).
    stretch_request: Option<(ClipId, String, Option<f64>)>,
    /// "Exportieren …", siehe [`export`].
    export: export::ExportHost,
    /// Ablage der Effekt Presets (ADR 0068).
    presets: presets::PresetHost,
    chains: chains::ChainHost,
    /// MIDI Dateien im Menü "File", siehe [`midi`].
    midi: midi::MidiHost,
    /// Erkennt das Tempo der importierten Dateien (die app setzt es um, siehe [`TempoDetector`]).
    detector: Arc<dyn TempoDetector>,
    /// Meldet den Stand des Songs gedrosselt an die app (ADR 0019, Schritt 3).
    song_feed: SongFeed,
    /// Ladezustand der Audio Quellen aus der app (ADR 0019, Nachtrag Ladeanzeige).
    clip_loads: ClipLoadFeed,
    /// Letztes Bild der Ladeanimation auf der Zeitleiste.
    load_frame: Instant,
    /// Ein Befehl will die Übersicht öffnen, das geschieht beim nächsten Zeichnen (dort gibt es
    /// das Fenster für den Fokus).
    shortcuts_requested: bool,
    /// Hält den Timer am Leben, mit der Shell endet auch er.
    /// Der Platz, dessen Spektrum die Engine gerade liefert (ein offenes EQ Fenster).
    analyzed: Option<Key>,
    /// Aufnahme von Automation (Touch, Latch, Write), siehe [`record`].
    rec: Recorder,
    /// Die Parameter der Plugins, wie Zeitleiste und Aufnahme der Automation sie kennen, mit dem
    /// Stand von Projekt und Plugins, aus dem sie stammen.
    lane_params: Arc<PluginParams>,
    lane_params_of: Option<(u64, u64)>,
    /// Projektdatei, gespeicherter Stand und laufende Abläufe, siehe [`project`].
    files: ProjectFiles,
    /// Die Zahl des Vorzählers über der Seite.
    count_in: count_in::CountInHost,
    /// MIDI Zuweisungen und Lernen, siehe [`midi_learn`].
    midi_learn: midi_learn::MidiLearn,
    _poller: Task<()>,
}

impl Shell {
    /// Erzeugt die Shell mit dem dunklen Theme (Start Modus) über der gegebenen Verbindung und startet den
    /// Timer, der sie abfragt. `rows` sind die Spuren, die das Step Grid zeigt.
    pub fn new(link: Box<dyn EngineLink>, rows: Vec<TrackRow>, cx: &mut Context<Self>) -> Self {
        let grid = cx.new(|cx| StepGrid::new(rows, cx));
        let grid_commands = cx.subscribe(&grid, |shell, _grid, event: &GridEvent, cx| {
            match event {
                GridEvent::Live(cmd) => shell.state.send(*cmd),
                GridEvent::Record(edit) => {
                    shell.state.record_group(&edit.cmds, edit.label.clone());
                }
                GridEvent::Apply(edit) => shell.state.send_group(&edit.cmds, edit.label.clone()),
            }
            shell.forward_events(cx);
            cx.notify();
        });
        let theme = Theme::for_mode(ThemeMode::default());
        let song_page = cx.new(|cx| SongPage::new(theme, cx));
        let song_edits = cx.subscribe(&song_page, |shell, _page, event: &SongEvent, cx| {
            match event {
                SongEvent::Edit(edit) => {
                    shell.rec_flag(edit, cx);
                    shell.state.record(edit.clone());
                }
                SongEvent::AddTrack(edit) => shell.state.record((**edit).clone()),
                SongEvent::SetColor(edit) => shell.state.record((**edit).clone()),
                SongEvent::ToggleLoop => shell.toggle_looping(cx),
                SongEvent::ImportAudio(edit) => shell.state.record((**edit).clone()),
                SongEvent::ImportMidi(edit) => {
                    shell.state.record_midi_import((**edit).clone());
                    shell.forward_events(cx);
                }
                SongEvent::Status(text) => {
                    shell.status = Some((text.clone().into(), Instant::now()));
                }
                SongEvent::AudioImported(paths) => shell.on_audio_imported(paths, cx),
                SongEvent::Arrange(edit) => shell.state.record(edit.clone()),
                SongEvent::PadRequest(request) => shell.apply_pad(request.clone(), cx),
                SongEvent::TempoEdit(edit) => {
                    shell.state.record_tempo((**edit).clone());
                    shell.forward_events(cx);
                }
                SongEvent::MarkerEdit(edit) => shell.state.record((**edit).clone()),
                SongEvent::ChordEdit(edit) => shell.state.record((**edit).clone()),
                SongEvent::KeyEdit(edit) => shell.state.record((**edit).clone()),
                SongEvent::LaneEdit(edit) => shell.state.record((**edit).clone()),
                SongEvent::RecordLane(edit) => shell.state.record((**edit).clone()),
                SongEvent::AddLane(edit) => shell.state.record((**edit).clone()),
                SongEvent::RemoveLane(edit) => shell.state.record((**edit).clone()),
                SongEvent::Manage(edit) => {
                    shell.state.record((**edit).clone());
                    if let TrackManageEdit::Duplicate(copy) = &**edit {
                        shell.fill_duplicate(copy, cx);
                    }
                }
                SongEvent::ClipEdit(edit) => {
                    shell.state.record((**edit).clone());
                    // Sofort statt im nächsten Takt: man hört auf das Loslassen.
                    shell.publish_song(Instant::now(), cx);
                }
                SongEvent::ClipGroupEdit(edit) => {
                    shell.state.record((**edit).clone());
                    shell.publish_song(Instant::now(), cx);
                }
                SongEvent::CompEdit(edit) => shell.state.record((**edit).clone()),
                SongEvent::Insert(edit) => match &**edit {
                    InsertEdit::Set(e) => {
                        shell.state.record(e.as_ref().clone());
                        // Bypass und Entfernen laufen auch hier durch.
                        if e.old == Slot::Empty {
                            shell.show_inserted((InsertOwner::Track(e.track), e.slot), cx);
                        }
                    }
                    InsertEdit::Move(e) => {
                        shell.move_effects(e.slot_order(true), cx);
                        shell.state.record(e.clone());
                    }
                },
                SongEvent::FxDrop { target, drag, ctrl } => shell.apply_mixer(
                    &MixerEvent::FxDrop {
                        target: *target,
                        drag: drag.clone(),
                        ctrl: *ctrl,
                    },
                    cx,
                ),
                SongEvent::SetSend(edit) => {
                    shell.rec_send(edit, cx);
                    shell.state.record(*edit);
                }
                SongEvent::AddSendTrack(edit) => shell.state.record((**edit).clone()),
                SongEvent::Volume(edit) => {
                    shell.rec_control(
                        AutoTarget::TrackVolume(edit.track),
                        record::level_frac(edit.to),
                        cx,
                    );
                    shell.state.record(edit.clone());
                }
                SongEvent::OpenMasterEffect { slot } => {
                    shell.effects.request((InsertOwner::Master, *slot));
                    cx.notify();
                }
                SongEvent::MasterInsert { slot, choice } => shell.apply_mixer(
                    &MixerEvent::MasterInsert {
                        slot: *slot,
                        choice: *choice,
                    },
                    cx,
                ),
                SongEvent::MasterBypass { slot } => {
                    shell.apply_mixer(&MixerEvent::MasterBypass { slot: *slot }, cx)
                }
                SongEvent::MidiMenu { target, at } => shell.open_midi_menu(*target, *at, cx),
                SongEvent::MasterVolume(db) => shell.set_master_db(*db, cx),
                SongEvent::DetectTempo(Some(path)) => {
                    let targets = shell.song_page.read(cx).tempo_target_clips(path);
                    shell.detect_tempo(std::slice::from_ref(path), targets, false, cx)
                }
                SongEvent::AlignRequest(clips) => shell.begin_align(clips, cx),
                SongEvent::DetectTempo(None) => shell.report_no_tempo_source(cx),
                SongEvent::StretchRequest {
                    clip,
                    name,
                    path: Some(path),
                } => shell.begin_stretch(*clip, name, path, cx),
                SongEvent::StretchRequest { path: None, .. } => shell.report_no_tempo_source(cx),
                SongEvent::OpenPianoRoll => shell.open_piano_roll(cx),
                SongEvent::OpenTrackSettings(track) => shell.track_settings.request(*track),
                SongEvent::OpenEffect { track, slot } => {
                    shell.effects.request((InsertOwner::Track(*track), *slot))
                }
                SongEvent::OpenChains { owner, at } => shell.request_chains(*owner, *at, cx),
                SongEvent::Seek(tick) => shell.seek(*tick, cx),
                SongEvent::TrackView(view) => shell.prefs.set_track_view(*view),
                SongEvent::FreezeRequest(track) => shell.begin_freeze(*track, cx),
                SongEvent::ToggleMonitor(track) => shell.toggle_monitor(*track, cx),
                SongEvent::InputMenu { track, at } => shell.open_input_menu(*track, *at, cx),
                SongEvent::OneSided(found) => shell.offer_mono(found, cx),
                SongEvent::AsMono(edit) => shell.state.record((**edit).clone()),
            }
            // Ein neuer Edit kann Redo Schritte oder alte Schritte aus der Historie werfen und
            // Clips entfernen: Dateien, die nichts mehr braucht, aus der AssetTable räumen.
            if matches!(
                event,
                SongEvent::Edit(_)
                    | SongEvent::ImportAudio(_)
                    | SongEvent::ImportMidi(_)
                    | SongEvent::Manage(_)
                    | SongEvent::ClipEdit(_)
                    | SongEvent::ClipGroupEdit(_)
                    | SongEvent::CompEdit(_)
            ) {
                let mut used = shell.state.history().referenced_assets();
                shell.song_page.read(cx).clipboard_assets(&mut used, cx);
                shell
                    .song_page
                    .update(cx, |page, _| page.sweep_assets(&used));
            }
            cx.notify();
        });
        let mixer = cx.new(|_| MixerView::new(theme));
        let piano = cx.new(|_| PianoRollView::new(theme));
        let bottom_subscriptions = [
            cx.subscribe(&mixer, |shell, _mixer, event: &MixerEvent, cx| {
                shell.apply_mixer(event, cx);
            }),
            cx.subscribe(&piano, |shell, _piano, event: &PianoRollEvent, cx| {
                shell.apply_piano(event, cx);
            }),
            cx.observe(&song_page, |shell, page, cx| {
                // Auch die Werkzeugleiste ändert das Raster, das Popup merkt es sich.
                let snap = page.read(cx).snap(cx);
                shell.chrome.remember_grid(snap);
                shell.sync_mixer(cx);
                shell.sync_monitor(cx);
                shell.sync_full_mixer_selection(cx);
                shell.sync_full_mixer_fx(cx);
                shell.sync_piano(cx);
            }),
        ];
        let full_mixer = cx.new(|_| FullMixerView::new(theme));
        let metering = {
            let project = Arc::new(song_page.read(cx).project().clone());
            cx.new(|cx| MeteringView::new(theme, project, cx))
        };
        let chords = cx.new(|_| ChordsView::new(theme));
        let chords_events =
            cx.subscribe(
                &chords,
                |shell, _view, event: &ChordsEvent, cx| match *event {
                    ChordsEvent::Seek(tick) => {
                        shell
                            .song_page
                            .update(cx, |page, cx| page.set_playhead(tick, cx));
                        shell.seek(tick, cx);
                    }
                    ChordsEvent::Import(grid) => shell.import_chords(grid, cx),
                },
            );
        let full_mixer_events = cx.subscribe(
            &full_mixer,
            |shell, _mixer, event: &FullMixerEvent, cx| match event {
                FullMixerEvent::Mixer(event) => shell.apply_mixer(event, cx),
                FullMixerEvent::MasterVolume(db) => shell.set_master_db(*db, cx),
                FullMixerEvent::ResetLoudness => shell.reset_loudness(cx),
                FullMixerEvent::FxParam {
                    key,
                    kind,
                    index,
                    value,
                } => shell.set_inspector_param(*key, *kind, *index, *value, cx),
                FullMixerEvent::InspectorOpen(open) => shell.prefs.set_mixer_inspector(*open),
                FullMixerEvent::ToggleMonitor(track) => {
                    shell.toggle_monitor(*track, cx);
                }
            },
        );
        let beat_page = cx.new(|cx| BeatPage::new(grid.clone(), piano.clone(), theme, cx));
        let browser = cx.new(|_| Browser::new());
        let browser_status = cx.subscribe(&browser, |shell, _browser, msg: &StatusMessage, cx| {
            shell.status = Some((msg.0.clone().into(), Instant::now()));
            cx.notify();
        });
        let browser_pick = cx.subscribe(&browser, |shell, _browser, pick: &PickEffect, cx| {
            shell.insert_picked(pick.0, cx);
        });
        let poller = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(POLL_INTERVAL).await;
                // Schlägt das fehl, ist die Shell weg und der Timer endet mit ihr.
                if this.update(cx, |shell, cx| shell.tick(cx)).is_err() {
                    break;
                }
            }
        });
        let mut shell = Self {
            capturing: false,
            record_master: false,
            punch_take: None,
            loop_take: None,
            mode: ThemeMode::default(),
            theme,
            state: ShellState::new(link),
            focus: cx.focus_handle(),
            history_focus: cx.focus_handle(),
            prev_focus: None,
            mixer_shown: false,
            history_scroll: ScrollHandle::new(),
            history_revealed: None,
            history_list: HistoryListCache::default(),
            last_poll: Instant::now(),
            docks: DockLayout::default(),
            bottom_tab: BottomTab::default(),
            drag: None,
            grid,
            page: Page::default(),
            song_page,
            beat_page,
            browser,
            status: None,
            capture: CaptureRing::new(),
            capture_epoch: Instant::now(),
            live: LiveRouter::new(),
            midi_target: None,
            chrome: ChromeState::new(AudioInfo::mock()),
            audio_settings: AudioHost::default(),
            _grid_commands: grid_commands,
            _song_edits: song_edits,
            mixer,
            mixer_revision: None,
            full_mixer_fx: None,
            leads_key: None,
            full_mixer,
            full_mixer_open: false,
            monitor: crate::monitor::MonitorState::default(),
            inputs: Default::default(),
            _full_mixer_events: full_mixer_events,
            loudness: LoudnessPoll::default(),
            load: LoadPoll::default(),
            metering,
            chords,
            chord_flow: ChordFlow::new(),
            chord_analyzer: Arc::new(NoAnalyzer),
            _chords_events: chords_events,
            piano,
            piano_key: None,
            _bottom_subscriptions: bottom_subscriptions,
            _browser_status: browser_status,
            _browser_pick: browser_pick,
            effects: EffectLayer::default(),
            track_settings: TrackSettingsLayer::default(),
            palette: None,
            shortcuts: None,
            settings: None,
            plugin_port: Rc::new(NoPlugins),
            plugin_list: None,
            plugin_instances: Rc::new(NoInstances),
            plugin_views: 0,
            waiting_plugin: None,
            settings_requested: false,
            shortcuts_requested: false,
            prefs: Rc::new(MemoryPreferences::default()),
            bpm_dialog: None,
            bpm_entry: None,
            own_tempo: None,
            bpm_request: None,
            stretch_dialog: None,
            stretch_request: None,
            export: export::ExportHost::default(),
            presets: presets::PresetHost::default(),
            chains: chains::ChainHost::default(),
            midi: midi::MidiHost::default(),
            detector: Arc::new(NoDetector),
            song_feed: SongFeed::default(),
            clip_loads: ClipLoadFeed::default(),
            load_frame: Instant::now(),
            analyzed: None,
            rec: Recorder::new(),
            lane_params: Arc::default(),
            lane_params_of: None,
            files: ProjectFiles::new(),
            midi_learn: midi_learn::MidiLearn::default(),
            count_in: count_in::CountInHost::default(),
            _poller: poller,
        };
        shell.reset_saved_state(cx);
        shell
    }

    /// Der Fokus, an dem die Tastenkürzel (Leertaste) hängen.
    pub fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// Ein Timer Takt: Engine abfragen und nur bei sichtbarer Änderung neu zeichnen.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_poll).as_secs_f32();
        self.last_poll = now;
        // Der Bereich ändert sich auch beim Ziehen im Lineal, ohne dass die Shell davon hört.
        self.sync_loop_range(cx);
        let mut changed = self.state.poll(dt);
        // Anzeige folgt der Tempo Karte des Projekts (auch nach Undo, Neu, Laden).
        // Per Referenz: `sync_tempo_map` vergleicht und kopiert nur bei einer Änderung.
        changed |= self
            .chrome
            .sync_tempo_map(&self.song_page.read(cx).project().tempo_map);
        self.forward_events(cx);
        self.rec_tick(cx);
        self.publish_song(now, cx);
        let waiting_changed = self.sync_clip_loads(now, cx);
        self.sync_count_in(cx);
        self.mixer.update(cx, |mixer, cx| mixer.tick_meters(dt, cx));
        if self.full_mixer_open {
            self.full_mixer
                .update(cx, |mixer, cx| mixer.tick_meters(dt, cx));
        }
        let metering = self.metering_visible();
        if metering {
            self.metering.update(cx, |m, cx| m.tick(dt, cx));
        }
        if self.loudness.tick(self.full_mixer_open || metering, dt) {
            self.show_loudness(cx);
        }
        let load_changed = self.load.tick(dt);
        self.sync_chords(cx);
        self.sync_typing(cx);
        self.sync_midi(cx);
        self.midi_tick(now, cx);
        self.sync_live_take(cx);
        self.tick_inputs(dt, cx);
        self.sync_spectrum(dt, cx);
        let state = &self.state;
        self.effects
            .tick_reduction(|key| state.insert_reduction(key), dt, cx);
        self.sync_tune(now, dt, cx);
        self.collect_recordings(cx);
        self.poll_audio_settings(cx);
        changed |= self.project_tick(now, cx);
        changed |= self.plugin_tick(cx);
        let expired = self
            .status
            .as_ref()
            .is_some_and(|(_, since)| !status_visible(now.duration_since(*since)));
        if expired {
            self.status = None;
        }
        if changed || expired || waiting_changed || load_changed {
            cx.notify();
        }
    }

    /// Liest den Ladezustand der app, wenn er sich geändert hat, und gibt ihn an die Zeitleiste.
    /// Solange etwas lädt, zeichnet sie alle [`LOAD_FRAME`] neu (Animation des Balkens). Gibt
    /// ein wartendes Play frei, sobald alles bereit ist. `true`, wenn sich die Anzeige "Lädt…"
    /// ändert.
    fn sync_clip_loads(&mut self, now: Instant, cx: &mut Context<Self>) -> bool {
        let fresh = self.clip_loads.refresh();
        let animate = self.clip_loads.loads().any_loading()
            && now.saturating_duration_since(self.load_frame) >= LOAD_FRAME;
        if fresh || animate {
            self.load_frame = now;
            let loads = self.clip_loads.loads().clone();
            self.song_page
                .update(cx, |page, cx| page.set_clip_loads(loads, cx));
        }
        if !self.state.play_waiting() {
            return false;
        }
        let ready = self.play_ready(cx);
        self.state.set_counts_in(self.chrome.counts_in());
        let started = self.state.poll_play_wait(now, ready);
        if started {
            self.forward_events(cx);
        }
        started
    }

    /// Ob Play jetzt starten darf (siehe [`play_ready`]).
    fn play_ready(&self, cx: &App) -> bool {
        let key = self.song_key(cx);
        play_ready(
            self.clip_loads.loads(),
            self.song_feed.revision(),
            self.song_feed.is_current(key),
        )
    }

    /// Schlüssel des aktuellen Song Stands, wie [`Shell::publish_song`] ihn meldet.
    fn song_key(&self, cx: &App) -> SongKey {
        let page = self.song_page.read(cx);
        SongKey::new(
            page.revision(),
            self.state.transport.bpm,
            page.loop_range(cx),
        )
        .with_metronome(self.chrome.metronome)
        .with_click(self.chrome.click)
    }

    /// Meldet der Piano Roll Wiedergabe, scharfe Aufnahme und Abspielkopf für das Tastaturklavier.
    fn sync_typing(&mut self, cx: &mut Context<Self>) {
        // Im Vorzähler spielt die Engine schon, die Position steht: Kopf und Aufnahme warten.
        let held = self.state.position_held();
        self.song_page
            .update(cx, |page, cx| page.set_position_held(held, cx));
        let playing = self.state.transport.playing && !held;
        let armed = self.chrome.recording;
        let playhead = self.song_page.read(cx).playhead_at(Instant::now(), cx);
        self.piano.update(cx, |piano, cx| {
            piano.set_position_held(held);
            piano.set_transport(playing, armed, playhead, cx)
        });
    }

    /// Reicht alle gelesenen Ereignisse an das Step Grid weiter.
    fn forward_events(&mut self, cx: &mut Context<Self>) {
        // Stop hat den Kopf zurückgeholt, die Zeitleiste zieht nach.
        if let Some(tick) = self.state.take_returned_playhead() {
            self.song_page
                .update(cx, |page, cx| page.set_playhead(tick, cx));
        }
        let events = self.state.take_events();
        if events.is_empty() {
            return;
        }
        self.mixer
            .update(cx, |mixer, cx| mixer.apply_levels(&events, cx));
        if self.full_mixer_open {
            self.full_mixer
                .update(cx, |mixer, cx| mixer.apply_levels(&events, cx));
        }
        if self.metering_visible() {
            self.metering
                .update(cx, |metering, cx| metering.apply_levels(&events, cx));
        }
        self.grid.update(cx, |grid, cx| {
            for event in &events {
                grid.apply_event(event, cx);
            }
        });
        // Der Abspielkopf der Zeitleiste läuft auch bei verborgener Song Seite mit.
        self.song_page
            .update(cx, |page, cx| page.apply_engine_events(&events, cx));
        // Die Zeitanzeige der Transportleiste liest denselben Kopf.
        if events.iter().any(|e| !matches!(e, Event::Level { .. })) {
            cx.notify();
        }
    }

    /// Reicht die Leseschicht für Audio Dateien an die Song Seite weiter (siehe
    /// [`AudioProbe`]). Ohne sie ist jede Datei "noch nicht unterstützt".
    pub fn set_audio_probe(&mut self, probe: Arc<dyn AudioProbe>, cx: &mut Context<Self>) {
        self.song_page
            .update(cx, |page, _| page.set_audio_probe(probe));
    }

    /// Reicht die Zeit Dehnung für "Clip an Projekt Tempo anpassen" an die Song Seite weiter
    /// (siehe [`ClipStretcher`]).
    pub fn set_clip_stretcher(
        &mut self,
        stretcher: Arc<dyn ClipStretcher>,
        cx: &mut Context<Self>,
    ) {
        self.song_page
            .update(cx, |page, _| page.set_clip_stretcher(stretcher));
    }

    /// Setzt die Suche nach Plugins und sucht im Hintergrund nach neuen. Bis dahin gilt, was der
    /// letzte Scan fand. Nach [`Shell::set_preferences`] aufrufen, dort stehen die eigenen Ordner.
    pub fn set_plugin_port(&mut self, port: Rc<dyn PluginPort>) {
        port.start_scan(&self.prefs.plugin_dirs());
        self.plugin_port = port;
        self.plugin_list = None;
    }

    /// Setzt die laufenden Plugins des Projekts (siehe [`PluginInstances`]).
    pub fn set_plugin_instances(&mut self, instances: Rc<dyn PluginInstances>) {
        self.plugin_instances = instances;
    }

    /// Führt die Auswahl der Plugins und offene Plugin Fenster nach. `true`, wenn neu zu zeichnen
    /// ist.
    fn plugin_tick(&mut self, cx: &mut Context<Self>) -> bool {
        let list = self.plugin_port.revision();
        if self.plugin_list != Some(list) {
            self.plugin_list = Some(list);
            plugin_choice::set_plugins(&self.plugin_port.plugins());
            self.browser.update(cx, |_, cx| cx.notify());
        }
        self.poll_waiting_plugin(cx);
        let views = self.plugin_instances.revision();
        let stand = (self.song_page.read(cx).revision(), views);
        if self.lane_params_of.replace(stand) != Some(stand) {
            self.sync_lane_params(cx);
        }
        std::mem::replace(&mut self.plugin_views, views) != views && !self.effects.keys().is_empty()
    }

    /// Führt nach, welche Parameter der Plugins die Automation kennt.
    fn sync_lane_params(&mut self, cx: &mut Context<Self>) {
        let params = PluginParams::collect(
            self.song_page.read(cx).project(),
            &*self.plugin_instances,
            &self.lane_params,
        );
        if params != *self.lane_params {
            self.set_lane_params(Arc::new(params), cx);
        }
    }

    fn set_lane_params(&mut self, params: Arc<PluginParams>, cx: &mut Context<Self>) {
        self.lane_params = params.clone();
        self.rec.set_plugin_params(params.clone());
        self.song_page
            .update(cx, |page, cx| page.set_plugin_params(params, cx));
    }

    /// Setzt einen Parameter eines Plugins, auch für die Aufnahme von Automation.
    pub(crate) fn set_plugin_param(
        &mut self,
        instance: u64,
        id: u32,
        value: f64,
        cx: &mut Context<Self>,
    ) {
        self.rec_plugin(instance, id, value, cx);
        self.plugin_instances.set_param(instance, id, value);
        cx.notify();
    }

    /// Lädt ein Preset, das ein Plugin mitbringt.
    pub(crate) fn load_plugin_preset(
        &mut self,
        instance: u64,
        index: usize,
        cx: &mut Context<Self>,
    ) {
        self.plugin_instances.load_preset(instance, index);
        cx.notify();
    }

    /// Öffnet oder schließt das eigene Fenster eines Plugins.
    pub(crate) fn toggle_plugin_window(
        &mut self,
        instance: u64,
        open: bool,
        title: &str,
        cx: &mut Context<Self>,
    ) {
        if open {
            self.plugin_instances.close_window(instance);
        } else {
            self.plugin_instances.open_window(instance, title);
        }
        cx.notify();
    }

    /// Startet ein Plugin neu.
    pub(crate) fn reload_plugin(&mut self, instance: u64, cx: &mut Context<Self>) {
        self.plugin_instances.reload(instance);
        cx.notify();
    }

    /// Reicht das Einfrieren von Spuren an die Song Seite weiter (siehe [`TrackFreezer`]).
    pub fn set_track_freezer(&mut self, freezer: Arc<dyn TrackFreezer>, cx: &mut Context<Self>) {
        self.song_page
            .update(cx, |page, _| page.set_track_freezer(freezer));
    }

    /// Menü "Spur einfrieren": sammelt die Reglerwerte der Inserts der Spur (sie leben in der
    /// Oberfläche, nicht im Modell) und startet das Rendern in der Song Seite.
    fn begin_freeze(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let mut params = Vec::new();
        if let Some(t) = self.song_page.read(cx).project().track(track) {
            for (slot, s) in t.inserts.iter().enumerate() {
                let Slot::Plugin { name, .. } = s else {
                    continue;
                };
                if let Some(kind) = FxKind::from_name(name) {
                    let values = self
                        .effects
                        .values()
                        .values((InsertOwner::Track(track), slot), kind);
                    params.push(SlotValues { slot, kind, values });
                }
            }
        }
        self.sync_leads(cx);
        let bpm = self.state.transport.bpm;
        self.song_page
            .update(cx, |page, cx| page.start_freeze(track, params, bpm, cx));
    }

    /// Reicht den Speicher für Einstellungen der Oberfläche an die Shell weiter (siehe
    /// [`Preferences`]). Ohne ihn gilt ein Speicher im Arbeitsspeicher, nichts bleibt über den
    /// Neustart.
    pub fn set_preferences(&mut self, prefs: Rc<dyn Preferences>, cx: &mut Context<Self>) {
        self.browser
            .update(cx, |browser, cx| browser.set_preferences(prefs.clone(), cx));
        self.chrome.recent = prefs.recent_projects();
        self.prefs = prefs;
        self.apply_startup_settings(cx);
    }

    /// Wendet die gemerkten Einstellungen an: Theme, Auto BPM, das Raster der Zeitleiste und
    /// die Ansicht der Spurliste.
    fn apply_startup_settings(&mut self, cx: &mut Context<Self>) {
        let settings = Settings::load(&*self.prefs);
        self.chrome.apply_settings(&settings);
        self.chrome.click = self.prefs.click_settings();
        self.set_theme_mode(settings.theme, cx);
        let snap = settings.startup_snap();
        let view = self.prefs.track_view();
        self.song_page.update(cx, |page, cx| {
            page.set_snap(snap, cx);
            page.set_track_view(view, cx);
        });
        let overview = self.prefs.overview_strip();
        self.song_page
            .update(cx, |page, cx| page.set_overview(overview, cx));
        self.state.set_audio_log(self.prefs.audio_log_minutes());
        self.effects.set_advanced(self.prefs.advanced_effects(), cx);
        let inspector = self.prefs.mixer_inspector();
        self.full_mixer
            .update(cx, |mixer, cx| mixer.set_inspector_open(inspector, cx));
        cx.notify();
    }

    /// Reicht die Tempo Erkennung an die Shell weiter (siehe [`TempoDetector`]). Ohne sie findet
    /// "Erkennen" nie ein Tempo.
    pub fn set_tempo_detector(&mut self, detector: Arc<dyn TempoDetector>) {
        self.detector = detector;
    }

    /// Reicht die Akkord Erkennung an die Shell weiter (siehe [`ChordAnalyzer`]). Ohne sie
    /// meldet das Panel, dass nichts angeschlossen ist.
    pub fn set_chord_analyzer(&mut self, analyzer: Arc<dyn ChordAnalyzer>, cx: &mut Context<Self>) {
        self.song_page
            .update(cx, |page, _| page.set_chord_analyzer(analyzer.clone()));
        self.chord_analyzer = analyzer;
    }

    /// Ob das Akkord Panel gerade zu sehen ist.
    fn chords_visible(&self) -> bool {
        self.visible_bottom_tab() == Some(BottomTab::Chords)
    }

    /// Gleicht das Akkord Panel mit dem gewählten Clip ab, nur solange es zu sehen ist. Eine neue
    /// Anfrage startet die Analyse in einem Hintergrund Task (Dekodieren und Rechnen dauern, die
    /// Oberfläche bleibt frei), das Ergebnis kommt über [`Shell::finish_chords`] zurück.
    fn sync_chords(&mut self, cx: &mut Context<Self>) {
        if !self.chords_visible() {
            return;
        }
        let page = self.song_page.read(cx);
        let request = page.chord_request();
        if let (Some(key), Some(req)) = (self.chord_flow.update(request.as_ref()), &request) {
            let analyzer = self.chord_analyzer.clone();
            let (path, start, len) = (req.path.clone(), req.src_start_sec, req.len_sec);
            let work = cx.background_spawn(async move {
                analyzer.analyze(&path, start, len).map(std::sync::Arc::new)
            });
            cx.spawn(async move |this, cx| {
                let result = work.await;
                // Schlägt das fehl, ist die Shell weg und es gibt nichts mehr zu zeigen.
                this.update(cx, |shell, cx| shell.finish_chords(key, result, cx))
                    .ok();
            })
            .detach();
        }
        // Erst vergleichen, kopiert wird nur bei einer Änderung (sonst 62,5 Klone der Tempo
        // Karte je Sekunde).
        let panel = self.chord_flow.panel();
        let tempo = &self.song_page.read(cx).project().tempo_map;
        if self
            .chords
            .read(cx)
            .is_current(panel, request.as_ref(), tempo)
        {
            return;
        }
        let (panel, tempo) = (panel.clone(), tempo.clone());
        self.chords.update(cx, |view, cx| {
            view.set_state(&panel, request.as_ref(), &tempo, cx)
        });
    }

    /// Knopf "Als Akkord Spur übernehmen" im Akkord Panel.
    fn import_chords(&mut self, grid: ImportGrid, cx: &mut Context<Self>) {
        let ChordPanel::Ready(report) = self.chord_flow.panel().clone() else {
            return;
        };
        let done = self.song_page.update(cx, |page, cx| {
            page.chord_request()
                .is_some_and(|request| page.import_chords(&report, &request, grid, cx))
        });
        if !done {
            self.status = Some((
                "Keine sicheren Akkorde zu übernehmen".into(),
                Instant::now(),
            ));
            cx.notify();
        }
    }

    /// Zweiter Teil von [`Shell::sync_chords`] im UI Thread: nimmt das Ergebnis an.
    fn finish_chords(
        &mut self,
        key: crate::chords::AnalysisKey,
        result: Result<std::sync::Arc<crate::chords::ChordReport>, String>,
        cx: &mut Context<Self>,
    ) {
        if self.chord_flow.finish(key, result) {
            self.sync_chords(cx);
        }
    }

    /// Reicht die Erkennung der Transienten an die Song Seite weiter (siehe
    /// [`TransientDetector`]). Ohne sie zeigt "Transienten anzeigen" nichts.
    pub fn set_transient_detector(
        &mut self,
        detector: Arc<dyn TransientDetector>,
        cx: &mut Context<Self>,
    ) {
        self.song_page
            .update(cx, |page, _| page.set_transient_detector(detector));
    }

    /// Setzt die Messung von CPU und RAM für die Titelleiste (siehe [`SystemLoad`]).
    pub fn set_system_load(&mut self, port: Rc<dyn SystemLoad>) {
        self.load = LoadPoll::new(port);
    }

    /// Setzt die Lautheit des Masters (siehe [`MasterLoudness`]). Der Vollbild Mixer liest sie
    /// nur, solange er offen ist. Ohne sie zeigt er "—".
    pub fn set_master_loudness(&mut self, port: Rc<dyn MasterLoudness>, cx: &mut Context<Self>) {
        self.loudness.set_port(port);
        self.show_loudness(cx);
    }

    /// Klick auf LUFS oder True Peak im Vollbild Mixer.
    fn reset_loudness(&mut self, cx: &mut Context<Self>) {
        if self.loudness.reset() {
            self.show_loudness(cx);
        }
    }

    /// Reicht den zuletzt gelesenen Stand der Lautheit an den Vollbild Mixer.
    fn show_loudness(&mut self, cx: &mut Context<Self>) {
        let shown = self.loudness.shown();
        self.full_mixer
            .update(cx, |mixer, cx| mixer.set_loudness(shown, cx));
        self.metering
            .update(cx, |metering, cx| metering.set_loudness(shown, cx));
    }

    /// Ob das Metering Panel gerade zu sehen ist und Pegel und Lautheit braucht.
    fn metering_visible(&self) -> bool {
        self.visible_bottom_tab() == Some(BottomTab::Metering)
    }

    /// Setzt den Empfänger für den Stand des Songs (siehe [`SongSink`]). Die app baut daraus
    /// den Wiedergabeplan. Der Empfänger bekommt beim nächsten Takt den aktuellen Stand.
    pub fn set_song_sink(&mut self, sink: Rc<dyn SongSink>) {
        self.song_feed.set_sink(sink);
    }

    /// Setzt die Schnittstelle für den Ladezustand der Audio Quellen (siehe [`ClipLoadPort`]).
    /// Ohne sie zeigt die Zeitleiste kein Laden und Play wartet nie.
    pub fn set_clip_load_port(&mut self, port: Rc<dyn ClipLoadPort>) {
        self.clip_loads.set_port(port);
    }

    /// Meldet den Stand des Songs, wenn sich Projekt, Tempo oder Schleifenbereich geändert
    /// haben, gedrosselt und nie während eines Zugs. Jede übernommene Änderung (Edit, Undo, Redo,
    /// Import, neues Projekt) läuft über [`SongPage::project_edited`] und zählt dort die
    /// Revision hoch, daran hängt der Schlüssel.
    fn publish_song(&mut self, now: Instant, cx: &mut Context<Self>) {
        let bpm = self.state.transport.bpm;
        let metronome = self.chrome.metronome;
        let click = self.chrome.click;
        self.sync_leads(cx);
        // Eine eingefrorene Spur gilt nur bei dem Tempo, bei dem sie entstand.
        self.song_page
            .update(cx, |page, cx| page.set_tempo(bpm, cx));
        let key = self.song_key(cx);
        let page = self.song_page.read(cx);
        let busy = page.is_dragging(cx);
        let running = self.state.transport.playing && !self.state.position_held();
        let playing = running.then_some(PlayPoint {
            tick: self.state.position,
            at: now,
        });
        // Vor dem Stand, der sie startet.
        for (from, to) in plugin_choice::take_copies() {
            self.plugin_instances.copy_state(from, &to);
        }
        self.song_feed.poll(key, busy, now, |revision| {
            let snapshot = page.song_snapshot(revision, bpm, metronome, click, cx);
            SongSnapshot {
                playing,
                ..snapshot
            }
        });
    }

    /// Audio Dateien sind importiert (ein Undo Schritt ist schon aufgezeichnet). Fragt je nach
    /// Auto BPM und gemerkter Antwort, erkennt gleich oder tut nichts (siehe [`decide`]).
    fn on_audio_imported(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let warp = self.prefs.warp_import();
        // Hat das Projekt schon Audio, gilt sein Tempo: die neuen Loops werden daran angepasst,
        // ohne Frage und ohne das Tempo zu ändern (ADR 0048, Nachtrag).
        let targets = self.song_page.read(cx).imported_clips();
        if warp && self.song_page.read(cx).has_audio_besides(&targets) {
            self.warp_imported(targets, cx);
            cx.notify();
            return;
        }
        // Ein selbst gewähltes Tempo bleibt, das Audio auch: ohne Frage und ohne Erkennung.
        if self.chrome.auto_bpm
            && let Some(message) = self.own_tempo_message(cx)
        {
            self.status = Some((message.into(), Instant::now()));
            cx.notify();
            return;
        }
        match decide(self.chrome.auto_bpm, self.prefs.bpm_answer()) {
            Decision::Ask => self.bpm_request = Some(paths.to_vec()),
            Decision::Detect => self.detect_tempo(paths, targets, warp, cx),
            Decision::Skip => {}
        }
        cx.notify();
    }

    /// Erkennt das Tempo der gerade importierten Dateien in einem Hintergrund Task (Dekodieren
    /// und Analyse dauern, die Oberfläche bleibt frei). Die erste Datei mit Tempo gewinnt, das
    /// Tempo wird danach als ein Edit gesetzt, zusammen mit der Ausrichtung der Clips `targets`
    /// auf den Takt (siehe [`Shell::finish_detect`]).
    ///
    /// Mit `warp` werden die übrigen Dateien der Ablage, deren Tempo abweicht, ans neue Tempo
    /// gedehnt (siehe [`crate::song::warp`]).
    fn detect_tempo(
        &mut self,
        paths: &[PathBuf],
        targets: Vec<ClipId>,
        warp: bool,
        cx: &mut Context<Self>,
    ) {
        let names = file_names(paths);
        self.status = Some((
            format!("Tempo wird erkannt: {}", names.join(", ")).into(),
            Instant::now(),
        ));
        let detector = self.detector.clone();
        let paths = paths.to_vec();
        let begun = self.begun(&targets, cx);
        let page = self.song_page.read(cx);
        let (beats_per_bar, jobs) = (page.bar_beats(), page.align_targets(&targets));
        let warp_targets = if warp {
            page.warp_targets(&targets)
        } else {
            Vec::new()
        };
        let work = cx.background_spawn(async move {
            let found = detect_with_beats(detector.as_ref(), &paths, beats_per_bar)?;
            let warps = plan_drop(
                detector.as_ref(),
                &warp_targets,
                found.bpm,
                beats_per_bar,
                Some(&found.path),
            );
            let jobs = without_stretched(jobs, &warps);
            let clips = beats_for_clips(
                detector.as_ref(),
                &jobs,
                found.bpm,
                beats_per_bar,
                Some((&found.path, found.bpm, found.beats)),
            );
            Some((found, clips, warps))
        });
        let epoch = self.song_page.read(cx).epoch();
        cx.spawn(async move |this, cx| {
            let found = work.await;
            // Schlägt das fehl, ist die Shell weg und es gibt nichts mehr zu setzen.
            this.update(cx, |shell, cx| {
                if shell.song_page.read(cx).epoch() == epoch {
                    shell.finish_detect(found, &names, &begun, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Befehl "Tempo erkennen": nimmt die Datei des gewählten Audio Clips der Song Seite, sonst
    /// die des ersten Audio Clips mit Datei. Gibt es keine, meldet die Statusleiste das.
    fn detect_tempo_of_selection(&mut self, cx: &mut Context<Self>) {
        match self.song_page.read(cx).tempo_source() {
            Some(path) => {
                let targets = self.song_page.read(cx).tempo_target_clips(&path);
                self.detect_tempo(&[path], targets, false, cx)
            }
            None => self.report_no_tempo_source(cx),
        }
    }

    /// Clip Menü "Clip an Projekt Tempo anpassen": schätzt das Tempo der Datei im Hintergrund
    /// (Vorgabe fürs Fenster, dazu ein Tempo aus dem Dateinamen) und öffnet dann das Fenster.
    fn begin_stretch(&mut self, clip: ClipId, name: &str, path: &PathBuf, cx: &mut Context<Self>) {
        self.status = Some(("Tempo des Clips wird geschätzt…".into(), Instant::now()));
        let detector = self.detector.clone();
        let file = file_names(std::slice::from_ref(path))
            .pop()
            .unwrap_or_default();
        let path = path.clone();
        let name = name.to_owned();
        let work = cx.background_spawn(async move { detector.detect(&path).ok() });
        let epoch = self.song_page.read(cx).epoch();
        cx.spawn(async move |this, cx| {
            let estimate = work.await;
            this.update(cx, |shell, cx| {
                if shell.song_page.read(cx).epoch() != epoch {
                    return;
                }
                shell.stretch_request = Some((clip, name, prefill_bpm(&file, estimate)));
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Öffnet das Fenster "Clip an Projekt Tempo anpassen" mit Fokus darin.
    fn open_stretch_dialog(
        &mut self,
        (clip, name, prefill): (ClipId, String, Option<f64>),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme;
        let dialog = cx.new(|cx| StretchDialog::new(&name, prefill, theme, cx));
        let sub = cx.subscribe_in(
            &dialog,
            window,
            move |shell, _dialog, event: &StretchDialogEvent, window, cx| {
                if shell.stretch_dialog.take().is_some() {
                    shell.restore_focus(window, cx);
                }
                if let StretchDialogEvent::Accept { source_bpm, algo } = *event {
                    let project_bpm = f64::from(shell.state.transport.bpm);
                    shell.song_page.update(cx, |page, cx| {
                        page.start_stretch(clip, source_bpm, project_bpm, algo, cx);
                    });
                }
                cx.notify();
            },
        );
        self.remember_focus(window, cx);
        let focus = dialog.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.stretch_dialog = Some((dialog, sub));
        cx.notify();
    }

    /// Meldet in der Statusleiste, dass es keine Audio Datei zum Erkennen gibt.
    fn report_no_tempo_source(&mut self, cx: &mut Context<Self>) {
        self.status = Some((NO_TEMPO_SOURCE.into(), Instant::now()));
        cx.notify();
    }

    /// Hält fest, wovon eine Auswertung der Clips `clips` ausgeht.
    fn begun(&self, clips: &[ClipId], cx: &App) -> Begun {
        Begun {
            bpm: self.state.transport.bpm,
            places: self.song_page.read(cx).clip_places(clips),
        }
    }

    /// Nimmt Clips aus, die der Nutzer seit `begun` selbst verschoben hat: sie werden nicht
    /// ausgerichtet, eine Dehnung lässt sie, wo sie sind. Gibt den Text dazu zurück.
    fn keep_moved(
        &self,
        begun: &Begun,
        clips: &mut Vec<ClipBeats>,
        warps: &mut [WarpItem],
        cx: &App,
    ) -> Option<String> {
        let moved = self.song_page.read(cx).moved_since(&begun.places);
        clips.retain(|c| !moved.contains(&c.clip));
        for item in warps.iter_mut().filter(|w| moved.contains(&w.clip)) {
            if let WarpPlan::Stretch { beats, .. } = &mut item.plan {
                *beats = None;
            }
        }
        match moved.len() {
            0 => None,
            1 => Some("Ein verschobener Clip bleibt, wo er liegt".to_owned()),
            n => Some(format!("{n} verschobene Clips bleiben, wo sie liegen")),
        }
    }

    /// Zweiter Teil von [`Shell::detect_tempo`] im UI Thread: setzt das Tempo (rückgängig
    /// machbar) und meldet, oder meldet, dass keine Datei ein Tempo hatte.
    fn finish_detect(
        &mut self,
        found: Option<(Detected, Vec<ClipBeats>, Vec<WarpItem>)>,
        names: &[String],
        begun: &Begun,
        cx: &mut Context<Self>,
    ) {
        let message = match found {
            Some((detected, ..)) if self.state.transport.bpm != begun.bpm => {
                let own = crate::transport::bpm_label(self.state.transport.bpm);
                let found = detected_message(detected.bpm, &detected.name);
                format!("{found}, dein Tempo {own} BPM bleibt")
            }
            Some((detected, mut clips, mut warps)) => {
                let kept = self.keep_moved(begun, &mut clips, &mut warps, cx);
                let bpm = f64::from((detected.bpm as f32).clamp(BPM_MIN, BPM_MAX));
                // Erst das Tempo, dann ausrichten: die Edits rechnen mit den Ticks danach.
                let audio = self
                    .song_page
                    .update(cx, |page, cx| page.change_tempo(bpm as f32, cx));
                let outcome = self
                    .song_page
                    .update(cx, |page, cx| page.apply_alignment(bpm, &clips, cx));
                match outcome.edit.clone() {
                    Some(edit) => self.state.set_bpm_and_align(bpm as f32, audio, edit),
                    None => self.state.set_bpm(bpm as f32, |_| audio),
                }
                self.forward_events(cx);
                let mut message = detected_message(bpm, &detected.name);
                if !clips.is_empty() {
                    let differing = differing_tempi(&clips, bpm);
                    message.push_str(". ");
                    message.push_str(&align_status(
                        outcome.aligned,
                        outcome.unsure,
                        &differing,
                        bpm,
                    ));
                }
                for text in self.start_warps(&warps, bpm, cx).into_iter().chain(kept) {
                    message.push_str(". ");
                    message.push_str(&text);
                }
                message
            }
            None => missing_message(names),
        };
        self.status = Some((message.into(), Instant::now()));
        cx.notify();
    }

    /// Stößt die Dehnung aller Clips mit [`WarpPlan::Stretch`] an (Hintergrund, je Clip ein
    /// Undo Schritt samt Ausrichtung) und gibt den Text für die Statusleiste zurück, `None`
    /// wenn nichts gedehnt wird.
    fn start_warps(
        &mut self,
        warps: &[WarpItem],
        bpm: f64,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        let mut count = 0;
        for item in warps {
            if let WarpPlan::Stretch { source_bpm, beats } = &item.plan {
                let (clip, source, beats) = (item.clip, *source_bpm, *beats);
                self.song_page.update(cx, |page, cx| {
                    page.start_stretch_aligned(clip, source, bpm, StretchAlgo::Beats, beats, cx);
                });
                count += 1;
            }
        }
        (count > 0).then(|| warp_message(count, bpm))
    }

    /// Loops einer Ablage in ein Projekt mit Audio: das Projekt Tempo bleibt, jede Datei mit
    /// abweichendem Tempo wird gedehnt, die übrigen am Takt ausgerichtet (siehe
    /// [`Shell::finish_warp`]).
    fn warp_imported(&mut self, targets: Vec<ClipId>, cx: &mut Context<Self>) {
        let begun = self.begun(&targets, cx);
        let page = self.song_page.read(cx);
        let (beats_per_bar, jobs) = (page.bar_beats(), page.align_targets(&targets));
        let warp_targets = page.warp_targets(&targets);
        let bpm = f64::from(self.state.transport.bpm);
        self.status = Some(("Loops werden ans Tempo angepasst…".into(), Instant::now()));
        let detector = self.detector.clone();
        let work = cx.background_spawn(async move {
            let warps = plan_drop(detector.as_ref(), &warp_targets, bpm, beats_per_bar, None);
            let jobs = without_stretched(jobs, &warps);
            let clips = beats_for_clips(detector.as_ref(), &jobs, bpm, beats_per_bar, None);
            (clips, warps)
        });
        let epoch = self.song_page.read(cx).epoch();
        cx.spawn(async move |this, cx| {
            let (mut clips, mut warps) = work.await;
            this.update(cx, |shell, cx| {
                if shell.song_page.read(cx).epoch() == epoch {
                    // Bei einem anderen Tempo passt das Ergebnis nicht mehr.
                    if shell.state.transport.bpm != begun.bpm {
                        shell.status = Some((TEMPO_CHANGED.into(), Instant::now()));
                        cx.notify();
                        return;
                    }
                    let kept = shell.keep_moved(&begun, &mut clips, &mut warps, cx);
                    shell.finish_warp(bpm, &clips, &warps, kept, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Zweiter Teil von [`Shell::warp_imported`] im UI Thread.
    fn finish_warp(
        &mut self,
        bpm: f64,
        clips: &[ClipBeats],
        warps: &[WarpItem],
        kept: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let outcome = self
            .song_page
            .update(cx, |page, cx| page.apply_alignment(bpm, clips, cx));
        if let Some(edit) = outcome.edit {
            self.state.set_bpm_and_align(bpm as f32, None, edit);
            self.forward_events(cx);
        }
        let texts: Vec<String> = self
            .start_warps(warps, bpm, cx)
            .into_iter()
            .chain(kept)
            .collect();
        let message = if texts.is_empty() {
            "Loops passen schon zum Projekt Tempo".to_owned()
        } else {
            texts.join(". ")
        };
        self.status = Some((message.into(), Instant::now()));
        cx.notify();
    }

    /// Befehl und Clip Menü "Auf Takt ausrichten": fragt die Schläge der Dateien bei dem Tempo
    /// der Transportleiste in einem Hintergrund Task und richtet danach aus (siehe
    /// [`Shell::finish_align`]).
    fn begin_align(&mut self, clips: &[ClipId], cx: &mut Context<Self>) {
        let begun = self.begun(clips, cx);
        let page = self.song_page.read(cx);
        let (beats_per_bar, jobs) = (page.bar_beats(), page.align_targets(clips));
        if jobs.is_empty() {
            self.status = Some((NO_TEMPO_SOURCE.into(), Instant::now()));
            cx.notify();
            return;
        }
        self.status = Some(("Takt wird erkannt…".into(), Instant::now()));
        let bpm = f64::from(self.state.transport.bpm);
        let detector = self.detector.clone();
        let work = cx.background_spawn(async move {
            beats_for_clips(detector.as_ref(), &jobs, bpm, beats_per_bar, None)
        });
        let epoch = self.song_page.read(cx).epoch();
        cx.spawn(async move |this, cx| {
            let mut found = work.await;
            this.update(cx, |shell, cx| {
                if shell.song_page.read(cx).epoch() == epoch {
                    if shell.state.transport.bpm != begun.bpm {
                        shell.status = Some((TEMPO_CHANGED.into(), Instant::now()));
                        cx.notify();
                        return;
                    }
                    shell.keep_moved(&begun, &mut found, &mut [], cx);
                    shell.finish_align(bpm, &found, cx);
                }
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    /// Zweiter Teil von [`Shell::begin_align`] im UI Thread: richtet aus (ein Undo Schritt) und
    /// meldet, auch den Hinweis auf "Clip an Projekt Tempo anpassen" bei anderem Tempo.
    fn finish_align(&mut self, bpm: f64, found: &[ClipBeats], cx: &mut Context<Self>) {
        let outcome = self
            .song_page
            .update(cx, |page, cx| page.apply_alignment(bpm, found, cx));
        if let Some(edit) = outcome.edit {
            self.state.record(edit);
        }
        let message = align_status(
            outcome.aligned,
            outcome.unsure,
            &differing_tempi(found, bpm),
            bpm,
        );
        self.status = Some((message.into(), Instant::now()));
        cx.notify();
    }

    /// Öffnet das Fenster "BPM automatisch erkennen?" mit Fokus darin. Ein schon offenes wird
    /// durch das neue ersetzt.
    fn open_bpm_dialog(
        &mut self,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme;
        let names = file_names(&paths);
        let dialog = cx.new(|cx| BpmDialog::new(&names, theme, cx));
        let sub = cx.subscribe_in(
            &dialog,
            window,
            move |shell, _dialog, event: &BpmDialogEvent, window, cx| {
                let BpmDialogEvent::Answer { answer, remember } = *event;
                shell.answer_bpm_dialog(answer, remember, &paths, window, cx);
            },
        );
        self.remember_focus(window, cx);
        let focus = dialog.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.bpm_dialog = Some((dialog, sub));
        cx.notify();
    }

    /// Antwort aus dem Fenster: merkt sie bei gesetztem Haken, schließt das Fenster und erkennt,
    /// wenn die Antwort "Erkennen" ist.
    fn answer_bpm_dialog(
        &mut self,
        answer: BpmAnswer,
        remember: bool,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(store) = answer_to_store(answer, remember) {
            self.prefs.set_bpm_answer(Some(store));
        }
        if self.bpm_dialog.take().is_some() {
            self.restore_focus(window, cx);
        }
        if answer == BpmAnswer::Detect {
            let targets = self.song_page.read(cx).imported_clips();
            let warp = self.prefs.warp_import();
            self.detect_tempo(paths, targets, warp, cx);
        }
        cx.notify();
    }

    /// Vergisst die gemerkte Antwort: beim nächsten Import fragt die Shell wieder.
    pub(crate) fn reset_bpm_answer(&mut self, cx: &mut Context<Self>) {
        self.prefs.set_bpm_answer(None);
        cx.notify();
    }

    /// Ablage im Arrangement. Auf der Song Seite legt sie Clips an (auf einer neuen Spur ab
    /// Takt 1, die Zeitleiste zielt genauer, wenn sie selbst die Ablage annimmt), sonst gibt es
    /// nur die Meldung in der Statusleiste.
    fn drop_on_arrangement(&mut self, paths: &[std::path::PathBuf], cx: &mut Context<Self>) {
        if self.page == Page::Song {
            let paths = paths.to_vec();
            self.song_page.update(cx, |page, cx| {
                page.import_files(paths, DropTarget::new_track(Tick::ZERO), cx);
            });
            return;
        }
        eprintln!("{}", crate::song::import::drop_log_line(paths.len()));
        let dropped = paths.iter().filter(|p| is_song_file(p)).count();
        self.status = Some((
            drop_message(dropped, paths.len().saturating_sub(dropped)).into(),
            Instant::now(),
        ));
        cx.notify();
    }

    /// Schaltet das Theme um und merkt die Wahl für den nächsten Start.
    pub(crate) fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let mode = self.mode.toggled();
        self.prefs.set_theme_mode(mode);
        self.set_theme_mode(mode, cx);
    }

    /// Setzt das Theme und gibt es an Step Grid, Browser und die übrigen Ansichten weiter.
    fn set_theme_mode(&mut self, mode: ThemeMode, cx: &mut Context<Self>) {
        self.mode = mode;
        self.theme = Theme::for_mode(self.mode);
        let theme = self.theme;
        self.grid.update(cx, |grid, cx| grid.set_theme(theme, cx));
        self.browser
            .update(cx, |browser, cx| browser.set_theme(theme, cx));
        self.song_page
            .update(cx, |page, cx| page.set_theme(theme, cx));
        self.beat_page
            .update(cx, |page, cx| page.set_theme(theme, cx));
        self.audio_settings.set_theme(theme, cx);
        if let Some((window, _)) = &self.settings {
            window.update(cx, |w, _| w.set_theme(theme));
        }
        self.mixer
            .update(cx, |mixer, cx| mixer.set_theme(theme, cx));
        self.full_mixer
            .update(cx, |mixer, cx| mixer.set_theme(theme, cx));
        self.piano
            .update(cx, |piano, cx| piano.set_theme(theme, cx));
        self.metering
            .update(cx, |metering, cx| metering.set_theme(theme, cx));
        self.chords
            .update(cx, |chords, cx| chords.set_theme(theme, cx));
        cx.notify();
    }

    /// Zeigt die Seite im Hauptbereich.
    /// Schließt auch den Vollbild Mixer, damit die gewählte Seite zu sehen ist.
    pub(crate) fn set_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.close_full_mixer(cx);
        if self.page != page {
            if self.page == Page::Song {
                self.song_page
                    .update(cx, |song, cx| song.finish_timeline_input(cx));
            }
            self.page = page;
            cx.notify();
        }
    }

    /// Wechselt zwischen Song und Beat Seite.
    /// Rechtsklick auf Tempo oder Taktart: öffnet das Popup und nimmt den Fokus, damit Escape
    /// es schließen kann.
    pub(crate) fn open_popup(
        &mut self,
        popup: TransportPopup,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.chrome.open_popup(popup);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// Wählt im Raster Popup einen Wert: gilt für Zeitleiste, Werkzeugleiste und Piano Roll.
    pub(crate) fn pick_grid(&mut self, snap: Snap, cx: &mut Context<Self>) {
        let snap = self.chrome.pick_grid(snap);
        self.song_page
            .update(cx, |page, cx| page.set_snap(snap, cx));
        cx.notify();
    }

    /// Wählt im Metronom Popup eine Lautstärke und merkt sie. Der Song Stand trägt sie zum Plan.
    pub(crate) fn pick_click_volume(&mut self, db: i8, cx: &mut Context<Self>) {
        if self.chrome.set_click_volume(db) {
            self.prefs.set_click_settings(self.chrome.click);
        }
        cx.notify();
    }

    /// Schaltet den Akzent des Metronoms um und merkt ihn.
    pub(crate) fn toggle_click_accent(&mut self, cx: &mut Context<Self>) {
        self.chrome.toggle_click_accent();
        self.prefs.set_click_settings(self.chrome.click);
        cx.notify();
    }

    /// Schaltet die Schleife um: der Schalter der Transportleiste, die Zeitleiste folgt.
    pub(crate) fn toggle_looping(&mut self, cx: &mut Context<Self>) {
        let on = !self.chrome.looping;
        self.set_looping(on, cx);
    }

    /// Schaltet Punch In und Out um. Der Bereich ist der Schleifenbereich der Zeitleiste, sie
    /// zeigt ihn dann in der Farbe der Aufnahme. Nur Zustand der Oberfläche, nicht im Projekt.
    pub(crate) fn toggle_punch(&mut self, cx: &mut Context<Self>) {
        self.chrome.punch = !self.chrome.punch;
        let on = self.chrome.punch;
        self.song_page.update(cx, |page, cx| page.set_punch(on, cx));
        // Beim Einschalten ohne Bereich ist der Standardbereich eben entstanden.
        self.sync_loop_range(cx);
        let text = if on {
            "Punch an: die Aufnahme läuft durch, der Clip gilt nur im Schleifenbereich"
        } else {
            "Punch aus"
        };
        self.status = Some((text.into(), Instant::now()));
        cx.notify();
    }

    /// Setzt die Schleife und gibt sie an die Zeitleiste weiter, die beim Einschalten ohne
    /// Bereich den Standardbereich anlegt.
    pub(crate) fn set_looping(&mut self, on: bool, cx: &mut Context<Self>) {
        self.forget_loop_take();
        self.chrome.looping = on;
        self.song_page
            .update(cx, |page, cx| page.set_looping(on, cx));
        // Erst den Bereich (beim Einschalten eventuell eben angelegt), dann der Schalter.
        self.sync_loop_range(cx);
        self.state.set_engine_loop(on);
        self.forward_events(cx);
        cx.notify();
    }

    /// Schaltet das Einrasten um, das Raster bleibt gemerkt.
    pub(crate) fn toggle_snap(&mut self, cx: &mut Context<Self>) {
        let current = self.song_page.read(cx).snap(cx);
        let snap = self.chrome.toggle_snap(current);
        self.song_page
            .update(cx, |page, cx| page.set_snap(snap, cx));
        cx.notify();
    }

    /// Öffnet den Vollbild Mixer oder schließt ihn und kehrt zur Seite darunter zurück.
    pub(crate) fn toggle_full_mixer(&mut self, cx: &mut Context<Self>) {
        if self.full_mixer_open {
            self.close_full_mixer(cx);
            return;
        }
        if self.page == Page::Song {
            self.song_page
                .update(cx, |song, cx| song.finish_timeline_input(cx));
        }
        self.full_mixer_open = true;
        // Der Mixer hat das Projekt schon (`sync_mixer`), Auswahl und Master folgen hier.
        let selected = self.song_page.read(cx).selected_track();
        let master = self.chrome.master_db;
        self.full_mixer.update(cx, |mixer, cx| {
            mixer.set_selected(selected, cx);
            mixer.set_master_db(master, cx);
        });
        cx.notify();
    }

    /// Schließt den Vollbild Mixer, falls er offen ist.
    pub(crate) fn close_full_mixer(&mut self, cx: &mut Context<Self>) {
        if std::mem::take(&mut self.full_mixer_open) {
            self.full_mixer.update(cx, |mixer, cx| {
                mixer.finish_rename(cx);
                mixer.close_menu(cx);
            });
            cx.notify();
        }
    }

    pub(crate) fn toggle_page(&mut self, cx: &mut Context<Self>) {
        self.set_page(self.page.toggled(), cx);
    }

    /// Öffnet die Befehlspalette mit Fokus darin, oder schließt sie, wenn sie offen ist.
    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.is_some() {
            self.close_palette(window, cx);
            return;
        }
        let theme = self.theme;
        let palette = cx.new(|cx| {
            let mut palette = Palette::new(default_registry(), cx);
            palette.set_theme(theme);
            palette
        });
        let sub = cx.subscribe_in(
            &palette,
            window,
            |shell, _palette, event: &PaletteEvent, window, cx| {
                shell.close_palette(window, cx);
                if let PaletteEvent::Run(id) = event {
                    shell.run_command(*id, cx);
                }
            },
        );
        self.remember_focus(window, cx);
        let focus = palette.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.palette = Some((palette, sub));
        cx.notify();
    }

    /// Schließt die Palette und gibt den Fokus an die Shell zurück.
    fn close_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.palette.take().is_some() {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

    /// Öffnet die Übersicht der Tastenkürzel mit Fokus darin, oder schließt sie, wenn sie offen
    /// ist.
    fn toggle_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcuts.is_some() {
            self.close_shortcuts(window, cx);
            return;
        }
        // Die Palette würde sonst unter der Übersicht offen bleiben.
        self.close_palette(window, cx);
        let theme = self.theme;
        let overlay = cx.new(|cx| ShortcutsOverlay::new(&default_registry(), theme, cx));
        let sub = cx.subscribe_in(
            &overlay,
            window,
            |shell, _overlay, _event: &ShortcutsEvent, window, cx| {
                shell.close_shortcuts(window, cx);
            },
        );
        self.remember_focus(window, cx);
        let focus = overlay.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.shortcuts = Some((overlay, sub));
        cx.notify();
    }

    /// Öffnet das Einstellungsfenster mit Fokus darin, oder schließt es, wenn es offen ist.
    fn toggle_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.is_some() {
            self.close_settings(window, cx);
            return;
        }
        // Palette und Übersicht würden sonst unter dem Fenster offen bleiben.
        self.close_palette(window, cx);
        self.close_shortcuts(window, cx);
        let (theme, prefs, plugins) = (self.theme, self.prefs.clone(), self.plugin_port.clone());
        let view = cx.new(|cx| SettingsWindow::new(prefs, plugins, theme, cx));
        let sub = cx.subscribe_in(
            &view,
            window,
            |shell, _view, event: &SettingsEvent, window, cx| match event {
                SettingsEvent::Dismiss => shell.close_settings(window, cx),
                SettingsEvent::Changed(change) => shell.on_setting_changed(change, cx),
                SettingsEvent::OpenAudio => {
                    shell.close_settings(window, cx);
                    shell.run_command(AUDIO_SETTINGS, cx);
                }
            },
        );
        self.remember_focus(window, cx);
        let focus = view.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.settings = Some((view, sub));
        cx.notify();
    }

    /// Schließt das Einstellungsfenster und gibt den Fokus an die Shell zurück.
    fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings.take().is_some() {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

    /// Wendet einen Wert aus dem Einstellungsfenster sofort an (gespeichert ist er schon).
    fn on_setting_changed(&mut self, change: &Change, cx: &mut Context<Self>) {
        match change {
            Change::Theme(mode) => self.set_theme_mode(*mode, cx),
            Change::AutoBpm(on) => self.chrome.auto_bpm = *on,
            // Die gemerkte Antwort liest die Shell bei jedem Import aus dem Speicher.
            Change::BpmAnswer(_) | Change::WarpImport(_) => {}
            Change::Grid(grid) => {
                if self.song_page.read(cx).snap(cx) == Snap::Off {
                    self.chrome.remember_grid(*grid);
                } else {
                    self.pick_grid(*grid, cx);
                }
            }
            Change::SnapOn(on) => {
                if *on != (self.song_page.read(cx).snap(cx) != Snap::Off) {
                    self.toggle_snap(cx);
                }
            }
            Change::RemoveFavorite(_) => self
                .browser
                .update(cx, |browser, cx| browser.reload_favorites(cx)),
            Change::AudioLog(minutes) => self.state.set_audio_log(*minutes),
            // Das Fenster scannt selbst neu, die Shell hat nichts anzuwenden.
            Change::AddPluginDir(_) | Change::RemovePluginDir(_) => {}
        }
        cx.notify();
    }

    /// Schließt die Übersicht und gibt den Fokus an die Shell zurück.
    fn close_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcuts.take().is_some() {
            self.restore_focus(window, cx);
            cx.notify();
        }
    }

    /// Setzt die Master Lautstärke auf `db` und meldet sie der Engine. Bedienung, kein Edit:
    /// nichts davon kommt in die Undo Historie.
    pub(crate) fn set_master_db(&mut self, db: f32, cx: &mut Context<Self>) {
        let cmd = self.chrome.set_master_db(db);
        self.send_volume(cmd, cx);
    }

    /// Setzt die Master Lautstärke aus der Mausposition `x` auf der Reglerbahn.
    pub(crate) fn set_master_db_at(&mut self, x: f32, cx: &mut Context<Self>) {
        let cmd = self.chrome.set_master_db_at(x);
        self.send_volume(cmd, cx);
    }

    /// Ein Mausrad Schritt auf dem Lautstärkeregler.
    pub(crate) fn nudge_master_db(&mut self, up: bool, cx: &mut Context<Self>) {
        let cmd = self.chrome.nudge_master_db(up);
        self.send_volume(cmd, cx);
    }

    fn send_volume(&mut self, cmd: Option<Command>, cx: &mut Context<Self>) {
        let master = self.chrome.master_db;
        if cmd.is_some() {
            // Vor dem Wert: der Override der Master Lane geht zuerst an die Engine.
            self.rec_control(AutoTarget::MasterVolume, record::level_frac(master), cx);
        }
        self.full_mixer
            .update(cx, |mixer, cx| mixer.set_master_db(master, cx));
        // Die Master Zeile der Spurliste zeigt denselben Pegel.
        self.song_page
            .update(cx, |page, cx| page.set_master_db(master, cx));
        if let Some(cmd) = cmd {
            self.state.send_command(cmd);
            self.forward_events(cx);
        }
        cx.notify();
    }

    /// Setzt die Angaben zum Audio Gerät, die die Titelleiste zeigt.
    pub fn set_audio_info(&mut self, audio: AudioInfo, cx: &mut Context<Self>) {
        self.chrome.audio = audio;
        cx.notify();
    }

    /// Reicht die Verbindung zum Audio System an das Fenster Audio Einstellungen weiter. Ohne
    /// sie meldet das Fenster, dass kein Audio System angebunden ist.
    pub fn set_audio_devices(&mut self, devices: Rc<dyn AudioDevices>) {
        self.audio_settings.set_devices(devices);
    }

    /// Fragt das Audio System ab: neue Angaben gehen in die Titelleiste, Meldungen in die
    /// Statusleiste.
    fn poll_audio_settings(&mut self, cx: &mut Context<Self>) {
        let update = self.audio_settings.poll(cx);
        if let Some(info) = update.info {
            self.chrome.audio = info;
            cx.notify();
        }
        if let Some(text) = update.notices.into_iter().last() {
            self.status = Some((text.into(), Instant::now()));
            cx.notify();
        }
    }

    /// Führt den Befehl zur Kennung aus. Unbekannte Kennungen tun nichts.
    pub(crate) fn run_command(&mut self, id: CommandId, cx: &mut Context<Self>) {
        match id {
            TRANSPORT_TOGGLE_PLAY => self.toggle_play(cx),
            TRANSPORT_PLAY => self.play(cx),
            TRANSPORT_PAUSE => self.pause(cx),
            TRANSPORT_STOP => self.stop(cx),
            TRANSPORT_TOGGLE_LOOP => self.toggle_looping(cx),
            TRANSPORT_TOGGLE_PUNCH => self.toggle_punch(cx),
            VIEW_TOGGLE_THEME => self.toggle_theme(cx),
            VIEW_PAGE_SONG => self.set_page(Page::Song, cx),
            VIEW_PAGE_BEAT => self.set_page(Page::Beat, cx),
            VIEW_TOGGLE_PAGE => self.toggle_page(cx),
            // Geöffnet wird beim nächsten Zeichnen, dort gibt es das Fenster für den Fokus.
            AUDIO_SETTINGS => {
                self.audio_settings.request_open();
                cx.notify();
            }
            // Geöffnet wird beim nächsten Zeichnen, dort gibt es das Fenster für den Fokus.
            SETTINGS_OPEN => {
                self.settings_requested = true;
                cx.notify();
            }
            HELP_SHORTCUTS => {
                self.shortcuts_requested = true;
                cx.notify();
            }
            TRACK_ADD_SEND => self
                .song_page
                .update(cx, |page, cx| page.add_send_track(cx)),
            TRACK_ADD_AUDIO => self
                .song_page
                .update(cx, |page, cx| page.add_track(TrackKind::Audio, cx)),
            TRACK_ADD_MIDI => self
                .song_page
                .update(cx, |page, cx| page.add_track(TrackKind::Midi, cx)),
            TRACK_COLLAPSE_ALL => self
                .song_page
                .update(cx, |page, cx| page.set_all_collapsed(true, cx)),
            TRACK_EXPAND_ALL => self
                .song_page
                .update(cx, |page, cx| page.set_all_collapsed(false, cx)),
            EDIT_MODE_GRID | EDIT_MODE_SLIP | EDIT_MODE_SHUFFLE | EDIT_MODE_SPOT => {
                let mode = match id {
                    EDIT_MODE_SLIP => EditMode::Slip,
                    EDIT_MODE_SHUFFLE => EditMode::Shuffle,
                    EDIT_MODE_SPOT => EditMode::Spot,
                    _ => EditMode::Grid,
                };
                self.song_page
                    .update(cx, |page, cx| page.set_edit_mode(mode, cx));
            }
            EDIT_CUT if self.page == Page::Song => {
                self.song_page.update(cx, |page, cx| page.cut_clips(cx))
            }
            EDIT_COPY if self.page == Page::Song => {
                self.song_page.update(cx, |page, cx| page.copy_clips(cx))
            }
            EDIT_PASTE if self.page == Page::Song => {
                self.song_page.update(cx, |page, cx| page.paste_clips(cx))
            }
            EDIT_SPOT_CLIP if self.page == Page::Song => {
                self.song_page.update(cx, |page, cx| page.spot_selected(cx))
            }
            VIEW_TOGGLE_FOLLOW => self.song_page.update(cx, |page, cx| page.toggle_follow(cx)),
            VIEW_TOGGLE_OVERVIEW => {
                let on = !self.song_page.read(cx).overview_on();
                self.prefs.set_overview_strip(on);
                self.song_page
                    .update(cx, |page, cx| page.set_overview(on, cx));
            }
            VIEW_TOGGLE_TRANSIENTS if self.page == Page::Song => self
                .song_page
                .update(cx, |page, cx| page.toggle_transients(cx)),
            VIEW_TOGGLE_CHORD_TRACK if self.page == Page::Song => self
                .song_page
                .update(cx, |page, cx| page.toggle_chord_lane(cx)),
            VIEW_TOGGLE_TEMPO_TRACK if self.page == Page::Song => self
                .song_page
                .update(cx, |page, cx| page.toggle_tempo_lane(cx)),
            EDIT_SPLIT_TRANSIENTS if self.page == Page::Song => self
                .song_page
                .update(cx, |page, cx| page.split_at_transients(cx)),
            EDIT_QUANTIZE_AUDIO if self.page == Page::Song => self
                .song_page
                .update(cx, |page, cx| page.quantize_audio(cx)),
            VIEW_FIT_ALL => self.song_page.update(cx, |page, cx| page.zoom_fit_all(cx)),
            VIEW_FIT_SELECTION => self
                .song_page
                .update(cx, |page, cx| page.zoom_fit_selection(cx)),
            MARKER_ADD => self.song_page.update(cx, |page, cx| page.add_marker(cx)),
            MARKER_PREV => self
                .song_page
                .update(cx, |page, cx| page.seek_prev_marker(cx)),
            MARKER_NEXT => self
                .song_page
                .update(cx, |page, cx| page.seek_next_marker(cx)),
            EDIT_ALIGN_TO_BEAT if self.page == Page::Song => {
                self.song_page.update(cx, |page, cx| page.align_to_beat(cx))
            }
            TOOLS_DETECT_TEMPO => self.detect_tempo_of_selection(cx),
            TOOLS_SAVE_AUDIO_LOG => self.save_audio_log(cx),
            EDIT_CAPTURE_MIDI => self.capture_midi(cx),
            RECORD_MASTER_TOGGLE => self.toggle_record_master(cx),
            FILE_LOAD_DEMO => self.file_command(FileCommand::Demo, cx),
            FILE_NEW_PROJECT => self.file_command(FileCommand::New, cx),
            FILE_OPEN => self.file_command(FileCommand::Open(None), cx),
            FILE_SAVE => self.file_command(FileCommand::Save, cx),
            FILE_SAVE_AS => self.file_command(FileCommand::SaveAs, cx),
            FILE_EXPORT => self.request_export(cx),
            FILE_IMPORT_MIDI => self.request_midi_import(cx),
            FILE_EXPORT_MIDI => self.request_midi_export(cx),
            // Die Spurbefehle wirken auf die gewählte Spur der Song Seite.
            TRACK_RENAME if self.page == Page::Song => self
                .song_page
                .update(cx, |page, cx| page.rename_selected(cx)),
            TRACK_DUPLICATE if self.page == Page::Song => self
                .song_page
                .update(cx, |page, cx| page.duplicate_selected(cx)),
            TRACK_SETTINGS if self.page == Page::Song => self
                .song_page
                .update(cx, |page, cx| page.open_settings_selected(cx)),
            TRACK_DELETE if self.page == Page::Song => self
                .song_page
                .update(cx, |page, cx| page.delete_selected(cx)),
            EDIT_UNDO => self.undo(cx),
            EDIT_REDO => self.redo(cx),
            VIEW_TOGGLE_LEFT_DOCK => self.toggle_dock(DockSide::Left, cx),
            VIEW_TOGGLE_RIGHT_DOCK => self.toggle_dock(DockSide::Right, cx),
            VIEW_TOGGLE_BOTTOM_DOCK => self.toggle_dock(DockSide::Bottom, cx),
            MIXER_RESET_CLIPS => self.mixer.update(cx, |mixer, cx| mixer.reset_all_clips(cx)),
            VIEW_MIXER => self.show_bottom_tab(BottomTab::Mixer, cx),
            VIEW_MIXER_FULL => self.toggle_full_mixer(cx),
            VIEW_PIANO_ROLL => self.show_bottom_tab(BottomTab::PianoRoll, cx),
            VIEW_HISTORY => self.show_bottom_tab(BottomTab::History, cx),
            VIEW_METERING => {
                ensure_tab(&mut self.docks, &mut self.bottom_tab, BottomTab::Metering);
                cx.notify();
            }
            VIEW_CHORDS => {
                ensure_tab(&mut self.docks, &mut self.bottom_tab, BottomTab::Chords);
                self.sync_chords(cx);
                cx.notify();
            }
            VIEW_TOGGLE_GHOSTS => self.piano.update(cx, |piano, cx| piano.toggle_ghosts(cx)),
            EDIT_TOGGLE_SCALE_LOCK => {
                self.piano
                    .update(cx, |piano, cx| piano.toggle_scale_lock(cx));
            }
            EDIT_SNAP_TO_SCALE => self.piano.update(cx, |piano, cx| piano.snap_to_scale(cx)),
            _ => {}
        }
    }

    /// Blendet das Dock der Seite ein oder aus.
    pub(crate) fn toggle_dock(&mut self, side: DockSide, cx: &mut Context<Self>) {
        self.docks.toggle(side);
        cx.notify();
    }

    /// Zeigt den Reiter im unteren Dock, oder blendet das Dock aus, wenn er schon sichtbar ist.
    fn show_bottom_tab(&mut self, tab: BottomTab, cx: &mut Context<Self>) {
        show_tab(&mut self.docks, &mut self.bottom_tab, tab);
        cx.notify();
    }

    /// Zeigt die Piano Roll im unteren Dock (nie ausblenden) und gibt ihr den Tastaturfokus.
    fn open_piano_roll(&mut self, cx: &mut Context<Self>) {
        ensure_tab(&mut self.docks, &mut self.bottom_tab, BottomTab::PianoRoll);
        self.piano.update(cx, |piano, cx| piano.request_focus(cx));
    }

    /// Sagt der Song Seite, welchen Spuren Tune folgt, wenn sich Regler oder Projekt geändert haben.
    fn sync_leads(&mut self, cx: &mut Context<Self>) {
        let page = self.song_page.read(cx);
        let key = (self.effects.values().revision(), page.revision());
        if self.leads_key == Some(key) {
            return;
        }
        self.leads_key = Some(key);
        let leads = Leads::read(page.project(), self.effects.values());
        self.song_page
            .update(cx, |page, cx| page.set_leads(leads, cx));
    }

    /// Gibt dem Mixer den Stand der Song Seite, aber nur, wenn sich das Projekt geändert hat.
    /// Die Seite zeichnet oft neu (Abspielkopf), eine Kopie des Projekts kostet mehr.
    fn sync_mixer(&mut self, cx: &mut Context<Self>) {
        let revision = self.song_page.read(cx).revision();
        if self.mixer_revision == Some(revision) {
            return;
        }
        self.mixer_revision = Some(revision);
        let project = Arc::new(self.song_page.read(cx).project().clone());
        self.mixer
            .update(cx, |mixer, cx| mixer.set_project(project.clone(), cx));
        self.full_mixer
            .update(cx, |mixer, cx| mixer.set_project(project.clone(), cx));
        self.metering
            .update(cx, |metering, cx| metering.set_project(project, cx));
    }

    /// Gibt dem Vollbild Mixer die gewählte Spur der Spurliste. Zeichnet nur bei Änderung neu.
    /// Meldet der Engine, welche scharfen Spuren mit "I" mitgehört werden, und zeigt dem Mixer
    /// die Schalter. Nur Änderungen gehen hinaus.
    /// Schaltet "I" der Spur um (aus Spurkopf, Dock Mixer oder Voll Mixer) und meldet es allen.
    pub(crate) fn toggle_monitor(&mut self, track: TrackId, cx: &mut Context<Self>) {
        self.monitor.toggle(track);
        self.sync_monitor(cx);
    }

    fn sync_monitor(&mut self, cx: &mut Context<Self>) {
        self.sync_inputs(cx);
        let changes = self.monitor.changes(self.song_page.read(cx).project());
        for (track, on) in changes {
            self.state.set_monitor(track, on);
        }
        let on = self.monitor.on_set().clone();
        self.full_mixer
            .update(cx, |mixer, cx| mixer.set_monitored(&on, cx));
        self.mixer
            .update(cx, |mixer, cx| mixer.set_monitored(&on, cx));
        self.song_page
            .update(cx, |page, cx| page.set_monitored(&on, cx));
    }

    fn sync_full_mixer_selection(&mut self, cx: &mut Context<Self>) {
        let selected = self.song_page.read(cx).selected_track();
        self.full_mixer
            .update(cx, |mixer, cx| mixer.set_selected(selected, cx));
    }

    /// Gibt dem Inspektor des Vollbild Mixers die Effektwerte der gewählten Spur, nur solange
    /// der Mixer offen ist und nur, wenn sich Werte, Auswahl oder Projekt geändert haben.
    fn sync_full_mixer_fx(&mut self, cx: &mut Context<Self>) {
        if !self.full_mixer_open {
            return;
        }
        let page = self.song_page.read(cx);
        let selected = page.selected_track();
        let key = (self.effects.values().revision(), selected, page.revision());
        if self.full_mixer_fx == Some(key) {
            return;
        }
        self.full_mixer_fx = Some(key);
        let track = selected.and_then(|id| page.project().track(id));
        let snapshot = FxSnapshot::of_track(track, self.effects.values());
        self.full_mixer
            .update(cx, |mixer, cx| mixer.set_inspector_fx(snapshot, cx));
    }

    /// Wendet eine Änderung aus dem Mixer über die Song Seite an und zeichnet sie auf.
    pub(crate) fn apply_mixer(&mut self, event: &MixerEvent, cx: &mut Context<Self>) {
        if let MixerEvent::MidiMenu { target, at } = *event {
            self.open_midi_menu(target, at, cx);
            return;
        }
        // Pegel, Pan, Send und Mute sind Regler für die Aufnahme von Automation, vor dem Wert.
        self.rec_mixer_event(event, cx);
        if let MixerEvent::FxDrop { target, drag, ctrl } = event {
            let plan =
                crate::fxdrop::plan_drop(self.song_page.read(cx).project(), drag, *target, *ctrl);
            let copied = self.dragged_values(drag, cx);
            for step in &plan {
                self.apply_mixer(step, cx);
                self.fill_copy(step, copied.as_ref(), cx);
            }
            return;
        }
        if let MixerEvent::ToggleMonitor { track } = *event {
            self.toggle_monitor(track, cx);
            return;
        }
        if let MixerEvent::InputMenu { track, at } = *event {
            self.open_input_menu(track, at, cx);
            return;
        }
        if let MixerEvent::OpenEffect { track, slot } = *event {
            // Das Fenster entsteht beim nächsten Zeichnen, dort gibt es das gpui Fenster.
            self.effects.request((InsertOwner::Track(track), slot));
            cx.notify();
            return;
        }
        if let MixerEvent::OpenChains { owner, at } = *event {
            self.request_chains(owner, at, cx);
            return;
        }
        if let MixerEvent::OpenMasterEffect { slot } = *event {
            self.effects.request((InsertOwner::Master, slot));
            cx.notify();
            return;
        }
        if let MixerEvent::Select { track } = *event {
            self.song_page
                .update(cx, |page, cx| page.select_track(Some(track), cx));
            return;
        }
        // Duplizieren und Löschen laufen über die Song Seite, mit ihrem Undo und ihrer Auswahl.
        if let MixerEvent::Duplicate { track } = *event {
            self.song_page
                .update(cx, |page, cx| page.duplicate_track(track, cx));
            return;
        }
        if let MixerEvent::Delete { track } = *event {
            self.song_page
                .update(cx, |page, cx| page.delete_track(track, cx));
            return;
        }
        let Some(edit) = MixerEdit::from_event(self.song_page.read(cx).project(), event) else {
            return;
        };
        self.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| edit.apply_project(p))
        });
        match edit {
            MixerEdit::Volume(e) => self.state.record(e),
            MixerEdit::Pan(e) => self.state.record(e),
            MixerEdit::Flag(e) => self.state.record(e),
            MixerEdit::Insert(e) => self.state.record(e),
            MixerEdit::Rename(e) => self.state.record(TrackManageEdit::Rename(e)),
            MixerEdit::Color(e) => self.state.record(e),
            MixerEdit::Send(e) => self.state.record(e),
            MixerEdit::Reorder(e) => {
                self.move_effects(e.slot_order(true), cx);
                self.state.record(e);
            }
            MixerEdit::MoveEffect(e) => self.state.record(e),
            MixerEdit::Master(e) => self.state.record(e),
            MixerEdit::Output(e) => self.state.record(e),
            MixerEdit::Input(e) => self.state.record(e),
        }
        match *event {
            MixerEvent::Insert {
                track,
                slot,
                choice: InsertChoice::Effect(_),
            } => self.show_inserted((InsertOwner::Track(track), slot), cx),
            MixerEvent::MasterInsert {
                slot,
                choice: InsertChoice::Effect(_),
            } => self.show_inserted((InsertOwner::Master, slot), cx),
            _ => {}
        }
        cx.notify();
    }

    /// Legt den Bypass des Effekts im Platz `key` um, ein Undo Schritt wie in der Spurliste.
    pub(crate) fn effect_bypass(&mut self, key: Key, cx: &mut Context<Self>) {
        let InsertOwner::Track(track) = key.0 else {
            self.apply_mixer(&MixerEvent::MasterBypass { slot: key.1 }, cx);
            return;
        };
        let edit = inserts::bypass_edit(self.song_page.read(cx).project(), track, key.1);
        if let Some(edit) = edit {
            self.apply_slot_edit(edit, cx);
        }
    }

    /// Legt ein Kabel des Plugins im Platz `key` auf eine andere Spur, ein Undo Schritt.
    pub(crate) fn wire_plugin(
        &mut self,
        key: Key,
        list: PluginList,
        other: Option<TrackId>,
        cx: &mut Context<Self>,
    ) {
        let InsertOwner::Track(track) = key.0 else {
            return;
        };
        let project = self.song_page.read(cx).project();
        if let Some(edit) = cable_edit(project, track, key.1, list, other) {
            self.apply_slot_edit(edit, cx);
        }
    }

    /// Entfernt den Effekt im Platz `key`, ein Undo Schritt. Das Fenster schließt beim nächsten
    /// Zeichnen, weil der Platz dann leer ist.
    pub(crate) fn effect_remove(&mut self, key: Key, cx: &mut Context<Self>) {
        let InsertOwner::Track(track) = key.0 else {
            let event = MixerEvent::MasterInsert {
                slot: key.1,
                choice: InsertChoice::Remove,
            };
            self.apply_mixer(&event, cx);
            return;
        };
        let edit = inserts::remove_edit(self.song_page.read(cx).project(), track, key.1);
        if let Some(edit) = edit {
            self.apply_slot_edit(edit, cx);
        }
    }

    /// Ein Regler eines Effektfensters hat einen neuen Wert: die Fenster merken ihn, die Engine
    /// bekommt ihn, wenn er sich geändert hat.
    pub(crate) fn set_effect_param(
        &mut self,
        key: Key,
        kind: FxKind,
        index: usize,
        value: f32,
        cx: &mut Context<Self>,
    ) {
        if let Some(value) = self.effects.set_param(key, kind, index, value, cx) {
            self.rec_insert(key, kind, index, value, cx);
            self.state.set_insert_param(key, kind, index, value);
        }
    }

    /// Gleicht den Abgriff der Engine mit dem obersten offenen EQ Fenster ab und gibt dessen
    /// Kurve das neue Spektrum. Ohne offenes EQ Fenster ist der Abgriff aus und nichts rechnet
    /// (ADR 0050).
    fn sync_spectrum(&mut self, dt: f32, cx: &mut Context<Self>) {
        let wanted = self.effects.spectrum_key();
        if wanted != self.analyzed {
            if let Some(old) = self.analyzed {
                self.effects.clear_spectrum(old, cx);
            }
            self.analyzed = wanted;
            self.state.set_analyzer(wanted);
        }
        if let Some(key) = wanted {
            let frame = self.state.poll_spectrum();
            self.effects.tick_spectrum(key, frame.as_ref(), dt, cx);
        }
    }

    /// Ein Regler im Inspektor des Vollbild Mixers hat einen neuen Wert: wie im Effektfenster,
    /// dazu folgt der Regler eines offenen Fensters.
    pub(crate) fn set_inspector_param(
        &mut self,
        key: Key,
        kind: FxKind,
        index: usize,
        value: f32,
        cx: &mut Context<Self>,
    ) {
        let changed = self
            .effects
            .set_param_from_inspector(key, kind, index, value, cx);
        if let Some(value) = changed {
            self.rec_insert(key, kind, index, value, cx);
            self.state.set_insert_param(key, kind, index, value);
        }
    }

    /// Setzt die Regler eines Effektfensters zurück, auch in der Engine.
    pub(crate) fn reset_effect_params(&mut self, key: Key, cx: &mut Context<Self>) {
        if let Some(kind) = self.effects.reset_params(key, cx) {
            self.state.reset_insert_params(key, kind);
        }
    }

    /// Wendet einen Platz Edit über die Song Seite an und zeichnet ihn auf.
    fn apply_slot_edit(&mut self, edit: SetSlotEdit, cx: &mut Context<Self>) {
        self.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| edit.apply_project(p))
        });
        self.state.record(edit);
        cx.notify();
    }

    /// Öffnet vorgemerkte Spur Einstellungsfenster und schließt die, deren Spur weg ist
    /// (gelöscht, auch per Undo).
    fn sync_track_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for track in self.track_settings.take_requests() {
            if self.song_page.read(cx).project().track(track).is_some() {
                self.track_settings.open(track, window, cx);
            }
        }
        let closed = self
            .track_settings
            .close_stale(self.song_page.read(cx).project());
        if !closed.is_empty() {
            let focus = self.focus.clone();
            self.track_settings.after_close(&closed, &focus, window, cx);
        }
    }

    /// Die Angaben zu den offenen Spur Einstellungsfenstern, in Zeichenreihenfolge.
    fn track_settings_infos(&self, cx: &Context<Self>) -> Vec<TrackSettingsInfo> {
        let page = self.song_page.read(cx);
        let monitored = self.monitor.on_set();
        self.track_settings
            .tracks()
            .iter()
            .filter_map(|&t| {
                settings_info(page.project(), t, page.is_frozen(t), monitored.contains(&t))
            })
            .collect()
    }

    /// Friert die Spur ein oder taut sie auf, wie im Kontextmenü des Spurkopfs.
    pub(crate) fn settings_freeze(&mut self, track: TrackId, frozen: bool, cx: &mut Context<Self>) {
        self.song_page.update(cx, |page, cx| {
            if frozen {
                page.unfreeze(track, cx);
            } else {
                page.request_freeze(track, cx);
            }
        });
    }

    /// Öffnet vorgemerkte Effektfenster und schließt die, deren Platz leer wurde.
    fn sync_effects(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(key) = self.effects.take_request() {
            let filled = effect_logic::info(self.song_page.read(cx).project(), key).is_some();
            if filled {
                self.effects.open(key, window, cx);
            }
        }
        // Liegt im Platz ein anderer Effekt, passt die Liste seiner Presets nicht mehr.
        if let Some((key, kind)) = self.effects.preset_target()
            && self.effect_at(key, cx).map(|(_, k)| k) != Some(kind)
        {
            self.effects.close_presets(window, cx);
        }
        let lost = self.prune_effects(cx);
        self.state.history.keep_for_undo(lost);
        let closed = self.effects.close_stale(self.song_page.read(cx).project());
        if !closed.is_empty() {
            let focus = self.focus.clone();
            self.effects.after_close(&closed, &focus, window, cx);
        }
    }

    /// Die Angaben zu den offenen Effektfenstern, in Zeichenreihenfolge.
    fn effect_infos(&self, cx: &Context<Self>) -> Vec<(Key, EffectInfo)> {
        let page = self.song_page.read(cx);
        let (project, frozen) = (page.project(), page.frozen_ids());
        self.effects
            .keys()
            .iter()
            .filter_map(|&k| {
                let mut info = effect_logic::info(project, k)?;
                info.wiring = Wiring::of(project, k, frozen);
                Some((k, info))
            })
            .collect()
    }

    /// Gibt der Piano Roll den gewählten Clip, seine Spurfarbe, das Raster und die Ghost Notes,
    /// aber nur, wenn
    /// sich Projekt, Auswahl oder Raster geändert haben.
    fn sync_piano(&mut self, cx: &mut Context<Self>) {
        let page = self.song_page.read(cx);
        let key = (page.revision(), page.selected(), page.snap(cx));
        if self.piano_key == Some(key) {
            return;
        }
        self.piano_key = Some(key);
        let project = page.project();
        let chosen = selected_clip(project, key.1);
        let meter = chosen
            .as_ref()
            .map(|(_, clip, _)| clip_meter(project, clip));
        // Strum rechnet Millisekunden mit der Tempo Karte am Ort des Clips um.
        let tempo = project.tempo_map.clone();
        // Noten der anderen MIDI Clips im selben Zeitraum, blass unter den eigenen.
        let ghosts = chosen.as_ref().map_or_else(Vec::new, |(track, clip, _)| {
            ghosts::collect(project, *track, clip.id)
        });
        self.piano.update(cx, |piano, cx| {
            piano.set_tempo_map(&tempo);
            piano.set_ghost_notes(ghosts, cx);
            if let Some(meter) = meter {
                piano.set_grid(key.2, meter, cx);
            }
            piano.set_track_color(chosen.as_ref().map(|(_, _, color)| *color), cx);
            piano.set_clip(chosen.map(|(track, clip, _)| (track, clip)), cx);
        });
    }

    /// Spielt eine live gespielte Note auf der Ziel Spur (ADR 0045): die Spur der geöffneten
    /// Piano Roll, sonst die gewählte MIDI Spur.
    fn play_live_note(&mut self, pitch: u8, velocity: u8, cx: &mut Context<Self>) {
        let page = self.song_page.read(cx);
        let target = target_of(
            page.project(),
            self.piano.read(cx).open_track(),
            page.selected_track(),
        );
        let msgs = self
            .live
            .note(self.song_page.read(cx).project(), target, pitch, velocity);
        for msg in msgs {
            self.state.live_note(msg);
        }
    }

    /// Meldet der Engine das Ziel des MIDI Eingangs (bei Änderung) und nimmt die Noten, die er
    /// gespielt hat, in den Erfassen Ring auf (ADR 0045, ADR 0044).
    fn sync_midi(&mut self, cx: &mut Context<Self>) {
        let page = self.song_page.read(cx);
        let project = page.project();
        let target = target_of(
            project,
            self.piano.read(cx).open_track(),
            page.selected_track(),
        )
        .and_then(|id| project.tracks.iter().position(|t| t.id == id));
        if self.midi_target != Some(target) {
            self.midi_target = Some(target);
            self.state.set_live_target(target);
        }
        for (pitch, velocity) in self.state.take_played_notes() {
            self.record_live_note(pitch, velocity, cx);
        }
    }

    /// Lässt alle Stimmen der zuletzt gespielten Spur ausklingen (ADR 0045).
    fn stop_live(&mut self, cx: &mut Context<Self>) {
        for msg in self.live.stop(self.song_page.read(cx).project()) {
            self.state.live_note(msg);
        }
    }

    /// Nimmt eine live gespielte Note in den Ring auf, mit Wanduhr und, solange die Wiedergabe
    /// läuft, mit der Songposition.
    fn record_live_note(&mut self, pitch: u8, velocity: u8, cx: &mut Context<Self>) {
        let now = Instant::now();
        let song = self
            .state
            .transport
            .playing
            .then(|| self.song_page.read(cx).playhead_at(now, cx));
        let wall_us = now.duration_since(self.capture_epoch).as_micros() as u64;
        self.capture.push(LiveEvent {
            wall_us,
            song,
            pitch,
            velocity,
        });
    }

    /// "MIDI erfassen": legt die letzte live gespielte Phrase als MIDI Clip an (ein Undo Schritt).
    fn capture_midi(&mut self, cx: &mut Context<Self>) {
        if self.refuse_while_pad_plays(cx) {
            return;
        }
        let now = Instant::now();
        let playing = self.state.transport.playing;
        let playhead = self.song_page.read(cx).playhead_at(now, cx);
        let at = Now {
            wall_us: now.duration_since(self.capture_epoch).as_micros() as u64,
            playing,
            playhead,
        };
        let phrase = extract(&self.capture, self.song_page.read(cx).project(), at);
        let text = status_text(phrase.as_ref());
        if let Some(phrase) = phrase {
            let selected = self.song_page.read(cx).selected_track();
            let theme = self.theme;
            let edit = self.song_page.update(cx, |page, _| {
                plan_clip(page.project_mut(), selected, &phrase, &theme)
            });
            if let Some(edit) = edit {
                let track = edit.entries.first().map(|e| (e.track, e.clip.id));
                self.song_page.update(cx, |page, cx| {
                    page.edit_project(cx, |p| edit.apply_project(p))
                });
                self.state.record(edit);
                if let Some((track, clip)) = track {
                    self.song_page
                        .update(cx, |page, cx| page.select_clip(track, clip, cx));
                }
            }
        }
        self.status = Some((text.into(), now));
        cx.notify();
    }

    /// Wendet eine Notenänderung der Piano Roll über die Song Seite an und zeichnet sie auf.
    fn apply_piano(&mut self, event: &PianoRollEvent, cx: &mut Context<Self>) {
        if let PianoRollEvent::LiveNote { pitch, velocity } = *event {
            self.play_live_note(pitch, velocity, cx);
            return self.record_live_note(pitch, velocity, cx);
        }
        if matches!(event, PianoRollEvent::LiveStop) {
            return self.stop_live(cx);
        }
        if let PianoRollEvent::OpenClip { track, clip } = *event {
            // Wie ein Klick in der Zeitleiste, die Piano Roll folgt über `sync_piano`.
            return self
                .song_page
                .update(cx, |page, cx| page.select_clip(track, clip, cx));
        }
        let PianoRollEvent::Notes {
            track,
            clip,
            before,
            after,
            label,
        } = event
        else {
            return self.apply_clip_length(event, cx);
        };
        if self.refuse_while_pad_plays(cx) {
            return;
        }
        let edit = NotesEdit {
            track: *track,
            clip: *clip,
            before: before.clone(),
            after: after.clone(),
            label,
        };
        self.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| edit.apply_project(p))
        });
        self.state.record(edit);
        cx.notify();
    }

    /// Wendet eine neue Clip Länge der Piano Roll an: derselbe Edit wie beim Ziehen des rechten
    /// Clip Rands in der Zeitleiste.
    fn apply_clip_length(&mut self, event: &PianoRollEvent, cx: &mut Context<Self>) {
        let PianoRollEvent::ClipLength { clip, length, .. } = event else {
            return;
        };
        if self.refuse_while_pad_plays(cx) {
            return;
        }
        let Some(edit) = resize_edit(self.song_page.read(cx).project(), *clip, *length) else {
            return;
        };
        self.song_page.update(cx, |page, cx| {
            page.edit_project(cx, |p| edit.apply_project(p))
        });
        self.state.record(edit);
        cx.notify();
    }

    /// Unteres Dock: Reiterleiste und darunter der Inhalt des gewählten Reiters. Der Mixer
    /// scrollt senkrecht, wenn das Dock niedriger als ein Kanalzug ist. Die Piano Roll zeigt den
    /// gewählten Clip der Zeitleiste.
    fn bottom_dock(&mut self, height: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let mut tabs = div()
            .flex()
            .flex_none()
            .gap_1()
            .h(px(BOTTOM_TAB_H))
            .px_2()
            .items_center()
            .border_b_1()
            .border_color(Hsla::from(t.border));
        for tab in BottomTab::ALL {
            let active = tab == self.bottom_tab;
            let label = div()
                .id(("bottom-tab", tab as usize))
                .px_2()
                .py_0p5()
                .rounded(px(4.0))
                .cursor_pointer()
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(if active { t.text } else { t.text_muted }))
                .when(active, |d| d.bg(Hsla::from(t.control)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _, _window, cx| {
                        shell.bottom_tab = tab;
                        cx.notify();
                    }),
                )
                .child(tab.title());
            tabs = tabs.child(label);
        }
        let body = match self.bottom_tab {
            BottomTab::Mixer => div()
                .id("bottom-mixer")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .child(self.mixer.clone()),
            // Zeigt die Beat Seite die Piano Roll schon, bleibt hier nur ein Hinweis: eine
            // Ansicht darf nur an einer Stelle hängen.
            BottomTab::PianoRoll
                if self.page == Page::Beat && self.beat_page.read(cx).shows_piano() =>
            {
                div()
                    .id("bottom-piano-roll")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(t.text_muted))
                    .child("Die Piano Roll ist im Editor der Beat Seite offen")
            }
            BottomTab::PianoRoll => div()
                .id("bottom-piano-roll")
                .flex_1()
                .min_h_0()
                .child(self.piano.clone()),
            BottomTab::Metering => div()
                .id("bottom-metering")
                .flex_1()
                .min_h_0()
                .child(self.metering.clone()),
            BottomTab::Chords => div()
                .id("bottom-chords")
                .flex_1()
                .min_h_0()
                .child(self.chords.clone()),
            BottomTab::History => {
                let list = self.history_list.get(self.state.history());
                // Nur beim Wechsel der aktuellen Zeile, damit Scrollen mit dem Rad möglich bleibt.
                if self.history_revealed != Some(list.current) {
                    if reveal_current(&list, &self.history_scroll) {
                        self.history_revealed = Some(list.current);
                    }
                    // Sonst ist das Fenster noch unvermessen: das nächste Bild versucht es erneut.
                    cx.notify();
                }
                div()
                    .id("bottom-history-body")
                    .flex_1()
                    .min_h_0()
                    .child(history_panel(
                        &list,
                        t,
                        &self.history_focus,
                        &self.history_scroll,
                        cx,
                    ))
            }
        };
        div()
            .flex()
            .flex_col()
            .h(px(height))
            .w_full()
            .flex_none()
            .bg(Hsla::from(t.surface))
            .child(tabs)
            .child(body)
    }

    /// Fläche für Docks und Hauptbereich: das Fenster ohne obere Leiste und Statusleiste.
    fn dock_area(window: &Window) -> (f32, f32) {
        let size = window.viewport_size();
        (
            f32::from(size.width),
            f32::from(size.height) - TITLEBAR_H - TRANSPORT_H,
        )
    }

    /// Maus gedrückt auf einem Griff: Doppelklick setzt die Größe zurück, sonst beginnt das Ziehen.
    fn handle_down(&mut self, side: DockSide, event: &MouseDownEvent, cx: &mut Context<Self>) {
        if event.click_count >= 2 {
            self.docks.reset_size(side);
            self.drag = None;
        } else {
            let pos = (f32::from(event.position.x), f32::from(event.position.y));
            self.drag = Some(DockDrag::new(side, pos, self.docks));
        }
        cx.notify();
    }

    /// Play des Nutzers. Laden noch Audio Quellen, wartet es mit "Lädt…" darauf (siehe
    /// [`ShellState::request_play`]), ein zweites Play bricht das Warten ab.
    /// Schaltet die Aufnahme. Ist mindestens eine Audio Spur scharf, nimmt die Engine vom
    /// Eingang auf (ADR 0027), mit dem Schalter "Master aufnehmen" (ADR 0030) stattdessen den
    /// Master, auch ohne scharfe Spur. Die Wiedergabe startet, wenn sie nicht läuft. Beim Ausschalten
    /// bleibt die Wiedergabe, die fertige Datei wird in [`Self::collect_recordings`] zum Clip.
    pub(crate) fn toggle_recording(&mut self, cx: &mut Context<Self>) {
        // Die Aufnahme landet auf der Zeitleiste, während ein Pad spielt wäre ihre Stelle falsch.
        if !self.chrome.recording && self.song_page.read(cx).pad_playing() {
            self.status = Some((
                "Aufnahme geht nicht, solange ein Scratch Pad spielt".into(),
                Instant::now(),
            ));
            cx.notify();
            return;
        }
        // Beim Speichern ziehen Dateien um, so lange beginnt keine Aufnahme.
        if !self.chrome.recording && self.is_saving() {
            self.status = Some(("Erst wird noch gespeichert".into(), Instant::now()));
            cx.notify();
            return;
        }
        // Noch beim Zählen: der zweite Klick bricht ab wie Stop, statt ohne Aufnahme zu spielen.
        if self.chrome.recording && self.state.count_in_beat().is_some() {
            self.stop(cx);
            return;
        }
        self.chrome.recording = !self.chrome.recording;
        if self.chrome.recording && self.record_master {
            self.capturing = true;
            self.state.record_start_master();
            self.play_for_take(cx);
        } else if self.chrome.recording {
            if armed_audio_tracks(self.song_page.read(cx).project()).is_empty() {
                self.status = Some((
                    "Keine Audio Spur scharf, es wird nichts aufgenommen".into(),
                    Instant::now(),
                ));
            } else {
                self.capturing = true;
                // Ein Rest der letzten Aufnahme würde sonst mit der neuen verwachsen.
                self.song_page
                    .update(cx, |page, cx| page.clear_live_take(cx));
                self.punch_take = self
                    .chrome
                    .punch
                    .then(|| self.song_page.read(cx).loop_range(cx))
                    .flatten();
                self.loop_take = self
                    .chrome
                    .looping
                    .then(|| self.song_page.read(cx).loop_range(cx))
                    .flatten();
                self.start_inputs(cx);
                self.play_for_take(cx);
            }
        } else if self.capturing {
            self.capturing = false;
            self.state.record_stop();
        }
        cx.notify();
    }

    /// Die Wiedergabe für eine Aufnahme: startet sie, wenn sie steht. Ein schon wartendes Play
    /// bleibt stehen, die Aufnahme wartet mit ihm (noch ein Play bräche es ab).
    fn play_for_take(&mut self, cx: &mut Context<Self>) {
        if !self.state.transport.playing && !self.state.play_waiting() {
            self.play(cx);
        }
    }

    /// Schaltet um, ob die Aufnahme den Master statt des Eingangs aufnimmt. Wirkt ab der
    /// nächsten Aufnahme, eine laufende bleibt, wie sie ist.
    fn toggle_record_master(&mut self, cx: &mut Context<Self>) {
        self.record_master = !self.record_master;
        let text = if self.record_master {
            "Aufnahme nimmt den Master auf, Clip auf neuer Spur \"Resample\""
        } else {
            "Aufnahme nimmt wieder vom Eingang auf"
        };
        self.status = Some((text.into(), Instant::now()));
        cx.notify();
    }

    /// "Letzte Minuten sichern": bittet den Audio Logger um die Datei. Ist er aus, sagt die Leiste,
    /// wo man ihn einschaltet.
    fn save_audio_log(&mut self, cx: &mut Context<Self>) {
        let text = if self.prefs.audio_log_minutes() == 0 {
            "Audio Logger ist aus, in den Einstellungen unter Audio einschalten"
        } else {
            self.state.save_audio_log();
            "Letzte Minuten werden gesichert ..."
        };
        self.status = Some((text.into(), Instant::now()));
        cx.notify();
    }

    /// Holt die neuen Spitzen der laufenden Aufnahme vom Eingang und zeigt sie als wachsenden
    /// Clip. Nur solange die Aufnahme läuft und vom Eingang kommt, der Master (ADR 0030) legt
    /// seine Spur erst am Ende an. Nach dem Stopp bleibt der letzte Stand stehen, bis der echte
    /// Clip da ist (siehe `SongPage::finish_recording`) oder die Aufnahme scheitert.
    fn sync_live_take(&mut self, cx: &mut Context<Self>) {
        if !self.capturing || self.record_master {
            return;
        }
        let punch = self.punch_take;
        for batch in self.state.poll_live_takes() {
            self.song_page
                .update(cx, |page, cx| page.apply_live_take(&batch, punch, cx));
        }
    }

    /// Legt beendete Aufnahmen als Clips an oder meldet, warum es keine gibt.
    fn collect_recordings(&mut self, cx: &mut Context<Self>) {
        for take in self.state.take_recordings() {
            let from_input = matches!(take.landing, Landing::Armed | Landing::Tracks(_));
            if from_input && (take.path.is_none() || take.wait_micros.is_none()) {
                (self.punch_take, self.loop_take) = (None, None);
            }
            match take.path {
                Some(path) => {
                    let Some(wait_micros) = take.wait_micros else {
                        self.song_page
                            .update(cx, |page, cx| page.clear_live_take(cx));
                        let text = recording_not_played_status(&path, take.note.as_deref());
                        self.status = Some((text.into(), Instant::now()));
                        continue;
                    };
                    let timing = TakeTiming {
                        start: take.start,
                        lead_micros: take.lead_micros,
                        wait_micros,
                    };
                    match take.landing {
                        // Ihr Hinweis steht mit in der Meldung zu den Clips.
                        Landing::Armed => {
                            self.land_take(TakeFiles::Armed(path), timing, take.note, cx);
                            continue;
                        }
                        Landing::Tracks(files) => {
                            self.land_take(TakeFiles::Tracks(files), timing, take.note, cx);
                            continue;
                        }
                        Landing::NewTrackStarting(name) => self.song_page.update(cx, |page, cx| {
                            page.import_on_new_track(path, Anchor::Take(timing), name, cx);
                        }),
                        Landing::NewTrackEnding(name) => self.song_page.update(cx, |page, cx| {
                            page.import_on_new_track(path, Anchor::Ends(take.start), name, cx);
                        }),
                        Landing::SavedOnly => {
                            let text = format!("Mitschnitt gesichert: {}", path.display());
                            self.status = Some((text.into(), Instant::now()));
                            continue;
                        }
                    }
                    if let Some(note) = take.note {
                        self.status = Some((note.into(), Instant::now()));
                    }
                }
                None => {
                    // Ohne Datei kommt kein Clip, der wachsende bliebe sonst stehen.
                    self.song_page
                        .update(cx, |page, cx| page.clear_live_take(cx));
                    let why = take.note.unwrap_or_default();
                    self.status = Some((
                        format!("Aufnahme fehlgeschlagen: {why}").into(),
                        Instant::now(),
                    ));
                }
            }
        }
    }

    pub(crate) fn play(&mut self, cx: &mut Context<Self>) {
        self.clip_loads.refresh();
        let ready = self.play_ready(cx);
        self.state.set_counts_in(self.chrome.counts_in());
        self.state.request_play(Instant::now(), ready);
        self.forward_events(cx);
        cx.notify();
    }

    pub(crate) fn stop(&mut self, cx: &mut Context<Self>) {
        let take = std::mem::take(&mut self.capturing);
        // Auch ohne scharfe Spur (nichts aufgenommen) geht der Aufnahme Knopf mit Stop aus.
        self.chrome.recording = false;
        self.state.stop_with_take(take);
        self.forward_events(cx);
        self.sync_count_in(cx);
        cx.notify();
    }

    pub(crate) fn pause(&mut self, cx: &mut Context<Self>) {
        let take = self.capturing && self.state.transport.playing;
        if take {
            self.capturing = false;
            self.chrome.recording = false;
        }
        self.state.pause_with_take(take);
        self.forward_events(cx);
        self.sync_count_in(cx);
        cx.notify();
    }

    /// Schickt einen Sprung an die Engine. Die Zeitleiste zeigt den Kopf schon dort.
    pub(crate) fn seek(&mut self, tick: Tick, cx: &mut Context<Self>) {
        // Solange die Position noch steht (Laden, Vorzähler), verschiebt ein Sprung nur den
        // Start der Aufnahme, die Datei passt weiter zu Durchgängen.
        if !(self.state.play_waiting() || self.state.position_held()) {
            self.forget_loop_take();
        }
        // Eine laufende Aufnahme von Automation endet an dieser Stelle und beginnt am Ziel neu.
        self.rec_seek();
        self.state.seek(tick);
        self.forward_events(cx);
        cx.notify();
    }

    /// Zum Anfang: der Kopf springt auf Tick 0, die Wiedergabe läuft weiter, wenn sie lief.
    pub(crate) fn go_to_start(&mut self, cx: &mut Context<Self>) {
        self.song_page
            .update(cx, |page, cx| page.set_playhead(Tick::ZERO, cx));
        self.seek(Tick::ZERO, cx);
    }

    /// Gibt den Schleifenbereich der Zeitleiste an die Engine, wenn er sich geändert hat.
    fn sync_loop_range(&mut self, cx: &mut Context<Self>) {
        let range = self.song_page.read(cx).loop_range(cx);
        if range != self.loop_take {
            self.forget_loop_take();
        }
        self.state.sync_loop_range(range);
    }

    /// Ein Sprung oder eine andere Schleife während der Aufnahme: die Datei passt nicht mehr zu
    /// Durchgängen, sie wird wie ohne Schleife ein Clip.
    fn forget_loop_take(&mut self) {
        if self.capturing {
            self.loop_take = None;
        }
    }

    /// Leertaste: wie [`Shell::play`], während der Wiedergabe Stop, während des Wartens Abbruch.
    pub(crate) fn toggle_play(&mut self, cx: &mut Context<Self>) {
        self.clip_loads.refresh();
        let ready = self.play_ready(cx);
        // Stoppt die Leertaste eine laufende Wiedergabe, endet eine Aufnahme wie beim Stop Knopf.
        let stopping = self.state.transport.playing && !self.state.play_waiting();
        let take = stopping && std::mem::take(&mut self.capturing);
        if stopping {
            self.chrome.recording = false;
        }
        self.state.set_counts_in(self.chrome.counts_in());
        self.state
            .request_toggle_with_take(Instant::now(), ready, take);
        self.forward_events(cx);
        self.sync_count_in(cx);
        cx.notify();
    }

    pub(crate) fn nudge_bpm(&mut self, delta: f32, cx: &mut Context<Self>) {
        let page = &self.song_page;
        self.state.nudge_bpm(delta, |bpm| {
            page.update(cx, |page, cx| page.change_tempo(bpm, cx))
        });
        self.keep_own_tempo(cx);
        self.forward_events(cx);
        cx.notify();
    }

    pub(crate) fn undo(&mut self, cx: &mut Context<Self>) {
        let inserts = self.leave_step(History::undo_inserts, cx);
        let state = &mut self.state;
        let cmds = self
            .song_page
            .update(cx, |page, cx| page.edit_project(cx, |p| state.undo_in(p)));
        self.enter_step(inserts, History::keep_for_redo, cx);
        self.mirror(&cmds, cx);
        self.stop_capture_for_pad(cx);
    }

    pub(crate) fn redo(&mut self, cx: &mut Context<Self>) {
        let inserts = self.leave_step(History::redo_inserts, cx);
        let state = &mut self.state;
        let cmds = self
            .song_page
            .update(cx, |page, cx| page.edit_project(cx, |p| state.redo_in(p)));
        self.enter_step(inserts, History::keep_for_undo, cx);
        self.mirror(&cmds, cx);
        self.stop_capture_for_pad(cx);
    }

    /// Ob ein Fenster offen ist, das den Fokus an sich nimmt.
    fn modal_open(&self) -> bool {
        self.palette.is_some()
            || self.shortcuts.is_some()
            || self.settings.is_some()
            || self.bpm_dialog.is_some()
            || self.stretch_dialog.is_some()
            || self.export.dialog.is_some()
            || self.audio_settings.view().is_some()
    }

    /// Der Fokus des obersten offenen Fensters. Alle Fenster liegen auf derselben Ebene, das
    /// zuletzt gezeichnete liegt oben, daher die umgekehrte Reihenfolge von `render`.
    fn top_modal_focus(&self, cx: &App) -> Option<FocusHandle> {
        if let Some((dialog, _)) = &self.export.dialog {
            return Some(dialog.read(cx).focus_handle(cx));
        }
        if let Some((dialog, _)) = &self.stretch_dialog {
            return Some(dialog.read(cx).focus_handle(cx));
        }
        if let Some((dialog, _)) = &self.bpm_dialog {
            return Some(dialog.read(cx).focus_handle(cx));
        }
        if let Some(view) = self.audio_settings.view() {
            return Some(view.read(cx).focus_handle(cx));
        }
        if let Some((view, _)) = &self.settings {
            return Some(view.read(cx).focus_handle(cx));
        }
        if let Some((overlay, _)) = &self.shortcuts {
            return Some(overlay.read(cx).focus_handle(cx));
        }
        self.palette
            .as_ref()
            .map(|(palette, _)| palette.read(cx).focus_handle(cx))
    }

    /// Wo der Fokus gerade liegt, soweit das Element nur zeitweise gezeichnet wird.
    fn focus_in(&self, window: &Window, cx: &App) -> FocusIn {
        FocusIn {
            song: self.song_page.read(cx).has_focus(window, cx),
            beat: self
                .grid
                .read(cx)
                .focus_handle()
                .contains_focused(window, cx),
            piano: self.piano.read(cx).has_focus(window, cx),
            history: self.history_focus.contains_focused(window, cx),
            mixer: self.mixer.read(cx).has_focus(window, cx)
                || self.full_mixer.read(cx).has_focus(window, cx),
        }
    }

    /// Merkt sich den Fokus, bevor ein Fenster ihn nimmt. Ist schon eins offen, bleibt der
    /// ältere Merker stehen, denn der Fokus liegt dann im Fenster.
    fn remember_focus(&mut self, window: &Window, cx: &App) {
        if self.modal_open() {
            return;
        }
        self.prev_focus = window
            .focused(cx)
            .map(|handle| (handle, self.focus_in(window, cx)));
    }

    /// Gibt den Fokus nach dem Schließen eines Fensters zurück: an das Element von vorher,
    /// wenn es noch gezeichnet wird, sonst an die Shell. Bleibt ein anderes Fenster offen,
    /// bekommt das oberste davon den Fokus, der Merker bleibt dann für dessen Schließen stehen.
    pub(crate) fn restore_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(modal) = self.top_modal_focus(cx) {
            window.focus(&modal, cx);
            return;
        }
        let bottom = self.visible_bottom_tab();
        let full = self.full_mixer_open;
        match self.prev_focus.take() {
            Some((handle, held))
                if restore_target(self.page, bottom, self.beat_page.read(cx).tab(), held)
                    == Restore::Previous
                    && !(full && hidden_by_full_mixer(held)) =>
            {
                window.focus(&handle, cx);
            }
            _ => window.focus(&self.focus, cx),
        }
    }

    /// Holt den Fokus zur Shell zurück, wenn er auf einem Element liegt, das nach einem Wechsel
    /// von Seite oder Reiter nicht mehr gezeichnet wird. Ohne das fände gpui den Kontext "Shell"
    /// nicht mehr, und Leertaste, Tab und Strg+Z täten nichts, bis man wieder klickt.
    fn rescue_orphaned_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let held = self.focus_in(window, cx);
        let bottom = self.visible_bottom_tab();
        let beat = self.beat_page.read(cx).tab();
        if orphaned(self.page, bottom, beat, held)
            || (self.full_mixer_open && hidden_by_full_mixer(held))
        {
            window.focus(&self.focus, cx);
        }
    }

    /// Übernimmt eine offene Namenseingabe im Mixer, sobald er verschwindet (Strg+J, F9, anderer
    /// Reiter). Gleich danach holt [`Self::rescue_orphaned_focus`] den Fokus aus dem nicht mehr
    /// gezeichneten Feld zur Shell.
    fn finish_hidden_mixer_rename(&mut self, cx: &mut Context<Self>) {
        let shown = self.visible_bottom_tab() == Some(BottomTab::Mixer);
        if std::mem::replace(&mut self.mixer_shown, shown) && !shown {
            self.mixer.update(cx, |mixer, cx| mixer.finish_rename(cx));
        }
    }

    /// Der sichtbare Reiter des unteren Docks, `None` bei verborgenem Dock. Der Vollbild Mixer
    /// verdeckt das Dock samt Hauptbereich.
    fn visible_bottom_tab(&self) -> Option<BottomTab> {
        (self.docks.bottom.visible && !self.full_mixer_open).then_some(self.bottom_tab)
    }

    /// Der Fokus des Verlaufs, damit ein Klick darauf die Pfeiltasten bekommt.
    pub(crate) fn history_focus(&self) -> FocusHandle {
        self.history_focus.clone()
    }

    /// Springt zum Zustand `index` der Verlaufsliste, indem es über das gewöhnliche Undo und
    /// Redo schrittweise dorthin läuft. Die Engine bekommt so dieselben Befehle wie sonst.
    pub(crate) fn jump_to_history(&mut self, index: usize, cx: &mut Context<Self>) {
        // Eine laufende Bewegung ist ein Schritt und verschiebt das Ende des Verlaufs.
        self.state.finish_gestures();
        match self.state.history().jump_steps(index) {
            Some(HistoryJump::Undo(n)) => (0..n).for_each(|_| self.undo(cx)),
            Some(HistoryJump::Redo(n)) => (0..n).for_each(|_| self.redo(cx)),
            None => {}
        }
    }

    /// Bewegt die Position im Verlauf per Taste (Pfeile, Pos1, Ende).
    pub(crate) fn navigate_history(&mut self, nav: HistoryNav, cx: &mut Context<Self>) {
        // Vor dem Ziel, sonst zählt der Schritt der laufenden Bewegung nicht mit.
        self.state.finish_gestures();
        let target = self.history_list.get(self.state.history()).target(nav);
        self.jump_to_history(target, cx);
    }

    /// Zieht die lokalen Spiegel mit den Befehlen nach, die Undo oder Redo an die Engine
    /// geschickt haben. Das Tempo kommt als Ereignis zurück, nur das Step Grid braucht das.
    fn mirror(&mut self, cmds: &[Command], cx: &mut Context<Self>) {
        self.grid.update(cx, |grid, cx| {
            for cmd in cmds {
                grid.apply_command(cmd, cx);
            }
        });
        self.forward_events(cx);
        cx.notify();
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        self.finish_hidden_mixer_rename(cx);
        self.rescue_orphaned_focus(window, cx);
        if self.audio_settings.take_open_request() && self.audio_settings.view().is_none() {
            self.remember_focus(window, cx);
            self.audio_settings.open(t, window, cx);
        }
        if std::mem::take(&mut self.shortcuts_requested) && self.shortcuts.is_none() {
            self.toggle_shortcuts(window, cx);
        }
        if std::mem::take(&mut self.settings_requested) && self.settings.is_none() {
            self.toggle_settings(window, cx);
        }
        if let Some(request) = self.stretch_request.take() {
            self.open_stretch_dialog(request, window, cx);
        }
        if let Some(paths) = self.bpm_request.take() {
            self.open_bpm_dialog(paths, window, cx);
        }
        self.run_file_requests(window, cx);
        if std::mem::take(&mut self.export.requested) && self.export.dialog.is_none() {
            self.open_export_dialog(window, cx);
        }
        let area = Self::dock_area(window);
        let left_w = self.docks.visible_size(DockSide::Left, area);
        let right_w = self.docks.visible_size(DockSide::Right, area);
        let bottom_h = self.docks.visible_size(DockSide::Bottom, area);
        let handle = |side, cx: &mut Context<Self>| {
            dock::handle(
                side,
                &t,
                cx.listener(move |shell, event: &MouseDownEvent, _window, cx| {
                    shell.handle_down(side, event, cx)
                }),
            )
        };
        let accent = Hsla::from(t.accent);
        let history = HistoryLabels {
            undo: self.state.history().undo_label(),
            redo: self.state.history().redo_label(),
        };
        let titlebar = titlebar::view(
            TitleBarProps {
                chrome: &self.chrome,
                theme: &t,
                status: self.status.as_ref().map(|(text, _)| text.clone()),
                meter: &self.state.meter,
                load: self.load.shown(),
                history,
            },
            window,
            cx,
        );
        let transport_bar = transport_bar::view(
            TransportBarProps {
                chrome: &self.chrome,
                theme: &t,
                transport: &self.state.transport,
                play_waiting: self.state.play_waiting(),
                paused: self.state.paused(),
                playhead: self.song_page.read(cx).playhead_at(Instant::now(), cx),
                bpm_at_playhead: {
                    let page = self.song_page.read(cx);
                    page.tempo_at(page.playhead_at(Instant::now(), cx))
                },
                page: self.page,
                docks: self.docks,
                snap: self.song_page.read(cx).snap(cx),
                bpm_answer: self.prefs.bpm_answer(),
                bpm_entry: self.bpm_entry.as_ref(),
                compact: f32::from(window.viewport_size().width) < COMPACT_BELOW,
                full_mixer: self.full_mixer_open,
            },
            cx,
        );
        self.sync_track_settings(window, cx);
        self.sync_effects(window, cx);
        self.sync_full_mixer_fx(cx);
        let effect_infos = self.effect_infos(cx);
        self.effects.prepare(&effect_infos, &t, cx);
        let effect_windows = {
            let plugins = self.plugin_instances.clone();
            self.effects
                .render(&effect_infos, &*plugins, &t, window, cx)
        };
        let settings_infos = self.track_settings_infos(cx);
        let settings_windows = {
            let project = self.song_page.read(cx).project().clone();
            self.track_settings
                .prepare(&settings_infos, &project, &t, cx);
            self.track_settings
                .render(&settings_infos, &project, &t, window, cx)
        };
        let midi_menu = self.midi_menu(cx);
        let midi_banner = self.midi_banner(cx);
        let input_menu = self.input_menu(cx);
        let mono_offer = self.mono_offer(cx);
        let frame_overlay = frame::overlay(window, &t, cx);
        let page_view = match self.page {
            Page::Song => self.song_page.clone().into_any_element(),
            Page::Beat => self.beat_page.clone().into_any_element(),
        };
        let palette = self.palette.as_ref().map(|(p, _)| p.clone());
        let shortcuts = self.shortcuts.as_ref().map(|(s, _)| s.clone());
        let settings_window = self.settings.as_ref().map(|(w, _)| w.clone());
        let audio_window = self.audio_settings.view();
        let bpm_dialog = self.bpm_dialog.as_ref().map(|(d, _)| d.clone());
        let stretch_dialog = self.stretch_dialog.as_ref().map(|(d, _)| d.clone());
        let chains = self.chains_element(window, cx);
        let export_dialog = self.export.dialog.as_ref().map(|(d, _)| d.clone());
        let count = self.count_in_overlay(&t);
        // Die Palette liegt neben dem Shell Kontext, damit die Leertaste dort Text bleibt.
        let root = div()
            .key_context("Shell")
            .track_focus(&self.focus)
            .on_action(cx.listener(|shell, _: &TogglePage, _window, cx| shell.toggle_page(cx)))
            .on_action(cx.listener(|shell, _: &ToggleTheme, _window, cx| shell.toggle_theme(cx)))
            .on_action(cx.listener(|shell, _: &RenameTrack, _window, cx| {
                shell.run_command(TRACK_RENAME, cx)
            }))
            .on_action(cx.listener(|shell, _: &ToggleGhostNotes, _window, cx| {
                shell.run_command(VIEW_TOGGLE_GHOSTS, cx)
            }))
            .on_action(cx.listener(|shell, _: &CaptureMidi, _window, cx| {
                shell.run_command(EDIT_CAPTURE_MIDI, cx)
            }))
            .on_action(
                cx.listener(|shell, _: &ShowMixer, _window, cx| shell.run_command(VIEW_MIXER, cx)),
            )
            .on_action(cx.listener(|shell, _: &ToggleMixerFull, _window, cx| {
                shell.run_command(VIEW_MIXER_FULL, cx)
            }))
            .on_action(cx.listener(|shell, _: &ShowPianoRoll, _window, cx| {
                shell.run_command(VIEW_PIANO_ROLL, cx)
            }))
            .on_action(cx.listener(|shell, _: &ToggleLeftDock, _window, cx| {
                shell.toggle_dock(DockSide::Left, cx)
            }))
            .on_action(cx.listener(|shell, _: &ToggleBottomDock, _window, cx| {
                shell.toggle_dock(DockSide::Bottom, cx)
            }))
            .on_key_down(cx.listener(|shell, event: &KeyDownEvent, _window, cx| {
                if event.keystroke.key != "escape" {
                    return;
                }
                if shell.chrome.popup.is_some() {
                    shell.chrome.close_popup();
                    cx.stop_propagation();
                    cx.notify();
                } else if shell.full_mixer_open {
                    // Erst ein offenes Menü im Mixer, dann der Mixer selbst.
                    let menu = shell
                        .full_mixer
                        .update(cx, |mixer, cx| mixer.close_menu(cx));
                    if !menu {
                        shell.close_full_mixer(cx);
                    }
                    cx.stop_propagation();
                }
            }))
            .on_mouse_move(cx.listener(|shell, event: &MouseMoveEvent, window, cx| {
                // Die Taste wurde außerhalb des Fensters losgelassen: Touch endet.
                if event.pressed_button != Some(MouseButton::Left) && shell.rec.pointer_is_down() {
                    shell.rec_pointer(false, cx);
                }
                let Some(drag) = shell.drag else { return };
                if event.pressed_button != Some(MouseButton::Left) {
                    // Die Taste wurde außerhalb des Fensters losgelassen.
                    shell.drag = None;
                    return;
                }
                let pos = (f32::from(event.position.x), f32::from(event.position.y));
                let layout = drag.layout_at(pos, Self::dock_area(window));
                if layout != shell.docks {
                    shell.docks = layout;
                    cx.notify();
                }
            }))
            .capture_any_mouse_up(cx.listener(|shell, event: &MouseUpEvent, _window, cx| {
                shell.drag = None;
                if event.button == MouseButton::Left {
                    shell.rec_pointer(false, cx);
                }
            }))
            .capture_any_mouse_down(cx.listener(|shell, event: &MouseDownEvent, _window, cx| {
                if event.button == MouseButton::Left {
                    shell.rec_pointer(true, cx);
                }
            }))
            .on_action(
                cx.listener(|shell, _: &OpenSettings, window, cx| {
                    shell.toggle_settings(window, cx)
                }),
            )
            .on_action(cx.listener(|shell, _: &ShowShortcuts, window, cx| {
                shell.toggle_shortcuts(window, cx)
            }))
            .on_action(cx.listener(|shell, _: &OpenCommandPalette, window, cx| {
                shell.toggle_palette(window, cx)
            }))
            .flex()
            .flex_col()
            .size_full()
            .bg(Hsla::from(t.background))
            .text_color(Hsla::from(t.text))
            .child(titlebar)
            .child(transport_bar)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .when(left_w > 0.0, |row| {
                        row.child(
                            div()
                                .w(px(left_w))
                                .h_full()
                                .flex_none()
                                .bg(Hsla::from(t.surface))
                                .child(self.browser.clone()),
                        )
                        .child(handle(DockSide::Left, cx))
                    })
                    .child(if self.full_mixer_open {
                        // Der Vollbild Mixer ersetzt Hauptbereich und unteres Dock.
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .relative()
                            .child(self.full_mixer.clone())
                            .children(count)
                            .into_any_element()
                    } else {
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(
                                div()
                                    .id("arrangement")
                                    .relative()
                                    .flex_1()
                                    .min_h_0()
                                    .w_full()
                                    .bg(Hsla::from(t.background))
                                    .p_3()
                                    .border_2()
                                    .border_color(Hsla::from(t.background))
                                    .can_drop(|value, _window, _cx| {
                                        value
                                            .downcast_ref::<DragPayload>()
                                            .is_none_or(|p| accepts(DropZone::Arrangement, p))
                                    })
                                    .drag_over::<ExternalPaths>(move |s, _, _, _| {
                                        s.border_color(accent)
                                    })
                                    .drag_over::<DragPayload>(move |s, payload, _, _| {
                                        if accepts(DropZone::Arrangement, payload) {
                                            s.border_color(accent)
                                        } else {
                                            s
                                        }
                                    })
                                    .on_drop(cx.listener(
                                        |shell, paths: &ExternalPaths, _window, cx| {
                                            shell.drop_on_arrangement(paths.paths(), cx);
                                        },
                                    ))
                                    .on_drop(cx.listener(
                                        |shell, payload: &DragPayload, _window, cx| {
                                            if let DragPayload::Files(paths) = payload {
                                                shell.drop_on_arrangement(paths, cx);
                                            }
                                        },
                                    ))
                                    .child(page_view)
                                    .children(mono_offer)
                                    .children(count),
                            )
                            .when(bottom_h > 0.0, |col| {
                                col.child(handle(DockSide::Bottom, cx))
                                    .child(self.bottom_dock(bottom_h, cx))
                            })
                            .into_any_element()
                    })
                    .when(right_w > 0.0, |row| {
                        row.child(handle(DockSide::Right, cx)).child(
                            div()
                                .w(px(right_w))
                                .h_full()
                                .flex_none()
                                .bg(Hsla::from(t.surface))
                                .p_3()
                                .child("Inspektor"),
                        )
                    }),
            );
        // Leertaste und Strg+Z/Y hängen an der äußeren Hülle: Wurzel und Effektfenster sind
        // Geschwister, nur dieser gemeinsame Vorfahr liegt im Pfad beider Fokusse. Aus demselben
        // Grund steht die Schrift hier: alle Fenster, Menüs und Dialoge erben sie.
        div()
            .size_full()
            .font_family(crate::assets::FONT_FAMILY)
            .on_action(cx.listener(|shell, _: &TogglePlay, _window, cx| shell.toggle_play(cx)))
            .on_action(cx.listener(|shell, _: &Undo, _window, cx| shell.undo(cx)))
            .on_action(cx.listener(|shell, _: &Redo, _window, cx| shell.redo(cx)))
            .on_action(cx.listener(|shell, _: &OpenProject, _window, cx| {
                shell.file_command(FileCommand::Open(None), cx)
            }))
            .on_action(cx.listener(|shell, _: &SaveProject, _window, cx| {
                shell.file_command(FileCommand::Save, cx)
            }))
            .on_action(cx.listener(|shell, _: &SaveProjectAs, _window, cx| {
                shell.file_command(FileCommand::SaveAs, cx)
            }))
            .child(root)
            .children(settings_windows)
            .children(effect_windows)
            // Effektfenster sind verzögert gezeichnet (Priorität 3). Palette, Tastenkürzel und
            // Audio Einstellungen sind modal und liegen deshalb mit höherer Priorität darüber.
            .children(chains)
            .children(palette.map(|p| deferred(p).with_priority(5)))
            .children(shortcuts.map(|s| deferred(s).with_priority(5)))
            .children(settings_window.map(|w| deferred(w).with_priority(5)))
            .children(audio_window.map(|w| deferred(w).with_priority(5)))
            .children(bpm_dialog.map(|d| deferred(d).with_priority(5)))
            .children(stretch_dialog.map(|d| deferred(d).with_priority(5)))
            .children(export_dialog.map(|d| deferred(d).with_priority(5)))
            .children(midi_menu)
            .children(input_menu)
            .children(midi_banner)
            .children(frame_overlay)
    }
}

/// Ob der Fokus auf einem Element liegt, das der Vollbild Mixer verdeckt: Seiten und unteres
/// Dock werden dann nicht gezeichnet.
fn hidden_by_full_mixer(held: FocusIn) -> bool {
    held.song || held.beat || held.piano || held.history || held.mixer
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::link::RecordingLink;
    use crate::step_grid::{StepGridState, TrackRow};
    use rustdaw_model::{Tick, TrackId};
    use rustdaw_protocol::{Command, Event, Level, MeterTarget};

    fn state() -> (ShellState, RecordingLink) {
        let probe = RecordingLink::new();
        (ShellState::new(Box::new(probe.clone())), probe)
    }

    fn master(peak: f32) -> Event {
        Event::Level {
            target: MeterTarget::Master,
            level: Level {
                peak_l: peak,
                peak_r: peak,
                rms_l: 0.0,
                rms_r: 0.0,
            },
        }
    }

    fn grid() -> StepGridState {
        StepGridState::new(vec![TrackRow {
            id: TrackId(0),
            name: "kick".into(),
            steps: vec![false; 16],
        }])
    }

    #[test]
    fn monitor_switches_reach_the_link() {
        let (mut s, probe) = state();
        s.set_monitor(2, true);
        s.set_monitor(2, false);
        assert_eq!(probe.monitors(), [(2, true), (2, false)]);
    }

    #[test]
    fn live_notes_reach_the_link() {
        use crate::link::LiveMsg;
        let (mut s, probe) = state();
        let on = LiveMsg::On {
            track: 1,
            pitch: 60,
            velocity: 100,
        };
        s.live_note(on);
        s.live_note(LiveMsg::AllOff { track: 1 });
        assert_eq!(probe.live(), [on, LiveMsg::AllOff { track: 1 }]);
    }

    #[test]
    fn the_midi_target_and_played_notes_pass_through_the_link() {
        let (mut s, probe) = state();
        s.set_live_target(Some(3));
        s.set_live_target(None);
        assert_eq!(probe.targets(), [Some(3), None]);
        probe.push_played(60, 100);
        probe.push_played(60, 0);
        assert_eq!(s.take_played_notes(), [(60, 100), (60, 0)]);
        assert_eq!(s.take_played_notes(), []);
    }

    #[test]
    fn recording_calls_reach_the_link_and_finished_takes_come_back_once() {
        let (mut s, probe) = state();
        s.record_start(Vec::new());
        s.record_stop();
        assert_eq!(probe.record_calls(), ["start", "stop"]);
        let take = crate::link::Recorded {
            path: Some("/r/rec-1.wav".into()),
            start: Tick(960),
            lead_micros: 0,
            wait_micros: Some(0),
            note: None,
            landing: crate::link::Landing::Armed,
        };
        probe.push_recorded(take.clone());
        assert_eq!(s.take_recordings(), [take]);
        assert!(s.take_recordings().is_empty());
        assert!(!s.history().can_undo(), "the clip edit comes later");
    }

    #[test]
    fn live_peaks_reach_the_shell_once_and_change_no_history() {
        let (mut s, probe) = state();
        assert!(s.poll_live_takes().is_empty());
        let live = crate::link::LiveTake {
            track: None,
            start: Tick(0),
            lead_micros: 0,
            wait_micros: Some(0),
            sample_rate: 48_000,
            frames_per_peak: 256,
            peaks: vec![(-0.5, 0.5)],
            lost: 0,
        };
        probe.push_live_take(live.clone());
        assert_eq!(s.poll_live_takes(), [live]);
        assert!(s.poll_live_takes().is_empty());
        assert!(!s.history().can_undo(), "nothing enters the undo history");
    }

    #[test]
    fn a_master_recording_start_reaches_the_link_and_stop_is_shared() {
        let (mut s, probe) = state();
        s.record_start_master();
        s.record_stop();
        assert_eq!(probe.record_calls(), ["start_master", "stop"]);
    }

    #[test]
    fn the_audio_log_length_and_save_reach_the_link() {
        let (mut s, probe) = state();
        s.set_audio_log(5);
        s.set_audio_log(0);
        s.save_audio_log();
        assert_eq!(probe.audio_log(), [5, 0]);
        assert_eq!(probe.audio_log_saves(), 1);
        assert!(!s.history().can_undo());
    }

    #[test]
    fn seek_sends_the_tick_and_is_not_recorded() {
        let (mut s, probe) = state();
        s.seek(Tick(9600));
        s.seek(Tick::ZERO);
        assert_eq!(
            probe.sent(),
            [Command::Seek { tick: 9600 }, Command::Seek { tick: 0 }]
        );
        assert!(!s.history().can_undo());
    }

    #[test]
    fn set_engine_loop_sends_set_loop() {
        let (mut s, probe) = state();
        s.set_engine_loop(true);
        s.set_engine_loop(false);
        assert_eq!(
            probe.sent(),
            [
                Command::SetLoop { on: true },
                Command::SetLoop { on: false }
            ]
        );
        assert!(!s.history().can_undo());
    }

    #[test]
    fn the_loop_range_goes_to_the_engine_only_when_it_changes() {
        let (mut s, probe) = state();
        let range = Some((Tick(3840), Tick(7680)));
        s.sync_loop_range(None);
        s.sync_loop_range(None);
        s.sync_loop_range(range);
        s.sync_loop_range(range);
        s.sync_loop_range(Some((Tick(0), Tick(3840))));
        s.sync_loop_range(None);
        assert_eq!(
            probe.loop_ranges(),
            [None, range, Some((Tick(0), Tick(3840))), None]
        );
        // Der Bereich ist kein Befehl im Protokoll.
        assert!(probe.sent().is_empty());
    }

    #[test]
    fn polled_playhead_reaches_the_step_grid_state() {
        let (mut s, probe) = state();
        let mut g = grid();
        probe.push_event(Event::Playhead { step: 5 });
        s.poll(0.0);
        for e in s.take_events() {
            g.apply(&e);
        }
        assert_eq!(g.playhead(), Some(5));
        assert!(s.take_events().is_empty(), "events are handed out once");
    }

    #[test]
    fn events_arrive_in_engine_order_including_non_playhead_ones() {
        let (mut s, probe) = state();
        probe.push_event(Event::Playhead { step: 2 });
        probe.push_event(master(0.5));
        s.poll(0.0);
        let got = s.take_events();
        assert_eq!(got.len(), 2);
        assert_eq!(got[0], Event::Playhead { step: 2 });
    }

    #[test]
    fn stop_confirmation_after_a_command_clears_the_grid_playhead() {
        let (mut s, probe) = state();
        let mut g = grid();
        g.apply(&Event::Playhead { step: 3 });
        probe.push_event(Event::Transport {
            playing: false,
            bpm: 120.0,
        });
        s.stop();
        for e in s.take_events() {
            g.apply(&e);
        }
        assert_eq!(g.playhead(), None);
    }

    #[test]
    fn insert_knob_values_go_to_the_link() {
        let probe = RecordingLink::new();
        let mut state = ShellState::new(Box::new(probe.clone()));
        state.set_insert_param((InsertOwner::Track(TrackId(3)), 2), FxKind::Delay, 1, 0.4);
        assert_eq!(
            probe.insert_params(),
            vec![(TrackId(3), 2, FxKind::Delay, 1, 0.4)]
        );
        assert!(probe.sent().is_empty(), "kein Protokoll Befehl");
        assert!(!state.history().can_undo(), "nicht im Verlauf");
    }

    #[test]
    fn master_knob_values_go_to_the_master_call() {
        let probe = RecordingLink::new();
        let mut state = ShellState::new(Box::new(probe.clone()));
        state.set_insert_param((InsertOwner::Master, 4), FxKind::Delay, 1, 0.4);
        assert_eq!(probe.master_params(), vec![(4, FxKind::Delay, 1, 0.4)]);
        assert!(probe.insert_params().is_empty(), "nicht der Spur Weg");
    }

    #[test]
    fn eq_knobs_of_tracks_and_master_reach_the_engine_like_any_effect() {
        let probe = RecordingLink::new();
        let mut state = ShellState::new(Box::new(probe.clone()));
        // Band 2, Gain (Index 8) und "Band an" des Bandes 4 (Index 19).
        state.set_insert_param((InsertOwner::Track(TrackId(2)), 0), FxKind::Eq, 8, 6.0);
        state.set_insert_param((InsertOwner::Track(TrackId(2)), 0), FxKind::Eq, 19, 0.0);
        state.set_insert_param((InsertOwner::Master, 1), FxKind::Eq, 8, -3.0);
        assert_eq!(
            probe.insert_params(),
            vec![
                (TrackId(2), 0, FxKind::Eq, 8, 6.0),
                (TrackId(2), 0, FxKind::Eq, 19, 0.0)
            ]
        );
        assert_eq!(probe.master_params(), vec![(1, FxKind::Eq, 8, -3.0)]);
    }

    #[test]
    fn the_analyzer_target_and_spectra_pass_through_without_history() {
        let probe = RecordingLink::new();
        let mut state = ShellState::new(Box::new(probe.clone()));
        let key = (InsertOwner::Track(TrackId(3)), 2);
        assert_eq!(state.poll_spectrum(), None);
        state.set_analyzer(Some(key));
        let frame = crate::link::SpectrumFrame {
            sample_rate: 48_000.0,
            pre_db: vec![-60.0; 3],
            post_db: vec![-50.0; 3],
        };
        probe.push_spectrum(frame.clone());
        assert_eq!(state.poll_spectrum(), Some(frame));
        assert_eq!(state.poll_spectrum(), None);
        state.set_analyzer(None);
        assert_eq!(probe.analyzers(), vec![Some(key), None]);
        assert!(!state.history().can_undo());
    }

    #[test]
    fn resetting_an_effect_sends_every_default() {
        let probe = RecordingLink::new();
        let mut state = ShellState::new(Box::new(probe.clone()));
        state.reset_insert_params((InsertOwner::Track(TrackId(1)), 9), FxKind::Reverb);
        let sent = probe.insert_params();
        assert_eq!(sent.len(), FxKind::Reverb.param_count());
        for (index, &(track, slot, kind, i, value)) in sent.iter().enumerate() {
            assert_eq!(
                (track, slot, kind, i),
                (TrackId(1), 9, FxKind::Reverb, index)
            );
            let default = FxKind::Reverb.param(index).map(|p| p.default_value());
            assert_eq!(Some(value), default);
        }
    }

    #[test]
    fn grid_command_goes_to_the_link() {
        let (mut s, probe) = state();
        let cmd = Command::ToggleStep {
            track: TrackId(1),
            step: 4,
        };
        s.send_command(cmd);
        assert_eq!(probe.sent(), vec![cmd]);
    }

    #[test]
    fn starts_stopped_and_silent() {
        let (s, probe) = state();
        assert!(!s.transport.playing);
        assert_eq!(s.meter, MeterState::new());
        assert!(probe.sent().is_empty());
    }

    #[test]
    fn play_waits_for_loading_clips_and_starts_once_they_are_ready() {
        let (mut s, probe) = state();
        let t0 = Instant::now();
        s.request_play(t0, false);
        assert!(probe.sent().is_empty(), "noch nicht bereit");
        assert!(s.play_waiting());
        assert!(!s.poll_play_wait(t0 + Duration::from_millis(16), false));
        assert!(probe.sent().is_empty());
        assert!(s.poll_play_wait(t0 + Duration::from_millis(32), true));
        assert_eq!(probe.sent(), vec![Command::Play]);
        assert!(!s.play_waiting());
        assert!(!s.poll_play_wait(t0 + Duration::from_millis(48), true));
        assert_eq!(probe.sent(), vec![Command::Play]);
    }

    #[test]
    fn a_ready_song_plays_at_once_and_a_late_one_after_the_timeout() {
        let (mut s, probe) = state();
        let t0 = Instant::now();
        s.request_play(t0, true);
        assert_eq!(probe.sent(), vec![Command::Play]);
        assert!(!s.play_waiting());
        // Läuft die Wiedergabe schon, wartet ein weiteres Play nicht, auch wenn etwas lädt.
        probe.push_event(Event::Transport {
            playing: true,
            bpm: 120.0,
        });
        s.poll(0.0);
        s.request_play(t0, false);
        assert!(!s.play_waiting());
        assert_eq!(probe.sent(), vec![Command::Play, Command::Play]);

        let (mut s, probe) = state();
        s.request_play(t0, false);
        assert!(!s.poll_play_wait(t0 + Duration::from_secs(9), false));
        assert!(s.poll_play_wait(t0 + Duration::from_secs(10), false));
        assert_eq!(probe.sent(), vec![Command::Play]);
    }

    #[test]
    fn stop_and_a_second_play_cancel_the_wait() {
        let t0 = Instant::now();
        let later = t0 + Duration::from_secs(1);
        // Stop bricht ab und geht wie immer an die Engine.
        let (mut s, probe) = state();
        s.request_play(t0, false);
        s.stop();
        assert!(!s.play_waiting());
        assert!(!s.poll_play_wait(later, true));
        assert_eq!(probe.sent(), vec![Command::Stop]);
        // Play noch einmal bricht ab, ohne Befehl.
        let (mut s, probe) = state();
        s.request_play(t0, false);
        s.request_play(t0, false);
        assert!(!s.play_waiting());
        assert!(!s.poll_play_wait(later, true));
        assert!(probe.sent().is_empty());
        // Die Leertaste auch.
        let (mut s, probe) = state();
        s.request_toggle(t0, false);
        assert!(s.play_waiting());
        s.request_toggle(t0, false);
        assert!(!s.play_waiting());
        assert!(probe.sent().is_empty());
        // Läuft die Wiedergabe, stoppt die Leertaste wie bisher.
        let (mut s, probe) = state();
        s.request_toggle(t0, true);
        probe.push_event(Event::Transport {
            playing: true,
            bpm: 120.0,
        });
        s.poll(0.0);
        s.request_toggle(t0, false);
        assert_eq!(
            probe.sent(),
            vec![Command::Play, Command::Stop, Command::Seek { tick: 0 }]
        );
    }

    fn confirm(probe: &RecordingLink, s: &mut ShellState, playing: bool) {
        probe.push_event(Event::Transport {
            playing,
            bpm: 120.0,
        });
        s.poll(0.0);
    }

    fn at(probe: &RecordingLink, s: &mut ShellState, tick: u64) {
        probe.push_event(Event::Position {
            tick,
            plan: Default::default(),
        });
        s.poll(0.0);
    }

    #[test]
    fn stop_returns_to_where_play_started() {
        let (mut s, probe) = state();
        s.seek(Tick(9600));
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 20000);
        s.stop();
        assert_eq!(
            probe.sent(),
            vec![
                Command::Seek { tick: 9600 },
                Command::Play,
                Command::Stop,
                Command::Seek { tick: 9600 }
            ]
        );
        assert_eq!(s.take_returned_playhead(), Some(Tick(9600)));
        assert_eq!(s.take_returned_playhead(), None);
    }

    #[test]
    fn stop_without_a_play_does_not_seek() {
        let (mut s, probe) = state();
        s.stop();
        assert_eq!(probe.sent(), vec![Command::Stop]);
        assert_eq!(s.take_returned_playhead(), None);
    }

    #[test]
    fn space_bar_stop_and_delayed_play_return_too() {
        let (mut s, probe) = state();
        let t0 = Instant::now();
        s.seek(Tick(480));
        s.request_toggle(t0, true);
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 5000);
        s.request_toggle(t0, true);
        assert_eq!(probe.sent().last(), Some(&Command::Seek { tick: 480 }));
        assert_eq!(s.take_returned_playhead(), Some(Tick(480)));
        // Ein wartendes Play merkt sich die Position, an der es dann wirklich startet.
        let (mut s, probe) = state();
        s.request_play(t0, false);
        s.seek(Tick(960));
        assert!(s.poll_play_wait(t0 + Duration::from_millis(16), true));
        confirm(&probe, &mut s, true);
        s.stop();
        assert_eq!(probe.sent().last(), Some(&Command::Seek { tick: 960 }));
    }

    #[test]
    fn a_new_position_while_stopped_becomes_the_next_start() {
        let (mut s, probe) = state();
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 3000);
        s.stop();
        confirm(&probe, &mut s, false);
        s.take_returned_playhead();
        s.seek(Tick(1920));
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 4000);
        s.stop();
        assert_eq!(s.take_returned_playhead(), Some(Tick(1920)));
    }

    #[test]
    fn a_seek_while_playing_is_the_new_start() {
        let (mut s, probe) = state();
        s.play();
        confirm(&probe, &mut s, true);
        s.seek(Tick(7680));
        at(&probe, &mut s, 9000);
        s.stop();
        assert_eq!(s.take_returned_playhead(), Some(Tick(7680)));
    }

    #[test]
    fn loop_wraps_do_not_change_the_start() {
        let (mut s, probe) = state();
        s.seek(Tick(100));
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 3800);
        at(&probe, &mut s, 1000);
        at(&probe, &mut s, 1500);
        s.stop();
        assert_eq!(s.take_returned_playhead(), Some(Tick(100)));
    }

    #[test]
    fn a_second_play_while_running_keeps_the_start() {
        let (mut s, probe) = state();
        s.seek(Tick(100));
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 5000);
        s.play();
        s.stop();
        assert_eq!(s.take_returned_playhead(), Some(Tick(100)));
    }

    #[test]
    fn the_return_can_be_switched_off() {
        let (mut s, probe) = state();
        s.set_return_to_start(false);
        s.seek(Tick(100));
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 5000);
        s.stop();
        assert_eq!(probe.sent().last(), Some(&Command::Stop));
        assert_eq!(s.take_returned_playhead(), None);
    }

    #[test]
    fn a_recording_is_finalized_before_the_playhead_returns() {
        let (mut s, probe) = state();
        s.seek(Tick(480));
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 9000);
        s.stop_with_take(true);
        assert_eq!(
            probe.order(),
            vec![
                "Seek { tick: 480 }",
                "Play",
                "stop_recording",
                "Stop",
                "Seek { tick: 480 }"
            ]
        );
    }

    #[test]
    fn pause_halts_without_moving_the_playhead() {
        let (mut s, probe) = state();
        s.seek(Tick(480));
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 6000);
        assert!(!s.paused());
        s.pause();
        confirm(&probe, &mut s, false);
        assert!(s.paused());
        assert_eq!(probe.sent().last(), Some(&Command::Stop));
        assert_eq!(s.take_returned_playhead(), None);
        // Play setzt fort, ohne den gemerkten Start zu ersetzen.
        s.play();
        confirm(&probe, &mut s, true);
        assert!(!s.paused());
        at(&probe, &mut s, 9000);
        s.stop();
        assert_eq!(s.take_returned_playhead(), Some(Tick(480)));
    }

    #[test]
    fn stop_after_a_pause_returns_to_the_start() {
        let (mut s, probe) = state();
        s.seek(Tick(480));
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 6000);
        s.pause();
        confirm(&probe, &mut s, false);
        s.stop();
        assert_eq!(probe.sent().last(), Some(&Command::Seek { tick: 480 }));
        assert_eq!(s.take_returned_playhead(), Some(Tick(480)));
        assert!(!s.paused());
    }

    #[test]
    fn play_from_a_full_stop_remembers_the_new_position() {
        let (mut s, probe) = state();
        s.play();
        confirm(&probe, &mut s, true);
        s.pause();
        confirm(&probe, &mut s, false);
        s.stop();
        confirm(&probe, &mut s, false);
        s.take_returned_playhead();
        s.seek(Tick(1920));
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 4000);
        s.stop();
        assert_eq!(s.take_returned_playhead(), Some(Tick(1920)));
    }

    #[test]
    fn pause_while_stopped_does_nothing_and_cancels_a_wait() {
        let (mut s, probe) = state();
        s.pause();
        assert!(probe.sent().is_empty());
        assert!(!s.paused());
        s.request_play(Instant::now(), false);
        s.pause();
        assert!(!s.play_waiting());
        assert!(probe.sent().is_empty());
    }

    #[test]
    fn toggling_off_a_recording_finalizes_the_take_before_stop() {
        let (mut s, probe) = state();
        s.seek(Tick(480));
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 9000);
        s.request_toggle_with_take(Instant::now(), true, true);
        assert_eq!(
            probe.order(),
            vec![
                "Seek { tick: 480 }",
                "Play",
                "stop_recording",
                "Stop",
                "Seek { tick: 480 }"
            ]
        );
    }

    #[test]
    fn pausing_a_recording_finalizes_the_take_and_keeps_the_playhead() {
        let (mut s, probe) = state();
        s.seek(Tick(480));
        s.play();
        confirm(&probe, &mut s, true);
        at(&probe, &mut s, 9000);
        s.pause_with_take(true);
        assert_eq!(
            probe.order(),
            vec!["Seek { tick: 480 }", "Play", "stop_recording", "Stop"]
        );
    }

    #[test]
    fn play_and_stop_send_their_commands() {
        let (mut s, probe) = state();
        s.play();
        s.stop();
        assert_eq!(
            probe.sent(),
            vec![Command::Play, Command::Stop, Command::Seek { tick: 0 }]
        );
    }

    #[test]
    fn toggle_follows_the_confirmed_state() {
        let (mut s, probe) = state();
        s.toggle_play();
        probe.push_event(Event::Transport {
            playing: true,
            bpm: 120.0,
        });
        assert!(s.poll(0.0));
        s.toggle_play();
        assert_eq!(probe.sent(), vec![Command::Play, Command::Stop]);
    }

    #[test]
    fn answer_to_a_command_is_picked_up_without_waiting_for_the_timer() {
        let (mut s, probe) = state();
        probe.push_event(Event::Transport {
            playing: true,
            bpm: 90.0,
        });
        s.nudge_bpm(1.0, |_| None);
        assert!(s.transport.playing);
        assert_eq!(s.transport.bpm, 90.0);
    }

    #[test]
    fn nudge_sends_a_clamped_tempo() {
        let (mut s, probe) = state();
        s.nudge_bpm(10.0, |_| None);
        s.nudge_bpm(-1000.0, |_| None);
        assert_eq!(
            probe.sent(),
            vec![
                Command::SetTempo { bpm: 130.0 },
                Command::SetTempo { bpm: 20.0 }
            ]
        );
    }

    #[test]
    fn poll_without_news_reports_no_change() {
        let (mut s, _probe) = state();
        assert!(!s.poll(0.016));
        assert!(!s.poll(0.016));
    }

    #[test]
    fn level_event_is_a_change_and_the_decay_is_one_too() {
        let (mut s, probe) = state();
        probe.push_event(master(1.0));
        assert!(s.poll(0.016));
        assert_eq!(s.meter.left_bar(), 1.0);
        assert!(s.poll(0.5), "falling meter must redraw");
        assert!(s.meter.left_bar() < 1.0);
    }

    #[test]
    fn repeated_identical_level_with_decayed_meter_settles() {
        let (mut s, probe) = state();
        probe.push_event(master(1.0));
        s.poll(0.0);
        s.poll(1000.0); // fällt bis zum Boden
        assert!(!s.poll(0.016), "silent meter at the floor is no change");
    }

    fn toggle_cmd(track: u32, step: u16) -> Command {
        Command::ToggleStep {
            track: TrackId(track),
            step,
        }
    }

    fn confirm_tempo(probe: &RecordingLink, bpm: f32) {
        probe.push_event(Event::Transport {
            playing: false,
            bpm,
        });
    }

    #[test]
    fn nothing_to_undo_sends_nothing() {
        let (mut s, probe) = state();
        assert!(s.undo().is_empty());
        assert!(s.redo().is_empty());
        assert!(probe.sent().is_empty());
    }

    #[test]
    fn undoing_a_step_click_sends_the_toggle_again_and_returns_it() {
        let (mut s, probe) = state();
        s.send_command(toggle_cmd(1, 4));
        assert_eq!(s.undo(), vec![toggle_cmd(1, 4)]);
        assert_eq!(probe.sent(), vec![toggle_cmd(1, 4), toggle_cmd(1, 4)]);
    }

    #[test]
    fn undo_and_redo_are_not_recorded_themselves() {
        let (mut s, probe) = state();
        s.send_command(toggle_cmd(1, 4));
        s.undo();
        assert!(!s.history().can_undo());
        assert!(s.history().can_redo());
        assert_eq!(s.redo(), vec![toggle_cmd(1, 4)]);
        assert_eq!(s.history().undo_len(), 1);
        assert!(!s.history().can_redo());
        assert_eq!(probe.sent().len(), 3);
    }

    #[test]
    fn a_group_is_one_undo_step_and_goes_to_the_engine() {
        let (mut s, probe) = state();
        s.send_group(&[toggle_cmd(1, 0), toggle_cmd(1, 2)], "Muster".into());
        assert_eq!(probe.sent(), [toggle_cmd(1, 0), toggle_cmd(1, 2)]);
        assert_eq!(s.history().undo_len(), 1);
        assert_eq!(s.history().undo_label().as_deref(), Some("Muster"));
        assert_eq!(s.undo(), vec![toggle_cmd(1, 2), toggle_cmd(1, 0)]);
        assert_eq!(s.redo(), vec![toggle_cmd(1, 0), toggle_cmd(1, 2)]);
    }

    #[test]
    fn a_recorded_group_sends_nothing_itself() {
        let (mut s, probe) = state();
        s.record_group(&[toggle_cmd(1, 0), toggle_cmd(1, 2)], "Muster".into());
        assert!(probe.sent().is_empty());
        assert_eq!(s.history().undo_len(), 1);
    }

    #[test]
    fn a_group_of_one_toggle_is_a_plain_step_edit_and_an_empty_group_is_nothing() {
        let (mut s, _probe) = state();
        s.send_group(&[], "leer".into());
        assert!(!s.history().can_undo());
        s.send_group(&[toggle_cmd(1, 4)], "egal".into());
        assert_eq!(
            s.history().undo_label().as_deref(),
            Some("Step 5 auf Spur 1 umschalten")
        );
    }

    #[test]
    fn project_edits_are_recorded_and_undone_through_the_shared_history() {
        use crate::history::{TrackFlag, TrackFlagEdit};
        use crate::song::demo::demo_project;
        let (mut s, probe) = state();
        let mut project = demo_project();
        let drums = project.tracks[0].id;
        let edit = TrackFlagEdit {
            track: drums,
            name: "Drums".into(),
            flag: TrackFlag::Mute,
            value: true,
        };
        edit.apply_project(&mut project);
        s.record(edit);
        assert_eq!(
            s.history().undo_label().as_deref(),
            Some("Drums stummschalten")
        );
        // Ein Step Edit dazwischen: Undo geht in umgekehrter Reihenfolge durch beide Arten.
        s.send_command(toggle_cmd(1, 4));
        assert_eq!(s.undo_in(&mut project), vec![toggle_cmd(1, 4)]);
        assert!(project.tracks[0].mute);
        assert!(s.undo_in(&mut project).is_empty());
        assert!(!project.tracks[0].mute);
        assert!(s.redo_in(&mut project).is_empty());
        assert!(project.tracks[0].mute);
        assert_eq!(s.redo_in(&mut project), vec![toggle_cmd(1, 4)]);
        // Die Projekt Änderung selbst erzeugt nie einen Befehl für die Engine.
        assert_eq!(probe.sent().len(), 3);
    }

    #[test]
    fn a_new_send_track_is_undone_and_redone_with_the_same_id() {
        use crate::song::demo::demo_project;
        use crate::song::send_track::new_send_edit;
        let (mut s, _probe) = state();
        let mut project = demo_project();
        let edit = new_send_edit(&mut project, &Theme::dark());
        let id = edit.track.id;
        edit.apply_project(&mut project);
        s.record(edit);
        assert_eq!(project.tracks.len(), 9);
        assert!(s.undo_in(&mut project).is_empty());
        assert!(project.track(id).is_none());
        assert!(s.redo_in(&mut project).is_empty());
        assert_eq!(project.tracks.last().map(|t| t.id), Some(id));
    }

    #[test]
    fn a_new_click_after_undo_drops_the_redo() {
        let (mut s, _probe) = state();
        s.send_command(toggle_cmd(1, 4));
        s.undo();
        s.send_command(toggle_cmd(1, 5));
        assert!(!s.history().can_redo());
        assert!(s.redo().is_empty());
    }

    #[test]
    fn undo_commands_bring_the_local_grid_back() {
        let (mut s, _probe) = state();
        let mut g = grid();
        let start = g.clone();
        for step in [2, 7, 2] {
            let cmd = g.toggle(0, step).expect("valid step");
            s.send_command(cmd);
        }
        let after = g.clone();
        assert_ne!(after, start);
        while s.history().can_undo() {
            for cmd in s.undo() {
                g.apply_command(&cmd);
            }
        }
        assert_eq!(g, start);
        while s.history().can_redo() {
            for cmd in s.redo() {
                g.apply_command(&cmd);
            }
        }
        assert_eq!(g, after);
    }

    #[test]
    fn a_tempo_click_is_recorded_and_undo_restores_the_confirmed_tempo() {
        let (mut s, probe) = state();
        confirm_tempo(&probe, 130.0);
        s.nudge_bpm(10.0, |_| None);
        assert_eq!(
            s.history().undo_label().as_deref(),
            Some("Tempo auf 130 BPM")
        );
        assert_eq!(s.undo(), vec![Command::SetTempo { bpm: 120.0 }]);
        assert_eq!(
            probe.sent(),
            vec![
                Command::SetTempo { bpm: 130.0 },
                Command::SetTempo { bpm: 120.0 }
            ]
        );
    }

    #[test]
    fn setting_the_tempo_is_one_undoable_edit() {
        let (mut s, probe) = state();
        confirm_tempo(&probe, 120.0);
        s.poll(0.0);
        s.set_bpm(128.0, |_| None);
        assert_eq!(
            s.history().undo_label().as_deref(),
            Some("Tempo auf 128 BPM")
        );
        assert_eq!(s.undo(), vec![Command::SetTempo { bpm: 120.0 }]);
        assert_eq!(probe.sent()[0], Command::SetTempo { bpm: 128.0 });
    }

    /// Eine Gruppe mit einem Clip, der von `from` nach `to` wandert.
    fn move_group(project: &mut Project, to: u64) -> GroupClipEdit {
        use crate::timeline::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit};
        let track = project.tracks[0].id;
        let before = project.tracks[0].clips[0].clone();
        let mut after = before.clone();
        after.start = Tick(to);
        GroupClipEdit {
            kind: ClipEditKind::Align,
            edits: vec![ReplaceClipEdit {
                kind: ClipEditKind::Align,
                before: Some(ClipPlacement {
                    track,
                    index: 0,
                    clip: before,
                }),
                after: Some(ClipPlacement {
                    track,
                    index: 0,
                    clip: after,
                }),
                also: None,
            }],
        }
    }

    #[test]
    fn tempo_and_alignment_are_one_undo_step() {
        let (mut s, probe) = state();
        confirm_tempo(&probe, 120.0);
        s.poll(0.0);
        let mut project = crate::song::demo::demo_project();
        let start = project.tracks[0].clips[0].start;
        let group = move_group(&mut project, start.0 + 480);
        group.apply_project(&mut project);
        s.set_bpm_and_align(128.0, None, group);
        assert_eq!(s.history().undo_len(), 1);
        let label = s.history().undo_label().unwrap_or_default();
        assert!(
            label.contains("128") && label.contains("ausrichten"),
            "{label}"
        );
        assert_eq!(
            s.undo_in(&mut project),
            vec![Command::SetTempo { bpm: 120.0 }]
        );
        assert_eq!(project.tracks[0].clips[0].start, start);
    }

    #[test]
    fn alignment_alone_is_one_step_without_a_tempo_command() {
        let (mut s, probe) = state();
        confirm_tempo(&probe, 128.0);
        s.poll(0.0);
        let mut project = crate::song::demo::demo_project();
        let start = project.tracks[0].clips[0].start;
        let group = move_group(&mut project, start.0 + 480);
        group.apply_project(&mut project);
        s.set_bpm_and_align(128.0, None, group);
        assert_eq!(s.history().undo_len(), 1);
        assert_eq!(s.undo_in(&mut project), Vec::<Command>::new());
        assert_eq!(project.tracks[0].clips[0].start, start);
    }

    #[test]
    fn setting_the_same_tempo_records_nothing() {
        let (mut s, probe) = state();
        confirm_tempo(&probe, 128.0);
        s.poll(0.0);
        s.set_bpm(128.0, |_| None);
        assert!(!s.history().can_undo());
    }

    #[test]
    fn a_tempo_click_that_changes_nothing_is_not_recorded() {
        let (mut s, probe) = state();
        confirm_tempo(&probe, 400.0);
        s.poll(0.0);
        s.nudge_bpm(1.0, |_| None);
        assert!(!s.history().can_undo());
    }

    #[test]
    fn master_volume_goes_to_the_engine_but_is_not_an_edit() {
        let (mut st, probe) = state();
        st.send_command(Command::SetParam {
            param: crate::link::MASTER_VOLUME,
            value: 0.5,
        });
        assert_eq!(
            probe.sent(),
            [Command::SetParam {
                param: crate::link::MASTER_VOLUME,
                value: 0.5
            }]
        );
        assert!(st.undo().is_empty());
        assert_eq!(st.history().undo_label(), None);
    }

    #[test]
    fn transport_buttons_are_not_edits() {
        let (mut s, _probe) = state();
        s.play();
        s.stop();
        s.toggle_play();
        assert!(!s.history().can_undo());
    }
}
