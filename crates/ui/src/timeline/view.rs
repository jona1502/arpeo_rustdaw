//! Die Ansicht der Zeitleiste: hält den Zustand, übersetzt Mausereignisse und meldet
//! [`TimelineEvent`]s nach außen.
//!
//! Die Ansicht kennt weder die Engine noch die Spurliste. Der Besitzer (die Song Seite)
//! abonniert die Ereignisse, setzt den Abspielkopf aus der Engine und gleicht die senkrechte
//! Scroll Position mit der Spurliste ab.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    Bounds, Context, EventEmitter, ExternalPaths, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, Pixels, Render, ScrollEvent, Styled, Window, div, px,
};
use rustdaw_model::{ClipId, Project, Tick, TrackId};

use super::canvas::{TimelineInput, timeline_canvas};
use super::geometry::{clamp_scroll_y, rows_view_h};
use super::input::{Hit, WHEEL_LINE_PX, Wheel, apply_wheel, hit_test, seek_tick, wheel_action};
use super::peaks::{PeakCache, PeakSource, PlaceholderPeaks};
use super::toolstrip::{ToolstripEvent, zoom_step};
use super::viewport::{DEFAULT_PX_PER_TICK, Snap, Viewport};
use crate::design::TRACK_ROW_H;
use crate::dnd::DragPayload;
use crate::song::import::{DropTarget, drop_target};
use crate::theme::Theme;

/// Ereignis der Zeitleiste an ihren Besitzer.
#[derive(Clone, Copy, Debug, PartialEq)]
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
    /// die Scroll Position wird neu geklemmt. Meldet kein Ereignis.
    pub fn set_project(&mut self, project: Arc<Project>, cx: &mut Context<Self>) {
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

    /// Wendet ein Ereignis der Werkzeugleiste an: Snap und Zoom gehören der Zeitleiste,
    /// das Werkzeug nicht (noch keine Werkzeuglogik).
    pub fn handle_toolstrip(&mut self, event: &ToolstripEvent, cx: &mut Context<Self>) {
        match *event {
            ToolstripEvent::Snap(snap) => self.set_snap(snap, cx),
            ToolstripEvent::Zoom(dir) => self.zoom(dir, cx),
            ToolstripEvent::Tool(_) => {}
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

    fn on_mouse_down(&mut self, event: &MouseDownEvent, cx: &mut Context<Self>) {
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
        };
        div()
            .relative()
            .size_full()
            .overflow_hidden()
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
                cx.listener(|this, event: &MouseDownEvent, _, cx| this.on_mouse_down(event, cx)),
            )
            .child(timeline_canvas(
                input,
                self.peaks.clone(),
                self.bounds.clone(),
            ))
    }
}
