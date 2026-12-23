//! Die Ansicht der Zeitleiste: hält den Zustand, übersetzt Mausereignisse und meldet
//! [`TimelineEvent`]s nach außen.
//!
//! Die Ansicht kennt weder die Engine noch die Spurliste. Der Besitzer (die Song Seite)
//! abonniert die Ereignisse, setzt den Abspielkopf aus der Engine und gleicht die senkrechte
//! Scroll Position mit der Spurliste ab.
//!
//! Sektionen bearbeitet die Ansicht selbst (Doppelklick, Ziehen, Rechtsklick, Eingabe
//! an Ort und Stelle), ändert das Projekt aber nie. Sie meldet eine [`ArrangeRequest`], der
//! Besitzer macht daraus mit [`ArrangeRequest::into_edit`] einen Edit, wendet ihn an, zeichnet
//! ihn auf und gibt das neue Projekt mit [`TimelineView::set_project`] zurück. Die Logik steht in
//! [`super::arrange`].
//!
//! # Clips bearbeiten
//!
//! Mit dem Werkzeug Auswahl lassen sich Clips ziehen (verschieben auf das Raster, mit Alt frei,
//! Strg beim Loslassen kopiert),
//! an den Rändern kürzen, mit Entf oder Rücktaste löschen und mit Strg+D duplizieren (siehe
//! [`super::edit`]). Während des Ziehens ändert sich das Projekt nicht, die Ansicht zeichnet nur
//! eine Vorschau. Beim Loslassen meldet sie genau ein [`TimelineEvent::Edit`]. Sie spiegelt den
//! Edit in ihrer Kopie des Projekts. Der Besitzer wendet ihn auf das echte Projekt an (vorher
//! [`ReplaceClipEdit::reserve_ids`]) und zeichnet ihn in der Historie auf. Rechtsklick auf einen Clip öffnet
//! sein Menü (Umbenennen, Duplizieren, Teilen, Löschen, Farbe). Die Kürzel gelten nur
//! im Tastaturkontext der Zeitleiste ([`super::actions::KEY_CONTEXT`]).
//!
//! Der Edit Modus ([`EditMode`], Tasten 1 bis 4) bestimmt das Raster der Clip Züge (Slip ist
//! frei), lässt im Modus Shuffle spätere Clips nachrücken ([`super::shuffle`]) und öffnet im
//! Modus Spot nach einem Klick die Positionseingabe ([`super::spot`], auch Taste P). Strg+Alt
//! und Ziehen im Inneren eines Audio Clips verschiebt dessen Inhalt ([`super::slip`]).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::StatefulInteractiveElement as _;
use gpui::prelude::FluentBuilder;
use gpui::{
    Bounds, Context, Div, EventEmitter, ExternalPaths, FocusHandle, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, ScrollEvent, Styled, Window, anchored, deferred, div, px,
};
use rustdaw_model::{
    AutoLane, ChordId, ClipId, LaneId, Project, Rgb, SectionId, TakeGroup, TakeGroupId, TakeId,
    Tick, TrackId,
};
use rustdaw_protocol::Event;

use self::gain::GainDragState;
use super::actions::{
    AddMarker, CancelClipDrag, DeleteClip, DuplicateClip, EditModeGrid, EditModeShuffle,
    EditModeSlip, EditModeSpot, EraserTool, FitAll, FitSelection, KEY_CONTEXT, NextMarker,
    PrevMarker, SelectAllClips, SplitClip, SpotClip, ToggleFollow, ToggleLoop,
};
use super::arrange::{
    ArrangePreview, ArrangeRequest, EditTarget, HeaderHit, SectionDrag, SectionZone, TextField,
    commit_name, delete_section_request, drag_section, finish_section_drag, header_hit,
    initial_text, next_section_name, plan_section,
};
use super::autolane_edit::LaneEdit;
use super::canvas::{LaneTip, TimelineInput, timeline_canvas};
use super::chordlane::header_height;
use super::chordtrack::{ChordDrag, Draft, Hit as ChordHit};
use super::clipboard::Clipboard;
use super::edit::{
    DragState, GrabZone, Pointer, ReplaceClipEdit, clip_zone_in, delete_edit, duplicate_edit,
    placement_of, recolor_edit, rename_edit,
};
use super::editmode::{EditMode, is_content_slip};
use super::eraser::Eraser;
use super::fit::{fit_all, fit_selection};
use super::follow::Follow;
use super::geometry::{
    Rect, clamp_scroll_y, clip_rect, row_at, row_top, rows_view_h_in, section_rect,
};
use super::group::{GroupClipEdit, group_delete_edit, group_recolor_edit};
use super::input::{Hit, WHEEL_LINE_PX, Wheel, apply_wheel, hit_test_in, seek_tick, wheel_action};
use super::lane_target::LaneOwner;
use super::livetake::LiveFeed;
use super::loading::load_phase;
use super::looprange::LoopRange;
use super::markers::{MarkerId, MarkersEdit};
use super::new_clip::{create_clip_edit, free_span, is_midi_clip};
use super::peaks::{PeakCache, PeakSource, PlaceholderPeaks};
use super::rows::{RowHeights, RowLayout};
use super::scissors::{Cut, scissors_cut};
use super::selection::{Marquee, Selection};
use super::shuffle::{
    shuffle_delete_edit, shuffle_duplicate_edit, shuffle_edit, shuffle_move_previews,
};
use super::slip::ContentSlip;
use super::split::{ClipMenuItem, can_split, menu_items, split_edit, split_tick};
use super::spot::{SPOT_HINT, parse_position, spot_edit, spot_preview, spot_text};
use super::tempolane::{TempoDrag, TempoEdit};
use super::toolstrip::{FitKind, Tool, ToolstripEvent, zoom_step};
use super::transients::{
    DEFAULT_STRENGTH, Magnets, STRENGTH_STEP, TransientMap, magnet_radius, menu_extras,
};
use super::viewport::{DEFAULT_PX_PER_TICK, Snap, Viewport, drag_snap};
use crate::design::{FONT_LABEL, FONT_SMALL};
use crate::dnd::DragPayload;
use crate::history::Edit;
use crate::song::chord_edit::{ChordEdit, KeyEdit};
use crate::song::clip_load::ClipLoads;
use crate::song::comp_edit::CompKind;
use crate::song::import::{DropTarget, drop_target_in};
use crate::song::playhead::{PlayheadClock, song_length};
use crate::theme::Theme;
use crate::transients::{DEFAULT_STEP, SENSITIVITY_STEPS};

mod autolane;
mod chordedit;
mod chordlane;
mod clipboard;
mod fade;
mod gain;
mod looping;
mod markers;
mod takes;
mod tempolane;
mod tools;
mod transients;

/// Tastaturkontext der Zeitleiste: beim Tippen in der Eingabe nur `ArrangeInput`, sonst
/// [`KEY_CONTEXT`] mit den Clip Kürzeln. So greifen Entf, Rücktaste, Strg+D und Escape der Clip
/// Bearbeitung nie, während ein Name getippt wird.
pub fn key_context_for(editing: bool) -> &'static str {
    if editing { "ArrangeInput" } else { KEY_CONTEXT }
}

/// Ereignis der Zeitleiste an ihren Besitzer.
#[derive(Clone, Debug, PartialEq)]
pub enum TimelineEvent {
    /// Klick ins Lineal: der Abspielkopf soll hierhin (eingerastet auf das Snap Raster). Die
    /// Ansicht bewegt ihn nicht selbst, der Besitzer ruft [`TimelineView::set_playhead`].
    Seek(Tick),
    /// Die Marker haben sich geändert. Die Ansicht hat den Edit schon selbst angewendet.
    MarkerEdit(Box<MarkersEdit>),
    /// Die Akkorde haben sich geändert (ADR 0042). Die Ansicht hat den Edit schon angewendet.
    ChordEdit(Box<ChordEdit>),
    /// Die Tonarten haben sich geändert. Die Ansicht hat den Edit schon angewendet.
    KeyEdit(Box<KeyEdit>),
    /// Auswahl hat sich geändert: Spur und Clip, oder `None` nach einem Klick ins Leere. Die
    /// Ansicht hat die Auswahl schon selbst übernommen.
    Select(Option<(TrackId, ClipId)>),
    /// Doppelklick auf einen MIDI Clip. Vorher ging schon ein [`TimelineEvent::Select`] auf
    /// denselben Clip raus. Der Besitzer zeigt die Piano Roll.
    OpenClip {
        /// Spur des Clips.
        track: TrackId,
        /// Der Clip.
        clip: ClipId,
    },
    /// Eintrag "Tempo aus Clip erkennen" im Clip Menü eines Audio Clips. Der Besitzer sucht die
    /// Datei und erkennt.
    DetectTempo {
        /// Der Clip.
        clip: ClipId,
    },
    /// Eintrag "Auf Takt ausrichten" im Clip Menü oder der Befehl dazu: die Audio Clips, die
    /// ausgerichtet werden sollen. Der Besitzer fragt die Schläge und richtet aus.
    AlignClips {
        /// Die Clips.
        clips: Vec<ClipId>,
    },
    /// Eintrag "Clip an Projekt Tempo anpassen" im Clip Menü eines Audio Clips. Der Besitzer
    /// fragt Tempo und Verfahren und dehnt.
    StretchClip {
        /// Der Clip.
        clip: ClipId,
    },
    /// Ausschnitt oder Zoom haben sich geändert.
    ViewportChanged(Viewport),
    /// Senkrechte Scroll Position hat sich geändert (Pixel), für den Abgleich mit der Spurliste.
    ScrollYChanged(f32),
    /// Der Nutzer hat eine Sektion angelegt, geändert oder gelöscht. Die Ansicht
    /// hat das Projekt nicht angefasst: der Besitzer macht mit [`ArrangeRequest::into_edit`] einen
    /// Edit daraus, wendet ihn an, zeichnet ihn auf und ruft [`TimelineView::set_project`].
    Arrange(ArrangeRequest),
    /// Ein Clip wurde bearbeitet (verschoben, gekürzt, kopiert, gelöscht, dupliziert). Die
    /// Ansicht hat den Edit schon in ihrer Kopie des Projekts nachgezogen, der Besitzer wendet
    /// ihn mit `apply_project` auf das echte Projekt an (vorher `reserve_ids`) und legt ihn in
    /// die Historie. Bei Kopie und Duplikat folgt danach ein [`TimelineEvent::Select`] auf den
    /// neuen Clip, bei Löschen eines auf `None`.
    Edit(Box<ReplaceClipEdit>),
    /// Eintrag "Einfügen" im Clip Menü. Der Besitzer kennt die gewählte Spur und ruft
    /// [`TimelineView::paste_clipboard`].
    PasteRequest,
    /// Das Comp einer Take Gruppe wurde in den Take Zeilen geändert (ADR 0038). Die Zeitleiste
    /// ändert nichts selbst, der Besitzer baut den Edit.
    Comp {
        /// Die Spur der Gruppe.
        track: TrackId,
        /// Die Gruppe, wie sie sein soll.
        group: Box<TakeGroup>,
        /// Art der Änderung.
        kind: CompKind,
    },
    /// Eintrag "Comp auflösen" im Clip Menü.
    DissolveComp {
        /// Die Spur der Gruppe.
        track: TrackId,
        /// Die Gruppe.
        group: TakeGroupId,
    },
    /// Mehrere Clips wurden gemeinsam bewegt, kopiert oder gelöscht, ein Schritt für die
    /// Historie. Sonst wie [`TimelineEvent::Edit`], bei Kopien folgt ein
    /// [`TimelineEvent::Select`] auf den Hauptclip.
    GroupEdit(Box<GroupClipEdit>),
    /// Das Kürzel für die Schleife wurde gedrückt. Der Schalter liegt in der Transportleiste,
    /// der Besitzer schaltet ihn um und ruft [`TimelineView::set_looping`].
    ToggleLoop,
    /// Die Transienten Anzeige oder ihre Empfindlichkeit hat sich geändert. Der Besitzer
    /// besorgt die Einsätze (aus dem Cache oder per Erkennung) und ruft
    /// [`TimelineView::set_transient_map`].
    TransientsChanged {
        /// Die Anzeige ist an.
        on: bool,
        /// Empfindlichkeit zwischen 0 und 1.
        sensitivity: f32,
    },
    /// Die Akkord Spur oder ihre Bezugsspur hat sich geändert. Der Besitzer besorgt die Blöcke
    /// (aus dem Zwischenspeicher oder per Erkennung) und ruft [`TimelineView::set_chord_blocks`].
    ChordLaneChanged {
        /// Die Spur ist an.
        on: bool,
        /// Die gewählte Bezugsspur, `None` heißt die erste Audio Spur.
        choice: Option<TrackId>,
    },
    /// Die Tempo Karte wurde in der Tempo Spur bearbeitet (Punkt gesetzt, gezogen, gelöscht,
    /// Verlauf oder Taktart geändert). Die Ansicht hat den Edit schon in ihrer Kopie des Projekts
    /// nachgezogen, der Besitzer wendet ihn mit `apply_project` an, legt ihn in die Historie und
    /// sorgt dafür, dass die Engine das Tempo bekommt. Ein Zug ist ein Edit.
    TempoEdit(Box<TempoEdit>),
    /// Eine Automation Lane wurde in ihrer Zeile bearbeitet (Punkt gesetzt, gezogen, gelöscht,
    /// Kurvenform oder gebogen). Ein Zug ist ein Edit. Die Ansicht ändert ihre Kopie des
    /// Projekts nicht, der Besitzer wendet den Edit an, legt ihn in die Historie und gibt der
    /// Ansicht den neuen Stand.
    LaneEdit(Box<LaneEdit>),
    /// Menü "Lane entfernen" in einer Automation Zeile. Der Besitzer macht den Edit.
    RemoveLane {
        /// Der Besitzer der Lane: eine Spur oder der Master.
        owner: LaneOwner,
        /// Die Lane.
        lane: LaneId,
    },
    /// Mitlaufen wurde ein oder aus geschaltet (Kürzel oder Aufruf von außen). Die Werkzeugleiste
    /// zeigt den Zustand, der Besitzer gibt ihn dorthin weiter.
    FollowChanged(bool),
    /// Der Edit Modus wurde per Kürzel oder Befehl gewechselt. Die Werkzeugleiste zeigt ihn,
    /// der Besitzer gibt ihn dorthin weiter.
    EditModeChanged(EditMode),
    /// Das Werkzeug wurde per Kürzel gewechselt. Die Werkzeugleiste zeigt es, der Besitzer gibt
    /// es dorthin weiter.
    ToolChanged(Tool),
}

/// Audio Dateien wurden auf die Zeitleiste abgelegt. Die Ansicht legt selbst nichts an, der
/// Besitzer (die Song Seite) ruft damit `SongPage::import_files`.
#[derive(Clone, Debug, PartialEq)]
pub struct FilesDropped {
    /// Die abgelegten Pfade, unsortiert nach Art.
    pub paths: Vec<PathBuf>,
    /// Spur unter der Maus (oder keine) und gerasteter Tick.
    pub target: DropTarget,
}

/// Was gerade gezogen wird.
#[derive(Clone, Copy, Debug)]
enum DragTarget {
    Section(SectionId, SectionDrag),
}

/// Ein laufendes Ziehen. Das Projekt bleibt unberührt, gezeichnet wird die Vorschau.
struct Drag {
    target: DragTarget,
    /// Abstand des Zeigers zum Anfang beim Anfassen.
    grab: Tick,
    /// Raster der letzten Bewegung (mit Alt aus), das Loslassen übernimmt es, damit das Ergebnis
    /// der Vorschau entspricht.
    snap: Snap,
    preview: Option<ArrangePreview>,
}

/// Was die Eingabe ändert.
#[derive(Clone, Copy, Debug)]
enum EditSubject {
    /// Der Name einer Sektion.
    Arrange(EditTarget),
    /// Der Name eines Markers.
    Marker(MarkerId),
    /// Der Name eines Clips.
    Clip(ClipId),
    /// Die Startposition eines Clips (Edit Modus Spot).
    Spot(ClipId),
    /// Das Tempo des Punkts der Tempo Karte bei diesem Tick.
    Tempo(Tick),
}

/// Die Eingabe an Ort und Stelle.
struct Editing {
    target: EditSubject,
    field: TextField,
    /// Enter mit ungültigem Text (nur bei [`EditSubject::Spot`]): das Feld bleibt offen und
    /// zeigt einen roten Rahmen, bis weiter getippt wird.
    error: bool,
}

/// Wofür das Kontextmenü gilt.
#[derive(Clone, Copy, Debug)]
enum MenuTarget {
    Section(SectionId),
    /// Ein Marker.
    Marker(MarkerId),
    /// Die Akkord Spur: was unter dem Zeiger lag und wo.
    ChordLane {
        /// Die Stelle (ungerastet).
        at: Tick,
        hit: ChordHit,
    },
    /// Ein Punkt der Tempo Spur: Verlauf und Löschen.
    TempoPoint(Tick),
    /// Taktart ab diesem Takt (Tempo Spur).
    TempoSig(u32),
    /// Eine Automation Lane: Punkt, Segment oder leere Stelle unter dem Zeiger.
    Lane {
        owner: LaneOwner,
        lane: LaneId,
        hit: crate::timeline::autolane::Hit,
    },
    /// Ein Clip. `playhead` und `split` (gerasteter Tick unter dem Zeiger) gelten für den
    /// Moment des Rechtsklicks, damit das Menü beim Zeichnen nicht springt.
    Clip {
        track: TrackId,
        clip: ClipId,
        playhead: Tick,
        split: Tick,
    },
}

/// Das offene Kontextmenü, Position in Fensterkoordinaten (der Klickpunkt).
struct Menu {
    at: Point<Pixels>,
    target: MenuTarget,
}

/// Breite des Kontextmenüs.
const MENU_W: f32 = 132.0;
/// Breite des Clip Kontextmenüs, sie fasst die Zeile mit den Farbfeldern.
const CLIP_MENU_W: f32 = 204.0;
/// Kantenlänge eines Farbfelds im Clip Kontextmenü.
const SWATCH: f32 = 16.0;
/// Anzahl der Farben der Spurpalette, die das Clip Kontextmenü anbietet.
const CLIP_COLORS: usize = 8;
/// Kantenlänge der Knöpfe einer Stellzeile im Clip Menü.
const STEPPER_BTN: f32 = 18.0;
/// Breite des Werts einer Stellzeile im Clip Menü.
const STEPPER_VALUE_W: f32 = 44.0;
/// Höhe einer Zeile im Kontextmenü.
const MENU_ROW_H: f32 = 26.0;
/// Kleinste Breite des Eingabefelds beim Umbenennen einer Sektion.
const MIN_INPUT_W: f32 = 72.0;
/// Kleinste Breite des Felds für die Startposition (Spot), es fasst `999.4.4.239`.
const SPOT_INPUT_W: f32 = 120.0;

/// Die Zeitleiste als gpui Ansicht.
pub struct TimelineView {
    project: Arc<Project>,
    viewport: Viewport,
    theme: Theme,
    playhead: Tick,
    /// Rechnet den Abspielkopf zwischen den Engine Ereignissen weiter.
    clock: PlayheadClock,
    selection: Selection,
    scroll_y: f32,
    rows: Arc<RowLayout>,
    extra_rows: usize,
    snap: Snap,
    /// Edit Modus für Clips, siehe [`EditMode`].
    edit_mode: EditMode,
    arrange_drag: Option<Drag>,
    editing: Option<Editing>,
    menu: Option<Menu>,
    tool: Tool,
    drag: DragState,
    /// Laufender Zug am Inhalt eines Clips (Strg+Alt), siehe [`ContentSlip`].
    content_slip: Option<ContentSlip>,
    /// Clip, dessen Positionseingabe ein Loslassen ohne Zug öffnet (Edit Modus Spot).
    spot_on_up: Option<ClipId>,
    /// Das nächste Zeichnen holt den Fokus in die Zeitleiste (Positionseingabe per Befehl).
    focus_pending: bool,
    /// Der Zeiger steht auf einem Clip Rand (Mauszeiger Größe ändern).
    hover_edge: bool,
    /// Clip unter dem Zeiger, zeigt seinen Gain Griff.
    hover_clip: Option<ClipId>,
    /// Der Zeiger steht auf einem Gain Griff (Mauszeiger Höhe ändern).
    hover_handle: bool,
    /// Laufender Zug am Gain Griff.
    gain_drag: Option<GainDragState>,
    /// Der Zeiger steht auf einem Blendengriff (Mauszeiger Größe ändern).
    hover_fade: bool,
    /// Laufender Zug an einem Blendengriff.
    fade_drag: Option<crate::timeline::fade::FadeDrag>,
    /// Laufender Rahmen der Rahmenauswahl.
    marquee: Option<Marquee>,
    /// Laufender Zug mit dem Radierer.
    eraser: Option<Eraser>,
    /// Schnitt unter der Maus mit der Schere (für die Schnittlinie).
    cut: Option<Cut>,
    /// Das Raster des laufenden Zugs (mit Alt aus), bestimmt die Mindestlänge beim Ziehen
    /// einer ganzen Auswahl am Rand.
    drag_snap: Snap,
    /// Was ein Klick ohne Zug an der Auswahl ändert: der Clip und ob umgeschaltet wird
    /// (Umschalt oder Strg) oder die Auswahl auf ihn schrumpft. Der Zug macht daraus nichts.
    click_on_up: Option<(ClipId, bool)>,
    /// Fokus der Zeitleiste, legt die erste Darstellung an (die Ansicht braucht dafür ein
    /// `cx`, `new` hat keins).
    focus: Option<FocusHandle>,
    /// Die kopierten Clips (Strg+C), Zustand der Oberfläche.
    clipboard: Clipboard,
    /// Schleifenbereich, Zustand der Oberfläche und nicht im Modell (siehe ADR 0011, Nachtrag
    /// Schleifenbereich).
    loop_range: Option<LoopRange>,
    /// Die Schleife ist eingeschaltet, die Uhr springt dann am Ende des Bereichs zurück.
    looping: bool,
    /// Punch In und Out ist an: der Schleifenbereich gilt auch als Punch Bereich und wird im
    /// Lineal in der Farbe der Aufnahme gezeigt.
    punch: bool,
    /// Der wachsende Clip einer laufenden Aufnahme, nur Anzeige (ADR 0027, Nachtrag Live Clip).
    /// Geteilt mit dem Zeichner, damit ein langes Take nicht pro Bild kopiert wird.
    live: LiveFeed,
    /// Laufender Zug im Streifen des Lineals.
    loop_drag: Option<looping::LoopDragState>,
    /// Mitlaufen mit dem Abspielkopf, siehe [`Follow`].
    follow: Follow,
    /// Laufender Zug an einem Marker.
    marker_drag: Option<markers::MarkerDragState>,
    /// Ladezustand der Audio Quellen aus der app, für die Ladeanzeige der Clips.
    clip_loads: Arc<ClipLoads>,
    /// Eingefrorene Spuren, für die Tönung ihrer Clips.
    frozen: Arc<std::collections::HashSet<TrackId>>,
    /// Beginn der Ladeanimation, ihre Phase rechnet ab hier.
    load_epoch: Instant,
    /// Die Transienten werden gezeigt, rasten ein und gelten für Teilen und Quantisieren.
    transient_on: bool,
    /// Stufe der Empfindlichkeit der Erkennung.
    transient_step: u8,
    /// Einsätze der Clips auf der Zeitleiste, von der Song Seite gerechnet.
    transient_map: Arc<TransientMap>,
    /// Stärke des Quantisierens in Prozent.
    quantize_pct: u8,
    /// Höhe der Master Spur unter dem Kopf (leere Spur, bündig zur Zeile der Spurliste), 0 wenn
    /// sie aus ist.
    master_lane_h: f32,
    /// Gewählte Punkte einer Automation Lane (Lane und Ticks), Zustand der Ansicht.
    lane_sel: Option<(LaneId, Vec<Tick>)>,
    /// Laufender Zug in einer Automation Zeile.
    lane_drag: Option<autolane::LaneDrag>,
    /// Zug in einer Take Zeile (ADR 0038).
    take_drag: Option<takes::TakeGesture>,
    /// Wert unter dem Zeiger in einer Automation Zeile.
    lane_hover: Option<(LaneId, LaneTip)>,
    /// Lanes mit laufender Aufnahme samt der neuen Strecke (Vorschau, nicht im Projekt).
    lane_recording: Vec<AutoLane>,
    /// Die Tempo Spur ist an.
    tempo_on: bool,
    /// Laufender Zug an einem Tempo Punkt, die Karte des Projekts bleibt bis zum Loslassen.
    tempo_drag: Option<TempoDrag>,
    /// Die Akkord Spur ist an.
    chord_on: bool,
    /// Gewählte Bezugsspur (Sitzungszustand), `None` heißt die erste Audio Spur.
    chord_choice: Option<TrackId>,
    /// Name der Bezugsspur für die Beschriftung.
    chord_reference: Option<String>,
    /// Erkannte Blöcke, von der Song Seite gerechnet.
    chord_blocks: Arc<Vec<crate::chords::ChordBlock>>,
    /// Block unter dem Zeiger und dessen x für den Hinweis.
    chord_hover: Option<(usize, f32)>,
    /// Gewählte Akkorde der Akkord Spur.
    chord_sel: Vec<ChordId>,
    /// Laufender Zug an Akkorden, das Projekt bleibt bis zum Loslassen.
    chord_drag: Option<ChordDrag>,
    /// Die offene Akkord oder Tonart Wahl mit ihrem Ort.
    chord_picker: Option<(Point<Pixels>, Draft)>,
    peaks: Rc<RefCell<PeakCache>>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl TimelineView {
    /// Füttert den wachsenden Clip der laufenden Aufnahme mit neuen Spitzen. Der erste Stapel
    /// legt ihn an, `punch` ist der Bereich beim Start der Aufnahme. Das Projekt bleibt
    /// unberührt.
    pub fn apply_live_take(
        &mut self,
        batch: &crate::link::LiveTake,
        punch: Option<(Tick, Tick)>,
        cx: &mut Context<Self>,
    ) {
        self.live.apply(batch, punch);
        cx.notify();
    }

    /// Nimmt den wachsenden Clip weg (der echte Clip ist da oder die Aufnahme ist gescheitert).
    pub fn clear_live(&mut self, cx: &mut Context<Self>) {
        if self.live.clear() {
            cx.notify();
        }
    }

    /// Ob gerade der Clip einer Aufnahme gezeigt wird.
    pub fn has_live(&self) -> bool {
        self.live.is_active()
    }

    /// Übernimmt den Ladezustand der Audio Quellen und zeichnet neu, auch wenn er gleich ist:
    /// die Shell ruft das während des Ladens für die Animation regelmäßig auf.
    pub fn set_clip_loads(&mut self, loads: Arc<ClipLoads>, cx: &mut Context<Self>) {
        self.clip_loads = loads;
        cx.notify();
    }

    /// Setzt die eingefrorenen Spuren: ihre Clips werden getönt (ADR 0043).
    pub fn set_frozen(
        &mut self,
        frozen: Arc<std::collections::HashSet<TrackId>>,
        cx: &mut Context<Self>,
    ) {
        if self.frozen != frozen {
            self.frozen = frozen;
            cx.notify();
        }
    }

    /// Legt die Ansicht am Songanfang an: Standard Maßstab, Zeilenhöhe aus dem Entwurf, Snap 1/4,
    /// nichts gewählt, Abspielkopf auf Tick 0, Platzhalter Wellenformen.
    pub fn new(project: Arc<Project>, theme: Theme) -> Self {
        let mut clock = PlayheadClock::new(Instant::now());
        clock.set_song_len(song_length(&project));
        Self {
            project,
            viewport: Viewport::new(0.0, DEFAULT_PX_PER_TICK),
            theme,
            playhead: Tick::ZERO,
            clock,
            selection: Selection::default(),
            scroll_y: 0.0,
            rows: Arc::new(RowLayout::default()),
            extra_rows: 0,
            snap: Snap::DEFAULT,
            edit_mode: EditMode::Grid,
            arrange_drag: None,
            editing: None,
            menu: None,
            tool: Tool::Select,
            drag: DragState::default(),
            content_slip: None,
            spot_on_up: None,
            focus_pending: false,
            hover_edge: false,
            hover_clip: None,
            hover_handle: false,
            gain_drag: None,
            hover_fade: false,
            fade_drag: None,
            marquee: None,
            cut: None,
            eraser: None,
            drag_snap: Snap::Off,
            click_on_up: None,
            focus: None,
            clipboard: Clipboard::default(),
            loop_range: None,
            looping: false,
            punch: false,
            live: LiveFeed::default(),
            loop_drag: None,
            follow: Follow::new(),
            marker_drag: None,
            clip_loads: Arc::new(ClipLoads::default()),
            frozen: Arc::default(),
            load_epoch: Instant::now(),
            transient_on: false,
            transient_step: DEFAULT_STEP,
            transient_map: Arc::new(TransientMap::default()),
            quantize_pct: DEFAULT_STRENGTH,
            master_lane_h: 0.0,
            lane_sel: None,
            lane_drag: None,
            take_drag: None,
            lane_hover: None,
            lane_recording: Vec::new(),
            tempo_on: false,
            tempo_drag: None,
            chord_on: false,
            chord_choice: None,
            chord_reference: None,
            chord_blocks: Arc::new(Vec::new()),
            chord_hover: None,
            chord_sel: Vec::new(),
            chord_drag: None,
            chord_picker: None,
            peaks: Rc::new(RefCell::new(PeakCache::new(Box::new(PlaceholderPeaks)))),
            bounds: Rc::new(Cell::new(Bounds::default())),
        }
    }

    /// Der Ausschnitt. Die Breite führt die Ansicht bei Mausereignissen nach, vorher ist sie 0.
    pub fn viewport(&self) -> Viewport {
        self.viewport
    }

    /// Senkrechte Scroll Position in Pixel.
    pub fn scroll_y(&self) -> f32 {
        self.scroll_y
    }

    /// Der Hauptclip der Auswahl: der zuletzt gewählte. Piano Roll und Taste S gelten ihm.
    pub fn selected(&self) -> Option<ClipId> {
        self.selection.primary()
    }

    /// Befehl "Auf Takt ausrichten": meldet die gewählten Clips dem Besitzer.
    pub fn align_selection(&mut self, cx: &mut Context<Self>) {
        let clips = self.selection.ids().to_vec();
        cx.emit(TimelineEvent::AlignClips { clips });
    }

    /// Alle gewählten Clips.
    pub fn selected_ids(&self) -> &[ClipId] {
        self.selection.ids()
    }

    /// Position des Abspielkopfs, wie sie zuletzt gezeichnet wurde.
    pub fn playhead(&self) -> Tick {
        self.playhead
    }

    /// Position des Abspielkopfs zum Zeitpunkt `now`, auch zwischen zwei Engine Ereignissen.
    /// Die Zeitanzeige der Transportleiste liest sie, damit sie mit dem Kopf übereinstimmt.
    pub fn playhead_at(&self, now: Instant) -> Tick {
        self.clock.now_tick(now)
    }

    /// Aktuelles Snap Raster.
    pub fn snap(&self) -> Snap {
        self.snap
    }

    /// Höhe des Kopfbereichs (Lineal, Sektionen, bei eingeschalteter Akkord Spur diese) über den
    /// Zeilen: [`HEADER_H`] plus [`CHORD_LANE_H`] plus die Tempo Spur plus die Master Spur (eine
    /// Spurzeile).
    ///
    /// [`HEADER_H`]: crate::design::HEADER_H
    /// [`CHORD_LANE_H`]: crate::design::CHORD_LANE_H
    pub fn header_h(&self) -> f32 {
        header_height(self.chord_on, self.tempo_on, self.master_lane_h)
    }

    /// Tauscht das Projekt, etwa nach einem Edit. Cache Einträge entfernter Clips verfallen,
    /// die Scroll Position wird neu geklemmt, ein laufender Zug bricht ab. Meldet kein
    /// Ereignis.
    pub fn set_project(&mut self, project: Arc<Project>, cx: &mut Context<Self>) {
        self.drag.cancel();
        self.take_drag = None;
        self.tempo_drag = None;
        self.marker_drag = None;
        self.chord_drag = None;
        self.lane_drag = None;
        self.lane_hover = None;
        self.peaks.borrow_mut().retain_clips(|id| {
            project
                .tracks
                .iter()
                .any(|t| t.clips.iter().any(|c| c.id == id))
        });
        self.selection.retain_existing(&project);
        self.retain_chord_selection(&project);
        // Die Songlänge folgt den Clips, die Wiedergabe schleift am Ende des letzten.
        self.clock.set_song_len(song_length(&project));
        self.project = project;
        self.retain_lane_selection();
        self.scroll_y = self.clamped_scroll(self.scroll_y);
        cx.notify();
    }

    /// Setzt die Vorschau der laufenden Aufnahme von Automation: die Lanes mit der neuen Strecke
    /// darin. Sie gelten beim Zeichnen statt der Lanes des Projekts, das sich nicht ändert. Leer
    /// beendet die Vorschau. Meldet kein Ereignis und zeichnet nur bei einer Änderung neu.
    pub fn set_lane_recording(&mut self, lanes: Vec<AutoLane>, cx: &mut Context<Self>) {
        if self.lane_recording != lanes {
            self.lane_recording = lanes;
            cx.notify();
        }
    }

    /// Tauscht die Quelle der Wellenformen, etwa gegen die Spitzenwerte importierter Dateien.
    /// Der Cache wird geleert.
    pub fn set_peak_source(&mut self, source: Box<dyn PeakSource>, cx: &mut Context<Self>) {
        *self.peaks.borrow_mut() = PeakCache::new(source);
        cx.notify();
    }

    /// Wechselt das Theme und zeichnet neu.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Setzt den Abspielkopf, etwa nach [`TimelineEvent::Seek`]. Läuft die Wiedergabe, geht er
    /// von dort aus weiter, bis die Engine ein Ereignis schickt.
    pub fn set_playhead(&mut self, tick: Tick, cx: &mut Context<Self>) {
        self.clock.seek(tick, Instant::now());
        if self.playhead != tick {
            self.playhead = tick;
            cx.notify();
        }
    }

    /// Siehe [`PlayheadClock::set_held`].
    pub fn set_position_held(&mut self, held: bool, cx: &mut Context<Self>) {
        let now = Instant::now();
        // Der Takt der Shell ruft das jedes Mal, gezeichnet wird nur beim Wechsel.
        if self.clock.set_held(held, now) {
            self.playhead = self.clock.now_tick(now);
            cx.notify();
        }
    }

    /// Führt den Abspielkopf mit Engine Ereignissen nach (Position, Play, Stop, Tempo). Solange
    /// die Wiedergabe läuft, zeichnet sich die Ansicht danach in jedem Bild neu und rechnet den
    /// Kopf zwischen den Ereignissen weiter, im Stillstand ruht sie.
    pub fn apply_engine_events(&mut self, events: &[Event], cx: &mut Context<Self>) {
        // Pegel gibt es mit jedem Poll, sie ändern am Kopf nichts und sollen nicht neu zeichnen.
        if events.iter().all(|e| matches!(e, Event::Level { .. })) {
            return;
        }
        let now = Instant::now();
        for event in events {
            self.clock.apply_event(event, now);
        }
        self.playhead = self.clock.now_tick(now);
        cx.notify();
    }

    /// Setzt die Auswahl von außen auf einen Clip (oder keinen). Meldet nichts.
    pub fn set_selected(&mut self, clip: Option<ClipId>, cx: &mut Context<Self>) {
        self.selection.set_single(clip);
        cx.notify();
    }

    /// Setzt das Snap Raster, es bestimmt die feinen Rasterlinien und das Einrasten beim Seek.
    pub fn set_snap(&mut self, snap: Snap, cx: &mut Context<Self>) {
        self.snap = snap;
        cx.notify();
    }

    /// Der Edit Modus für Clips.
    pub fn edit_mode(&self) -> EditMode {
        self.edit_mode
    }

    /// Wechselt den Edit Modus (Kürzel 1 bis 4, Befehl) und meldet den Wechsel mit
    /// [`TimelineEvent::EditModeChanged`]. Ein laufender Zug bricht ab, weil er mit den Regeln
    /// des alten Modus begann.
    pub fn set_edit_mode(&mut self, mode: EditMode, cx: &mut Context<Self>) {
        if self.apply_edit_mode(mode) {
            cx.emit(TimelineEvent::EditModeChanged(mode));
            cx.notify();
        }
    }

    /// Übernimmt den Modus ohne Meldung. `true`, wenn er sich geändert hat.
    fn apply_edit_mode(&mut self, mode: EditMode) -> bool {
        if self.edit_mode == mode {
            return false;
        }
        self.edit_mode = mode;
        self.drag.cancel();
        self.click_on_up = None;
        true
    }

    /// Setzt die Zeilenhöhen, etwa weil die Spurliste Spuren eingeklappt hat. Zeilen hinter den
    /// bekannten Höhen sind `TRACK_ROW_H` hoch.
    pub fn set_rows(&mut self, rows: RowLayout, cx: &mut Context<Self>) {
        if *self.rows != rows {
            self.rows = Arc::new(rows);
            self.scroll_y = self.clamped_scroll(self.scroll_y);
            cx.notify();
        }
    }

    /// Setzt, wie viele leere Zeilen hinter der letzten Spur stehen, etwa weil die Spurliste
    /// dort Zeilen ohne Spur zeigt. Sie zählen beim Scrollen und bekommen eine Trennlinie.
    pub fn set_extra_rows(&mut self, extra_rows: usize, cx: &mut Context<Self>) {
        self.extra_rows = extra_rows;
        self.scroll_y = self.clamped_scroll(self.scroll_y);
        cx.notify();
    }

    /// Klemmt eine senkrechte Scroll Position auf den scrollbaren Bereich dieser Ansicht, wie
    /// [`TimelineView::set_scroll_y`] es tut. Für den Besitzer, der erst rechnen will.
    pub fn clamp_scroll(&self, scroll_y: f32) -> f32 {
        self.clamped_scroll(scroll_y)
    }

    /// Höhe des Spurbereichs im letzten Frame, für den Besitzer, der eine Zeile ins Bild
    /// scrollen will.
    pub fn rows_view_h(&self) -> f32 {
        self.view_h()
    }

    /// Setzt die senkrechte Scroll Position von außen (Abgleich mit der Spurliste), geklemmt.
    /// Meldet nichts, damit sich beide Seiten nicht gegenseitig anstoßen.
    pub fn set_scroll_y(&mut self, scroll_y: f32, cx: &mut Context<Self>) {
        self.scroll_y = self.clamped_scroll(scroll_y);
        cx.notify();
    }

    /// Zoom ein oder aus um den festen Faktor, Anker ist die Mitte.
    pub fn zoom(&mut self, dir: super::toolstrip::ZoomDir, cx: &mut Context<Self>) {
        self.sync_width();
        let before = self.viewport;
        zoom_step(&mut self.viewport, dir);
        if self.viewport != before {
            cx.emit(TimelineEvent::ViewportChanged(self.viewport));
            cx.notify();
        }
    }

    /// Ob Mitlaufen eingeschaltet ist.
    pub fn follow_enabled(&self) -> bool {
        self.follow.enabled()
    }

    /// Schaltet Mitlaufen ein oder aus und meldet den Wechsel mit
    /// [`TimelineEvent::FollowChanged`]. Ein Wechsel hebt eine Pause auf.
    pub fn set_follow(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.follow.enabled() != on {
            self.follow.set_enabled(on);
            cx.emit(TimelineEvent::FollowChanged(on));
            cx.notify();
        }
    }

    /// Schaltet Mitlaufen um.
    pub fn toggle_follow(&mut self, cx: &mut Context<Self>) {
        self.set_follow(!self.follow.enabled(), cx);
    }

    /// Lässt den Ausschnitt dem Abspielkopf folgen, ein Bild lang. Regeln in [`Follow`].
    fn follow_playhead(&mut self, cx: &mut Context<Self>) {
        self.sync_width();
        let playing = self.clock.is_running();
        if let Some(scroll) = self.follow.step(&self.viewport, self.playhead, playing) {
            self.viewport.set_scroll_ticks(scroll);
            cx.emit(TimelineEvent::ViewportChanged(self.viewport));
        }
    }

    /// Das Projekt, das die Zeitleiste zeigt.
    pub fn project(&self) -> &Arc<Project> {
        &self.project
    }

    /// Ob die Uhr des Abspielkopfs läuft.
    pub fn is_playing(&self) -> bool {
        self.clock.is_running()
    }

    /// Setzt den linken Rand des Ausschnitts (Übersichtsleiste). Das Mitlaufen pausiert.
    pub fn scroll_to_tick(&mut self, ticks: f64, cx: &mut Context<Self>) {
        self.sync_width();
        let before = self.viewport;
        let playing = self.clock.is_running();
        self.follow
            .manual_scroll(&self.viewport, self.playhead, playing);
        self.viewport.set_scroll_ticks(ticks);
        self.viewport_changed(before, cx);
    }

    /// Zoomt auf den Bereich `lo..hi` in Ticks (Übersichtsleiste). Das Mitlaufen pausiert.
    pub fn show_ticks(&mut self, lo: f64, hi: f64, cx: &mut Context<Self>) {
        self.sync_width();
        let before = self.viewport;
        let playing = self.clock.is_running();
        self.follow
            .manual_scroll(&self.viewport, self.playhead, playing);
        self.viewport
            .zoom_to_fit(Tick(lo.max(0.0) as u64)..Tick(hi.max(0.0).ceil() as u64));
        self.viewport_changed(before, cx);
    }

    /// Zoomt auf den ganzen Song, siehe [`fit_all`].
    pub fn zoom_fit_all(&mut self, cx: &mut Context<Self>) {
        self.sync_width();
        let before = self.viewport;
        fit_all(&mut self.viewport, &self.project);
        self.viewport_changed(before, cx);
    }

    /// Zoomt auf die gewählten Clips. Ohne Auswahl zeigt es den ganzen Song.
    pub fn zoom_fit_selection(&mut self, cx: &mut Context<Self>) {
        self.sync_width();
        let before = self.viewport;
        let ids = self.selection.ids().to_vec();
        if !fit_selection(&mut self.viewport, &self.project, &ids) {
            fit_all(&mut self.viewport, &self.project);
        }
        self.viewport_changed(before, cx);
    }

    fn viewport_changed(&mut self, before: Viewport, cx: &mut Context<Self>) {
        if self.viewport != before {
            cx.emit(TimelineEvent::ViewportChanged(self.viewport));
            cx.notify();
        }
    }

    /// Wendet ein Ereignis der Werkzeugleiste an: Snap und Zoom gehören der Zeitleiste. Das
    /// Werkzeug merkt sie sich, Clips bearbeitet nur [`Tool::Select`].
    pub fn handle_toolstrip(&mut self, event: &ToolstripEvent, cx: &mut Context<Self>) {
        match *event {
            ToolstripEvent::Snap(snap) => self.set_snap(snap, cx),
            ToolstripEvent::Zoom(dir) => self.zoom(dir, cx),
            ToolstripEvent::Follow(on) => self.set_follow(on, cx),
            ToolstripEvent::Fit(FitKind::All) => self.zoom_fit_all(cx),
            ToolstripEvent::Fit(FitKind::Selection) => self.zoom_fit_selection(cx),
            ToolstripEvent::EditMode(mode) => {
                if self.apply_edit_mode(mode) {
                    cx.notify();
                }
            }
            ToolstripEvent::Tool(tool) => {
                self.apply_tool(tool);
                cx.notify();
            }
        }
    }

    /// Das aktive Werkzeug.
    pub fn tool(&self) -> Tool {
        self.tool
    }

    /// Wechselt das Werkzeug (Kürzel) und meldet es mit [`TimelineEvent::ToolChanged`].
    pub fn set_tool(&mut self, tool: Tool, cx: &mut Context<Self>) {
        if self.tool != tool {
            self.apply_tool(tool);
            cx.emit(TimelineEvent::ToolChanged(tool));
            cx.notify();
        }
    }

    /// Übernimmt das Werkzeug und verwirft, was nur das alte brauchte.
    fn apply_tool(&mut self, tool: Tool) {
        self.tool = tool;
        self.drag.cancel();
        self.marquee = None;
        self.cut = None;
        self.eraser = None;
    }

    /// Anzahl der Zeilen: Spuren plus leere Zeilen dahinter.
    fn row_count(&self) -> usize {
        self.project.tracks.len() + self.extra_rows
    }

    /// Höhe des Spurbereichs im letzten Frame.
    fn view_h(&self) -> f32 {
        rows_view_h_in(self.bounds.get().size.height.as_f32(), self.header_h())
    }

    fn clamped_scroll(&self, scroll_y: f32) -> f32 {
        clamp_scroll_y(scroll_y, self.row_count(), &*self.rows, self.view_h())
    }

    /// Übernimmt die Breite des letzten Frames in den Viewport.
    fn sync_width(&mut self) {
        let width = f64::from(self.bounds.get().size.width.as_f32());
        self.viewport.set_width_px(width);
    }

    /// Position eines Fensterpunkts in der Zeitleiste.
    fn local(&self, position: gpui::Point<Pixels>) -> (f32, f32) {
        let origin = self.bounds.get().origin;
        (
            (position.x - origin.x).as_f32(),
            (position.y - origin.y).as_f32(),
        )
    }

    /// Ablage von Dateien: meldet Spur und Tick unter der Maus (`position` im Fenster).
    /// `keep_track` ist Alt beim Ablegen.
    fn on_drop_files(
        &mut self,
        paths: Vec<PathBuf>,
        position: gpui::Point<Pixels>,
        keep_track: bool,
        cx: &mut Context<Self>,
    ) {
        // Ein laufender Clip Zug und eine Ablage schließen sich praktisch aus (beide halten die
        // Maustaste), sicherheitshalber endet der Zug ohne Edit.
        if self.drag.cancel() {
            cx.notify();
        }
        self.sync_width();
        let (x, y) = self.local(position);
        // Auf die Master Spur kann nichts abgelegt werden.
        if self.is_master_lane(y) {
            return;
        }
        let target = drop_target_in(
            &self.project,
            &self.viewport,
            self.snap,
            &*self.rows,
            self.scroll_y,
            self.header_h(),
            x,
            y,
        );
        // Alt beim Ablegen: alte Regel, Clip auf die Spur unter der Maus.
        let target = target.with_keep_track(keep_track);
        cx.emit(FilesDropped { paths, target });
    }

    fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        self.sync_width();
        let delta = event.delta.pixel_delta(px(WHEEL_LINE_PX));
        let (x, _) = self.local(event.position);
        let action = wheel_action(Wheel {
            dx: delta.x.as_f32(),
            dy: delta.y.as_f32(),
            ctrl: event.modifiers.control,
            shift: event.modifiers.shift,
            x,
        });
        let (viewport, scroll_y) = (self.viewport, self.scroll_y);
        let view_h = self.view_h();
        let rows = self.row_count();
        self.scroll_y = apply_wheel(
            &mut self.viewport,
            self.scroll_y,
            action,
            rows,
            &*self.rows,
            view_h,
        );
        if self.viewport != viewport {
            // Waagrechtes Scrollen von Hand (nicht Zoom) pausiert das Mitlaufen.
            if action.zoom.is_none() && self.viewport.scroll_ticks() != viewport.scroll_ticks() {
                self.follow
                    .manual_scroll(&self.viewport, self.playhead, self.clock.is_running());
            }
            cx.emit(TimelineEvent::ViewportChanged(self.viewport));
        }
        if self.scroll_y != scroll_y {
            cx.emit(TimelineEvent::ScrollYChanged(self.scroll_y));
        }
        cx.notify();
    }

    /// Zeigerstand für den Zug aus einer Fensterposition.
    fn pointer(&self, position: gpui::Point<Pixels>, copy: bool) -> Pointer {
        let (x, y) = self.local(position);
        let header_h = self.header_h();
        let track = (y >= header_h)
            .then(|| {
                row_at(
                    y - header_h,
                    self.project.tracks.len(),
                    &*self.rows,
                    self.scroll_y,
                )
            })
            .flatten()
            .and_then(|index| self.project.tracks.get(index))
            .map(|t| t.id);
        Pointer {
            tick: self.viewport.x_to_tick_f64(f64::from(x)),
            track,
            px: (x, y),
            copy,
        }
    }

    /// Spiegelt einen Edit in der eigenen Kopie des Projekts und meldet ihn.
    fn emit_edit(&mut self, edit: ReplaceClipEdit, cx: &mut Context<Self>) {
        edit.apply_project(Arc::make_mut(&mut self.project));
        cx.emit(TimelineEvent::Edit(Box::new(edit)));
    }

    /// Wählt `clip` auf `track` und meldet es.
    fn select_and_emit(&mut self, track: TrackId, clip: ClipId, cx: &mut Context<Self>) {
        self.selection.set_single(Some(clip));
        cx.emit(TimelineEvent::Select(Some((track, clip))));
    }

    /// Meldet den Hauptclip der Auswahl (oder `None`), nachdem sie sich geändert hat.
    fn emit_primary(&mut self, cx: &mut Context<Self>) {
        let primary = self
            .selection
            .primary()
            .and_then(|id| placement_of(&self.project, id).map(|p| (p.track, id)));
        cx.emit(TimelineEvent::Select(primary));
    }

    /// Spiegelt einen Gruppen Edit in der eigenen Kopie des Projekts und meldet ihn.
    fn emit_group_edit(&mut self, edit: GroupClipEdit, cx: &mut Context<Self>) {
        let project = Arc::make_mut(&mut self.project);
        edit.reserve_ids(project);
        edit.apply_project(project);
        cx.emit(TimelineEvent::GroupEdit(Box::new(edit)));
    }

    /// Ob gerade ein Zug mit der Maus läuft, der Song oder Schleife ändern kann: Clip, Inhalt,
    /// Gain, Sektion, Marker oder Schleifenbereich. Solange meldet die Shell keinen neuen Stand
    /// an die app (ADR 0019, Schritt 3).
    pub fn is_dragging(&self) -> bool {
        self.drag.is_dragging()
            || self.content_slip.is_some()
            || self.gain_drag.is_some()
            || self.fade_drag.is_some()
            || self.eraser.is_some()
            || self.arrange_drag.is_some()
            || self.marker_drag.is_some()
            || self.loop_drag.is_some()
            || self.tempo_drag.is_some()
            || self.chord_drag.is_some()
            || self.lane_drag.is_some()
            || self.take_drag.is_some()
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.take_drag.is_some() {
            self.sync_width();
            self.on_take_move(event, cx);
            return;
        }
        if self.lane_drag.is_some() {
            self.sync_width();
            self.on_lane_move(event, cx);
            return;
        }
        if self.tempo_drag.is_some() {
            self.sync_width();
            self.on_tempo_move(event, cx);
            return;
        }
        if self.chord_drag.is_some() {
            self.sync_width();
            self.on_chord_move(event, cx);
            return;
        }
        if self.marker_drag.is_some() {
            self.sync_width();
            self.on_marker_move(event, cx);
            return;
        }
        if self.loop_drag.is_some() {
            self.sync_width();
            self.on_loop_move(event, cx);
            return;
        }
        // Ein Zug an einer Sektion hat Vorrang vor dem Zug eines Clips, beide laufen nie zugleich.
        if self.arrange_drag.is_some() {
            self.on_arrange_move(event, cx);
            return;
        }
        self.sync_width();
        if self.gain_drag.is_some() {
            self.gain_move(event, cx);
            return;
        }
        if self.fade_drag.is_some() {
            self.fade_move(event, cx);
            return;
        }
        if self.marquee.is_some() {
            self.on_marquee_move(event, cx);
            return;
        }
        if self.eraser.is_some() {
            self.on_eraser_move(event, cx);
            return;
        }
        if self.content_slip.is_some() {
            if event.pressed_button == Some(MouseButton::Left) {
                let pointer = self.pointer(event.position, false);
                if let Some(slip) = self.content_slip.as_mut() {
                    slip.update(pointer);
                }
            } else {
                // Die Taste wurde ausserhalb losgelassen, ohne dass wir es erfuhren.
                self.content_slip = None;
            }
            cx.notify();
            return;
        }
        if self.drag.is_dragging() {
            if event.pressed_button == Some(MouseButton::Left) {
                let pointer = self.pointer(event.position, event.modifiers.control);
                // Alt wird bei jeder Bewegung neu gelesen: mit Alt ist der Zug frei, im Modus
                // Slip immer.
                let snap = self.edit_mode.clip_snap(self.snap, event.modifiers.alt);
                self.drag_snap = snap;
                let magnets = if self.transient_on && !event.modifiers.alt {
                    self.transient_map
                        .magnets(magnet_radius(self.viewport.px_per_tick()))
                } else {
                    Magnets::NONE
                };
                self.drag
                    .update_snapped(&self.project, snap, magnets, pointer);
            } else {
                // Die Taste wurde ausserhalb losgelassen, ohne dass wir es erfuhren.
                self.drag.cancel();
            }
            cx.notify();
            return;
        }
        let (x, y) = self.local(event.position);
        self.update_cut(x, y, self.edit_mode.free(event.modifiers.alt), cx);
        let edge = self.tool == Tool::Select
            && clip_zone_in(
                &self.project,
                &self.viewport,
                self.header_h(),
                &*self.rows,
                self.scroll_y,
                x,
                y,
            )
            .is_some_and(|(_, _, zone)| zone != GrabZone::Body)
            || self.loop_edge_at(x, y)
            || self.take_edge_at(x, y);
        let gain_hover = self.update_gain_hover(x, y);
        let fade_hover = self.update_fade_hover(x, y);
        let chord_hover = self.update_chord_hover(x, y);
        let lane_hover = self.update_lane_hover(x, y);
        if edge != self.hover_edge || gain_hover || fade_hover || chord_hover || lane_hover {
            self.hover_edge = edge;
            cx.notify();
        }
    }

    /// Beendet den Zug und meldet den Edit, falls sich etwas geändert hat. Strg beim Loslassen
    /// macht aus dem Verschieben eine Kopie.
    fn on_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.take_drag.is_some() {
            self.finish_take_drag(event, cx);
            return;
        }
        if self.lane_drag.is_some() {
            self.finish_lane_drag(event.modifiers.shift, cx);
            return;
        }
        if self.tempo_drag.is_some() {
            self.finish_tempo_drag(cx);
            return;
        }
        if self.chord_drag.is_some() {
            self.finish_chord_drag(cx);
            return;
        }
        if self.marker_drag.is_some() {
            self.finish_marker_drag(cx);
            return;
        }
        if self.loop_drag.take().is_some() {
            cx.notify();
            return;
        }
        if self.arrange_drag.is_some() {
            self.finish_arrange_drag(event.position, cx);
            return;
        }
        if self.gain_drag.is_some() {
            self.finish_gain_drag(cx);
            return;
        }
        if self.fade_drag.is_some() {
            self.finish_fade_drag(cx);
            return;
        }
        if self.marquee.is_some() {
            self.finish_marquee(cx);
            return;
        }
        if self.eraser.is_some() {
            self.finish_eraser(cx);
            return;
        }
        if let Some(slip) = self.content_slip.take() {
            if let Some(edit) = slip.finish() {
                self.emit_edit(edit, cx);
            }
            cx.notify();
            return;
        }
        self.finish_drag(event.modifiers.control, cx);
    }

    /// Löscht die gewählten Clips in einem Schritt.
    fn delete_selected(&mut self, cx: &mut Context<Self>) {
        if self.drag.is_dragging() {
            return;
        }
        // Gewählte Akkorde gehen vor, sie sind nur nach einem Klick in ihre Spur gewählt.
        if self.delete_selected_chords(cx) {
            return;
        }
        // Gewählte Punkte einer Automation Lane gehen vor.
        if self.delete_lane_points(cx) {
            return;
        }
        self.delete_selected_clips(cx);
    }

    /// Löscht die gewählten Clips, ohne Rücksicht auf gewählte Punkte.
    fn delete_selected_clips(&mut self, cx: &mut Context<Self>) {
        match self.selection.ids() {
            [] => {}
            [one] => self.delete_clip(*one, cx),
            many => {
                let edit = if self.edit_mode.ripples() {
                    shuffle_delete_edit(&self.project, many)
                } else {
                    group_delete_edit(&self.project, many)
                };
                let Some(edit) = edit else {
                    return;
                };
                self.emit_group_edit(edit, cx);
                self.selection.clear();
                cx.emit(TimelineEvent::Select(None));
                cx.notify();
            }
        }
    }

    /// Löscht `clip`. War er gewählt, fällt er aus der Auswahl.
    fn delete_clip(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        if self.drag.is_dragging() {
            return;
        }
        if self.edit_mode.ripples() {
            let Some(edit) = shuffle_delete_edit(&self.project, &[clip]) else {
                return;
            };
            self.emit_group_edit(edit, cx);
        } else {
            let Some(edit) = delete_edit(&self.project, clip) else {
                return;
            };
            self.emit_edit(edit, cx);
        }
        if self.selection.contains(clip) {
            self.selection.click(clip, true);
            self.emit_primary(cx);
        }
        cx.notify();
    }

    /// Legt per Doppelklick einen leeren MIDI Clip bei `tick` auf `track` an und wählt ihn, damit
    /// die Piano Roll ihn zeigt. Ohne Platz oder auf einer anderen Spur als MIDI passiert nichts.
    fn create_clip_at(&mut self, track: TrackId, tick: Tick, cx: &mut Context<Self>) {
        // Die Kennung erst vergeben, wenn es Platz gibt.
        if free_span(&self.project, track, tick).is_none() {
            return;
        }
        let new_id = Arc::make_mut(&mut self.project).next_clip_id();
        let Some(edit) = create_clip_edit(&self.project, track, tick, new_id) else {
            return;
        };
        self.emit_edit(edit, cx);
        self.select_and_emit(track, new_id, cx);
    }

    /// Dupliziert die Auswahl: ein Clip direkt hinter dem Original, mehrere als Block hinter
    /// dem Ende der Auswahl. Danach sind die Kopien gewählt.
    fn duplicate_selected(&mut self, cx: &mut Context<Self>) {
        match self.selection.ids() {
            [] => {}
            [one] => self.duplicate_clip(*one, cx),
            _ => self.duplicate_group(cx),
        }
    }

    /// Dupliziert `clip` direkt hinter dem Original und wählt die Kopie.
    fn duplicate_clip(&mut self, id: ClipId, cx: &mut Context<Self>) {
        if self.drag.is_dragging() {
            return;
        }
        // Die Kennung erst vergeben, wenn es den Clip gibt.
        if delete_edit(&self.project, id).is_none() {
            return;
        }
        let new_id = Arc::make_mut(&mut self.project).next_clip_id();
        let target = if self.edit_mode.ripples() {
            let Some(edit) = shuffle_duplicate_edit(&self.project, id, new_id) else {
                return;
            };
            let target = placement_of(&self.project, id).map(|p| p.track);
            self.emit_group_edit(edit, cx);
            target
        } else {
            let Some(edit) = duplicate_edit(&self.project, id, new_id) else {
                return;
            };
            let target = edit.after.as_ref().map(|a| a.track);
            self.emit_edit(edit, cx);
            target
        };
        if let Some(track) = target {
            self.select_and_emit(track, new_id, cx);
        }
        cx.notify();
    }

    /// Teilt den gewählten Clip am Abspielkopf, wenn der im Inneren des Clips liegt.
    fn split_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selection.primary() {
            self.split_clip(id, self.playhead, cx);
        }
    }

    /// Teilt `clip` bei `at` in einem Schritt. Die Auswahl bleibt auf dem linken Teil.
    fn split_clip(&mut self, clip: ClipId, at: Tick, cx: &mut Context<Self>) {
        // Die Kennung erst vergeben, wenn geteilt werden kann.
        if self.drag.is_dragging() || !can_split(&self.project, clip, at) {
            return;
        }
        let new_id = Arc::make_mut(&mut self.project).next_clip_id();
        let Some(edit) = split_edit(&self.project, clip, at, new_id) else {
            return;
        };
        self.emit_edit(edit, cx);
        cx.notify();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(focus) = &self.focus {
            window.focus(focus, cx);
        }
        self.sync_width();
        self.menu = None;
        self.spot_on_up = None;
        // Ein Klick außerhalb der Eingabe übernimmt sie.
        self.commit_editing(cx);
        self.commit_chord_picker(cx);
        let (x, y) = self.local(event.position);
        if !self.is_chord_lane(y) {
            self.chord_sel.clear();
        }
        // Ein Klick außerhalb der Automation Zeilen hebt die Wahl der Punkte auf.
        if self.lane_row_at(y).is_none() {
            self.lane_sel = None;
        }
        // Die Master Spur ist leer: ein Klick darin tut nichts.
        if self.is_master_lane(y) {
            cx.notify();
            return;
        }
        // Der obere Streifen des Lineals gehört dem Schleifenbereich, der Rest setzt den Kopf.
        if self.is_loop_strip(y) && x.is_finite() {
            self.on_loop_down(x, event.click_count, cx);
            cx.notify();
            return;
        }
        // Die Akkord Spur gehört ihren Akkorden und Tonarten.
        if self.is_chord_lane(y) && x.is_finite() {
            self.on_chord_down(event, x, y, cx);
            cx.notify();
            return;
        }
        // Die Tempo Spur gehört den Punkten und Taktart Markern.
        if self.is_tempo_lane(y) && x.is_finite() {
            self.on_tempo_down(event, x, y, window, cx);
            cx.notify();
            return;
        }
        // Die Markerspur gehört den Fähnchen, daneben setzt ein Klick den Kopf.
        if self.is_marker_lane(y)
            && let Some(id) = self.marker_at(x, y)
        {
            self.on_marker_down(id, x, event.click_count, window, cx);
            cx.notify();
            return;
        }
        // Eine Take Zeile ändert das Comp. Radierer und Schere gelten nur Clips.
        if !matches!(self.tool, Tool::Eraser | Tool::Scissors)
            && let Some(row) = self.take_row_at(y)
        {
            self.on_take_down(row, x, y);
            cx.notify();
            return;
        }
        // Eine Automation Zeile gehört ihren Punkten, Klicks dort erreichen keinen Clip.
        if let Some(row) = self.lane_row_at(y) {
            self.on_lane_down(event, row, x, y);
            cx.notify();
            return;
        }
        match hit_test_in(
            &self.project,
            &self.viewport,
            self.header_h(),
            &*self.rows,
            self.scroll_y,
            x,
            y,
        ) {
            Hit::Ruler => {
                let tick = self.ruler_tick(x, event.modifiers.alt);
                cx.emit(TimelineEvent::Seek(tick));
            }
            Hit::Clip { .. } | Hit::Row(_) | Hit::Empty if self.tool == Tool::Eraser => {
                self.eraser_down(x, y);
            }
            Hit::Clip { .. } if self.tool == Tool::Scissors => {
                self.scissors_down(x, y, self.edit_mode.free(event.modifiers.alt), cx);
            }
            Hit::Clip { clip, .. } if self.tool == Tool::Marquee => {
                self.begin_marquee((x, y), event.modifiers, Some(clip));
            }
            Hit::Clip { track, clip }
                if self.tool == Tool::Select && self.fade_hit(clip, x, y).is_some() =>
            {
                if let Some(edge) = self.fade_hit(clip, x, y) {
                    self.fade_down(track, clip, edge, event.click_count, cx);
                }
            }
            Hit::Clip { track, clip }
                if self.tool == Tool::Select && self.on_gain_handle(clip, x, y) =>
            {
                self.gain_down(track, clip, event.click_count, y, cx);
            }
            Hit::Clip { track, clip }
                if self.tool == Tool::Select
                    && is_content_slip(
                        event.modifiers.control,
                        event.modifiers.alt,
                        event.modifiers.shift,
                    )
                    && self.begin_content_slip(track, clip, event.position, cx) => {}
            Hit::Clip { track, clip } => {
                let extend = event.modifiers.shift || event.modifiers.control;
                self.select_down(clip, extend, cx);
                if event.click_count >= 2 && is_midi_clip(&self.project, track, clip) {
                    cx.emit(TimelineEvent::OpenClip { track, clip });
                }
                // Ein Clip, den Umschalt oder Strg gerade abgewählt hätte, wird erst beim
                // Loslassen abgewählt: Strg und Ziehen soll die Auswahl kopieren.
                if self.tool == Tool::Select {
                    let zone = clip_zone_in(
                        &self.project,
                        &self.viewport,
                        self.header_h(),
                        &*self.rows,
                        self.scroll_y,
                        x,
                        y,
                    )
                    .map_or(GrabZone::Body, |(_, _, zone)| zone);
                    // Im Modus Spot fragt ein Klick ohne Zug nach der Position.
                    self.spot_on_up = (self.edit_mode.spots_on_click()
                        && zone == GrabZone::Body
                        && event.click_count == 1)
                        .then_some(clip);
                    let pointer = self.pointer(event.position, event.modifiers.control);
                    self.drag.begin(&self.project, track, clip, zone, pointer);
                }
                cx.notify();
            }
            Hit::Row(track) if event.click_count >= 2 => {
                let tick = self.viewport.x_to_tick(f64::from(x));
                self.create_clip_at(track, tick, cx);
            }
            Hit::Row(_) | Hit::Empty => {
                let extend = event.modifiers.shift || event.modifiers.control;
                if self.tool == Tool::Select && !extend && !self.selection.is_empty() {
                    self.selection.clear();
                    cx.emit(TimelineEvent::Select(None));
                }
                // Mit der Schere tut ein Klick ins Leere nichts.
                if self.tool != Tool::Scissors {
                    self.begin_marquee((x, y), event.modifiers, None);
                }
            }
            Hit::Header => self.on_header_down(x, y, event.click_count, window, cx),
        }
        cx.notify();
    }

    /// Beginnt mit Strg+Alt einen Zug am Inhalt von `clip`, wenn der Zeiger im Inneren eines
    /// Audio Clips steht. Wählt den Clip allein. `false`, wenn kein Zug beginnt (Rand, MIDI),
    /// dann gilt der normale Zug.
    fn begin_content_slip(
        &mut self,
        track: TrackId,
        clip: ClipId,
        position: Point<Pixels>,
        cx: &mut Context<Self>,
    ) -> bool {
        let (x, y) = self.local(position);
        let body = clip_zone_in(
            &self.project,
            &self.viewport,
            self.header_h(),
            &*self.rows,
            self.scroll_y,
            x,
            y,
        )
        .is_some_and(|(_, _, zone)| zone == GrabZone::Body);
        let pointer = self.pointer(position, false);
        let Some(slip) = body
            .then(|| ContentSlip::begin(&self.project, track, clip, pointer))
            .flatten()
        else {
            return false;
        };
        self.drag.cancel();
        self.select_down(clip, false, cx);
        // Der Zug endet nicht über `finish_drag`, ein vorgemerkter Klick bliebe sonst liegen.
        self.click_on_up = None;
        self.content_slip = Some(slip);
        true
    }

    /// Linksklick in der Sektionsleiste.
    fn on_header_down(
        &mut self,
        x: f32,
        y: f32,
        clicks: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hit = self.header_hit(x, y);
        let tick = self.viewport.x_to_tick(f64::from(x));
        let double = clicks >= 2;
        match hit {
            HeaderHit::Section {
                id,
                zone: SectionZone::Triangle,
            } => {
                // Das Dreieck ist Schmuck, ein Klick springt zum Sektionsanfang.
                if let Some(section) = self.project.sections.iter().find(|s| s.id == id) {
                    cx.emit(TimelineEvent::Seek(section.start));
                }
            }
            HeaderHit::Section { id, .. } if double => {
                self.begin_edit(EditSubject::Arrange(EditTarget::Section(id)), window, cx);
            }
            HeaderHit::Section { id, zone } => {
                let kind = match zone {
                    SectionZone::Left => SectionDrag::ResizeLeft,
                    SectionZone::Right => SectionDrag::ResizeRight,
                    SectionZone::Triangle | SectionZone::Body => SectionDrag::Move,
                };
                let start = self
                    .project
                    .sections
                    .iter()
                    .find(|s| s.id == id)
                    .map_or(Tick::ZERO, |s| s.start);
                self.arrange_drag = Some(Drag {
                    target: DragTarget::Section(id, kind),
                    grab: tick.saturating_sub(start),
                    snap: Snap::Bar,
                    preview: None,
                });
            }
            HeaderHit::SectionEmpty => {
                if double && let Some((start, length)) = plan_section(&self.project, tick) {
                    let name = next_section_name(&self.project.sections).to_string();
                    cx.emit(TimelineEvent::Arrange(ArrangeRequest::AddSection {
                        start,
                        length,
                        name,
                    }));
                }
            }
            HeaderHit::None => {}
        }
    }

    fn header_hit(&self, x: f32, y: f32) -> HeaderHit {
        header_hit(&self.project, &self.viewport, x, y)
    }

    /// Rechtsklick: Kontextmenü für den Clip oder die Sektion unter dem Zeiger. Ein Clip wird
    /// dabei gewählt, und die Zeitleiste nimmt den Fokus, damit Escape das Menü schließt.
    fn on_right_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sync_width();
        self.commit_editing(cx);
        self.arrange_drag = None;
        if let Some(focus) = &self.focus {
            window.focus(focus, cx);
        }
        let (x, y) = self.local(event.position);
        if self.is_master_lane(y) {
            return;
        }
        self.commit_chord_picker(cx);
        if !self.is_chord_lane(y) {
            self.chord_sel.clear();
        }
        if self.is_chord_lane(y) {
            self.on_chord_right(event, x, y);
            cx.notify();
            return;
        }
        if self.is_tempo_lane(y) {
            self.on_tempo_right(event, x, y);
            cx.notify();
            return;
        }
        if let Some(id) = self.marker_at(x, y) {
            self.menu = Some(Menu {
                at: event.position,
                target: MenuTarget::Marker(id),
            });
            cx.notify();
            return;
        }
        if let Some(row) = self.lane_row_at(y) {
            self.on_lane_right(event, row, x, y);
            cx.notify();
            return;
        }
        let hit = hit_test_in(
            &self.project,
            &self.viewport,
            self.header_h(),
            &*self.rows,
            self.scroll_y,
            x,
            y,
        );
        let target = match hit {
            Hit::Clip { track, clip } if !self.drag.is_dragging() => {
                if !self.selection.contains(clip) {
                    self.select_and_emit(track, clip, cx);
                } else if self.selection.primary() != Some(clip) {
                    // Ein Clip der Auswahl: die Auswahl bleibt, er wird der Hauptclip.
                    self.selection.click(clip, false);
                    self.emit_primary(cx);
                }
                let tick = self.viewport.x_to_tick(f64::from(x));
                Some(MenuTarget::Clip {
                    track,
                    clip,
                    playhead: self.playhead,
                    split: split_tick(
                        &self.project,
                        self.snap,
                        self.edit_mode.free(event.modifiers.alt),
                        tick,
                    ),
                })
            }
            Hit::Header => match self.header_hit(x, y) {
                HeaderHit::Section { id, .. } => Some(MenuTarget::Section(id)),
                _ => None,
            },
            _ => None,
        };
        self.menu = target.map(|target| Menu {
            at: event.position,
            target,
        });
        cx.notify();
    }

    /// Öffnet die Eingabe für `target` mit dem bisherigen Namen.
    fn begin_edit(&mut self, target: EditSubject, window: &mut Window, cx: &mut Context<Self>) {
        self.arrange_drag = None;
        self.menu = None;
        let text = match target {
            EditSubject::Arrange(target) => initial_text(&self.project, target),
            EditSubject::Clip(id) => placement_of(&self.project, id)
                .map(|p| p.clip.name)
                .unwrap_or_default(),
            EditSubject::Marker(id) => self
                .project
                .markers
                .get(id)
                .map(|m| m.name.clone())
                .unwrap_or_default(),
            EditSubject::Spot(id) => placement_of(&self.project, id)
                .map(|p| spot_text(p.clip.start, &self.project.tempo_map))
                .unwrap_or_default(),
            EditSubject::Tempo(tick) => self.tempo_input_text(tick),
        };
        self.editing = Some(Editing {
            target,
            field: TextField::new(text),
            error: false,
        });
        let focus = self.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Ob der Fokus in der Zeitleiste liegt.
    pub fn has_focus(&self, window: &Window, cx: &gpui::App) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| focus.contains_focused(window, cx))
    }

    fn focus_handle(&mut self, cx: &mut Context<Self>) -> FocusHandle {
        self.focus.get_or_insert_with(|| cx.focus_handle()).clone()
    }

    /// Übernimmt die Eingabe und meldet das Ergebnis, falls es eines gibt.
    fn commit_editing(&mut self, cx: &mut Context<Self>) {
        if let Some(editing) = self.editing.take() {
            match editing.target {
                EditSubject::Arrange(target) => {
                    if let Some(request) = commit_name(&self.project, target, editing.field.text())
                    {
                        cx.emit(TimelineEvent::Arrange(request));
                    }
                }
                EditSubject::Marker(id) => {
                    self.commit_marker_name(id, editing.field.text(), cx);
                }
                EditSubject::Clip(id) => {
                    if let Some(edit) = rename_edit(&self.project, id, editing.field.text()) {
                        self.emit_edit(edit, cx);
                    }
                }
                EditSubject::Spot(id) => {
                    if let Some(start) =
                        parse_position(editing.field.text(), &self.project.tempo_map)
                    {
                        self.apply_spot(id, start, cx);
                    }
                }
                EditSubject::Tempo(tick) => {
                    self.commit_tempo_text(tick, editing.field.text(), cx);
                }
            }
            cx.notify();
        }
    }

    /// Übernimmt eine offene Eingabe (Namen, Position), etwa weil die Seite verschwindet. Ohne
    /// Eingabe passiert nichts.
    pub fn finish_editing(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
    }

    fn cancel_editing(&mut self, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            cx.notify();
        }
    }

    /// Öffnet die Positionseingabe (Edit Modus Spot) für `clip`. Das nächste Zeichnen holt den
    /// Fokus, damit das auch aus der Befehlspalette und dem Menü heraus klappt.
    pub(super) fn begin_spot(&mut self, clip: ClipId, cx: &mut Context<Self>) {
        let Some(place) = placement_of(&self.project, clip) else {
            return;
        };
        self.arrange_drag = None;
        self.menu = None;
        self.editing = Some(Editing {
            target: EditSubject::Spot(clip),
            field: TextField::new(spot_text(place.clip.start, &self.project.tempo_map)),
            error: false,
        });
        self.focus_pending = true;
        cx.notify();
    }

    /// Öffnet die Positionseingabe für den gewählten Clip (Taste P, Befehl "Clip an Position
    /// setzen"). Ohne Auswahl oder während eines Zugs passiert nichts.
    pub fn spot_selected(&mut self, cx: &mut Context<Self>) {
        if self.drag.is_dragging() || self.content_slip.is_some() {
            return;
        }
        if let Some(clip) = self.selection.primary() {
            self.begin_spot(clip, cx);
        }
    }

    /// Setzt `clip` auf den Beginn `start`, im Modus Shuffle mit nachrückenden Clips.
    fn apply_spot(&mut self, clip: ClipId, start: Tick, cx: &mut Context<Self>) {
        if self.edit_mode.ripples() {
            let Some(primary) = spot_preview(&self.project, clip, start) else {
                return;
            };
            let previews = shuffle_move_previews(&self.project, primary);
            if let Some(edit) = shuffle_edit(&self.project, &previews, false, || clip) {
                self.emit_group_edit(edit, cx);
            }
        } else if let Some(edit) = spot_edit(&self.project, clip, start) {
            self.emit_edit(edit, cx);
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.chord_picker.is_some() && event.keystroke.key == "enter" {
            self.commit_chord_picker(cx);
            cx.stop_propagation();
            return;
        }
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        let k = &event.keystroke;
        let m = &k.modifiers;
        match k.key.as_str() {
            "escape" => self.cancel_editing(cx),
            // Eine ungültige Position schließt das Feld nicht, es zeigt den Fehler.
            "enter"
                if matches!(editing.target, EditSubject::Spot(_))
                    && parse_position(editing.field.text(), &self.project.tempo_map).is_none() =>
            {
                editing.error = true;
            }
            "enter" => self.commit_editing(cx),
            "backspace" => {
                editing.field.backspace();
                editing.error = false;
            }
            _ => {
                if !(m.control || m.alt || m.platform)
                    && let Some(text) = &k.key_char
                {
                    editing.field.push_text(text);
                    editing.error = false;
                }
            }
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Mausbewegung: während des Ziehens die Vorschau nachführen. Ist die Taste schon
    /// losgelassen (Loslassen außerhalb verpasst), endet das Ziehen hier.
    fn on_arrange_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.arrange_drag.is_none() {
            return;
        }
        if event.pressed_button != Some(MouseButton::Left) {
            self.finish_arrange_drag(event.position, cx);
            return;
        }
        self.sync_width();
        let pointer = self.pointer_tick(event.position);
        let Some(drag) = self.arrange_drag.as_mut() else {
            return;
        };
        // Alt wird bei jeder Bewegung neu gelesen: mit Alt ist der Zug frei.
        drag.snap = drag_snap(Snap::Bar, event.modifiers.alt);
        drag.preview = match drag.target {
            DragTarget::Section(id, kind) => {
                drag_section(&self.project, id, kind, pointer, drag.grab, drag.snap)
                    .map(|to| ArrangePreview::section(&self.project, id, to))
            }
        };
        cx.notify();
    }

    fn pointer_tick(&self, position: gpui::Point<Pixels>) -> Tick {
        let (x, _) = self.local(position);
        self.viewport.x_to_tick(f64::from(x))
    }

    /// Beendet ein Ziehen und meldet die Änderung, wenn es eine gibt.
    fn finish_arrange_drag(&mut self, position: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        let Some(drag) = self.arrange_drag.take() else {
            return;
        };
        self.sync_width();
        let pointer = self.pointer_tick(position);
        let request = match drag.target {
            DragTarget::Section(id, kind) => {
                finish_section_drag(&self.project, id, kind, pointer, drag.grab, drag.snap)
            }
        };
        if let Some(request) = request {
            cx.emit(TimelineEvent::Arrange(request));
        }
        cx.notify();
    }

    /// Wählt einen Eintrag des Sektionsmenüs.
    fn on_menu(&mut self, rename: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else {
            return;
        };
        let MenuTarget::Section(id) = menu.target else {
            return;
        };
        if rename {
            self.begin_edit(EditSubject::Arrange(EditTarget::Section(id)), window, cx);
            return;
        }
        if let Some(request) = delete_section_request(&self.project, id) {
            cx.emit(TimelineEvent::Arrange(request));
        }
        cx.notify();
    }

    /// Wählt einen Eintrag des Clip Menüs.
    fn on_clip_menu(&mut self, item: ClipMenuItem, window: &mut Window, cx: &mut Context<Self>) {
        let Some(Menu {
            target:
                MenuTarget::Clip {
                    track,
                    clip,
                    playhead,
                    split,
                },
            ..
        }) = self.menu.take()
        else {
            return;
        };
        // Bei mehreren gewählten Clips gelten Löschen und Duplizieren für die ganze Auswahl,
        // der Rest bleibt beim angeklickten Clip.
        let multi = self.selection.len() > 1 && self.selection.contains(clip);
        match item {
            ClipMenuItem::Rename => self.begin_edit(EditSubject::Clip(clip), window, cx),
            ClipMenuItem::Duplicate if multi => self.duplicate_selected(cx),
            ClipMenuItem::Duplicate => self.duplicate_clip(clip, cx),
            ClipMenuItem::SplitAtPlayhead => self.split_clip(clip, playhead, cx),
            ClipMenuItem::SplitAtMouse => self.split_clip(clip, split, cx),
            ClipMenuItem::OpenPianoRoll => {
                self.select_and_emit(track, clip, cx);
                cx.emit(TimelineEvent::OpenClip { track, clip });
            }
            ClipMenuItem::Delete if multi => self.delete_selected(cx),
            ClipMenuItem::DetectTempo => {
                self.select_and_emit(track, clip, cx);
                cx.emit(TimelineEvent::DetectTempo { clip });
            }
            ClipMenuItem::StretchToTempo => {
                self.select_and_emit(track, clip, cx);
                cx.emit(TimelineEvent::StretchClip { clip });
            }
            ClipMenuItem::AlignToBeat => {
                let clips = self.targets_of(clip);
                cx.emit(TimelineEvent::AlignClips { clips });
            }
            ClipMenuItem::ResetGain => self.reset_gain_of(clip, cx),
            ClipMenuItem::Crossfade => self.crossfade_clip(clip, cx),
            ClipMenuItem::ToggleTransients => self.toggle_transients(cx),
            ClipMenuItem::SplitAtTransients => {
                let clips = self.targets_of(clip);
                self.split_at_transients_of(&clips, cx);
            }
            ClipMenuItem::Quantize => {
                let clips = self.targets_of(clip);
                self.quantize_clips(&clips, cx);
            }
            ClipMenuItem::Delete => self.delete_clip(clip, cx),
            ClipMenuItem::DissolveComp => {
                let found = self.project.tracks.iter().find_map(|t| {
                    let group = t.clips.iter().find(|c| c.id == clip)?.comp_of?;
                    Some((t.id, group))
                });
                if let Some((track, group)) = found {
                    cx.emit(TimelineEvent::DissolveComp { track, group });
                }
            }
            ClipMenuItem::Copy if multi => self.copy_selection(),
            ClipMenuItem::Copy => self.copy_to_clipboard(&[clip]),
            ClipMenuItem::Cut if multi => self.cut_selection(cx),
            ClipMenuItem::Cut => self.cut_clip(clip, cx),
            ClipMenuItem::Paste => cx.emit(TimelineEvent::PasteRequest),
        }
        cx.notify();
    }

    /// Setzt die eigene Farbe des Clips im Menü (`None`: wieder die Spurfarbe).
    fn on_clip_color(&mut self, color: Option<Rgb>, cx: &mut Context<Self>) {
        let Some(Menu {
            target: MenuTarget::Clip { clip, .. },
            ..
        }) = self.menu.take()
        else {
            return;
        };
        if self.selection.len() > 1 && self.selection.contains(clip) {
            if let Some(edit) = group_recolor_edit(&self.project, self.selection.ids(), color) {
                self.emit_group_edit(edit, cx);
            }
        } else if let Some(edit) = recolor_edit(&self.project, clip, color) {
            self.emit_edit(edit, cx);
        }
        cx.notify();
    }

    /// Position und Größe der Eingabe in der Zeitleiste: `(x, y, Breite, Höhe)`.
    fn input_rect(&self, target: EditSubject) -> Option<(f32, f32, f32, f32)> {
        match target {
            EditSubject::Arrange(EditTarget::Section(id)) => {
                let s = self.project.sections.iter().find(|s| s.id == id)?;
                let r = section_rect(s, &self.viewport);
                Some((r.x, r.y, r.w.max(MIN_INPUT_W), r.h))
            }
            EditSubject::Marker(id) => self.marker_input_rect(id),
            EditSubject::Tempo(tick) => Some(self.tempo_input_rect(tick)),
            EditSubject::Clip(id) | EditSubject::Spot(id) => {
                let min_w = if matches!(target, EditSubject::Spot(_)) {
                    SPOT_INPUT_W
                } else {
                    MIN_INPUT_W
                };
                let place = placement_of(&self.project, id)?;
                let index = self
                    .project
                    .tracks
                    .iter()
                    .position(|t| t.id == place.track)?;
                let top = self.header_h() + row_top(index, &*self.rows, self.scroll_y);
                let r = clip_rect(
                    &place.clip,
                    &self.viewport,
                    top,
                    (&*self.rows).height(index),
                );
                Some((r.x, r.y, r.w.max(min_w), r.h))
            }
        }
    }
}

impl EventEmitter<TimelineEvent> for TimelineView {}

impl EventEmitter<FilesDropped> for TimelineView {}

impl Render for TimelineView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        // Der Kopf wird pro Bild aus der Uhr gelesen. Läuft die Wiedergabe, ruft das nächste Bild
        // diese Ansicht (nur sie, nicht die Shell) erneut auf, im Stillstand endet die Kette.
        self.playhead = self.clock.now_tick(Instant::now());
        if self.clock.is_running() {
            window.request_animation_frame();
        }
        self.follow_playhead(cx);
        let input = TimelineInput {
            project: self.project.clone(),
            viewport: self.viewport,
            theme: self.theme,
            playhead: self.playhead,
            selected: self.selection.ids().to_vec(),
            scroll_y: self.scroll_y,
            extra_rows: self.extra_rows,
            rows: self.rows.clone(),
            snap: self.snap,
            header_h: self.header_h(),
            master_lane_h: self.master_lane_h,
            arrange: self.arrange_drag.as_ref().and_then(|d| d.preview.clone()),
            previews: self.drag_previews(),
            marquee: self.marquee_rect(),
            erasing: self.erasing(),
            cut: self.cut,
            hover: self.hover_clip,
            gain_preview: self.gain_preview(),
            gain_label: self.gain_drag.as_ref().map(|g| g.drag.clip),
            fade_preview: self.fade_preview(),
            loop_range: self.loop_range,
            looping: self.looping,
            punch: self.punch,
            live: self.live.clone(),
            markers: self.markers().to_vec(),
            loads: self.clip_loads.clone(),
            load_phase: load_phase(self.load_epoch.elapsed()),
            transients: self.transient_on.then(|| self.transient_map.clone()),
            chords: self.chord_input(),
            tempo: self.tempo_input(),
            lanes: self.lane_input(),
            comp_preview: self.comp_preview(),
            frozen: self.frozen.clone(),
        };
        let t = self.theme;
        let focus = self.focus_handle(cx);
        if std::mem::take(&mut self.focus_pending) {
            window.focus(&focus, cx);
        }
        let resizing = matches!(
            self.drag.zone(),
            Some(GrabZone::LeftEdge | GrabZone::RightEdge)
        ) || self.loop_resizing();
        let mut root = div()
            .id("timeline")
            .relative()
            .size_full()
            .overflow_hidden()
            // Beim Tippen gilt nur der Eingabekontext: Entf, Rücktaste, Strg+D und Escape der
            // Clip Kürzel greifen dann nicht, die Eingabe bekommt sie als Tasten.
            .key_context(key_context_for(self.editing.is_some()))
            .track_focus(&focus)
            .when(
                self.hover_edge || resizing || self.hover_fade || self.fade_drag.is_some(),
                |d| d.cursor_ew_resize(),
            )
            .when(self.hover_handle || self.gain_drag.is_some(), |d| {
                d.cursor_ns_resize()
            })
            .when(self.tool != Tool::Select, |d| d.cursor_crosshair())
            .on_action(cx.listener(|this, _: &DeleteClip, _, cx| this.delete_selected(cx)))
            .on_action(cx.listener(|this, _: &DuplicateClip, _, cx| this.duplicate_selected(cx)))
            .on_action(cx.listener(|this, _: &SplitClip, _, cx| this.split_selected(cx)))
            .on_action(cx.listener(|this, _: &SelectAllClips, _, cx| this.select_all(cx)))
            .on_action(cx.listener(|this, _: &CancelClipDrag, _, cx| this.cancel_or_deselect(cx)))
            .on_action(cx.listener(|_, _: &ToggleLoop, _, cx| cx.emit(TimelineEvent::ToggleLoop)))
            .on_action(cx.listener(|this, _: &ToggleFollow, _, cx| this.toggle_follow(cx)))
            .on_action(cx.listener(|this, _: &FitSelection, _, cx| this.zoom_fit_selection(cx)))
            .on_action(cx.listener(|this, _: &FitAll, _, cx| this.zoom_fit_all(cx)))
            .on_action(cx.listener(|this, _: &AddMarker, _, cx| this.add_marker_at_playhead(cx)))
            .on_action(cx.listener(|this, _: &PrevMarker, _, cx| this.seek_prev_marker(cx)))
            .on_action(cx.listener(|this, _: &NextMarker, _, cx| this.seek_next_marker(cx)))
            .on_action(cx.listener(|this, _: &SpotClip, _, cx| this.spot_selected(cx)))
            .on_action(cx.listener(|this, _: &EraserTool, _, cx| {
                this.set_tool(Tool::Eraser, cx);
            }))
            .on_action(cx.listener(|this, _: &EditModeGrid, _, cx| {
                this.set_edit_mode(EditMode::Grid, cx);
            }))
            .on_action(cx.listener(|this, _: &EditModeSlip, _, cx| {
                this.set_edit_mode(EditMode::Slip, cx);
            }))
            .on_action(cx.listener(|this, _: &EditModeShuffle, _, cx| {
                this.set_edit_mode(EditMode::Shuffle, cx);
            }))
            .on_action(cx.listener(|this, _: &EditModeSpot, _, cx| {
                this.set_edit_mode(EditMode::Spot, cx);
            }))
            .on_modifiers_changed(cx.listener(
                |this, event: &gpui::ModifiersChangedEvent, window, cx| {
                    // Alt allein bewegt die Maus nicht: die Schnittlinie folgt hier.
                    let (x, y) = this.local(window.mouse_position());
                    let free = this.edit_mode.free(event.modifiers.alt);
                    this.update_cut(x, y, free, cx);
                },
            ))
            // Verlässt der Zeiger die Zeitleiste, verschwindet der Gain Griff des Clips darunter.
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !*hovered
                    && (this.hover_clip.is_some()
                        || this.lane_hover.is_some()
                        || this.hover_handle
                        || this.hover_fade
                        || this.chord_hover.is_some())
                {
                    this.chord_hover = None;
                    this.lane_hover = None;
                    this.hover_clip = None;
                    this.hover_handle = false;
                    this.hover_fade = false;
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| this.on_scroll(event, cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                let alt = window.modifiers().alt;
                this.on_drop_files(paths.paths().to_vec(), window.mouse_position(), alt, cx);
            }))
            .on_drop(cx.listener(|this, payload: &DragPayload, window, cx| {
                if let DragPayload::Files(paths) = payload {
                    let alt = window.modifiers().alt;
                    this.on_drop_files(paths.clone(), window.mouse_position(), alt, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.on_mouse_down(event, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.on_right_down(event, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.on_mouse_move(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, cx| this.on_mouse_up(event, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, cx| this.on_mouse_up(event, cx)),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.on_key(event, cx)))
            .child(timeline_canvas(
                input,
                self.peaks.clone(),
                self.bounds.clone(),
            ));
        if let Some(editing) = &self.editing {
            // Die Leertaste ist in der Shell ein Kürzel, im Eingabefeld muss sie Text bleiben:
            // der Kontext "ArrangeInput" hebt es auf (siehe `run` in lib.rs).
            if let Some((x, y, w, h)) = self.input_rect(editing.target) {
                root = root.child(
                    div()
                        .absolute()
                        .left(px(x))
                        .top(px(y))
                        .w(px(w))
                        .h(px(h))
                        .flex()
                        .items_center()
                        .px(px(6.0))
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .bg(Hsla::from(t.surface))
                        .border_1()
                        .border_color(Hsla::from(if editing.error { t.rec } else { t.accent }))
                        .text_size(px(FONT_LABEL))
                        .text_color(Hsla::from(t.text))
                        // Ein Klick ins Feld übernimmt die Eingabe nicht, ein Klick irgendwo
                        // außerhalb der Zeitleiste schon. Sonst bliebe das Feld offen, ohne
                        // Fokus und ohne Weg hinein.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_mouse_down_out(
                            cx.listener(|this, _: &MouseDownEvent, _, cx| this.commit_editing(cx)),
                        )
                        .child(format!("{}\u{258F}", editing.field.text())),
                );
                // Die Positionseingabe erklärt unter dem Feld, was sie versteht.
                if matches!(editing.target, EditSubject::Spot(_)) {
                    root = root.child(
                        div()
                            .absolute()
                            .left(px(x))
                            .top(px(y + h + 2.0))
                            .px(px(6.0))
                            .py(px(2.0))
                            .whitespace_nowrap()
                            .bg(Hsla::from(t.panel))
                            .border_1()
                            .border_color(Hsla::from(t.border_strong))
                            .text_size(px(FONT_SMALL))
                            .text_color(Hsla::from(if editing.error {
                                t.rec
                            } else {
                                t.text_muted
                            }))
                            .child(SPOT_HINT),
                    );
                }
            }
        }
        if let Some(tip) = self.render_chord_tip() {
            root = root.child(tip);
        }
        if let Some(picker) = self.render_chord_picker(cx) {
            root = root.child(picker);
        }
        if let Some(menu) = &self.menu {
            root = match menu.target {
                MenuTarget::ChordLane { at, hit } => {
                    root.child(self.render_chord_menu(menu.at, at, hit, cx))
                }
                MenuTarget::TempoPoint(_) | MenuTarget::TempoSig(_) => {
                    root.child(self.render_tempo_menu(menu.at, menu.target, cx))
                }
                MenuTarget::Lane { owner, lane, hit } => {
                    root.child(self.render_lane_menu(menu.at, owner, lane, hit, cx))
                }
                MenuTarget::Section(_) => root.child(self.render_menu(menu.at, cx)),
                MenuTarget::Marker(_) => root.child(self.render_marker_menu(menu.at, cx)),
                MenuTarget::Clip {
                    clip,
                    playhead,
                    split,
                    ..
                } => root.child(self.render_clip_menu(menu.at, clip, playhead, split, cx)),
            };
        }
        root
    }
}

impl TimelineView {
    /// Das Kontextmenü mit Umbenennen und Löschen.
    fn render_menu(&self, at: Point<Pixels>, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let row = |ix: usize, label: &'static str, rename: bool, cx: &mut Context<Self>| {
            div()
                .id(("arrange-menu", ix))
                .flex()
                .items_center()
                .h(px(MENU_ROW_H))
                .px(px(10.0))
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(t.text))
                .hover(|s| s.bg(Hsla::from(t.control)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.on_menu(rename, window, cx);
                    }),
                )
                .child(label)
        };
        let panel = div()
            .w(px(MENU_W))
            .py(px(4.0))
            .bg(Hsla::from(t.panel))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .rounded(px(6.0))
            .child(row(0, "Umbenennen", true, cx))
            .child(row(1, "Löschen", false, cx));
        menu_at(at, panel)
    }
}

impl TimelineView {
    /// Das Kontextmenü eines Clips: die Einträge aus [`menu_items`] und eine Zeile Farbfelder.
    fn render_clip_menu(
        &self,
        at: Point<Pixels>,
        clip: ClipId,
        playhead: Tick,
        split: Tick,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let mut menu = div()
            .w(px(CLIP_MENU_W))
            .py(px(4.0))
            .bg(Hsla::from(t.panel))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .rounded(px(6.0))
            // Ein Klick im Menü soll die Zeitleiste nicht erreichen (er würde das Menü schließen).
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation());
        let mut items = menu_items(&self.project, clip, playhead, split);
        // Einfügen steht nur im Menü, wenn etwas kopiert ist.
        if !self.clipboard.is_empty()
            && let Some(at) = items.iter().position(|i| *i == ClipMenuItem::Copy)
        {
            items.insert(at + 1, ClipMenuItem::Paste);
        }
        // Audio Clips (sie haben die Tempo Erkennung) bekommen die Einträge der Transienten
        // vor dem Löschen.
        let is_audio = items.contains(&ClipMenuItem::DetectTempo);
        if is_audio {
            let targets = self.targets_of(clip);
            let extras = menu_extras(
                self.transient_on,
                self.can_split_at_transients(&targets),
                self.can_quantize(&targets),
            );
            let at = items
                .iter()
                .position(|i| *i == ClipMenuItem::Delete)
                .unwrap_or(items.len());
            items.splice(at..at, extras);
        }
        for (ix, item) in items.into_iter().enumerate() {
            menu = menu.child(
                div()
                    .id(("clip-menu", ix))
                    .flex()
                    .items_center()
                    .h(px(MENU_ROW_H))
                    .px(px(10.0))
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(t.text))
                    .hover(|s| s.bg(Hsla::from(t.control)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            this.on_clip_menu(item, window, cx);
                        }),
                    )
                    .child(item.label()),
            );
        }
        if is_audio && self.transient_on {
            menu = menu
                .child(self.stepper_row(
                    "Empfindlichkeit",
                    format!(
                        "{} %",
                        u32::from(self.transient_step) * 100 / u32::from(SENSITIVITY_STEPS)
                    ),
                    0,
                    cx,
                ))
                .child(self.stepper_row("Stärke", format!("{} %", self.quantize_pct), 1, cx));
        }
        let own = placement_of(&self.project, clip).and_then(|p| p.clip.color);
        let mut swatches = div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .px(px(10.0))
            .py(px(4.0));
        // Erst "Spurfarbe" (keine eigene Farbe), dann die ersten Farben der Spurpalette.
        swatches = swatches.child(
            div()
                .id(("clip-color", 0usize))
                .flex()
                .items_center()
                .justify_center()
                .w(px(SWATCH))
                .h(px(SWATCH))
                .rounded(px(3.0))
                .border_1()
                .border_color(Hsla::from(if own.is_none() {
                    t.accent
                } else {
                    t.border_strong
                }))
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(t.text_muted))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.on_clip_color(None, cx);
                    }),
                )
                .child("\u{00d7}"),
        );
        for (ix, c) in t.track_palette.iter().take(CLIP_COLORS).enumerate() {
            let rgb = Rgb(c.r, c.g, c.b);
            swatches = swatches.child(
                div()
                    .id(("clip-color", ix + 1))
                    .w(px(SWATCH))
                    .h(px(SWATCH))
                    .rounded(px(3.0))
                    .bg(Hsla::from(*c))
                    .border_1()
                    .border_color(Hsla::from(if own == Some(rgb) {
                        t.accent
                    } else {
                        t.border_strong
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.on_clip_color(Some(rgb), cx);
                        }),
                    ),
            );
        }
        let panel = menu
            .child(
                div()
                    .px(px(10.0))
                    .pt(px(4.0))
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(t.text_muted))
                    .child("Farbe"),
            )
            .child(swatches);
        menu_at(at, panel)
    }
}

impl TimelineView {
    /// Eine Zeile des Clip Menüs mit Wert und Knöpfen zum Verkleinern und Vergrößern.
    /// `which` 0 ist die Empfindlichkeit der Transienten, 1 die Stärke des Quantisierens. Ein
    /// Klick lässt das Menü offen.
    fn stepper_row(
        &self,
        label: &'static str,
        value: String,
        which: usize,
        cx: &mut Context<Self>,
    ) -> Div {
        let t = self.theme;
        let button = |ix: usize, text: &'static str, up: bool, cx: &mut Context<Self>| {
            div()
                .id(("clip-stepper", which * 2 + ix))
                .flex()
                .items_center()
                .justify_center()
                .w(px(STEPPER_BTN))
                .h(px(STEPPER_BTN))
                .rounded(px(3.0))
                .border_1()
                .border_color(Hsla::from(t.border_strong))
                .hover(|s| s.bg(Hsla::from(t.control)))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.step_value(which, up, cx);
                    }),
                )
                .child(text)
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.0))
            .px(px(10.0))
            .h(px(MENU_ROW_H))
            .text_size(px(FONT_LABEL))
            .text_color(Hsla::from(t.text))
            .child(div().flex_1().child(label))
            .child(button(0, "\u{2212}", false, cx))
            .child(div().w(px(STEPPER_VALUE_W)).text_center().child(value))
            .child(button(1, "+", true, cx))
    }

    /// Ändert Empfindlichkeit (`which` 0, ein Schritt der Erkennung) oder Stärke (1, zehn
    /// Prozent) um einen Schritt.
    fn step_value(&mut self, which: usize, up: bool, cx: &mut Context<Self>) {
        if which == 0 {
            let step = if up {
                self.transient_step.saturating_add(1)
            } else {
                self.transient_step.saturating_sub(1)
            };
            self.set_transient_step(step, cx);
        } else {
            let pct = if up {
                self.quantize_pct.saturating_add(STRENGTH_STEP)
            } else {
                self.quantize_pct.saturating_sub(STRENGTH_STEP)
            };
            self.set_quantize_percent(pct, cx);
        }
        cx.notify();
    }
}

/// Setzt ein Kontextmenü an den Klickpunkt. `anchored` hält es mit Rand im Fenster, am rechten
/// und unteren Rand rutscht es nach links und oben. Priorität 4: über Zeitleiste und Mixer,
/// unter den Dialogen (5).
fn menu_at(at: Point<Pixels>, panel: Div) -> impl IntoElement {
    deferred(
        anchored()
            .position(at)
            .anchor(gpui::Anchor::TopLeft)
            .snap_to_window_with_margin(px(8.0))
            .child(panel),
    )
    .with_priority(4)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn typing_replaces_the_clip_shortcut_context() {
        // Die Clip Kürzel (Entf, Rücktaste, Strg+D, Escape) hängen an KEY_CONTEXT. Beim Tippen
        // ist ein anderer Kontext aktiv, sie finden keine Bindung und kommen als Tasten an.
        assert_eq!(key_context_for(false), KEY_CONTEXT);
        assert_eq!(key_context_for(true), "ArrangeInput");
        assert_ne!(key_context_for(true), KEY_CONTEXT);
    }
}
