//! Song Seite: oben die Werkzeugleiste, darunter links die Spurliste und rechts die Zeitleiste.
//! Dieselbe Seite hängt auch oben auf der Beat Seite, dort eingeklappt
//! ([`SongPage::set_compact`]).
//!
//! Die Seite besitzt das Projekt (ADR 0010). Änderungen der Spurliste (M, S, Rec) wendet sie
//! sofort an und meldet sie als [`SongEvent`], die Shell legt sie in ihre Historie.
//!
//! Die Seite hält auch die Verdrahtung der beiden Ansichten (Logik ohne gpui in
//! [`crate::song::wiring`]):
//!
//! * Die Zeitleiste bekommt nach jeder Projektänderung eine Kopie in Spurlisten Reihenfolge
//!   ([`SongPage::project_edited`]).
//! * Die senkrechte Scroll Position liegt nur hier ([`SharedScroll`]), Spurliste und
//!   Zeitleiste lesen sie.
//! * Die Werkzeugleiste steuert Snap und Zoom der Zeitleiste, deren Auswahl merkt sich die Seite.
//! * Der Abspielkopf folgt der Engine ([`SongPage::apply_engine_events`]).

use std::cell::{Cell, RefCell};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::{
    App, AppContext, Bounds, Context, Entity, EventEmitter, FocusHandle, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement, Pixels,
    Point, Render, ScrollEvent, Styled, Subscription, Window, canvas, div, prelude::FluentBuilder,
    px,
};
use rustdaw_model::{ClipId, Project, Rgb, Tick, TrackId, TrackKind};
use rustdaw_protocol::Event;

use crate::design::{CHORD_LANE_H, RULER_H, TEMPO_LANE_H, TRACK_HEADER_H};
use crate::dnd::{is_midi_path, is_song_file};
use crate::history::{AddTrackEdit, Edit, SetTrackColorEdit, TrackFlag, TrackFlagEdit};
use crate::midi_learn::ControlTarget;
use crate::mixer::FADER_RESET_DB;
use crate::mixer::strip::SetVolumeEdit;
use crate::song::asset_peaks::AssetPeaks;
use crate::song::chord_edit::{ChordEdit, KeyEdit};
use crate::song::clip_load::ClipLoads;
use crate::song::colors::{next_free_color, set_color_edit};
use crate::song::comp_guard::{admit, admit_group};
use crate::song::demo::{empty_project, loaded};
use crate::song::folders::expand_folders;
use crate::song::freeze::{FrozenTracks, NoFreezer, TrackFreezer, apply};
use crate::song::import::{
    Anchor, AssetTable, AudioProbe, DropTarget, ImportAudioEdit, ImportReport, NoProbe,
    clip_audio_path, drop_log_line, drop_start, plan_import_at, plan_new_track_clip,
    plan_recording, probe_files, target_rejects_audio, tempo_source_path,
};
use crate::song::inserts::{self, ChipAction, InsertEdit};
use crate::song::lane_rows::LanesShown;
use crate::song::master_row_view;
use crate::song::midi_files::{ImportMidiEdit, MidiFiles, NoMidiFiles};
use crate::song::new_track::new_track_edit;
use crate::song::pads::{PadRequest, READ_ONLY_NOTE, engine_tick};
use crate::song::page_logic::{RenameKey, clip_name, hover_next, recording_status, rename_key};
use crate::song::plugin_choice;
use crate::song::publish::{ClickSettings, SongSnapshot, build_snapshot};
use crate::song::record_place::{TakeTiming, place};
use crate::song::retime::{Retimed, Retimer};
use crate::song::send_overlay::SendsView;
use crate::song::send_track::new_send_edit;
use crate::song::sends::{AddSendTrackEdit, SetSendEdit};
use crate::song::stems::song_files;
use crate::song::stretch::{
    ClipStretcher, NoStretcher, StretchAlgo, plan_stretch, stretch_ratio, stretched_file_name,
};
use crate::song::track_actions::{
    CollapseTrack, DuplicateTrack, ExpandTrack, LIST_CONTEXT, MoveTrackDown, MoveTrackUp,
    NAV_CONTEXT, SelectFirstTrack, SelectLastTrack, SelectNextTrack, SelectPrevTrack,
    ToggleTrackArm, ToggleTrackMute, ToggleTrackSolo,
};
use crate::song::track_keys;
use crate::song::track_keys::{
    Fold, MoveDir, Step, fold_change, move_step, reveal_scroll, row_index,
};
use crate::song::track_layout::{
    BORDER_HIT_W, Border, BorderDrag, Collapsed, ColumnWidths, borders, master_lanes_h, row_layout,
    track_blocks,
};
use crate::song::track_list::{self, SlotWindow, has_rec_button, toggle_edit};
use crate::song::track_manage_view::{self, RowUi};
use crate::song::track_ops::{
    NameInput, OpenMenu, TrackDrag, TrackManageEdit, TrackMenuItem, content_y, delete_edit,
    display_order, duplicate_edit, line_for_gap, rename_edit, selection_after_delete,
};
use crate::song::track_sidebar;
use crate::song::track_view::{Sidebar, TrackView, TrackViewMode, list_avail};
use crate::song::track_volume::{volume_edit, wheel_db};
use crate::song::track_volume_view::VolumeBounds;
use crate::song::wiring::{SharedScroll, TRAILING_ROWS, clip_exists, ordered_project};
use crate::theme::Theme;
use crate::timeline::arrange::{ArrangeEdit, ArrangeRequest};
use crate::timeline::autolane_edit::{AddLaneEdit, LaneEdit, RecordLaneEdit, RemoveLaneEdit};
use crate::timeline::edit::ReplaceClipEdit;
use crate::timeline::editmode::EditMode;
use crate::timeline::group::GroupClipEdit;
use crate::timeline::input::WHEEL_LINE_PX;
use crate::timeline::markers::MarkersEdit;
use crate::timeline::overview_strip::{OverviewEvent, OverviewStrip};
use crate::timeline::tempolane::TempoEdit;
use crate::timeline::toolstrip::{Toolstrip, ToolstripEvent};
use crate::timeline::view::{FilesDropped, TimelineEvent, TimelineView};
use crate::timeline::viewport::Snap;
use crate::transients::{
    DEFAULT_STEP, NoTransientDetector, TransientCache, TransientDetector, sensitivity_of,
};
use crate::widgets::slider::{Scale, SliderState};

mod align;
mod chords;
mod clipboard;
mod freeze;
mod lanes;
mod master;
mod midi;
mod pads;
mod project;
mod stems;
mod takes;
mod tempo;
mod transients;

pub use align::ClipPlace;

/// Ereignis der Song Seite an die Shell.
#[derive(Clone, Debug, PartialEq)]
pub enum SongEvent {
    /// Rechtsklick auf einen Lautstärkeregler: das Menü "MIDI zuweisen" (ADR 0071).
    MidiMenu {
        /// Der Regler.
        target: ControlTarget,
        /// Die Stelle des Klicks im Fenster.
        at: Point<Pixels>,
    },
    /// "I" einer Spur im Spurkopf wurde geklickt. Die Shell schaltet den Zustand um.
    ToggleMonitor(TrackId),
    /// Die Seite hat ihr Projekt geändert. Der Edit ist schon angewendet, die Shell zeichnet
    /// ihn nur noch in der Historie auf.
    Edit(TrackFlagEdit),
    /// Die Seite hat eine Spur angelegt (Audio, MIDI oder Send). Der Edit ist schon angewendet.
    AddTrack(Box<AddTrackEdit>),
    /// Die Seite hat die Farbe einer Spur geändert, eventuell mit Tausch. Der Edit ist schon
    /// angewendet.
    SetColor(Box<SetTrackColorEdit>),
    /// Eine Absicht aus der Pad Ansicht. Die Shell lehnt sie ab oder gibt sie an
    /// [`SongPage::apply_pad`].
    PadRequest(PadRequest),
    /// Das Kürzel für die Schleife in der Zeitleiste wurde gedrückt. Die Shell schaltet
    /// `chrome.looping` um und gibt es mit `SongPage::set_looping` zurück.
    ToggleLoop,
    /// Die Seite hat Audio Dateien als Clips (und neue Spuren) angelegt. Der Edit ist schon
    /// angewendet, es ist ein einziger Schritt für die ganze Ablage.
    ImportAudio(Box<ImportAudioEdit>),
    /// Die Seite hat MIDI Dateien als Clips (und neue Spuren) angelegt und in einem leeren Projekt
    /// ihr Tempo übernommen (ADR 0069). Schon angewendet, ein einziger Schritt.
    ImportMidi(Box<ImportMidiEdit>),
    /// Meldung für die Titelleiste, etwa das Ergebnis eines Imports.
    Status(String),
    /// Nach [`SongEvent::ImportAudio`]: die Dateinamen der angelegten Clips. Die Shell fragt dann
    /// (je nach Auto BPM), ob das Tempo erkannt werden soll.
    AudioImported(Vec<PathBuf>),
    /// Die Seite hat eine Sektion angelegt, geändert oder gelöscht (Zeitleiste).
    /// Der Edit ist schon angewendet.
    Arrange(ArrangeEdit),
    /// Die Seite hat die Tempo Karte geändert (Tempo Spur). Der Edit ist schon angewendet. Die
    /// Shell zeichnet ihn auf und gleicht das Tempo der Transportleiste (Punkt bei Tick 0) ab, die
    /// Karte selbst geht mit dem nächsten Stand des Songs an die app.
    TempoEdit(Box<Retimed<TempoEdit>>),
    /// Die Marker haben sich geändert. Der Edit ist schon angewendet.
    MarkerEdit(Box<MarkersEdit>),
    /// Die Akkorde haben sich geändert (Akkord Spur, ADR 0042). Schon angewendet.
    ChordEdit(Box<ChordEdit>),
    /// Die Tonarten haben sich geändert. Schon angewendet.
    KeyEdit(Box<KeyEdit>),
    /// Die Seite hat eine Automation Lane geändert (Punkte, Kurvenform, Modus). Der Edit ist
    /// schon angewendet, die Shell zeichnet ihn nur auf.
    LaneEdit(Box<LaneEdit>),
    /// Die Aufnahme von Automation hat eine Strecke in eine Lane geschrieben (Touch, Latch,
    /// Write). Schon angewendet, die Shell zeichnet sie als einen Schritt auf.
    RecordLane(Box<RecordLaneEdit>),
    /// Die Seite hat eine Automation Lane angelegt. Schon angewendet.
    AddLane(Box<AddLaneEdit>),
    /// Die Seite hat eine Automation Lane entfernt. Schon angewendet.
    RemoveLane(Box<RemoveLaneEdit>),
    /// Die Seite hat eine Spur umbenannt, gelöscht, dupliziert oder verschoben. Der Edit ist
    /// schon angewendet.
    Manage(Box<TrackManageEdit>),
    /// Die Seite hat einen Clip bearbeitet (verschoben, gekürzt, kopiert, gelöscht,
    /// dupliziert). Der Edit ist schon angewendet.
    ClipEdit(Box<ReplaceClipEdit>),
    /// Die Seite hat mehrere Clips gemeinsam bewegt, kopiert oder gelöscht, ein Schritt der
    /// Historie. Der Edit ist schon angewendet.
    ClipGroupEdit(Box<GroupClipEdit>),
    /// Takes und Comp geändert (ADR 0038), auch eine Loop Aufnahme. Der Edit ist schon
    /// angewendet.
    CompEdit(Box<crate::song::comp_edit::CompEdit>),
    /// Die Seite hat einen Insert Platz geändert (einsetzen, entfernen, Bypass, verschieben).
    /// Der Edit ist schon angewendet.
    Insert(Box<InsertEdit>),
    /// Ein Effekt wurde auf einen Spurkopf oder einen Insert Platz gezogen. Die Shell macht daraus
    /// Insert Edits (siehe [`crate::fxdrop::plan_drop`]).
    FxDrop {
        /// Wohin er fiel.
        target: crate::fxdrop::FxTarget,
        /// Was gezogen wurde.
        drag: crate::fxdrop::FxDrag,
        /// Strg beim Loslassen: Platz verschieben statt kopieren.
        ctrl: bool,
    },
    /// Die Seite hat einen Send geändert (anlegen, ändern, entfernen). Schon angewendet.
    SetSend(SetSendEdit),
    /// Die Seite hat eine Send Spur samt Send angelegt, ein Schritt. Schon angewendet.
    AddSendTrack(Box<AddSendTrackEdit>),
    /// Die Seite hat die Lautstärke einer Spur am Regler im Spurkopf geändert, derselbe Edit
    /// wie am Fader des Mixers. Schon angewendet, Schritte eines Zugs fassen sich zusammen.
    Volume(SetVolumeEdit),
    /// Linksklick auf einen belegten Platz der Master Zeile: die Shell zeigt das Effektfenster.
    OpenMasterEffect {
        /// Platz im Master, 0 bis 9.
        slot: usize,
    },
    /// Menü eines Master Platzes in der Master Zeile: einsetzen oder entfernen. Die Shell macht
    /// denselben Edit wie der Mixer (ein Undo Schritt).
    MasterInsert {
        /// Platz im Master, 0 bis 9.
        slot: usize,
        /// Die Wahl im Menü.
        choice: crate::mixer::InsertChoice,
    },
    /// Bypass eines Master Platzes in der Master Zeile umlegen (ein Undo Schritt).
    MasterBypass {
        /// Platz im Master, 0 bis 9.
        slot: usize,
    },
    /// Die Master Lautstärke wurde am Regler der Master Zeile auf diesen Pegel gestellt (dB).
    /// Bedienung wie am Fader des Mixers, kein Edit.
    MasterVolume(f32),
    /// Doppelklick auf einen MIDI Clip: die Shell zeigt die Piano Roll. Der Clip ist schon
    /// gewählt ([`SongPage::selected`]).
    OpenPianoRoll,
    /// Clip Menü "Tempo aus Clip erkennen": die Datei des Clips, `None` ohne Datei (etwa im Demo
    /// Projekt). Die Shell erkennt oder meldet das.
    DetectTempo(Option<PathBuf>),
    /// Clip Menü oder Befehl "Auf Takt ausrichten": die Clips. Die Shell fragt die Schläge im
    /// Hintergrund und richtet danach aus (siehe [`SongPage::apply_alignment`]).
    AlignRequest(Vec<ClipId>),
    /// Clip Menü "Clip an Projekt Tempo anpassen": Clip, Name und Datei (`None` ohne Datei). Die
    /// Shell fragt Tempo und Verfahren und ruft danach [`SongPage::start_stretch`].
    StretchRequest {
        /// Der Clip.
        clip: ClipId,
        /// Sein Name.
        name: String,
        /// Seine Datei.
        path: Option<PathBuf>,
    },
    /// Die Spur Einstellungen wurden verlangt (Kontextmenü des Spurkopfs oder Befehl): die Shell
    /// zeigt das Fenster der Spur oder holt es nach vorn.
    OpenTrackSettings(TrackId),
    /// Linksklick auf einen belegten Insert Chip: die Shell zeigt das Effektfenster.
    OpenEffect {
        /// Spur des Platzes.
        track: TrackId,
        /// Platz in der Spur, 0 bis 9.
        slot: usize,
    },
    /// Zeile "Ketten" im Menü eines Platzes: die Shell zeigt die Liste der Effektketten (ADR 0073).
    OpenChains {
        /// Wessen Plätze eine Kette belegt.
        owner: crate::popup::effect_logic::InsertOwner,
        /// Wo das Menü stand.
        at: Point<Pixels>,
    },
    /// Der Nutzer hat den Abspielkopf versetzt (Klick ins Lineal, Marker, Sektion). Die
    /// Zeitleiste zeigt ihn schon dort, die Shell schickt den Sprung an die Engine.
    Seek(Tick),
    /// Der Nutzer hat die Ansicht der Spurliste geändert (Spalten Inserts und Sends, Spalten
    /// oder Seitenleiste). Schon angewendet, die Shell merkt sie in den Einstellungen.
    TrackView(TrackView),
    /// Menü "Spur einfrieren": die Shell sammelt die Reglerwerte der Inserts und ruft danach
    /// [`SongPage::start_freeze`].
    FreezeRequest(TrackId),
}

/// Fokus und Rückgabe der offenen Farbauswahl. Dass sie offen ist und für welche Spur, steht
/// in `SongPage::menu` ([`OpenMenu::Color`]), hier nur, was daran hängt.
struct ColorPicker {
    /// Die Spur der Auswahl, damit ein Wechsel des Menüs auffällt.
    track: TrackId,
    /// Fokus der Auswahl, damit Escape sie schließen kann.
    focus: FocusHandle,
    /// Was vor dem Öffnen den Fokus hatte (die Shell). Beim Schließen bekommt es ihn zurück,
    /// sonst wären die Kürzel der Shell tot, bis der Nutzer irgendwo klickt.
    restore: Option<FocusHandle>,
}

/// Eine laufende Namenseingabe am Ort.
struct Renaming {
    track: TrackId,
    input: NameInput,
}

/// Das offene Menü an einem Insert Platz: Effektauswahl bei freiem, Chip Menü bei belegtem
/// Platz. Welches von beiden, folgt dem Inhalt des Platzes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InsertMenu {
    /// Spur des Platzes.
    pub track: TrackId,
    /// Platz in der Spur, 0 bis 9.
    pub slot: usize,
    /// Stelle im Fenster, an der das Menü erscheint (Klickposition).
    pub at: Point<Pixels>,
}

/// Die Song Seite mit Spurliste.
pub struct SongPage {
    pub(crate) theme: Theme,
    /// Zählt die Projektwechsel (siehe [`SongPage::epoch`]).
    epoch: u64,
    /// Laufende Aufträge im Hintergrund (siehe [`SongPage::is_busy`]).
    jobs: usize,
    pub(crate) project: Project,
    insert_window: SlotWindow,
    send_window: SlotWindow,
    /// Werkzeugleiste über der ganzen Seite.
    toolstrip: Entity<Toolstrip>,
    /// Übersichtsleiste unter der Zeitleiste.
    overview: Entity<OverviewStrip>,
    /// Ob die Übersichtsleiste sichtbar ist.
    overview_on: bool,
    /// Zeitleiste rechts neben der Spurliste.
    timeline: Entity<TimelineView>,
    /// Die eine Quelle der senkrechten Scroll Position von Spurliste und Zeitleiste.
    scroll: SharedScroll,
    /// Das offene Menü, höchstens eines: Spur Kontextmenü, Menü eines Insert Platzes oder
    /// Farbauswahl einer Spur.
    menu: OpenMenu<Point<Pixels>, InsertMenu>,
    /// Der gewählte Clip der Zeitleiste mit seiner Spur.
    selected: Option<(TrackId, ClipId)>,
    /// Fokus der geöffneten Farbauswahl, solange `menu` sie offen hält.
    picker: Option<ColorPicker>,
    /// Fokus, den die nächste Zeichnung zurückgibt, nachdem die Farbauswahl geschlossen wurde.
    pending_focus: Option<FocusHandle>,
    /// Die Audio Dateien des Projekts: Pfad, Dauer und grobe Spitzenwerte je [`AssetId`].
    ///
    /// [`AssetId`]: rustdaw_model::AssetId
    assets: Rc<RefCell<AssetTable>>,
    /// Liest abgelegte Dateien, die app speist sie ein. Vorgabe: liest nichts.
    probe: Arc<dyn AudioProbe>,
    /// Liest MIDI Dateien, die app speist es ein. Vorgabe: liest nichts.
    midi: Arc<dyn MidiFiles>,
    /// Dehnt Dateien, die app speist sie ein. Vorgabe: dehnt nichts.
    stretcher: Arc<dyn ClipStretcher>,
    /// Zähler für eindeutige Namen gedehnter Dateien.
    stretch_serial: u64,
    /// Rendert eingefrorene Spuren, die app speist es ein. Vorgabe: friert nichts ein.
    freezer: Arc<dyn TrackFreezer>,
    /// Die eingefrorenen Spuren samt Datei (ADR 0043), auch veraltete.
    frozen: FrozenTracks,
    /// Die Spuren, deren Datei gerade zu Inhalt und Tempo passt.
    frozen_ids: HashSet<TrackId>,
    /// Die Spuren mit "I", von der Shell gesetzt (siehe [`crate::monitor::MonitorState`]).
    monitored: HashSet<TrackId>,
    /// Spuren, die gerade gerendert werden.
    freezing: HashSet<TrackId>,
    /// Tempo der Transportleiste, wie es die Shell zuletzt gemeldet hat.
    tempo_bpm: f32,
    /// Führt Audio bei einem Tempo Wechsel nach.
    retimer: Retimer,
    /// Hinweis zu den Ordnern der letzten Ablage.
    import_note: Option<String>,
    /// Die Clips des letzten Audio Imports, für die Ausrichtung nach der Tempo Erkennung.
    imported: Vec<ClipId>,
    /// Die gewählte Spur (Klick auf den Spurkopf).
    track_sel: Option<TrackId>,
    /// Die Spur, deren Name gerade geändert wird.
    rename: Option<Renaming>,
    /// Fokus der Spurliste: ein Klick auf eine Zeile setzt ihn hierher, damit die Pfeiltasten
    /// die Spuren bewegen.
    list_focus: FocusHandle,
    /// Fokus des Eingabefelds, entsteht beim ersten Umbenennen.
    rename_focus: Option<FocusHandle>,
    /// Das Eingabefeld soll beim nächsten Zeichnen den Fokus nehmen.
    focus_pending: bool,
    /// Wer den Fokus vor der Eingabe hatte, dorthin geht er danach zurück.
    restore_focus: Option<FocusHandle>,
    /// Die Eingabe ist zu Ende, der Fokus soll beim nächsten Zeichnen zurück.
    release_focus: bool,
    pad_panel: pads::PadPanel,
    /// Laufendes Ziehen eines Spurkopfs.
    drag: Option<TrackDrag>,
    /// Die Master Zeile oben in der Spurliste (Sitzungszustand).
    master: crate::song::master_row_view::MasterState,
    /// Obere Kante des Zeilenbereichs im Fenster, vom letzten Zeichnen gemessen.
    rows_top: Rc<Cell<f32>>,
    /// Die eingeklappten Spuren, Zustand der Ansicht und nicht des Projekts.
    collapsed: Collapsed,
    /// Die Spuren, deren Automation Zeilen gezeigt werden (Sitzungszustand).
    lanes_shown: LanesShown,
    /// Das offene Menü "+ Lane" (Sitzungszustand).
    lane_menu: Option<crate::song::lane_rows::LaneMenu<Point<Pixels>>>,
    /// Die Parameter der Plugins, für die Ziele der Automation.
    plugin_params: Arc<crate::timeline::plugin_params::PluginParams>,
    /// Breiten der Spalten der Spurliste, wie der Nutzer sie gezogen hat.
    cols: ColumnWidths,
    /// Laufendes Ziehen einer Spaltengrenze.
    col_drag: Option<BorderDrag>,
    /// Größe der Seite vom letzten Zeichnen, daran hängt, wie breit die Spurliste sein darf.
    page_bounds: Rc<Cell<Bounds<Pixels>>>,
    /// Halten die Abos auf Werkzeugleiste und Zeitleiste am Leben.
    _subscriptions: [Subscription; 4],
    /// Menüs und Send Fenster an den Send Feldern der Spurliste.
    pub(crate) sends: SendsView,
    /// Zählt jede Projektänderung, damit andere Ansichten (Mixer) nur dann eine Kopie holen.
    revision: u64,
    /// Laufender Zug am Lautstärke Regler eines Spurkopfs. Der Wert steht im Projekt, hier
    /// nur der Bezugspunkt des Zugs.
    volume_drag: Option<(TrackId, SliderState)>,
    /// Der Lautstärke Regler unter der Maus.
    volume_hover: Option<TrackId>,
    /// Lage der Lautstärke Regler im Fenster, vom letzten Zeichnen gemessen.
    volume_bounds: VolumeBounds,
    /// Ansicht der Spurliste: sichtbare Spalten, Spalten oder Seitenleiste.
    view: TrackView,
    /// Die Seitenleiste mit Inserts und Sends einer Spur.
    sidebar: Sidebar,
    /// Der laufende Mausdruck traf einen Knopf der Spurzeile (M, S, Rec, Pfeil, Regler). Die
    /// Knöpfe setzen es vor dem Druck auf die Zeile, die Zeile liest und löscht es.
    row_control: bool,
    /// Der laufende Druck auf eine Spurzeile und ob er einen Knopf traf, bis zum Klick.
    row_press: Option<(TrackId, bool)>,
    /// Die Seite steht auf der Beat Seite: Inserts und Sends sind eingeklappt (nur Anzeige).
    compact: bool,
    /// Erkennt die Einsätze der Audio Dateien, die app speist sie ein. Vorgabe: findet nichts.
    transient_detector: Arc<dyn TransientDetector>,
    /// Ergebnisse der Erkennung je Datei und Empfindlichkeitsstufe.
    transient_cache: Rc<RefCell<TransientCache>>,
    /// Die Transienten Anzeige ist an (Spiegel der Zeitleiste).
    transient_on: bool,
    /// Empfindlichkeit der Erkennung (Spiegel der Zeitleiste).
    transient_sensitivity: f32,
    /// Erkennt die Akkorde der Bezugsspur, dieselbe Erkennung wie das Akkord Panel.
    chord_analyzer: Arc<dyn crate::chords::ChordAnalyzer>,
    /// Zwischenspeicher und Buchführung der Analysen der Akkord Spur.
    chord_jobs: Rc<RefCell<crate::song::chord_feed::LaneJobs>>,
    /// Die Akkord Spur ist an (Spiegel der Zeitleiste).
    chord_on: bool,
    /// Gewählte Bezugsspur (Spiegel der Zeitleiste), `None` heißt die erste Audio Spur.
    chord_choice: Option<TrackId>,
}

impl EventEmitter<SongEvent> for SongPage {}

impl SongPage {
    /// Song Seite im gegebenen Theme mit dem leeren Projekt (siehe [`empty_project`]). Das Demo
    /// Projekt lädt der Befehl "Demo Projekt laden".
    pub fn new(theme: Theme, cx: &mut Context<Self>) -> Self {
        Self::with_project(empty_project(), theme, cx)
    }

    /// Song Seite über einem eigenen Projekt.
    pub fn with_project(project: Project, theme: Theme, cx: &mut Context<Self>) -> Self {
        let toolstrip = cx.new(|_| Toolstrip::new(theme));
        let assets = Rc::new(RefCell::new(AssetTable::seeded_from(&project)));
        let timeline = cx.new(|cx| {
            let mut view = TimelineView::new(
                Arc::new(ordered_project(&project, &LanesShown::default())),
                theme,
            );
            view.set_extra_rows(TRAILING_ROWS, cx);
            // Die Master Zeile der Spurliste ist immer da, die Zeitleiste hält Platz frei.
            view.set_master_lane(true, cx);
            view.set_rows(
                row_layout(&project, &Collapsed::default(), &LanesShown::default()),
                cx,
            );
            // Importierte Clips zeigen die Wellenform ihrer Datei.
            view.set_peak_source(Box::new(AssetPeaks::new(assets.clone())), cx);
            view
        });
        let overview = cx.new(|_| OverviewStrip::new(timeline.clone(), theme));
        let subscriptions = [
            cx.subscribe(&overview, |page, _strip, event: &OverviewEvent, cx| {
                page.on_overview(event, cx)
            }),
            cx.subscribe(&toolstrip, |page, _strip, event: &ToolstripEvent, cx| {
                page.on_toolstrip(event, cx)
            }),
            cx.subscribe(&timeline, |page, _timeline, event: &TimelineEvent, cx| {
                page.on_timeline(event, cx)
            }),
            cx.subscribe(&timeline, |page, _timeline, drop: &FilesDropped, cx| {
                page.import_files(drop.paths.clone(), drop.target, cx)
            }),
        ];
        Self {
            theme,
            epoch: 0,
            jobs: 0,
            assets,
            probe: Arc::new(NoProbe),
            midi: Arc::new(NoMidiFiles),
            stretcher: Arc::new(NoStretcher),
            stretch_serial: 0,
            freezer: Arc::new(NoFreezer),
            frozen: FrozenTracks::new(),
            frozen_ids: HashSet::new(),
            monitored: HashSet::new(),
            freezing: HashSet::new(),
            tempo_bpm: 120.0,
            retimer: Retimer::default(),
            import_note: None,
            imported: Vec::new(),
            project,
            insert_window: SlotWindow::default(),
            send_window: SlotWindow::default(),
            toolstrip,
            overview,
            overview_on: true,
            timeline,
            scroll: SharedScroll::default(),
            selected: None,
            picker: None,
            pending_focus: None,
            track_sel: None,
            rename: None,
            list_focus: cx.focus_handle(),
            rename_focus: None,
            focus_pending: false,
            restore_focus: None,
            release_focus: false,
            pad_panel: pads::PadPanel::default(),
            menu: OpenMenu::None,
            drag: None,
            master: Default::default(),
            rows_top: Rc::new(Cell::new(0.0)),
            collapsed: Collapsed::default(),
            lanes_shown: LanesShown::default(),
            lane_menu: None,
            plugin_params: Arc::default(),
            cols: ColumnWidths::default(),
            col_drag: None,
            page_bounds: Rc::new(Cell::new(Bounds::default())),
            _subscriptions: subscriptions,
            sends: SendsView::default(),
            revision: 0,
            volume_drag: None,
            volume_hover: None,
            volume_bounds: VolumeBounds::default(),
            view: TrackView::default(),
            sidebar: Sidebar::default(),
            row_control: false,
            row_press: None,
            compact: false,
            transient_detector: Arc::new(NoTransientDetector),
            transient_cache: Rc::new(RefCell::new(TransientCache::default())),
            transient_on: false,
            chord_analyzer: Arc::new(crate::chords::NoAnalyzer),
            chord_jobs: Rc::new(RefCell::new(crate::song::chord_feed::LaneJobs::new())),
            chord_on: false,
            chord_choice: None,
            transient_sensitivity: sensitivity_of(DEFAULT_STEP),
        }
    }

    /// Die Zeitleiste, damit Tests ihre Lage und Ansicht lesen.
    #[cfg(test)]
    pub(crate) fn timeline(&self) -> &Entity<TimelineView> {
        &self.timeline
    }

    /// Das Projekt der Seite.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Das Projekt zum Ändern. Wer es ändert, ruft danach [`SongPage::project_edited`] auf,
    /// sonst bleibt die Zeitleiste auf dem alten Stand. Für Undo und Redo der Shell gibt es
    /// [`SongPage::edit_project`].
    pub fn project_mut(&mut self) -> &mut Project {
        &mut self.project
    }

    /// Setzt die Leseschicht für abgelegte Audio Dateien (siehe [`AudioProbe`]).
    pub fn set_audio_probe(&mut self, probe: Arc<dyn AudioProbe>) {
        self.probe = probe;
    }

    /// Setzt die Dehnung für "Clip an Projekt Tempo anpassen" (siehe [`ClipStretcher`]).
    pub fn set_clip_stretcher(&mut self, stretcher: Arc<dyn ClipStretcher>) {
        self.stretcher = stretcher;
    }

    /// Dehnt die Datei des Clips von `source_bpm` auf `project_bpm` in einem Hintergrund Task
    /// und stellt den Clip danach als ein Undo Schritt auf die neue Datei um. Fehler und
    /// Fortschritt melden sich als Status.
    pub fn start_stretch(
        &mut self,
        clip: ClipId,
        source_bpm: f64,
        project_bpm: f64,
        algo: StretchAlgo,
        cx: &mut Context<Self>,
    ) {
        self.start_stretch_aligned(clip, source_bpm, project_bpm, algo, None, cx);
    }

    /// Wie [`SongPage::start_stretch`]. Mit `beats` (Schläge der Original Datei) richtet der
    /// Clip sich danach auf den Takt aus, beides ist derselbe Undo Schritt (Loops beim Import,
    /// ADR 0048 Nachtrag).
    pub fn start_stretch_aligned(
        &mut self,
        clip: ClipId,
        source_bpm: f64,
        project_bpm: f64,
        algo: StretchAlgo,
        beats: Option<crate::tempo_detect::BeatInfo>,
        cx: &mut Context<Self>,
    ) {
        let Some(ratio) = stretch_ratio(source_bpm, project_bpm) else {
            cx.emit(SongEvent::Status(
                "Dehnen nicht möglich: Tempo ungültig oder Verhältnis außerhalb 0,25 bis 4"
                    .to_owned(),
            ));
            return;
        };
        let Some(source) = clip_audio_path(&self.project, &self.assets.borrow(), clip) else {
            cx.emit(SongEvent::Status(
                "Dehnen nicht möglich: Clip ohne Datei".to_owned(),
            ));
            return;
        };
        self.stretch_serial += 1;
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos() as u64)
            .wrapping_add(self.stretch_serial);
        let stem = crate::song::import::name_from_path(&source);
        let file_name = stretched_file_name(&stem, source_bpm, project_bpm, algo, unique);
        cx.emit(SongEvent::Status(format!("{stem} wird gedehnt…")));
        let stretcher = self.stretcher.clone();
        let probe = self.probe.clone();
        let place = self.clip_places(&[clip]);
        let work = async move {
            let path = stretcher.stretch(&source, ratio, algo, &file_name)?;
            let probed = probe_files(probe.as_ref(), std::slice::from_ref(&path));
            Ok::<_, String>((path, probed))
        };
        self.background_job(
            work,
            move |page, result, cx| {
                // Wer den Clip inzwischen verschoben hat, will ihn dort haben.
                let beats = beats.filter(|_| page.moved_since(&place).is_empty());
                let align = beats.map(|b| (crate::song::warp::scale_beats(&b, ratio), project_bpm));
                page.finish_stretch(clip, ratio, align, result, cx)
            },
            cx,
        );
    }

    /// Vergisst die gedehnten Dateien, ohne sie zu löschen (siehe [`ClipStretcher::forget_all`]).
    pub(crate) fn forget_stretched_files(&self) {
        self.stretcher.forget_all();
    }

    /// Zweiter Teil von [`SongPage::start_stretch`] im UI Thread.
    #[allow(clippy::type_complexity)]
    fn finish_stretch(
        &mut self,
        clip: ClipId,
        ratio: f64,
        align: Option<(crate::tempo_detect::BeatInfo, f64)>,
        result: Result<(PathBuf, Vec<crate::song::import::Probed>), String>,
        cx: &mut Context<Self>,
    ) {
        let text = match result {
            Err(e) => format!("Dehnen fehlgeschlagen: {e}"),
            Ok((path, probed)) => {
                let info = probed.into_iter().next().and_then(|p| p.result.ok());
                let edit = info.and_then(|info| {
                    plan_stretch(
                        &self.project,
                        &mut self.assets.borrow_mut(),
                        clip,
                        path,
                        info,
                        ratio,
                    )
                });
                match edit {
                    Some(mut edit) => {
                        edit.apply_project(&mut self.project);
                        if let Some((beats, bpm)) = align {
                            self.align_after_stretch(&mut edit, clip, bpm, &beats);
                        }
                        cx.emit(SongEvent::ClipEdit(Box::new(edit)));
                        self.project_edited(cx);
                        "Clip an Projekt Tempo angepasst".to_owned()
                    }
                    None => "Dehnen fehlgeschlagen: gedehnte Datei nicht lesbar".to_owned(),
                }
            }
        };
        cx.emit(SongEvent::Status(text));
    }

    /// Richtet den gerade gedehnten Clip nach den umgerechneten Schlägen aus und fasst das in
    /// `edit` zusammen (derselbe Clip, also ein Edit von vorher nach nachher). Der gedehnte Stand
    /// ist schon angewendet, der Ausrichten Edit wird es hier auch.
    fn align_after_stretch(
        &mut self,
        edit: &mut ReplaceClipEdit,
        clip: ClipId,
        bpm: f64,
        beats: &crate::tempo_detect::BeatInfo,
    ) {
        use crate::song::align::{align_edit, tempo_map_at};
        let map = tempo_map_at(&self.project, bpm);
        let aligned = {
            let assets = self.assets.borrow();
            let asset = self
                .project
                .tracks
                .iter()
                .flat_map(|t| &t.clips)
                .find(|c| c.id == clip)
                .and_then(|c| match c.content {
                    rustdaw_model::ClipContent::Audio { asset, .. } => assets.get(asset),
                    rustdaw_model::ClipContent::Midi { .. } => None,
                });
            asset.and_then(|a| align_edit(&self.project, &map, a, clip, beats))
        };
        if let Some(aligned) = aligned {
            aligned.apply_project(&mut self.project);
            edit.after = aligned.after;
        }
    }

    /// Legt aus abgelegten Dateien Spuren und Clips an: je Datei eine neue Audio Spur mit dem
    /// Dateinamen, direkt unter der Spur unter der Maus, Clip ab `target.tick`. Eine leere
    /// Audio Spur unter der Maus nimmt die erste Datei auf und wird umbenannt. Mit Alt
    /// (`target.keep_track`) kommen die Clips wie früher auf die Zielspur und darunter, MIDI
    /// und Send Spuren lehnen dann ab. Die Dateien werden im Hintergrund gelesen, danach folgt
    /// ein einziger Edit ([`SongEvent::ImportAudio`]) und eine Meldung ([`SongEvent::Status`]).
    /// Ein Ordner steht für die Audio Dateien darin (siehe [`expand_folders`]).
    /// MIDI Dateien darunter gehen ihren eigenen Weg (siehe [`SongPage::import_midi`]).
    pub fn import_files(
        &mut self,
        paths: Vec<PathBuf>,
        target: DropTarget,
        cx: &mut Context<Self>,
    ) {
        if self.pad_playing() {
            cx.emit(SongEvent::Status(READ_ONLY_NOTE.to_owned()));
            return;
        }
        // Eine Zeile auf stderr, damit man sieht, dass die Ablage im UI Thread angekommen ist.
        eprintln!("{}", drop_log_line(paths.len()));
        if paths.is_empty() {
            // Meldet "Keine Datei abgelegt", statt still nichts zu tun (etwa wenn die Plattform
            // eine Ablage ohne lesbare Pfade liefert).
            cx.emit(SongEvent::Status(ImportReport::default().message()));
            return;
        }
        self.import_note = None;
        // Was keine Datei der Song Seite ist, kann ein Ordner sein. Nachsehen braucht die Platte.
        if paths.iter().all(|p| is_song_file(p)) {
            self.import_expanded(paths, target, cx);
            return;
        }
        self.background_job(
            async move { expand_folders(paths) },
            move |page, found, cx| {
                page.import_note = found.note;
                if found.paths.is_empty() {
                    let note = page.take_import_note().unwrap_or_default();
                    cx.emit(SongEvent::Status(note));
                } else {
                    page.import_expanded(found.paths, target, cx);
                }
            },
            cx,
        );
    }

    /// Der Hinweis zu den Ordnern der letzten Ablage, einmal: er gehört an ihre letzte Meldung.
    pub fn take_import_note(&mut self) -> Option<String> {
        self.import_note.take()
    }

    /// `message` mit dem Hinweis zu den Ordnern.
    fn noted(&self, message: String) -> String {
        match &self.import_note {
            Some(note) => format!("{message}, {note}"),
            None => message,
        }
    }

    /// Wie [`SongPage::import_files`], ohne Ordner.
    fn import_expanded(&mut self, paths: Vec<PathBuf>, target: DropTarget, cx: &mut Context<Self>) {
        if paths.iter().any(|p| is_midi_path(p)) {
            let (midi, audio) = paths.into_iter().partition(|p| is_midi_path(p));
            self.import_midi(midi, audio, target, cx);
            return;
        }
        if target_rejects_audio(&self.project, target) {
            let report = ImportReport {
                wrong_track: true,
                ..ImportReport::default()
            };
            cx.emit(SongEvent::Status(report.message()));
            return;
        }
        let probe = self.probe.clone();
        self.background_job(
            async move { probe_files(probe.as_ref(), &paths) },
            move |page, probed, cx| page.finish_import(probed, target, cx),
            cx,
        );
    }

    /// Zeigt den wachsenden Clip der laufenden Aufnahme, siehe
    /// [`TimelineView::apply_live_take`]. Nur Anzeige, kein Projekt, kein Undo.
    pub fn apply_live_take(
        &mut self,
        batch: &crate::link::LiveTake,
        punch: Option<(Tick, Tick)>,
        cx: &mut Context<Self>,
    ) {
        self.timeline.update(cx, |timeline, cx| {
            timeline.apply_live_take(batch, punch, cx)
        });
    }

    /// Nimmt den wachsenden Clip weg.
    pub fn clear_live_take(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.clear_live(cx));
    }

    /// Legt eine fertige Aufnahme (ADR 0027) als Clip auf jede scharfe Audio Spur, ab `start`.
    /// Wie bei einer Ablage ist das ein Undo Schritt, aber ohne Tempo Frage.
    pub fn import_recording(
        &mut self,
        path: PathBuf,
        start: Tick,
        (lead_micros, wait_micros): (u64, u64),
        punch: Option<(Tick, Tick)>,
        looped: Option<(Tick, Tick)>,
        cx: &mut Context<Self>,
    ) {
        let probe = self.probe.clone();
        self.background_job(
            async move { probe_files(probe.as_ref(), &[path]) },
            move |page, probed, cx| {
                let timing = TakeTiming {
                    start,
                    lead_micros,
                    wait_micros,
                };
                page.finish_recording(probed, timing, punch, looped, cx)
            },
            cx,
        );
    }

    /// Legt eine fertige Datei als Clip auf eine neue Audio Spur `name` (ein Undo Schritt, ADR
    /// 0030), je nach `anchor` beginnend oder endend an einem Tick.
    pub fn import_on_new_track(
        &mut self,
        path: PathBuf,
        anchor: Anchor,
        name: String,
        cx: &mut Context<Self>,
    ) {
        let probe = self.probe.clone();
        self.background_job(
            async move { probe_files(probe.as_ref(), &[path]) },
            move |page, probed, cx| page.finish_on_new_track(probed, anchor, &name, cx),
            cx,
        );
    }

    /// Zweiter Teil von [`SongPage::import_on_new_track`] im UI Thread.
    fn finish_on_new_track(
        &mut self,
        probed: Vec<crate::song::import::Probed>,
        anchor: Anchor,
        name: &str,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = probed.into_iter().next() else {
            return;
        };
        let plan = plan_new_track_clip(
            &mut self.project,
            &mut self.assets.borrow_mut(),
            &self.theme,
            file,
            anchor,
            name,
        );
        let text = match plan.edit {
            Some(edit) => {
                edit.apply_project(&mut self.project);
                cx.emit(SongEvent::ImportAudio(Box::new(edit)));
                format!("Clip auf neuer Spur {name} angelegt")
            }
            None => "Datei nicht lesbar, kein Clip angelegt".to_owned(),
        };
        cx.emit(SongEvent::Status(text));
        self.project_edited(cx);
    }

    /// Zweiter Teil von [`SongPage::import_recording`] im UI Thread.
    fn finish_recording(
        &mut self,
        probed: Vec<crate::song::import::Probed>,
        timing: TakeTiming,
        punch: Option<(Tick, Tick)>,
        looped: Option<(Tick, Tick)>,
        cx: &mut Context<Self>,
    ) {
        let Some(file) = probed.into_iter().next() else {
            self.clear_live_take(cx);
            return;
        };
        // Loop Aufnahme (ADR 0038): die Durchgänge werden Takes.
        if let Some(range) = looped {
            let looped_timing = crate::song::loop_takes::LoopTiming {
                range,
                start: timing.start,
                lead_seconds: timing.lead_micros as f64 / 1e6,
                wait_seconds: timing.wait_micros as f64 / 1e6,
            };
            if self.finish_loop_recording(&file, looped_timing, punch, cx) {
                return;
            }
        }
        // Latenzausgleich: der Clip beginnt um Ein plus Ausgabe Latenz früher.
        let at = place(&self.project, timing);
        let plan = plan_recording(
            &mut self.project,
            &mut self.assets.borrow_mut(),
            file,
            at,
            punch,
        );
        let text = match plan.edit {
            Some(edit) => {
                let tracks = edit.entries.len();
                edit.apply_project(&mut self.project);
                cx.emit(SongEvent::ImportAudio(Box::new(edit)));
                recording_status(Some(tracks), punch.is_some())
            }
            None => recording_status(None, punch.is_some()),
        };
        // Der echte Clip steht jetzt am selben Platz (oder es gibt keinen): die Anzeige geht.
        self.clear_live_take(cx);
        cx.emit(SongEvent::Status(text));
        self.project_edited(cx);
    }

    /// Zweiter Teil von [`SongPage::import_files`] im UI Thread: plant, wendet an, meldet.
    fn finish_import(
        &mut self,
        probed: Vec<crate::song::import::Probed>,
        target: DropTarget,
        cx: &mut Context<Self>,
    ) {
        let first = self.project.tracks.iter().all(|t| t.clips.is_empty());
        let durations = probed.iter().filter_map(|p| {
            let info = p.result.as_ref().ok()?;
            Some((p.path.clone(), info.duration_seconds))
        });
        // Stems eines Songs beginnen gemeinsam, auch kurze.
        let song = song_files(durations, self.bar_beats());
        let start = |path: &Path, seconds| {
            let first = first || song.iter().any(|p| p == path);
            drop_start(first, target, seconds)
        };
        let report = self.place_audio(probed, target, start, cx);
        // Folgt noch eine Auswertung, hängt die Shell den Hinweis an deren Meldung.
        cx.emit(SongEvent::Status(self.noted(report.message())));
        if !report.file_paths.is_empty() {
            cx.emit(SongEvent::AudioImported(report.file_paths));
        }
        self.project_edited(cx);
    }

    /// Plant die Clips der gelesenen Audio Dateien und wendet sie als einen Schritt an.
    fn place_audio(
        &mut self,
        probed: Vec<crate::song::import::Probed>,
        target: DropTarget,
        start: impl Fn(&Path, f64) -> Tick,
        cx: &mut Context<Self>,
    ) -> ImportReport {
        let plan = plan_import_at(
            &mut self.project,
            &mut self.assets.borrow_mut(),
            &self.theme,
            probed,
            target,
            start,
        );
        if let Some(edit) = plan.edit {
            self.imported = edit.entries.iter().map(|e| e.clip.id).collect();
            edit.apply_project(&mut self.project);
            cx.emit(SongEvent::ImportAudio(Box::new(edit)));
        }
        plan.report
    }

    /// Ändert das Projekt mit `change` (etwa Undo oder Redo der Shell) und führt danach die
    /// Zeitleiste und die Spurliste nach.
    pub fn edit_project<R>(
        &mut self,
        cx: &mut Context<Self>,
        change: impl FnOnce(&mut Project) -> R,
    ) -> R {
        let result = change(&mut self.project);
        self.project_edited(cx);
        result
    }

    /// Räumt die [`AssetTable`] auf: behält nur Dateien, die ein Clip im Projekt nutzt oder die
    /// `history` (Undo und Redo, siehe [`crate::history::History::referenced_assets`]) noch
    /// braucht. Peaks und Detail Pyramide der übrigen fallen weg. Gibt die Zahl der entfernten
    /// Einträge zurück. Die Shell ruft das nach jedem aufgezeichneten Edit.
    pub fn sweep_assets(
        &mut self,
        history: &std::collections::BTreeSet<rustdaw_model::AssetId>,
    ) -> usize {
        crate::song::stretch::sweep_assets(
            &mut self.assets.borrow_mut(),
            &self.project,
            history,
            &*self.stretcher,
        )
    }

    /// Das Projekt hat sich geändert: gibt der Zeitleiste den neuen Stand, übernimmt deren
    /// neu geklemmte Scroll Position, verwirft eine Auswahl, die es nicht mehr gibt, und
    /// zeichnet die Seite neu.
    pub fn project_edited(&mut self, cx: &mut Context<Self>) {
        self.revision = self.revision.wrapping_add(1);
        // Undo und Laden bringen eine Karte mit, zu der die Offsets der Clips schon passen.
        self.assets
            .borrow_mut()
            .follow_tempo(&self.project.tempo_map);
        // Neue Clips können neue Dateien bringen, geänderte stehen an anderen Stellen.
        self.start_transient_jobs(cx);
        self.refresh_transient_map(cx);
        self.start_chord_jobs(cx);
        self.refresh_chord_lane(cx);
        let snapshot = Arc::new(ordered_project(&self.project, &self.lanes_shown));
        self.timeline
            .update(cx, |timeline, cx| timeline.set_project(snapshot, cx));
        self.collapsed.retain_existing(&self.project);
        self.lanes_shown.retain_existing(&self.project);
        self.sidebar.retain_existing(&self.project);
        self.sync_rows(cx);
        self.refresh_frozen(cx);
        // Weniger Spuren können die Scroll Position der Zeitleiste verkleinert haben.
        let y = self.timeline.read(cx).scroll_y();
        self.scroll.from_timeline(y);
        if let Some((track, clip)) = self.selected
            && !clip_exists(&self.project, track, clip)
        {
            self.selected = None;
            self.timeline
                .update(cx, |timeline, cx| timeline.set_selected(None, cx));
        }
        cx.notify();
    }

    /// Das Einrast Raster der Zeitleiste.
    pub fn snap(&self, cx: &App) -> Snap {
        self.timeline.read(cx).snap()
    }

    /// Setzt das Raster von außen (Popup der Transportleiste). Zeitleiste und Werkzeugleiste
    /// zeigen danach dasselbe, die Piano Roll liest es über die Shell beim Neuzeichnen.
    pub fn set_snap(&mut self, snap: Snap, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.set_snap(snap, cx));
        self.toolstrip
            .update(cx, |strip, cx| strip.set_snap(snap, cx));
        cx.notify();
    }

    /// Zähler der Projektänderungen. Ändert er sich, hat sich das Projekt geändert.
    pub fn revision(&self) -> u64 {
        self.revision
    }

    /// Der Schleifenbereich der Zeitleiste, auch bei ausgeschalteter Schleife.
    pub fn loop_range(&self, cx: &App) -> Option<(Tick, Tick)> {
        // Eine Schleife des Arrangements passt nicht zur Zeitleiste eines Pads.
        if self.pad_playing() {
            return None;
        }
        self.timeline
            .read(cx)
            .loop_range()
            .map(|range| (range.start, range.end))
    }

    /// Ob gerade ein Zug mit der Maus läuft (Zeitleiste oder Spurkopf). Solange gibt es keinen
    /// neuen Stand für die app.
    pub fn is_dragging(&self, cx: &App) -> bool {
        self.drag.is_some() || self.timeline.read(cx).is_dragging()
    }

    /// Der Stand des Songs für die app (ADR 0019, Schritt 3), mit dem Tempo `bpm` der
    /// Transportleiste.
    pub fn song_snapshot(
        &self,
        revision: u64,
        bpm: f32,
        metronome: bool,
        click: ClickSettings,
        cx: &App,
    ) -> SongSnapshot {
        let mut snapshot = build_snapshot(
            revision,
            &self.project,
            &self.assets.borrow(),
            bpm,
            self.loop_range(cx),
        );
        // Eingefrorene Spuren spielen ihre Datei statt Clips und Inserts (ADR 0043). Das Projekt
        // der Seite bleibt unberührt.
        if !self.frozen_ids.is_empty() {
            let mut project = (*snapshot.project).clone();
            apply(
                &mut project,
                &mut snapshot.assets,
                &self.frozen,
                &self.frozen_ids,
            );
            snapshot.project = Arc::new(project);
        }
        SongSnapshot {
            metronome,
            click,
            ..snapshot
        }
    }

    /// Der gewählte Clip mit seiner Spur, `None` ohne Auswahl.
    pub fn selected(&self) -> Option<(TrackId, ClipId)> {
        self.selected
    }

    /// Wählt einen Clip von außen, wie ein Klick in der Zeitleiste (etwa Strg+Klick auf eine
    /// Ghost Note der Piano Roll). Einen Clip, den es nicht gibt, ignoriert sie.
    pub fn select_clip(&mut self, track: TrackId, clip: ClipId, cx: &mut Context<Self>) {
        if !clip_exists(&self.project, track, clip) || self.selected == Some((track, clip)) {
            return;
        }
        self.selected = Some((track, clip));
        self.timeline
            .update(cx, |timeline, cx| timeline.set_selected(Some(clip), cx));
        cx.notify();
    }

    /// Die Audio Datei für "Tempo erkennen": die des gewählten Clips, sonst die des ersten
    /// Audio Clips mit Datei. `None`, wenn kein Clip eine Datei hat (etwa im Demo Projekt).
    pub fn tempo_source(&self) -> Option<PathBuf> {
        tempo_source_path(
            &self.project,
            &self.assets.borrow(),
            self.selected.map(|(_, clip)| clip),
        )
    }

    /// Die Anfrage für das Akkord Panel: Datei und Bereich des gewählten Audio Clips, `None` ohne
    /// Audio Clip in der Auswahl (siehe [`crate::chords::chord_request`]).
    pub fn chord_request(&self) -> Option<crate::chords::ChordRequest> {
        crate::chords::chord_request(
            &self.project,
            &self.assets.borrow(),
            self.selected.map(|(_, clip)| clip),
        )
    }

    /// Senkrechte Scroll Position von Spurliste und Zeitleiste in Pixeln.
    pub fn scroll_y(&self) -> f32 {
        self.scroll.y()
    }

    /// Führt den Abspielkopf der Zeitleiste mit den Ereignissen der Engine nach. Das Ereignis
    /// zählt auch, wenn die Beat Seite zu sehen ist, so steht der Kopf beim Zurückwechseln
    /// richtig.
    pub fn apply_engine_events(&mut self, events: &[Event], cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.apply_engine_events(events, cx));
    }

    /// Siehe [`TimelineView::set_position_held`].
    pub fn set_position_held(&mut self, held: bool, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.set_position_held(held, cx));
    }

    /// Position des Abspielkopfs zum Zeitpunkt `now`, dieselbe wie in der Zeitleiste. Die
    /// Zeitanzeige der Transportleiste liest sie.
    pub fn playhead_at(&self, now: Instant, cx: &App) -> Tick {
        self.timeline.read(cx).playhead_at(now)
    }

    /// Fenster der Insert Spalte (A-E oder F-J).
    pub fn insert_window(&self) -> SlotWindow {
        self.insert_window
    }

    /// Fenster der Send Spalte (A-E oder F-J).
    pub fn send_window(&self) -> SlotWindow {
        self.send_window
    }

    /// Schaltet die Insert Spalte auf ein anderes Fenster um.
    pub fn set_insert_window(&mut self, window: SlotWindow, cx: &mut Context<Self>) {
        if self.insert_window != window {
            self.insert_window = window;
            cx.notify();
        }
    }

    /// Schaltet die Send Spalte auf ein anderes Fenster um.
    pub fn set_send_window(&mut self, window: SlotWindow, cx: &mut Context<Self>) {
        if self.send_window != window {
            self.send_window = window;
            cx.notify();
        }
    }

    /// Übernimmt die Spuren mit "I" von der Shell. Zeichnet nur bei Änderung neu.
    pub fn set_monitored(&mut self, monitored: &HashSet<TrackId>, cx: &mut Context<Self>) {
        if self.monitored != *monitored {
            self.monitored.clone_from(monitored);
            cx.notify();
        }
    }

    /// Legt Mute, Solo oder Aufnahme einer Spur um: wendet den Edit an und meldet ihn.
    pub fn toggle_flag(&mut self, track: TrackId, flag: TrackFlag, cx: &mut Context<Self>) {
        let Some(edit) = toggle_edit(&self.project, track, flag) else {
            return;
        };
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::Edit(edit));
        self.project_edited(cx);
    }

    /// Stellt die Lautstärke einer Spur (Regler im Spurkopf): wendet den Edit an und meldet ihn.
    /// Ohne Änderung oder ohne Spur passiert nichts.
    pub fn set_track_volume(&mut self, track: TrackId, to: f32, cx: &mut Context<Self>) {
        let Some(edit) = volume_edit(&self.project, track, to) else {
            return;
        };
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::Volume(edit));
        self.project_edited(cx);
    }

    /// Linke Kante und Länge der Bahn des Lautstärke Reglers der Spur im Fenster.
    fn volume_track(&self, track: TrackId) -> (f32, f32) {
        self.volume_bounds
            .borrow()
            .get(&track)
            .copied()
            .unwrap_or_default()
    }

    /// Maustaste auf dem Lautstärke Regler bei `x` im Fenster: ein Doppelklick setzt auf 0 dB,
    /// sonst beginnt ein Zug (mit `fine` bleibt der Griff stehen und folgt der Maus langsam).
    pub(crate) fn volume_down(
        &mut self,
        track: TrackId,
        x: f32,
        clicks: usize,
        fine: bool,
        cx: &mut Context<Self>,
    ) {
        self.row_control = true;
        if clicks >= 2 {
            self.volume_drag = None;
            self.set_track_volume(track, FADER_RESET_DB, cx);
            cx.notify();
            return;
        }
        let Some(db) = self.project.track(track).map(|t| t.volume_db) else {
            return;
        };
        let (left, width) = self.volume_track(track);
        let mut state = SliderState::new(Scale::Level, db).with_default(FADER_RESET_DB);
        let changed = state.begin_drag(x - left, width, fine);
        self.volume_drag = Some((track, state));
        if changed {
            self.set_track_volume(track, state.value(), cx);
        }
        cx.notify();
    }

    /// Die Maus bewegt sich während eines Zugs am Lautstärke Regler. Ist die Taste nicht mehr
    /// gedrückt (außerhalb des Fensters losgelassen), endet der Zug.
    pub(crate) fn volume_move(
        &mut self,
        x: f32,
        fine: bool,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        let Some((track, mut state)) = self.volume_drag else {
            return;
        };
        if !pressed {
            self.volume_up(cx);
            return;
        }
        let (left, width) = self.volume_track(track);
        let changed = state.drag_to(x - left, width, fine);
        self.volume_drag = Some((track, state));
        if changed {
            self.set_track_volume(track, state.value(), cx);
        }
    }

    /// Beendet einen Zug am Lautstärke Regler.
    pub(crate) fn volume_up(&mut self, cx: &mut Context<Self>) {
        if self.volume_drag.take().is_some() {
            cx.notify();
        }
    }

    /// Ein Schritt des Mausrads auf dem Lautstärke Regler der Spur.
    pub(crate) fn nudge_track_volume(&mut self, track: TrackId, up: bool, cx: &mut Context<Self>) {
        if let Some(db) = self.project.track(track).map(|t| t.volume_db) {
            self.set_track_volume(track, wheel_db(db, up), cx);
        }
    }

    /// Die Maus betritt oder verlässt den Lautstärke Regler der Spur.
    pub(crate) fn hover_volume(&mut self, track: TrackId, hovered: bool, cx: &mut Context<Self>) {
        let next = hover_next(self.volume_hover, track, hovered);
        if next != self.volume_hover {
            self.volume_hover = next;
            cx.notify();
        }
    }

    /// Legt eine neue Send Spur (Bus) unter den vorhandenen an: wendet den Edit an und meldet ihn.
    pub fn add_send_track(&mut self, cx: &mut Context<Self>) {
        let edit = new_send_edit(&mut self.project, &self.theme);
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::AddTrack(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Wechselt das Theme und zeichnet neu, auch Werkzeugleiste und Zeitleiste.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        self.toolstrip
            .update(cx, |strip, cx| strip.set_theme(theme, cx));
        self.timeline
            .update(cx, |timeline, cx| timeline.set_theme(theme, cx));
        self.overview
            .update(cx, |strip, cx| strip.set_theme(theme, cx));
        cx.notify();
    }

    /// Legt eine neue Spur der Art `kind` hinter der letzten normalen Spur an (Bus kommt wie
    /// bei [`SongPage::add_send_track`] ans Ende): wendet den Edit an und meldet ihn.
    pub fn add_track(&mut self, kind: TrackKind, cx: &mut Context<Self>) {
        let edit = new_track_edit(&mut self.project, kind, &self.theme);
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::AddTrack(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Setzt die Farbe einer Spur und schließt die Farbauswahl. Trägt eine andere Spur die
    /// Farbe schon, tauschen beide. Ändert sich nichts (gleiche Farbe, Spur fehlt), gibt es
    /// keinen Edit.
    pub fn set_track_color(&mut self, track: TrackId, color: Rgb, cx: &mut Context<Self>) {
        self.menu.take_color();
        self.drop_picker();
        if let Some(edit) = set_color_edit(&self.project, track, color) {
            edit.apply_project(&mut self.project);
            cx.emit(SongEvent::SetColor(Box::new(edit)));
        }
        self.project_edited(cx);
    }

    /// Die Spur, deren Farbauswahl offen ist.
    pub fn color_picker(&self) -> Option<TrackId> {
        self.menu.color()
    }

    /// Der Fokus der offenen Farbauswahl, an den die Ansicht ihr Popover bindet.
    pub fn picker_focus(&self) -> Option<&FocusHandle> {
        self.picker.as_ref().map(|p| &p.focus)
    }

    /// Öffnet die Farbauswahl der Spur mit Fokus darin, oder schließt sie, wenn sie dieser
    /// Spur schon offen ist. Jedes andere offene Menü und das Send Overlay gehen zu.
    pub fn toggle_color_picker(
        &mut self,
        track: TrackId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.color_picker() == Some(track) {
            self.menu.close();
            self.drop_picker();
        } else {
            // Erst das Send Overlay schließen: es gibt den Fokus zurück, den die Auswahl danach
            // als ihren Rückgabefokus merkt.
            self.close_send_overlay(window, cx);
            // Eine Auswahl einer anderen Spur wird ersetzt, der ursprüngliche Fokus bleibt.
            let restore = match self.picker.take() {
                Some(old) => old.restore,
                None => window.focused(cx),
            };
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
            self.menu.open_color(track);
            self.picker = Some(ColorPicker {
                track,
                focus,
                restore,
            });
        }
        cx.notify();
    }

    /// Schließt die Farbauswahl.
    pub fn close_color_picker(&mut self, cx: &mut Context<Self>) {
        if self.menu.take_color().is_some() {
            self.drop_picker();
            cx.notify();
        }
    }

    /// Schließt die Farbauswahl sofort und gibt den Fokus zurück, bevor ein anderes Overlay
    /// ihn für sich nimmt.
    pub(crate) fn dismiss_color_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.menu.take_color();
        if let Some(picker) = self.picker.take() {
            if let Some(restore) = picker.restore {
                window.focus(&restore, cx);
            }
            cx.notify();
        }
    }

    /// Öffnet das Menü am Insert Platz `slot` der Spur an der Stelle `at`.
    pub fn open_insert_menu(
        &mut self,
        track: TrackId,
        slot: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.menu.open_insert(InsertMenu { track, slot, at });
        cx.notify();
    }

    /// Bittet die Shell, das Effektfenster des belegten Platzes `slot` zu öffnen.
    pub fn open_effect(&mut self, track: TrackId, slot: usize, cx: &mut Context<Self>) {
        self.close_insert_menu(cx);
        cx.emit(SongEvent::OpenEffect { track, slot });
    }

    /// Schließt das Insert Menü.
    pub fn close_insert_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take_insert().is_some() {
            cx.notify();
        }
    }

    /// Die gewählte Spur. Eine Spur, die es nicht mehr gibt (etwa nach Undo), gilt nicht.
    pub fn selected_track(&self) -> Option<TrackId> {
        self.track_sel
            .filter(|id| self.project.track(*id).is_some())
    }

    /// Wählt eine Spur oder hebt die Auswahl auf.
    pub fn select_track(&mut self, track: Option<TrackId>, cx: &mut Context<Self>) {
        if self.track_sel != track {
            self.track_sel = track;
            self.sidebar.follow_selection(track);
            cx.notify();
        }
    }

    /// Linker Mausdruck auf eine Spurzeile: Fokus in die Spurliste und die Spur wählen. Die
    /// Seitenleiste folgt erst dem Klick ([`SongPage::row_click`]), damit ein Zug am Namen sie
    /// nicht schließt.
    pub(crate) fn row_down(&mut self, track: TrackId, window: &mut Window, cx: &mut Context<Self>) {
        self.focus_list(window, cx);
        self.row_press = Some((track, std::mem::take(&mut self.row_control)));
        if self.track_sel != Some(track) {
            self.track_sel = Some(track);
            cx.notify();
        }
    }

    /// Linker Klick auf eine Spurzeile (Druck und Loslassen auf derselben Zeile): Seitenleiste
    /// öffnen, wechseln oder schließen (siehe [`Sidebar::click`]). Ein Knopf der Zeile wechselt
    /// nur den Inhalt einer offenen Leiste. Ein Doppelklick öffnet das Einstellungsfenster.
    pub(crate) fn row_click(&mut self, track: TrackId, click_count: usize, cx: &mut Context<Self>) {
        let Some((pressed, on_control)) = self.row_press.take() else {
            return;
        };
        if pressed != track {
            return;
        }
        if click_count == 2 && !on_control {
            cx.emit(SongEvent::OpenTrackSettings(track));
        }
        let clicked = self
            .sidebar
            .click(self.shown_view().mode, track, on_control, click_count);
        if clicked | self.sidebar.follow_selection(Some(track)) {
            cx.notify();
        }
    }

    /// Ein Knopf der Spurzeile wird gedrückt: der folgende Druck auf die Zeile öffnet oder
    /// schließt die Seitenleiste nicht.
    pub(crate) fn mark_row_control(&mut self) {
        self.row_control = true;
    }

    /// Die Ansicht der Spurliste.
    pub fn track_view(&self) -> TrackView {
        self.view
    }

    /// Klappt Inserts und Sends für die Beat Seite ein oder stellt die gewählte Ansicht wieder
    /// her. Nur Anzeige: weder die Wahl noch die Breiten noch die Einstellung ändern sich.
    pub fn set_compact(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.compact != on {
            self.compact = on;
            cx.notify();
        }
    }

    /// Die Ansicht, wie sie jetzt gezeichnet wird.
    fn shown_view(&self) -> TrackView {
        if self.compact {
            TrackView::FOLDED
        } else {
            self.view
        }
    }

    /// Setzt die Ansicht der Spurliste (gemerkte Einstellung beim Start), ohne Meldung.
    pub fn set_track_view(&mut self, view: TrackView, cx: &mut Context<Self>) {
        if self.view != view {
            self.view = view;
            self.sidebar.set_mode(view.mode);
            cx.notify();
        }
    }

    /// Ändert die Ansicht der Spurliste auf Wunsch des Nutzers und meldet sie der Shell.
    pub(crate) fn change_track_view(&mut self, view: TrackView, cx: &mut Context<Self>) {
        if self.view != view {
            self.set_track_view(view, cx);
            cx.emit(SongEvent::TrackView(view));
        }
    }

    /// Schaltet die Spalte INSERTS ein oder aus. In der Seitenleiste wirkt der Schalter nicht.
    pub fn toggle_inserts_column(&mut self, cx: &mut Context<Self>) {
        if self.view.toggles_active() {
            let view = TrackView {
                inserts: !self.view.inserts,
                ..self.view
            };
            self.change_track_view(view, cx);
        }
    }

    /// Schaltet die Spalte SENDS ein oder aus. In der Seitenleiste wirkt der Schalter nicht.
    pub fn toggle_sends_column(&mut self, cx: &mut Context<Self>) {
        if self.view.toggles_active() {
            let view = TrackView {
                sends: !self.view.sends,
                ..self.view
            };
            self.change_track_view(view, cx);
        }
    }

    /// Wählt Spalten oder Seitenleiste.
    pub fn set_track_view_mode(&mut self, mode: TrackViewMode, cx: &mut Context<Self>) {
        let view = TrackView { mode, ..self.view };
        self.change_track_view(view, cx);
    }

    /// Die Spur der offenen Seitenleiste. Auf der Beat Seite ist sie nicht zu sehen.
    pub fn sidebar_track(&self) -> Option<TrackId> {
        self.sidebar
            .track()
            .filter(|id| !self.compact && self.project.track(*id).is_some())
    }

    /// Schließt die Seitenleiste (Kreuz in ihrem Kopf).
    pub(crate) fn close_sidebar(&mut self, cx: &mut Context<Self>) {
        if self.sidebar.track().is_some() {
            self.sidebar = Sidebar::default();
            cx.notify();
        }
    }

    /// Escape in der Spurliste: schließt die Seitenleiste, wenn die Liste selbst den Fokus hat
    /// und kein Menü offen ist.
    fn on_list_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if event.keystroke.key != "escape" {
            return;
        }
        let focused = self.list_focus.is_focused(window) && !self.compact;
        if self.sidebar.escape(self.menu.is_open(), focused) {
            cx.stop_propagation();
            cx.notify();
        }
    }

    /// Ob der Fokus irgendwo auf der Seite liegt (Zeitleiste, Spurliste, Umbenennen).
    pub fn has_focus(&self, window: &Window, cx: &App) -> bool {
        self.list_focus.contains_focused(window, cx)
            || self
                .rename_focus
                .as_ref()
                .is_some_and(|focus| focus.contains_focused(window, cx))
            || self.timeline.read(cx).has_focus(window, cx)
    }

    /// Gibt der Spurliste den Tastaturfokus (nach einem Klick auf eine Zeile).
    pub(crate) fn focus_list(&self, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.list_focus, cx);
    }

    /// Wählt per Taste eine andere Spur und scrollt sie ins Bild. Der Mixer liest die Wahl
    /// über die Song Seite, ein eigener Abgleich ist nicht nötig.
    pub fn step_selection(&mut self, step: Step, cx: &mut Context<Self>) {
        let order = display_order(&self.project);
        let next = track_keys::step_selection(&order, self.selected_track(), step);
        self.select_track(next, cx);
        self.reveal_selected(cx);
    }

    /// Scrollt die gewählte Spur ganz ins Bild, mit der kleinsten Bewegung.
    fn reveal_selected(&mut self, cx: &mut Context<Self>) {
        let Some(index) = self
            .selected_track()
            .and_then(|id| row_index(&self.project, &self.lanes_shown, id))
        else {
            return;
        };
        let rows = row_layout(&self.project, &self.collapsed, &self.lanes_shown);
        let view_h = self.timeline.read(cx).rows_view_h();
        let wanted = reveal_scroll(&rows, index, self.scroll.y(), view_h);
        let current = self.scroll.y();
        let timeline = &self.timeline;
        let moved = self
            .scroll
            .from_list_wheel(current - wanted, |y| timeline.read(cx).clamp_scroll(y));
        if let Some(y) = moved {
            self.timeline
                .update(cx, |timeline, cx| timeline.set_scroll_y(y, cx));
            cx.notify();
        }
    }

    /// Schiebt die gewählte Spur eine Zeile (ein Edit, ein Undo Schritt). Am Rand der Gruppe
    /// passiert nichts.
    pub fn move_selected(&mut self, dir: MoveDir, cx: &mut Context<Self>) {
        let Some(edit) = self
            .selected_track()
            .and_then(|id| move_step(&self.project, id, dir))
        else {
            return;
        };
        self.apply_manage(TrackManageEdit::Move(edit), cx);
        self.reveal_selected(cx);
    }

    /// Legt Stumm, Solo oder Aufnahme der gewählten Spur um. Bus Spuren haben keine Aufnahme.
    pub fn toggle_selected_flag(&mut self, flag: TrackFlag, cx: &mut Context<Self>) {
        let Some(track) = self.selected_track().and_then(|id| self.project.track(id)) else {
            return;
        };
        if flag == TrackFlag::RecArm && !has_rec_button(track) {
            return;
        }
        let id = track.id;
        self.toggle_flag(id, flag, cx);
    }

    /// Klappt die gewählte Spur ein oder aus, wenn sie nicht schon so steht.
    pub fn fold_selected(&mut self, fold: Fold, cx: &mut Context<Self>) {
        let Some(id) = self.selected_track() else {
            return;
        };
        if fold_change(self.is_collapsed(id), fold).is_some() {
            self.toggle_collapsed(id, cx);
        }
    }

    /// Wendet einen Edit der Spurverwaltung an und meldet ihn.
    fn apply_manage(&mut self, edit: TrackManageEdit, cx: &mut Context<Self>) {
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::Manage(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Beginnt die Namenseingabe am Ort. Das Feld nimmt beim nächsten Zeichnen den Fokus.
    pub fn begin_rename(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Some(t) = self.project.track(track) else {
            return;
        };
        self.rename = Some(Renaming {
            track,
            input: NameInput::new(&t.name),
        });
        self.track_sel = Some(track);
        self.menu.close();
        self.drag = None;
        if self.rename_focus.is_none() {
            self.rename_focus = Some(cx.focus_handle());
        }
        self.focus_pending = true;
        cx.notify();
    }

    /// Übernimmt den Namen aus dem Feld. Ein leerer oder unveränderter Name ändert nichts, der
    /// alte bleibt.
    pub fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some(renaming) = self.rename.take() else {
            return;
        };
        self.release_focus = true;
        match rename_edit(&self.project, renaming.track, renaming.input.text()) {
            Some(edit) => self.apply_manage(TrackManageEdit::Rename(edit), cx),
            None => cx.notify(),
        }
    }

    /// Bricht die Namenseingabe ab, der Name bleibt.
    pub fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.rename.take().is_some() {
            self.release_focus = true;
            cx.notify();
        }
    }

    /// Hängt Text an den Namen im Feld.
    pub(crate) fn type_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some(renaming) = &mut self.rename {
            renaming.input.push_text(text);
            cx.notify();
        }
    }

    /// Eine Taste im Eingabefeld: Enter übernimmt, Escape bricht ab, sonst wird getippt.
    pub(crate) fn on_rename_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let m = &k.modifiers;
        match rename_key(&k.key, k.key_char.as_deref(), m.control, m.alt, m.platform) {
            RenameKey::Commit => self.commit_rename(cx),
            RenameKey::Cancel => self.cancel_rename(cx),
            RenameKey::Backspace => {
                if let Some(renaming) = &mut self.rename {
                    renaming.input.backspace();
                }
                cx.notify();
            }
            RenameKey::Type(text) => self.type_text(&text, cx),
            RenameKey::Ignore => {}
        }
    }

    /// Benennt die gewählte Spur um (Befehl `track.rename`, F2).
    pub fn rename_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_track() {
            self.begin_rename(id, cx);
        }
    }

    /// Öffnet das Einstellungsfenster der gewählten Spur (Befehl `track.settings`).
    pub fn open_settings_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_track() {
            cx.emit(SongEvent::OpenTrackSettings(id));
        }
    }

    /// Löscht die Spur samt Clips. War sie gewählt, rückt die Auswahl auf die nächste Spur der
    /// Liste, sonst auf die davor, sonst auf keine.
    pub fn delete_track(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Some(edit) = delete_edit(&self.project, track) else {
            return;
        };
        let next = selection_after_delete(&self.project, track);
        if self.rename.as_ref().is_some_and(|r| r.track == track) {
            self.rename = None;
            self.release_focus = true;
        }
        if self.track_sel == Some(track) {
            self.track_sel = next;
        }
        self.apply_manage(TrackManageEdit::Delete(edit), cx);
    }

    /// Löscht die gewählte Spur (Befehl `track.delete`).
    pub fn delete_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_track() {
            self.delete_track(id, cx);
        }
    }

    /// Legt eine Kopie direkt unter der Spur an und wählt sie.
    pub fn duplicate_track(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let color = next_free_color(&self.project, &self.theme.track_palette);
        let Some(edit) = duplicate_edit(&mut self.project, track, color) else {
            return;
        };
        self.track_sel = Some(edit.track.id);
        self.apply_manage(TrackManageEdit::Duplicate(edit), cx);
    }

    /// Dupliziert die gewählte Spur (Befehl `track.duplicate`).
    pub fn duplicate_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_track() {
            self.duplicate_track(id, cx);
        }
    }

    /// Öffnet das Kontextmenü der Spur an der Mausstelle und wählt die Spur.
    pub(crate) fn open_menu(&mut self, track: TrackId, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.track_sel = Some(track);
        self.menu.open_track(track, at);
        self.drag = None;
        cx.notify();
    }

    /// Schließt das Kontextmenü.
    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take_track().is_some() {
            cx.notify();
        }
    }

    /// Führt den gewählten Menüeintrag auf der Spur des Menüs aus.
    pub(crate) fn pick_menu_item(&mut self, item: TrackMenuItem, cx: &mut Context<Self>) {
        let Some((track, _)) = self.menu.take_track() else {
            return;
        };
        match item {
            TrackMenuItem::Rename => self.begin_rename(track, cx),
            TrackMenuItem::Duplicate => self.duplicate_track(track, cx),
            TrackMenuItem::Delete => self.delete_track(track, cx),
            TrackMenuItem::Settings => cx.emit(SongEvent::OpenTrackSettings(track)),
            TrackMenuItem::Freeze => self.request_freeze(track, cx),
            TrackMenuItem::Unfreeze => self.unfreeze(track, cx),
            TrackMenuItem::ShowAutomation | TrackMenuItem::HideAutomation => {
                self.toggle_lanes(track, cx);
            }
            TrackMenuItem::ShowTakes | TrackMenuItem::HideTakes => self.toggle_takes(track, cx),
        }
        cx.notify();
    }

    /// Greift den Spurkopf bei Höhe `y` (Fenster): wählt die Spur, ob gezogen wird, zeigt sich
    /// erst bei der Bewegung.
    pub(crate) fn begin_drag(&mut self, track: TrackId, y: f32, cx: &mut Context<Self>) {
        self.track_sel = Some(track);
        self.drag = Some(TrackDrag::new(track, y));
        cx.notify();
    }

    /// Die Maus bewegt sich: führt ein laufendes Ziehen nach.
    fn drag_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if let Some(col_drag) = self.col_drag {
            if event.pressed_button == Some(MouseButton::Left) {
                self.cols = col_drag.widths_at(f32::from(event.position.x), self.avail_w());
            } else {
                // Die Taste wurde außerhalb losgelassen.
                self.col_drag = None;
            }
            cx.notify();
            return;
        }
        let Some(mut drag) = self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde außerhalb losgelassen.
            self.drag = None;
            cx.notify();
            return;
        }
        // Die Automation Zeilen des Masters oben gehören zu keinem Block.
        let content_y = content_y(
            f32::from(event.position.y),
            self.rows_top.get(),
            self.scroll.y(),
        ) - master_lanes_h(&self.project, &self.lanes_shown);
        let rows = track_blocks(&self.project, &self.collapsed, &self.lanes_shown);
        drag.update(&self.project, f32::from(event.position.y), content_y, &rows);
        self.drag = Some(drag);
        cx.notify();
    }

    /// Die Maustaste ist oben: ein aktives Ziehen setzt die Spur um.
    fn drag_end(&mut self, cx: &mut Context<Self>) {
        if self.col_drag.take().is_some() {
            cx.notify();
            return;
        }
        let Some(drag) = self.drag.take() else {
            return;
        };
        if let Some(edit) = drag.finish(&self.project) {
            self.apply_manage(TrackManageEdit::Move(edit), cx);
        } else {
            cx.notify();
        }
    }

    /// Breite für Spurliste und Zeitleiste vom letzten Zeichnen, ohne eine offene
    /// Seitenleiste, 0 vor dem ersten.
    fn avail_w(&self) -> f32 {
        list_avail(
            self.page_bounds.get().size.width.as_f32(),
            self.sidebar_track().is_some(),
        )
    }

    /// Die gemerkten Spaltenbreiten, auf die Seite geklemmt. Ausgeblendete Spalten behalten
    /// ihre Breite.
    fn stored_widths(&self) -> ColumnWidths {
        self.cols
            .clamped_shown(self.shown_view().shown(), self.avail_w())
    }

    /// Die Spaltenbreiten, wie sie jetzt gezeichnet werden: die gezogenen, auf die Seite
    /// geklemmt, ausgeblendete Spalten 0 breit.
    pub fn column_widths(&self) -> ColumnWidths {
        self.stored_widths().visible(self.shown_view().shown())
    }

    /// Gibt der Zeitleiste die Zeilenhöhen, die zu den eingeklappten Spuren passen, und
    /// übernimmt deren neu geklemmte Scroll Position.
    fn sync_rows(&mut self, cx: &mut Context<Self>) {
        let rows = row_layout(&self.project, &self.collapsed, &self.lanes_shown);
        self.timeline
            .update(cx, |timeline, cx| timeline.set_rows(rows, cx));
        let y = self.timeline.read(cx).scroll_y();
        self.scroll.from_timeline(y);
    }

    /// Ob die Spur in der Spurliste eingeklappt ist.
    pub fn is_collapsed(&self, track: TrackId) -> bool {
        self.collapsed.contains(track)
    }

    /// Klappt eine Spur ein oder aus. Nur die Ansicht ändert sich, das Projekt nicht.
    pub fn toggle_collapsed(&mut self, track: TrackId, cx: &mut Context<Self>) {
        if self.project.track(track).is_none() {
            return;
        }
        self.collapsed.toggle(track);
        self.sync_rows(cx);
        cx.notify();
    }

    /// Klappt alle Spuren ein (`true`) oder aus (`false`).
    pub fn set_all_collapsed(&mut self, collapsed: bool, cx: &mut Context<Self>) {
        self.collapsed.set_all(&self.project, collapsed);
        self.sync_rows(cx);
        cx.notify();
    }

    /// Mausdruck auf einer Spaltengrenze: ein Doppelklick setzt die Breite zurück, sonst
    /// beginnt das Ziehen.
    fn border_down(&mut self, border: Border, event: &MouseDownEvent, cx: &mut Context<Self>) {
        let current = self.stored_widths();
        let shown = self.shown_view().shown();
        if event.click_count >= 2 {
            self.col_drag = None;
            self.cols = current
                .reset_shown(shown, border)
                .clamped_shown(shown, self.avail_w());
        } else {
            self.cols = current;
            self.col_drag = Some(BorderDrag::with_shown(
                border,
                f32::from(event.position.x),
                current,
                shown,
            ));
        }
        cx.notify();
    }

    /// Gibt den Fokus der Farbauswahl auf und merkt vor, ihn bei der nächsten Zeichnung
    /// zurückzugeben. Das Menü selbst schließt der Aufrufer.
    fn drop_picker(&mut self) {
        if let Some(picker) = self.picker.take() {
            self.pending_focus = picker.restore;
        }
    }

    /// Gleicht den Fokus der Farbauswahl mit dem offenen Menü ab: hat ein anderes Menü sie
    /// ersetzt oder geschlossen (Spur Menü, Insert Menü, Escape), geht der Fokus zurück.
    fn sync_color_picker(&mut self) {
        let stale = self
            .picker
            .as_ref()
            .is_some_and(|p| self.menu.color() != Some(p.track));
        if stale {
            self.drop_picker();
        }
    }

    /// Setzt den Effekt `effect` (Index in [`plugin_choice`]) in den Platz des offenen Menüs.
    ///
    /// Der Platz ist der angeklickte: Plus Felder stehen an ihrem Platz, ein Aufrücken nach
    /// links gäbe es nur auf Kosten der Reihenfolge der Kette.
    pub fn pick_effect(&mut self, effect: usize, cx: &mut Context<Self>) {
        let menu = self.menu.take_insert();
        cx.notify();
        let (Some(menu), Some(effect)) = (menu, plugin_choice::choice(effect)) else {
            return;
        };
        if let Some(edit) =
            inserts::insert_edit(&self.project, menu.track, menu.slot, effect.slot())
        {
            self.apply_insert(InsertEdit::Set(Box::new(edit)), cx);
        }
    }

    /// Führt die Aktion `action` am Platz des offenen Menüs aus.
    pub fn chip_action(&mut self, action: ChipAction, cx: &mut Context<Self>) {
        let menu = self.menu.take_insert();
        cx.notify();
        let Some(menu) = menu else { return };
        if let Some(edit) = inserts::action_edit(&self.project, menu.track, menu.slot, action) {
            self.apply_insert(edit, cx);
        }
    }

    /// Wendet einen Insert Edit an und meldet ihn.
    pub(crate) fn apply_insert(&mut self, edit: InsertEdit, cx: &mut Context<Self>) {
        self.edit_project(cx, |project| match &edit {
            InsertEdit::Set(e) => e.apply_project(project),
            InsertEdit::Move(e) => e.apply_project(project),
        });
        cx.emit(SongEvent::Insert(Box::new(edit)));
    }

    /// Snap und Zoom der Werkzeugleiste gehören der Zeitleiste.
    fn on_toolstrip(&mut self, event: &ToolstripEvent, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.handle_toolstrip(event, cx));
        // Das Raster gilt auch für die Piano Roll, die Shell liest es beim Neuzeichnen.
        cx.notify();
    }

    /// Zeigt die Übersichtsleiste oder blendet sie aus.
    pub fn set_overview(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.overview_on != on {
            self.overview_on = on;
            cx.notify();
        }
    }

    /// Ob die Übersichtsleiste sichtbar ist.
    pub fn overview_on(&self) -> bool {
        self.overview_on
    }

    fn on_overview(&mut self, event: &OverviewEvent, cx: &mut Context<Self>) {
        match *event {
            OverviewEvent::Scroll(t) => self.timeline.update(cx, |tl, cx| tl.scroll_to_tick(t, cx)),
            OverviewEvent::Show(lo, hi) => {
                self.timeline.update(cx, |tl, cx| tl.show_ticks(lo, hi, cx))
            }
            OverviewEvent::Seek(tick) => self.seek_to(tick, cx),
        }
    }

    /// Schaltet das Mitlaufen der Zeitleiste um (Befehl "Mitlaufen ein oder aus").
    pub fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.toggle_follow(cx));
    }

    /// Wechselt den Edit Modus der Zeitleiste (Befehle "Edit Modus ..."). Die Werkzeugleiste
    /// folgt über [`TimelineEvent::EditModeChanged`].
    pub fn set_edit_mode(&mut self, mode: EditMode, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.set_edit_mode(mode, cx));
    }

    /// Übernimmt offene Eingaben und schließt Menüs, bevor die Zeitleiste verschwindet oder auf
    /// der anderen Seite steht. Sonst stünden sie dort ohne Fokus oder an der falschen Stelle.
    pub fn finish_timeline_input(&mut self, cx: &mut Context<Self>) {
        self.commit_rename(cx);
        self.close_menu(cx);
        self.close_insert_menu(cx);
        self.close_color_picker(cx);
        self.close_master_menu(cx);
        self.close_master_auto_menu(cx);
        self.close_lane_menu(cx);
        self.drag = None;
        self.col_drag = None;
        self.timeline
            .update(cx, |timeline, cx| timeline.finish_editing(cx));
    }

    /// Öffnet die Positionseingabe für den gewählten Clip (Befehl "Clip an Position setzen").
    pub fn spot_selected(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.spot_selected(cx));
    }

    /// Zoomt die Zeitleiste auf den ganzen Song (Befehl "Alles zeigen").
    pub fn zoom_fit_all(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.zoom_fit_all(cx));
    }

    /// Zoomt die Zeitleiste auf die gewählten Clips (Befehl "Auswahl zeigen").
    pub fn zoom_fit_selection(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.zoom_fit_selection(cx));
    }

    /// Setzt einen Marker am Abspielkopf (Befehl "Marker setzen").
    pub fn add_marker(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.add_marker_at_playhead(cx));
    }

    /// Springt zum vorigen Marker (Befehl "Zum vorigen Marker springen").
    pub fn seek_prev_marker(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.seek_prev_marker(cx));
    }

    /// Springt zum nächsten Marker (Befehl "Zum nächsten Marker springen").
    pub fn seek_next_marker(&mut self, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.seek_next_marker(cx));
    }

    /// Setzt den Abspielkopf der Zeitleiste auf `tick`, etwa für Zum Anfang. Meldet nichts, den
    /// Sprung an die Engine schickt der Aufrufer.
    pub fn set_playhead(&mut self, tick: Tick, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.set_playhead(tick, cx));
    }

    /// Schaltet die Schleife der Zeitleiste ein oder aus (Spiegel von `chrome.looping`). Ohne
    /// Bereich legt sie beim Einschalten den Standardbereich an.
    pub fn set_looping(&mut self, on: bool, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.set_looping(on, cx));
    }

    /// Schaltet Punch In und Out der Zeitleiste ein oder aus (Spiegel von `chrome.punch`). Die
    /// Zeitleiste zeigt den Schleifenbereich dann als Punch Bereich, ohne Bereich entsteht der
    /// Standardbereich.
    pub fn set_punch(&mut self, on: bool, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.set_punch(on, cx));
    }

    /// Gibt den Ladezustand der Audio Quellen an die Zeitleiste, die ladende und gescheiterte
    /// Clips kennzeichnet. Zeichnet sie neu (auch für die Ladeanimation).
    pub fn set_clip_loads(&mut self, loads: Arc<ClipLoads>, cx: &mut Context<Self>) {
        self.timeline
            .update(cx, |timeline, cx| timeline.set_clip_loads(loads, cx));
    }

    /// Ereignisse der Zeitleiste: Klick ins Lineal, Auswahl und senkrechtes Scrollen.
    fn on_timeline(&mut self, event: &TimelineEvent, cx: &mut Context<Self>) {
        if self.refuse_read_only(event, cx) {
            return;
        }
        match event {
            // Der Kopf springt sofort in der Anzeige, die Shell schickt den Sprung an die Engine
            // (`Command::Seek`), deren Position ihn danach bestätigt.
            TimelineEvent::Seek(tick) => self.seek_to(*tick, cx),
            TimelineEvent::ChordLaneChanged { on, choice } => {
                self.request_chord_lane(*on, *choice, cx)
            }
            TimelineEvent::TransientsChanged { on, sensitivity } => {
                self.request_transients(*on, *sensitivity, cx)
            }
            // Der Schalter liegt in der Transportleiste, die Shell schaltet ihn um.
            TimelineEvent::ToggleLoop => cx.emit(SongEvent::ToggleLoop),
            // Die Werkzeugleiste zeigt den Zustand.
            TimelineEvent::FollowChanged(on) => {
                let on = *on;
                self.toolstrip
                    .update(cx, |strip, cx| strip.set_follow(on, cx));
            }
            TimelineEvent::EditModeChanged(mode) => {
                let mode = *mode;
                self.toolstrip
                    .update(cx, |strip, cx| strip.set_edit_mode(mode, cx));
            }
            TimelineEvent::ToolChanged(tool) => {
                let tool = *tool;
                self.toolstrip
                    .update(cx, |strip, cx| strip.set_tool(tool, cx));
            }
            TimelineEvent::Select(selection) => {
                self.selected = *selection;
                // Die Piano Roll im unteren Dock folgt der Auswahl.
                cx.notify();
            }
            // Die Zeitleiste steht schon dort, nur die Spurliste muss folgen.
            TimelineEvent::OpenClip { .. } => cx.emit(SongEvent::OpenPianoRoll),
            TimelineEvent::DetectTempo { clip } => {
                let path = clip_audio_path(&self.project, &self.assets.borrow(), *clip);
                cx.emit(SongEvent::DetectTempo(path));
            }
            TimelineEvent::AlignClips { clips } => {
                if !self.refuse_comp_clips(clips, cx) {
                    cx.emit(SongEvent::AlignRequest(clips.clone()));
                }
            }
            TimelineEvent::Comp { track, group, kind } => self.on_comp(*track, group, *kind, cx),
            TimelineEvent::DissolveComp { track, group } => self.dissolve_comp(*track, *group, cx),
            TimelineEvent::StretchClip { clip } => {
                if self.refuse_comp_clips(&[*clip], cx) {
                    return;
                }
                let path = clip_audio_path(&self.project, &self.assets.borrow(), *clip);
                let name = clip_name(&self.project, *clip);
                cx.emit(SongEvent::StretchRequest {
                    clip: *clip,
                    name,
                    path,
                });
            }
            TimelineEvent::ScrollYChanged(y) => {
                if self.scroll.from_timeline(*y) {
                    cx.notify();
                }
            }
            TimelineEvent::ViewportChanged(_) => {}
            TimelineEvent::Arrange(request) => self.apply_arrange(request.clone(), cx),
            // Die Zeitleiste hat die Karte in ihrer Kopie schon geändert, das Projekt der Seite
            // folgt. Das Tempo bei Tick 0 gleicht die Shell mit der Transportleiste ab.
            TimelineEvent::TempoEdit(edit) => {
                self.apply_tempo_edit((**edit).clone(), cx);
            }
            TimelineEvent::MarkerEdit(edit) => {
                edit.apply_project(&mut self.project);
                cx.emit(SongEvent::MarkerEdit(edit.clone()));
                self.project_edited(cx);
            }
            TimelineEvent::ChordEdit(edit) => self.apply_chord_edit((**edit).clone(), cx),
            TimelineEvent::KeyEdit(edit) => self.apply_key_edit((**edit).clone(), cx),
            // Die Zeitleiste hat eine Lane gezeichnet und gezogen: der Edit gilt erst hier am
            // Projekt der Seite, danach folgt der neue Stand der Zeitleiste.
            TimelineEvent::LaneEdit(edit) => self.apply_lane_edit((**edit).clone(), cx),
            TimelineEvent::RemoveLane { owner, lane } => self.remove_lane(*owner, *lane, cx),
            // Die Zeitleiste hat die Kennung des neuen Clips aus ihrer Kopie vergeben, der
            // Zähler des Projekts muss daran vorbei. Danach gilt der Edit wie jeder andere.
            TimelineEvent::Edit(edit) => {
                let mut edit = edit.clone();
                if !admit(&mut edit) {
                    self.refuse_comp_edit(cx);
                    return;
                }
                edit.reserve_ids(&mut self.project);
                edit.apply_project(&mut self.project);
                cx.emit(SongEvent::ClipEdit(edit.clone()));
                self.project_edited(cx);
            }
            TimelineEvent::PasteRequest => self.paste_clips(cx),
            TimelineEvent::GroupEdit(edit) => {
                let mut edit = edit.clone();
                if !admit_group(&mut edit) {
                    self.refuse_comp_edit(cx);
                    return;
                }
                edit.reserve_ids(&mut self.project);
                edit.apply_project(&mut self.project);
                cx.emit(SongEvent::ClipGroupEdit(edit.clone()));
                self.project_edited(cx);
            }
        }
    }

    /// Sektion der Zeitleiste: macht aus der Absicht einen Edit, wendet ihn an und
    /// meldet ihn der Shell für die Historie.
    fn apply_arrange(&mut self, request: ArrangeRequest, cx: &mut Context<Self>) {
        let Some(edit) = request.into_edit(&mut self.project) else {
            return;
        };
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::Arrange(edit));
        self.project_edited(cx);
    }

    /// Sprung an die Stelle `tick` der Zeitleiste. Während eines Pads geht er an die Stelle im
    /// Pad, die sie spielt.
    fn seek_to(&mut self, tick: Tick, cx: &mut Context<Self>) {
        let Some(engine) = engine_tick(&self.project, tick) else {
            cx.emit(SongEvent::Status(
                "Diese Stelle spielt das Scratch Pad nicht".to_owned(),
            ));
            return;
        };
        self.timeline
            .update(cx, |timeline, cx| timeline.set_playhead(engine, cx));
        cx.emit(SongEvent::Seek(engine));
    }

    /// Mausrad über der Spurliste: scrollt beide Spalten. Die Zeitleiste klemmt, sie kennt die
    /// Höhe des Zeilenbereichs.
    fn on_list_wheel(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        let dy = event.delta.pixel_delta(px(WHEEL_LINE_PX)).y.as_f32();
        let timeline = &self.timeline;
        let moved = self
            .scroll
            .from_list_wheel(dy, |y| timeline.read(cx).clamp_scroll(y));
        if let Some(y) = moved {
            self.timeline
                .update(cx, |timeline, cx| timeline.set_scroll_y(y, cx));
            cx.notify();
        }
    }
}

impl Render for SongPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_color_picker();
        if let Some(focus) = self.pending_focus.take() {
            window.focus(&focus, cx);
        }
        // Auf der Beat Seite gibt es keine Send Felder, ein offenes Send Fenster geht dort zu.
        self.sync_send_overlay(self.menu.is_open() || self.compact, window, cx);
        let send_ui = self.sends.ui();
        if self.focus_pending {
            self.focus_pending = false;
            if let Some(focus) = &self.rename_focus {
                if self.restore_focus.is_none() {
                    self.restore_focus = window.focused(cx);
                }
                window.focus(focus, cx);
            }
        } else if self.release_focus {
            self.release_focus = false;
            if let Some(back) = self.restore_focus.take() {
                window.focus(&back, cx);
            }
        }
        let t = self.theme;
        let border = Hsla::from(t.border);
        // Bei eingeschalteter Akkord Spur ist der Kopf der Zeitleiste um sie höher, die Zeilen der
        // Spurliste rücken mit.
        let header_h = TRACK_HEADER_H
            + if self.chord_on { CHORD_LANE_H } else { 0.0 }
            + if self.timeline.read(cx).tempo_lane_on() {
                TEMPO_LANE_H
            } else {
                0.0
            };
        let cols = self.column_widths();
        let header = track_list::header(
            &t,
            header_h,
            self.insert_window,
            self.send_window,
            cols,
            self.pad_playing(),
            cx,
        );
        // Die Master Zeile steht fest unter der Kopfzeile, die Zeitleiste hat dafür eine leere
        // Spur gleicher Höhe (siehe `song::master_row`).
        let master_row = master_row_view::row(
            &self.project,
            &self.master,
            &t,
            self.insert_window,
            cols,
            cx,
        );
        let master_menu = master_row_view::menu(&self.project, &self.master, &t, cx);
        let master_auto_menu =
            master_row_view::automation_menu(&self.master, self.lanes_shown.master(), &t, cx);
        let lane_menu = crate::song::lane_rows_view::menu(
            &self.project,
            &self.plugin_params,
            self.lane_menu.as_ref(),
            &t,
            cx,
        );
        let ui = RowUi {
            selected: self.selected_track(),
            rename: self
                .rename
                .as_ref()
                .zip(self.rename_focus.as_ref())
                .map(|(r, focus)| (r.track, r.input.text(), focus)),
            picker: self.picker.as_ref().map(|p| (p.track, &p.focus)),
            cols,
            collapsed: Some(&self.collapsed),
            volume_drag: self.volume_drag.map(|(track, _)| track),
            volume_hover: self.volume_hover,
            volume_bounds: Some(&self.volume_bounds),
            frozen: Some(&self.frozen_ids),
            monitored: Some(&self.monitored),
            lanes: Some(&self.lanes_shown),
            params: Some(&self.plugin_params),
        };
        let rows = track_list::rows_with_ui(
            &self.project,
            &t,
            self.insert_window,
            self.send_window,
            &ui,
            &send_ui,
            cx,
        );
        let marker = self.drag.filter(TrackDrag::is_active).map(|d| {
            let line = line_for_gap(&self.project, d.track, d.gap());
            let rows = track_blocks(&self.project, &self.collapsed, &self.lanes_shown);
            let master_h = master_lanes_h(&self.project, &self.lanes_shown);
            track_manage_view::drop_marker(line, &rows, master_h, cols.total(), &t)
        });
        let track_menu = match self.menu {
            OpenMenu::Track(track, at) => {
                let frozen = self.is_frozen(track);
                let blocked = !frozen && self.freeze_blocker(track).is_some();
                let lanes = self.lanes_shown.contains(track);
                let takes = self.takes_menu_state(track);
                Some(track_manage_view::context_menu(
                    at, frozen, blocked, lanes, takes, &t, cx,
                ))
            }
            _ => None,
        };
        // Die Spaltentrenner laufen als Linien über die ganze Höhe, auch unter der letzten Zeile.
        let separator = |x: f32| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(x))
                .w(px(1.0))
                .bg(border)
        };
        // Greifzonen auf den Spaltengrenzen: Größenzeiger, hell beim Überfahren und Ziehen. Die
        // Zone sitzt mittig auf der Grenze, die am rechten Rand ganz innen (außen liegt die
        // Zeitleiste). Doppelklick setzt die Breite zurück.
        let accent = Hsla::from(t.accent);
        let dragging = self.col_drag.map(|d| d.border);
        let mut handles = Vec::new();
        let mut separators = Vec::new();
        for &border in borders(self.shown_view().shown()) {
            let id = match border {
                Border::TrackInserts => "track-col-handle-1",
                Border::InsertsSends => "track-col-handle-2",
                Border::ListEnd => "track-col-handle-end",
            };
            if border != Border::ListEnd {
                separators.push(separator(cols.border_x(border) - 1.0));
            }
            let x = cols.border_x(border);
            let left_x = if border == Border::ListEnd {
                x - BORDER_HIT_W
            } else {
                x - BORDER_HIT_W / 2.0 - 0.5
            };
            handles.push(
                div()
                    .id(id)
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .left(px(left_x))
                    .w(px(BORDER_HIT_W))
                    .occlude()
                    .cursor_col_resize()
                    .when(dragging == Some(border), move |d| d.bg(accent))
                    .hover(move |s| s.bg(accent.opacity(0.5)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |page, event: &MouseDownEvent, _, cx| {
                            page.border_down(border, event, cx)
                        }),
                    ),
            );
        }
        let left = div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(cols.total()))
            .h_full()
            .bg(Hsla::from(t.surface))
            .key_context(LIST_CONTEXT)
            .track_focus(&self.list_focus)
            .on_action(
                cx.listener(|page, _: &CollapseTrack, _, cx| {
                    page.fold_selected(Fold::Collapse, cx)
                }),
            )
            .on_action(
                cx.listener(|page, _: &ExpandTrack, _, cx| page.fold_selected(Fold::Expand, cx)),
            )
            .border_r_1()
            .border_color(Hsla::from(t.border_strong))
            .on_key_down(cx.listener(|page, event: &KeyDownEvent, window, cx| {
                page.on_list_key(event, window, cx)
            }))
            .on_scroll(
                cx.listener(|page, event: &ScrollEvent, _window, cx| page.on_list_wheel(event, cx)),
            )
            // Neben dem Lineal der Zeitleiste: die Schalter der Ansicht.
            .child(if self.compact {
                track_sidebar::empty_controls(&t)
            } else {
                track_sidebar::view_controls(&t, self.view, cols.total(), cx)
            })
            .child(header)
            .child(master_row)
            // Die Zeilen liegen in einem Rahmen, der sie abschneidet. Die Scroll Position kommt
            // aus der Seite und nicht aus gpui, damit die Zeitleiste dieselbe nutzt.
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .overflow_hidden()
                    .child({
                        let rows_top = self.rows_top.clone();
                        // Misst die obere Kante des Zeilenbereichs für die Rechnung beim Ziehen.
                        canvas(
                            move |bounds, _, _| rows_top.set(bounds.origin.y.as_f32()),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .size_full()
                    })
                    .child(
                        div()
                            .relative()
                            .top(px(-self.scroll.y()))
                            .flex()
                            .flex_col()
                            .flex_none()
                            .children(rows)
                            .children(marker),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .top(px(RULER_H))
                    .bottom_0()
                    .left_0()
                    .w(px(cols.total()))
                    .children(separators)
                    .children(handles),
            );
        let menu = match self.menu {
            OpenMenu::Insert(m) => track_list::insert_menu(&self.project, &m, &t, cx),
            _ => None,
        };
        let sidebar = self
            .sidebar_track()
            .and_then(|id| track_sidebar::sidebar(self, id, &send_ui, cx));
        Self::clipboard_actions(div(), cx)
            .flex()
            .flex_col()
            .size_full()
            .bg(Hsla::from(t.background))
            .key_context(NAV_CONTEXT)
            .on_action(
                cx.listener(|page, _: &SelectPrevTrack, _, cx| page.step_selection(Step::Prev, cx)),
            )
            .on_action(
                cx.listener(|page, _: &SelectNextTrack, _, cx| page.step_selection(Step::Next, cx)),
            )
            .on_action(
                cx.listener(|page, _: &SelectFirstTrack, _, cx| {
                    page.step_selection(Step::First, cx)
                }),
            )
            .on_action(
                cx.listener(|page, _: &SelectLastTrack, _, cx| page.step_selection(Step::Last, cx)),
            )
            .on_action(
                cx.listener(|page, _: &MoveTrackUp, _, cx| page.move_selected(MoveDir::Up, cx)),
            )
            .on_action(
                cx.listener(|page, _: &MoveTrackDown, _, cx| page.move_selected(MoveDir::Down, cx)),
            )
            .on_action(cx.listener(|page, _: &ToggleTrackMute, _, cx| {
                page.toggle_selected_flag(TrackFlag::Mute, cx)
            }))
            .on_action(cx.listener(|page, _: &ToggleTrackSolo, _, cx| {
                page.toggle_selected_flag(TrackFlag::Solo, cx)
            }))
            .on_action(cx.listener(|page, _: &ToggleTrackArm, _, cx| {
                page.toggle_selected_flag(TrackFlag::RecArm, cx)
            }))
            .on_action(cx.listener(|page, _: &DuplicateTrack, _, cx| page.duplicate_selected(cx)))
            .when(self.col_drag.is_some(), |d| d.cursor_col_resize())
            .on_mouse_move(cx.listener(|page, event, _, cx| page.drag_move(event, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|page, _, _, cx| page.drag_end(cx)),
            )
            // Werkzeugleiste über die ganze Breite.
            .children(menu)
            .children(master_menu)
            .child(self.toolstrip.clone())
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child({
                        let page_bounds = self.page_bounds.clone();
                        // Misst die Breite der Seite, an ihr hängt die größte Spurliste.
                        canvas(move |bounds, _, _| page_bounds.set(bounds), |_, _, _, _| {})
                            .absolute()
                            .size_full()
                    })
                    .children(sidebar)
                    .child(left)
                    // Die Zeitleiste füllt den Rest. Ihre Zeilen beginnen auf derselben Höhe wie
                    // die der Spurliste, siehe `song::wiring::LIST_ROWS_TOP`.
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .bg(Hsla::from(t.background))
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .debug_selector(|| "song-timeline".into())
                                    .flex_1()
                                    .min_h_0()
                                    .child(self.timeline.clone()),
                            )
                            .when(self.overview_on, |d| d.child(self.overview.clone())),
                    ),
            )
            .children(track_menu)
            .children(master_auto_menu)
            .children(lane_menu)
            .children(self.pad_panel_view(cx))
            .children(self.send_overlay(window, cx))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::demo::demo_project;
    use gpui::TestAppContext;

    /// Eine Seite mit dem Demo Projekt und alle Ereignisse, die sie meldet.
    fn page(cx: &mut TestAppContext) -> (Entity<SongPage>, Rc<RefCell<Vec<SongEvent>>>) {
        let events = Rc::new(RefCell::new(Vec::new()));
        let page = cx.new(|cx| SongPage::with_project(demo_project(), Theme::dark(), cx));
        let sink = events.clone();
        cx.update(|cx| {
            cx.subscribe(&page, move |_, event: &SongEvent, _| {
                sink.borrow_mut().push(event.clone())
            })
            .detach();
        });
        (page, events)
    }

    #[gpui::test]
    fn rename_commits_the_typed_name_and_reports_one_edit(cx: &mut TestAppContext) {
        let (page, events) = page(cx);
        let track = page.read_with(cx, |p, _| p.project().tracks[0].id);
        page.update(cx, |p, cx| {
            p.begin_rename(track, cx);
            p.type_text("Neu", cx);
            p.commit_rename(cx);
        });
        page.read_with(cx, |p, _| {
            assert!(p.project().track(track).unwrap().name.ends_with("Neu"));
        });
        let manage = events
            .borrow()
            .iter()
            .filter(|e| matches!(e, SongEvent::Manage(_)))
            .count();
        assert_eq!(manage, 1);
    }

    #[gpui::test]
    fn a_double_click_on_a_track_opens_its_settings(cx: &mut TestAppContext) {
        let (page, events) = page(cx);
        let track = page.read_with(cx, |p, _| p.project().tracks[0].id);
        let opened = || {
            let events = events.borrow();
            let settings =
                |e: &&SongEvent| matches!(e, SongEvent::OpenTrackSettings(t) if *t == track);
            events.iter().filter(settings).count()
        };
        // Druck auf einen Knopf der Zeile, Zahl der Klicks, Fenster danach.
        for (on_control, clicks, want) in
            [(false, 1, 0), (true, 2, 0), (false, 2, 1), (false, 3, 1)]
        {
            page.update(cx, |p, cx| {
                p.row_press = Some((track, on_control));
                p.row_click(track, clicks, cx);
            });
            assert_eq!(opened(), want, "{on_control} {clicks}");
        }
    }

    #[gpui::test]
    fn cancelled_rename_changes_nothing(cx: &mut TestAppContext) {
        let (page, events) = page(cx);
        let (track, name) = page.read_with(cx, |p, _| {
            (p.project().tracks[0].id, p.project().tracks[0].name.clone())
        });
        page.update(cx, |p, cx| {
            p.begin_rename(track, cx);
            p.type_text("X", cx);
            p.cancel_rename(cx);
        });
        page.read_with(cx, |p, _| {
            assert_eq!(p.project().track(track).unwrap().name, name);
        });
        assert!(events.borrow().is_empty());
    }

    #[gpui::test]
    fn delete_selected_removes_the_track_and_moves_the_selection(cx: &mut TestAppContext) {
        let (page, events) = page(cx);
        let (first, count) = page.read_with(cx, |p, _| {
            (p.project().tracks[0].id, p.project().tracks.len())
        });
        page.update(cx, |p, cx| {
            p.select_track(Some(first), cx);
            p.delete_selected(cx);
        });
        page.read_with(cx, |p, _| {
            assert_eq!(p.project().tracks.len(), count - 1);
            assert!(p.project().track(first).is_none());
            assert_ne!(p.selected_track(), Some(first));
        });
        assert!(
            events
                .borrow()
                .iter()
                .any(|e| matches!(e, SongEvent::Manage(_)))
        );
    }

    #[gpui::test]
    fn duplicate_selected_selects_the_copy(cx: &mut TestAppContext) {
        let (page, _events) = page(cx);
        let (first, count) = page.read_with(cx, |p, _| {
            (p.project().tracks[0].id, p.project().tracks.len())
        });
        page.update(cx, |p, cx| {
            p.select_track(Some(first), cx);
            p.duplicate_selected(cx);
        });
        page.read_with(cx, |p, _| {
            assert_eq!(p.project().tracks.len(), count + 1);
            let copy = p.selected_track().unwrap();
            assert_ne!(copy, first);
        });
    }
}
