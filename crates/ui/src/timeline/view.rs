//! Die Ansicht der Zeitleiste: hält den Zustand, übersetzt Mausereignisse und meldet
//! [`TimelineEvent`]s nach außen.
//!
//! Die Ansicht kennt weder die Engine noch die Spurliste. Der Besitzer (die Song Seite)
//! abonniert die Ereignisse, setzt den Abspielkopf aus der Engine und gleicht die senkrechte
//! Scroll Position mit der Spurliste ab.
//!
//! Sektionen und Akkorde bearbeitet die Ansicht selbst (Doppelklick, Ziehen, Rechtsklick, Eingabe
//! an Ort und Stelle), ändert das Projekt aber nie. Sie meldet eine [`ArrangeRequest`], der
//! Besitzer macht daraus mit [`ArrangeRequest::into_edit`] einen Edit, wendet ihn an, zeichnet
//! ihn auf und gibt das neue Projekt mit [`TimelineView::set_project`] zurück. Die Logik steht in
//! [`super::arrange`].
//!
//! # Clips bearbeiten
//!
//! Mit dem Werkzeug Auswahl lassen sich Clips ziehen (verschieben, Alt beim Loslassen kopiert),
//! an den Rändern kürzen, mit Entf oder Rücktaste löschen und mit Strg+D duplizieren (siehe
//! [`super::edit`]). Während des Ziehens ändert sich das Projekt nicht, die Ansicht zeichnet nur
//! eine Vorschau. Beim Loslassen meldet sie genau ein [`TimelineEvent::Edit`]. Sie spiegelt den
//! Edit in ihrer Kopie des Projekts. Der Besitzer wendet ihn auf das echte Projekt an (vorher
//! [`ReplaceClipEdit::reserve_ids`]) und zeichnet ihn in der Historie auf. Die Kürzel gelten nur
//! im Tastaturkontext der Zeitleiste ([`super::actions::KEY_CONTEXT`]).

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::Instant;

use gpui::prelude::FluentBuilder;
use gpui::{
    Bounds, Context, EventEmitter, ExternalPaths, FocusHandle, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Render, ScrollEvent, Styled, Window, div, px,
};
use rustdaw_model::{ClipId, Project, SectionId, Tick, TrackId};
use rustdaw_protocol::Event;

use super::actions::{CancelClipDrag, DeleteClip, DuplicateClip, KEY_CONTEXT};
use super::arrange::{
    ArrangePreview, ArrangeRequest, EditTarget, HeaderHit, SectionDrag, SectionZone, TextField,
    chord_bar_h, commit_name, delete_chord_request, delete_section_request, drag_chord,
    drag_section, finish_chord_drag, finish_section_drag, header_h, header_hit, initial_text,
    next_section_name, plan_chord, plan_section, track_header_h,
};
use super::canvas::{TimelineInput, meter_at_left, timeline_canvas};
use super::edit::{
    DragState, GrabZone, Pointer, ReplaceClipEdit, clip_zone_in, delete_edit, duplicate_edit,
};
use super::geometry::{clamp_scroll_y, row_at, rows_view_h_in, section_rect, visible_chords};
use super::input::{Hit, WHEEL_LINE_PX, Wheel, apply_wheel, hit_test_in, seek_tick, wheel_action};
use super::new_clip::{create_clip_edit, free_span, is_midi_clip};
use super::peaks::{PeakCache, PeakSource, PlaceholderPeaks};
use super::toolstrip::{Tool, ToolstripEvent, zoom_step};
use super::viewport::{DEFAULT_PX_PER_TICK, Snap, Viewport};
use crate::design::{FONT_LABEL, SECTION_H, SECTION_TOP, TRACK_ROW_H};
use crate::dnd::DragPayload;
use crate::history::Edit;
use crate::song::import::{DropTarget, drop_target_in};
use crate::song::playhead::PlayheadClock;
use crate::theme::Theme;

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
    /// Ausschnitt oder Zoom haben sich geändert.
    ViewportChanged(Viewport),
    /// Senkrechte Scroll Position hat sich geändert (Pixel), für den Abgleich mit der Spurliste.
    ScrollYChanged(f32),
    /// Der Nutzer hat eine Sektion oder einen Akkord angelegt, geändert oder gelöscht. Die Ansicht
    /// hat das Projekt nicht angefasst: der Besitzer macht mit [`ArrangeRequest::into_edit`] einen
    /// Edit daraus, wendet ihn an, zeichnet ihn auf und ruft [`TimelineView::set_project`].
    Arrange(ArrangeRequest),
    /// Der Nutzer hat die Akkordleiste ein (`true`) oder ausgeklappt. Die Zeilen sind schon
    /// nachgerückt, die Spurliste muss ihre Kopfhöhe ([`TimelineView::track_header_h`]) neu
    /// abfragen.
    ChordsToggled(bool),
    /// Ein Clip wurde bearbeitet (verschoben, gekürzt, kopiert, gelöscht, dupliziert). Die
    /// Ansicht hat den Edit schon in ihrer Kopie des Projekts nachgezogen, der Besitzer wendet
    /// ihn mit `apply_project` auf das echte Projekt an (vorher `reserve_ids`) und legt ihn in
    /// die Historie. Bei Kopie und Duplikat folgt danach ein [`TimelineEvent::Select`] auf den
    /// neuen Clip, bei Löschen eines auf `None`.
    Edit(Box<ReplaceClipEdit>),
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
    Chord(Tick),
}

/// Ein laufendes Ziehen. Das Projekt bleibt unberührt, gezeichnet wird die Vorschau.
struct Drag {
    target: DragTarget,
    /// Abstand des Zeigers zum Anfang beim Anfassen.
    grab: Tick,
    preview: Option<ArrangePreview>,
}

/// Die Eingabe an Ort und Stelle.
struct Editing {
    target: EditTarget,
    field: TextField,
}

/// Wofür das Kontextmenü gilt.
#[derive(Clone, Copy, Debug)]
enum MenuTarget {
    Section(SectionId),
    Chord(Tick),
}

/// Das offene Kontextmenü, Position lokal zur Zeitleiste.
struct Menu {
    x: f32,
    y: f32,
    target: MenuTarget,
}

/// Breite des Kontextmenüs.
const MENU_W: f32 = 132.0;
/// Höhe einer Zeile im Kontextmenü.
const MENU_ROW_H: f32 = 26.0;
/// Breite des Eingabefelds für einen neuen Akkord.
const NEW_CHORD_INPUT_W: f32 = 96.0;
/// Kleinste Breite des Eingabefelds beim Umbenennen eines Akkords.
const MIN_CHORD_INPUT_W: f32 = 72.0;

/// Die Zeitleiste als gpui Ansicht.
pub struct TimelineView {
    project: Arc<Project>,
    viewport: Viewport,
    theme: Theme,
    playhead: Tick,
    /// Rechnet den Abspielkopf zwischen den Engine Ereignissen weiter.
    clock: PlayheadClock,
    selected: Option<ClipId>,
    scroll_y: f32,
    row_h: f32,
    extra_rows: usize,
    snap: Snap,
    chords_open: bool,
    arrange_drag: Option<Drag>,
    editing: Option<Editing>,
    menu: Option<Menu>,
    tool: Tool,
    drag: DragState,
    /// Der Zeiger steht auf einem Clip Rand (Mauszeiger Größe ändern).
    hover_edge: bool,
    /// Fokus der Zeitleiste, legt die erste Darstellung an (die Ansicht braucht dafür ein
    /// `cx`, `new` hat keins).
    focus: Option<FocusHandle>,
    peaks: Rc<RefCell<PeakCache>>,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl TimelineView {
    /// Legt die Ansicht am Songanfang an: Standard Maßstab, Zeilenhöhe aus dem Entwurf, Snap 1/4,
    /// nichts gewählt, Abspielkopf auf Tick 0, Platzhalter Wellenformen.
    pub fn new(project: Arc<Project>, theme: Theme) -> Self {
        Self {
            project,
            viewport: Viewport::new(0.0, DEFAULT_PX_PER_TICK),
            theme,
            playhead: Tick::ZERO,
            clock: PlayheadClock::new(Instant::now()),
            selected: None,
            scroll_y: 0.0,
            row_h: TRACK_ROW_H,
            extra_rows: 0,
            snap: Snap::Div(4),
            chords_open: true,
            arrange_drag: None,
            editing: None,
            menu: None,
            tool: Tool::Select,
            drag: DragState::default(),
            hover_edge: false,
            focus: None,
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

    /// Gewählter Clip.
    pub fn selected(&self) -> Option<ClipId> {
        self.selected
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

    /// Ob die Akkordleiste offen ist.
    pub fn chords_open(&self) -> bool {
        self.chords_open
    }

    /// Höhe des Kopfbereichs (Lineal, Sektionen, Akkorde) über den Zeilen: [`HEADER_H`] bei
    /// offener Akkordleiste, sonst kleiner.
    ///
    /// [`HEADER_H`]: crate::design::HEADER_H
    pub fn header_h(&self) -> f32 {
        header_h(self.chords_open)
    }

    /// Höhe der Kopfzeile der Spurliste (TRACK, INSERTS, SENDS), damit ihre Zeilen auf einer
    /// Höhe mit denen der Zeitleiste beginnen: [`TimelineView::header_h`] ohne das Lineal.
    pub fn track_header_h(&self) -> f32 {
        track_header_h(self.chords_open)
    }

    /// Öffnet oder schließt die Akkordleiste von außen (etwa beim Laden). Meldet nichts.
    pub fn set_chords_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.chords_open != open {
            self.chords_open = open;
            self.scroll_y = self.clamped_scroll(self.scroll_y);
            cx.notify();
        }
    }

    /// Tauscht das Projekt, etwa nach einem Edit. Cache Einträge entfernter Clips verfallen,
    /// die Scroll Position wird neu geklemmt, ein laufender Zug bricht ab. Meldet kein
    /// Ereignis.
    pub fn set_project(&mut self, project: Arc<Project>, cx: &mut Context<Self>) {
        self.drag.cancel();
        self.peaks.borrow_mut().retain_clips(|id| {
            project
                .tracks
                .iter()
                .any(|t| t.clips.iter().any(|c| c.id == id))
        });
        self.project = project;
        self.scroll_y = self.clamped_scroll(self.scroll_y);
        cx.notify();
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

    /// Setzt die Auswahl von außen. Meldet nichts.
    pub fn set_selected(&mut self, clip: Option<ClipId>, cx: &mut Context<Self>) {
        self.selected = clip;
        cx.notify();
    }

    /// Setzt das Snap Raster, es bestimmt die feinen Rasterlinien und das Einrasten beim Seek.
    pub fn set_snap(&mut self, snap: Snap, cx: &mut Context<Self>) {
        self.snap = snap;
        cx.notify();
    }

    /// Setzt die Zeilenhöhe, etwa wenn die Spurliste eine andere Höhe nutzt.
    pub fn set_row_h(&mut self, row_h: f32, cx: &mut Context<Self>) {
        if row_h.is_finite() && row_h > 0.0 {
            self.row_h = row_h;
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

    /// Wendet ein Ereignis der Werkzeugleiste an: Snap und Zoom gehören der Zeitleiste. Das
    /// Werkzeug merkt sie sich, Clips bearbeitet nur [`Tool::Select`].
    pub fn handle_toolstrip(&mut self, event: &ToolstripEvent, cx: &mut Context<Self>) {
        match *event {
            ToolstripEvent::Snap(snap) => self.set_snap(snap, cx),
            ToolstripEvent::Zoom(dir) => self.zoom(dir, cx),
            ToolstripEvent::Tool(tool) => {
                self.tool = tool;
                self.drag.cancel();
            }
        }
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
        clamp_scroll_y(scroll_y, self.row_count(), self.row_h, self.view_h())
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
    fn on_drop_files(
        &mut self,
        paths: Vec<PathBuf>,
        position: gpui::Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        // Ein laufender Clip Zug und eine Ablage schließen sich praktisch aus (beide halten die
        // Maustaste), sicherheitshalber endet der Zug ohne Edit.
        if self.drag.cancel() {
            cx.notify();
        }
        self.sync_width();
        let (x, y) = self.local(position);
        let target = drop_target_in(
            &self.project,
            &self.viewport,
            self.snap,
            self.row_h,
            self.scroll_y,
            self.header_h(),
            x,
            y,
        );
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
            self.row_h,
            view_h,
        );
        if self.viewport != viewport {
            cx.emit(TimelineEvent::ViewportChanged(self.viewport));
        }
        if self.scroll_y != scroll_y {
            cx.emit(TimelineEvent::ScrollYChanged(self.scroll_y));
        }
        cx.notify();
    }

    /// Zeigerstand für den Zug aus einer Fensterposition.
    fn pointer(&self, position: gpui::Point<Pixels>, alt: bool) -> Pointer {
        let (x, y) = self.local(position);
        let header_h = self.header_h();
        let track = (y >= header_h)
            .then(|| {
                row_at(
                    y - header_h,
                    self.project.tracks.len(),
                    self.row_h,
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
            alt,
        }
    }

    /// Spiegelt einen Edit in der eigenen Kopie des Projekts und meldet ihn.
    fn emit_edit(&mut self, edit: ReplaceClipEdit, cx: &mut Context<Self>) {
        edit.apply_project(Arc::make_mut(&mut self.project));
        cx.emit(TimelineEvent::Edit(Box::new(edit)));
    }

    /// Wählt `clip` auf `track` und meldet es.
    fn select_and_emit(&mut self, track: TrackId, clip: ClipId, cx: &mut Context<Self>) {
        self.selected = Some(clip);
        cx.emit(TimelineEvent::Select(Some((track, clip))));
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        // Ein Zug an Sektion oder Akkord hat Vorrang, beide Züge laufen nie zugleich.
        if self.arrange_drag.is_some() {
            self.on_arrange_move(event, cx);
            return;
        }
        self.sync_width();
        if self.drag.is_dragging() {
            if event.pressed_button == Some(MouseButton::Left) {
                let pointer = self.pointer(event.position, event.modifiers.alt);
                self.drag.update(&self.project, self.snap, pointer);
            } else {
                // Die Taste wurde ausserhalb losgelassen, ohne dass wir es erfuhren.
                self.drag.cancel();
            }
            cx.notify();
            return;
        }
        let (x, y) = self.local(event.position);
        let edge = self.tool == Tool::Select
            && clip_zone_in(
                &self.project,
                &self.viewport,
                self.header_h(),
                self.row_h,
                self.scroll_y,
                x,
                y,
            )
            .is_some_and(|(_, _, zone)| zone != GrabZone::Body);
        if edge != self.hover_edge {
            self.hover_edge = edge;
            cx.notify();
        }
    }

    /// Beendet den Zug und meldet den Edit, falls sich etwas geändert hat. Alt beim Loslassen
    /// macht aus dem Verschieben eine Kopie.
    fn on_mouse_up(&mut self, event: &MouseUpEvent, cx: &mut Context<Self>) {
        if self.arrange_drag.is_some() {
            self.finish_arrange_drag(event.position, cx);
            return;
        }
        if !self.drag.is_dragging() {
            return;
        }
        let project = &mut self.project;
        let edit = self.drag.finish(event.modifiers.alt, || {
            Arc::make_mut(project).next_clip_id()
        });
        if let Some(edit) = edit {
            let target = edit.after.as_ref().map(|a| (a.track, a.clip.id));
            let is_new = edit.new_clip_id().is_some();
            self.emit_edit(edit, cx);
            if let Some((track, clip)) = target.filter(|_| is_new) {
                self.select_and_emit(track, clip, cx);
            }
        }
        cx.notify();
    }

    /// Löscht den gewählten Clip.
    fn delete_selected(&mut self, cx: &mut Context<Self>) {
        let Some(edit) = self
            .selected
            .filter(|_| !self.drag.is_dragging())
            .and_then(|id| delete_edit(&self.project, id))
        else {
            return;
        };
        self.emit_edit(edit, cx);
        self.selected = None;
        cx.emit(TimelineEvent::Select(None));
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

    /// Dupliziert den gewählten Clip direkt hinter dem Original und wählt die Kopie.
    fn duplicate_selected(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.selected.filter(|_| !self.drag.is_dragging()) else {
            return;
        };
        // Die Kennung erst vergeben, wenn es den Clip gibt.
        if delete_edit(&self.project, id).is_none() {
            return;
        }
        let new_id = Arc::make_mut(&mut self.project).next_clip_id();
        let Some(edit) = duplicate_edit(&self.project, id, new_id) else {
            return;
        };
        let target = edit.after.as_ref().map(|a| a.track);
        self.emit_edit(edit, cx);
        if let Some(track) = target {
            self.select_and_emit(track, new_id, cx);
        }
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
        // Ein Klick außerhalb der Eingabe übernimmt sie.
        self.commit_editing(cx);
        let (x, y) = self.local(event.position);
        match hit_test_in(
            &self.project,
            &self.viewport,
            self.header_h(),
            self.row_h,
            self.scroll_y,
            x,
            y,
        ) {
            Hit::Ruler => {
                cx.emit(TimelineEvent::Seek(seek_tick(
                    &self.project,
                    &self.viewport,
                    self.snap,
                    x,
                )));
            }
            Hit::Clip { track, clip } => {
                self.selected = Some(clip);
                cx.emit(TimelineEvent::Select(Some((track, clip))));
                if event.click_count >= 2 && is_midi_clip(&self.project, track, clip) {
                    cx.emit(TimelineEvent::OpenClip { track, clip });
                }
                if self.tool == Tool::Select {
                    let zone = clip_zone_in(
                        &self.project,
                        &self.viewport,
                        self.header_h(),
                        self.row_h,
                        self.scroll_y,
                        x,
                        y,
                    )
                    .map_or(GrabZone::Body, |(_, _, zone)| zone);
                    let pointer = self.pointer(event.position, event.modifiers.alt);
                    self.drag.begin(&self.project, track, clip, zone, pointer);
                }
                cx.notify();
            }
            Hit::Row(track) if event.click_count >= 2 => {
                let tick = self.viewport.x_to_tick(f64::from(x));
                self.create_clip_at(track, tick, cx);
            }
            Hit::Row(_) | Hit::Empty => {
                if self.selected.take().is_some() {
                    cx.emit(TimelineEvent::Select(None));
                }
            }
            Hit::Header => self.on_header_down(x, y, event.click_count, window, cx),
        }
        cx.notify();
    }

    /// Linksklick in Sektions oder Akkordleiste.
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
            HeaderHit::Chevron => {
                self.chords_open = !self.chords_open;
                let scroll_y = self.scroll_y;
                self.scroll_y = self.clamped_scroll(scroll_y);
                cx.emit(TimelineEvent::ChordsToggled(self.chords_open));
                if self.scroll_y != scroll_y {
                    cx.emit(TimelineEvent::ScrollYChanged(self.scroll_y));
                }
            }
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
                self.begin_edit(EditTarget::Section(id), window, cx);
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
            HeaderHit::Chord(index) => {
                let Some(at) = self.project.chords.get(index).map(|c| c.at) else {
                    return;
                };
                if double {
                    self.begin_edit(EditTarget::Chord(at), window, cx);
                } else {
                    self.arrange_drag = Some(Drag {
                        target: DragTarget::Chord(at),
                        grab: tick.saturating_sub(at),
                        preview: None,
                    });
                }
            }
            HeaderHit::ChordEmpty => {
                if double && let Some(at) = plan_chord(&self.project, self.snap, tick) {
                    self.begin_edit(EditTarget::NewChord(at), window, cx);
                }
            }
            HeaderHit::None => {}
        }
    }

    fn header_hit(&self, x: f32, y: f32) -> HeaderHit {
        header_hit(
            &self.project,
            &self.viewport,
            self.chords_open,
            Tick(meter_at_left(&self.project, &self.viewport).ticks_per_bar()),
            x,
            y,
        )
    }

    /// Rechtsklick: Kontextmenü für Sektion oder Akkord unter dem Zeiger.
    fn on_right_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.sync_width();
        self.commit_editing(cx);
        self.arrange_drag = None;
        let (x, y) = self.local(event.position);
        self.menu = match self.header_hit(x, y) {
            HeaderHit::Section { id, .. } => Some(MenuTarget::Section(id)),
            HeaderHit::Chord(index) => self
                .project
                .chords
                .get(index)
                .map(|c| MenuTarget::Chord(c.at)),
            _ => None,
        }
        .map(|target| Menu { x, y, target });
        cx.notify();
    }

    /// Öffnet die Eingabe für `target` mit dem bisherigen Namen.
    fn begin_edit(&mut self, target: EditTarget, window: &mut Window, cx: &mut Context<Self>) {
        self.arrange_drag = None;
        self.menu = None;
        self.editing = Some(Editing {
            target,
            field: TextField::new(initial_text(&self.project, target)),
        });
        let focus = self.focus_handle(cx);
        window.focus(&focus, cx);
        cx.notify();
    }

    fn focus_handle(&mut self, cx: &mut Context<Self>) -> FocusHandle {
        self.focus.get_or_insert_with(|| cx.focus_handle()).clone()
    }

    /// Übernimmt die Eingabe und meldet das Ergebnis, falls es eines gibt.
    fn commit_editing(&mut self, cx: &mut Context<Self>) {
        if let Some(editing) = self.editing.take() {
            if let Some(request) = commit_name(&self.project, editing.target, editing.field.text())
            {
                cx.emit(TimelineEvent::Arrange(request));
            }
            cx.notify();
        }
    }

    fn cancel_editing(&mut self, cx: &mut Context<Self>) {
        if self.editing.take().is_some() {
            cx.notify();
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(editing) = self.editing.as_mut() else {
            return;
        };
        let k = &event.keystroke;
        let m = &k.modifiers;
        match k.key.as_str() {
            "escape" => self.cancel_editing(cx),
            "enter" => self.commit_editing(cx),
            "backspace" => editing.field.backspace(),
            _ => {
                if !(m.control || m.alt || m.platform)
                    && let Some(text) = &k.key_char
                {
                    editing.field.push_text(text);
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
        drag.preview = match drag.target {
            DragTarget::Section(id, kind) => {
                drag_section(&self.project, id, kind, pointer, drag.grab)
                    .map(|to| ArrangePreview::section(&self.project, id, to))
            }
            DragTarget::Chord(at) => drag_chord(&self.project, at, self.snap, pointer, drag.grab)
                .map(|to| ArrangePreview::chord(&self.project, at, to)),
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
                finish_section_drag(&self.project, id, kind, pointer, drag.grab)
            }
            DragTarget::Chord(at) => {
                finish_chord_drag(&self.project, at, self.snap, pointer, drag.grab)
            }
        };
        if let Some(request) = request {
            cx.emit(TimelineEvent::Arrange(request));
        }
        cx.notify();
    }

    /// Wählt einen Eintrag des Kontextmenüs.
    fn on_menu(&mut self, rename: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.menu.take() else {
            return;
        };
        if rename {
            let target = match menu.target {
                MenuTarget::Section(id) => EditTarget::Section(id),
                MenuTarget::Chord(at) => EditTarget::Chord(at),
            };
            self.begin_edit(target, window, cx);
            return;
        }
        let request = match menu.target {
            MenuTarget::Section(id) => delete_section_request(&self.project, id),
            MenuTarget::Chord(at) => delete_chord_request(&self.project, at),
        };
        if let Some(request) = request {
            cx.emit(TimelineEvent::Arrange(request));
        }
        cx.notify();
    }

    /// Position und Größe der Eingabe in der Zeitleiste: `(x, y, Breite, Höhe)`.
    fn input_rect(&self, target: EditTarget) -> Option<(f32, f32, f32, f32)> {
        let chord_top = SECTION_TOP + SECTION_H;
        let bar_h = chord_bar_h(self.chords_open);
        match target {
            EditTarget::Section(id) => {
                let s = self.project.sections.iter().find(|s| s.id == id)?;
                let r = section_rect(s, &self.viewport);
                Some((r.x, r.y, r.w.max(MIN_CHORD_INPUT_W), r.h))
            }
            EditTarget::Chord(at) => {
                let last_len = Tick(meter_at_left(&self.project, &self.viewport).ticks_per_bar());
                let cell = visible_chords(&self.project.chords, &self.viewport, last_len)
                    .find(|c| self.project.chords.get(c.index).is_some_and(|m| m.at == at))?;
                Some((
                    cell.x0,
                    chord_top,
                    (cell.x1 - cell.x0).max(MIN_CHORD_INPUT_W),
                    bar_h,
                ))
            }
            EditTarget::NewChord(at) => {
                let x = self.viewport.tick_to_x(at) as f32;
                Some((x, chord_top, NEW_CHORD_INPUT_W, bar_h))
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
        let input = TimelineInput {
            project: self.project.clone(),
            viewport: self.viewport,
            theme: self.theme,
            playhead: self.playhead,
            selected: self.selected,
            scroll_y: self.scroll_y,
            extra_rows: self.extra_rows,
            row_h: self.row_h,
            snap: self.snap,
            header_h: self.header_h(),
            chords_open: self.chords_open,
            arrange: self.arrange_drag.as_ref().and_then(|d| d.preview.clone()),
            preview: self.drag.preview(),
        };
        let t = self.theme;
        let focus = self.focus_handle(cx);
        let resizing = matches!(
            self.drag.zone(),
            Some(GrabZone::LeftEdge | GrabZone::RightEdge)
        );
        let mut root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            // Beim Tippen gilt nur der Eingabekontext: Entf, Rücktaste, Strg+D und Escape der
            // Clip Kürzel greifen dann nicht, die Eingabe bekommt sie als Tasten.
            .key_context(key_context_for(self.editing.is_some()))
            .track_focus(&focus)
            .when(self.hover_edge || resizing, |d| d.cursor_ew_resize())
            .on_action(cx.listener(|this, _: &DeleteClip, _, cx| this.delete_selected(cx)))
            .on_action(cx.listener(|this, _: &DuplicateClip, _, cx| this.duplicate_selected(cx)))
            .on_action(cx.listener(|this, _: &CancelClipDrag, _, cx| {
                if this.drag.cancel() {
                    cx.notify();
                } else {
                    cx.propagate();
                }
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| this.on_scroll(event, cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.on_drop_files(paths.paths().to_vec(), window.mouse_position(), cx);
            }))
            .on_drop(cx.listener(|this, payload: &DragPayload, window, cx| {
                if let DragPayload::Files(paths) = payload {
                    this.on_drop_files(paths.clone(), window.mouse_position(), cx);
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
                cx.listener(|this, event: &MouseDownEvent, _, cx| this.on_right_down(event, cx)),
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
                        .border_color(Hsla::from(t.accent))
                        .text_size(px(FONT_LABEL))
                        .text_color(Hsla::from(t.text))
                        // Ein Klick ins Feld übernimmt die Eingabe nicht.
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .child(format!("{}\u{258F}", editing.field.text())),
                );
            }
        }
        if let Some(menu) = &self.menu {
            root = root.child(self.render_menu(menu.x, menu.y, cx));
        }
        root
    }
}

impl TimelineView {
    /// Das Kontextmenü mit Umbenennen und Löschen.
    fn render_menu(&self, x: f32, y: f32, cx: &mut Context<Self>) -> impl IntoElement {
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
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(MENU_W))
            .py(px(4.0))
            .bg(Hsla::from(t.panel))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .rounded(px(6.0))
            .child(row(0, "Umbenennen", true, cx))
            .child(row(1, "Löschen", false, cx))
    }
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
