//! Die Ansicht der Zeitleiste: hält den Zustand, übersetzt Mausereignisse und meldet
//! [`TimelineEvent`]s nach außen.
//!
//! Die Ansicht kennt weder die Engine noch die Spurliste. Der Besitzer (die Song Seite)
//! abonniert die Ereignisse, setzt den Abspielkopf aus der Engine und gleicht die senkrechte
//! Scroll Position mit der Spurliste ab.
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

use gpui::prelude::FluentBuilder;
use gpui::{
    Bounds, Context, EventEmitter, ExternalPaths, FocusHandle, InteractiveElement, IntoElement,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Render,
    ScrollEvent, Styled, Window, div, px,
};
use rustdaw_model::{ClipId, Project, Tick, TrackId};

use super::actions::{CancelClipDrag, DeleteClip, DuplicateClip, KEY_CONTEXT};
use super::canvas::{TimelineInput, timeline_canvas};
use super::edit::{
    DragState, GrabZone, Pointer, ReplaceClipEdit, clip_zone_at, delete_edit, duplicate_edit,
};
use super::geometry::{clamp_scroll_y, row_at, rows_view_h};
use super::input::{Hit, WHEEL_LINE_PX, Wheel, apply_wheel, hit_test, seek_tick, wheel_action};
use super::peaks::{PeakCache, PeakSource, PlaceholderPeaks};
use super::toolstrip::{Tool, ToolstripEvent, zoom_step};
use super::viewport::{DEFAULT_PX_PER_TICK, Snap, Viewport};
use crate::design::{HEADER_H, TRACK_ROW_H};
use crate::dnd::DragPayload;
use crate::history::Edit;
use crate::song::import::{DropTarget, drop_target};
use crate::theme::Theme;

/// Ereignis der Zeitleiste an ihren Besitzer.
#[derive(Clone, Debug, PartialEq)]
pub enum TimelineEvent {
    /// Klick ins Lineal: der Abspielkopf soll hierhin (eingerastet auf das Snap Raster). Die
    /// Ansicht bewegt ihn nicht selbst, der Besitzer ruft [`TimelineView::set_playhead`].
    Seek(Tick),
    /// Auswahl hat sich geändert: Spur und Clip, oder `None` nach einem Klick ins Leere. Die
    /// Ansicht hat die Auswahl schon selbst übernommen.
    Select(Option<(TrackId, ClipId)>),
    /// Ausschnitt oder Zoom haben sich geändert.
    ViewportChanged(Viewport),
    /// Senkrechte Scroll Position hat sich geändert (Pixel), für den Abgleich mit der Spurliste.
    ScrollYChanged(f32),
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

/// Die Zeitleiste als gpui Ansicht.
pub struct TimelineView {
    project: Arc<Project>,
    viewport: Viewport,
    theme: Theme,
    playhead: Tick,
    selected: Option<ClipId>,
    scroll_y: f32,
    row_h: f32,
    extra_rows: usize,
    snap: Snap,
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
            selected: None,
            scroll_y: 0.0,
            row_h: TRACK_ROW_H,
            extra_rows: 0,
            snap: Snap::Div(4),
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

    /// Position des Abspielkopfs.
    pub fn playhead(&self) -> Tick {
        self.playhead
    }

    /// Aktuelles Snap Raster.
    pub fn snap(&self) -> Snap {
        self.snap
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

    /// Setzt den Abspielkopf, etwa aus der Engine oder nach [`TimelineEvent::Seek`].
    pub fn set_playhead(&mut self, tick: Tick, cx: &mut Context<Self>) {
        if self.playhead != tick {
            self.playhead = tick;
            cx.notify();
        }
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
        rows_view_h(self.bounds.get().size.height.as_f32())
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
        let target = drop_target(
            &self.project,
            &self.viewport,
            self.snap,
            self.row_h,
            self.scroll_y,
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
        let track = (y >= HEADER_H)
            .then(|| {
                row_at(
                    y - HEADER_H,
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
            && clip_zone_at(
                &self.project,
                &self.viewport,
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
        let (x, y) = self.local(event.position);
        match hit_test(
            &self.project,
            &self.viewport,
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
                if self.tool == Tool::Select {
                    let zone = clip_zone_at(
                        &self.project,
                        &self.viewport,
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
            Hit::Row(_) | Hit::Empty => {
                if self.selected.take().is_some() {
                    cx.emit(TimelineEvent::Select(None));
                    cx.notify();
                }
            }
            Hit::Header => {}
        }
    }
}

impl EventEmitter<TimelineEvent> for TimelineView {}

impl EventEmitter<FilesDropped> for TimelineView {}

impl Render for TimelineView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            preview: self.drag.preview(),
        };
        let focus = self.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let resizing = matches!(
            self.drag.zone(),
            Some(GrabZone::LeftEdge | GrabZone::RightEdge)
        );
        div()
            .relative()
            .size_full()
            .overflow_hidden()
            .key_context(KEY_CONTEXT)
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
            .child(timeline_canvas(
                input,
                self.peaks.clone(),
                self.bounds.clone(),
            ))
    }
}
