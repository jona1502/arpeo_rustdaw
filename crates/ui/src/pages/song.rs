//! Song Seite: links die Spurliste, rechts die Fläche der Zeitleiste (kommt später).
//!
//! Die Seite besitzt das Projekt (ADR 0010). Änderungen der Spurliste (M, S, Rec) wendet sie
//! sofort an und meldet sie als [`SongEvent`], die Shell legt sie in ihre Historie.

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AppContext, Context, EventEmitter, Hsla, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use rustdaw_model::{Project, TrackId};

use crate::design::{INSERTS_W, RULER_H, TOOLSTRIP_H, TRACK_LIST_W, TRACK_NAME_W};
use crate::history::{AddTrackEdit, Edit, TrackFlag, TrackFlagEdit};
use crate::song::asset_peaks::AssetPeaks;
use crate::song::demo::demo_project;
use crate::song::import::{
    AssetTable, AudioProbe, DropTarget, ImportAudioEdit, ImportReport, NoProbe, plan_import,
    probe_files, target_rejects_audio,
};
use crate::song::send_track::new_send_edit;
use crate::song::track_list::{self, SlotWindow, toggle_edit};
use crate::theme::Theme;

/// Ereignis der Song Seite an die Shell.
#[derive(Clone, Debug, PartialEq)]
pub enum SongEvent {
    /// Die Seite hat ihr Projekt geändert. Der Edit ist schon angewendet, die Shell zeichnet
    /// ihn nur noch in der Historie auf.
    Edit(TrackFlagEdit),
    /// Die Seite hat eine Spur angelegt (Send Spur). Der Edit ist schon angewendet.
    AddTrack(Box<AddTrackEdit>),
    /// Die Seite hat Audio Dateien als Clips (und neue Spuren) angelegt. Der Edit ist schon
    /// angewendet, es ist ein einziger Schritt für die ganze Ablage.
    ImportAudio(Box<ImportAudioEdit>),
    /// Meldung für die Titelleiste, etwa das Ergebnis eines Imports.
    Status(String),
}

/// Die Song Seite mit Spurliste.
pub struct SongPage {
    theme: Theme,
    project: Project,
    insert_window: SlotWindow,
    send_window: SlotWindow,
    /// Vertikaler Scroll Zustand der Spurliste. Die Zeitleiste teilt ihn später, damit beide
    /// Spalten zusammen laufen.
    scroll: ScrollHandle,
    /// Die Audio Dateien des Projekts: Pfad, Dauer und grobe Spitzenwerte je [`AssetId`].
    ///
    /// [`AssetId`]: rustdaw_model::AssetId
    assets: Rc<RefCell<AssetTable>>,
    /// Liest abgelegte Dateien, die app speist sie ein. Vorgabe: liest nichts.
    probe: Arc<dyn AudioProbe>,
}

impl EventEmitter<SongEvent> for SongPage {}

impl SongPage {
    /// Song Seite im gegebenen Theme mit dem Demo Projekt.
    pub fn new(theme: Theme) -> Self {
        Self::with_project(demo_project(), theme)
    }

    /// Song Seite über einem eigenen Projekt.
    pub fn with_project(project: Project, theme: Theme) -> Self {
        Self {
            theme,
            assets: Rc::new(RefCell::new(AssetTable::seeded_from(&project))),
            probe: Arc::new(NoProbe),
            project,
            insert_window: SlotWindow::default(),
            send_window: SlotWindow::default(),
            scroll: ScrollHandle::new(),
        }
    }

    /// Das Projekt der Seite.
    pub fn project(&self) -> &Project {
        &self.project
    }

    /// Das Projekt zum Ändern, etwa für Undo und Redo der Shell. Wer es ändert, ruft danach
    /// `cx.notify()` auf.
    pub fn project_mut(&mut self) -> &mut Project {
        &mut self.project
    }

    /// Setzt die Leseschicht für abgelegte Audio Dateien (siehe [`AudioProbe`]).
    pub fn set_audio_probe(&mut self, probe: Arc<dyn AudioProbe>) {
        self.probe = probe;
    }

    /// Wellenform Quelle über den Audio Dateien der Seite. Die Zeitleiste bekommt sie mit
    /// `TimelineView::set_peak_source`, damit importierte Clips ihre echte Wellenform zeigen.
    pub fn asset_peaks(&self) -> AssetPeaks {
        AssetPeaks::new(self.assets.clone())
    }

    /// Legt aus abgelegten Dateien Clips an: je Datei einer, ab `target.tick`, auf der Zielspur
    /// und darunter, sonst auf neuen Audio Spuren. Die Dateien werden im Hintergrund gelesen,
    /// danach folgt ein einziger Edit ([`SongEvent::ImportAudio`]) und eine Meldung
    /// ([`SongEvent::Status`]). MIDI und Send Spuren lehnen die Ablage ab.
    pub fn import_files(
        &mut self,
        paths: Vec<PathBuf>,
        target: DropTarget,
        cx: &mut Context<Self>,
    ) {
        if paths.is_empty() {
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
        let reading = cx.background_spawn(async move { probe_files(probe.as_ref(), &paths) });
        cx.spawn(async move |this, cx| {
            let probed = reading.await;
            // Schlägt das fehl, ist die Seite weg und es gibt nichts mehr anzulegen.
            this.update(cx, |page, cx| page.finish_import(probed, target, cx))
                .ok();
        })
        .detach();
    }

    /// Zweiter Teil von [`SongPage::import_files`] im UI Thread: plant, wendet an, meldet.
    fn finish_import(
        &mut self,
        probed: Vec<crate::song::import::Probed>,
        target: DropTarget,
        cx: &mut Context<Self>,
    ) {
        let plan = plan_import(
            &mut self.project,
            &mut self.assets.borrow_mut(),
            &self.theme,
            probed,
            target,
        );
        if let Some(edit) = plan.edit {
            edit.apply_project(&mut self.project);
            cx.emit(SongEvent::ImportAudio(Box::new(edit)));
        }
        cx.emit(SongEvent::Status(plan.report.message()));
        cx.notify();
    }

    /// Der Scroll Zustand der Spurliste, damit die Zeitleiste ihn teilen kann.
    pub fn scroll_handle(&self) -> &ScrollHandle {
        &self.scroll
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

    /// Legt Mute, Solo oder Aufnahme einer Spur um: wendet den Edit an und meldet ihn.
    pub fn toggle_flag(&mut self, track: TrackId, flag: TrackFlag, cx: &mut Context<Self>) {
        let Some(edit) = toggle_edit(&self.project, track, flag) else {
            return;
        };
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::Edit(edit));
        cx.notify();
    }

    /// Legt eine neue Send Spur (Bus) unter den vorhandenen an: wendet den Edit an und meldet ihn.
    pub fn add_send_track(&mut self, cx: &mut Context<Self>) {
        let edit = new_send_edit(&mut self.project, &self.theme);
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::AddTrack(Box::new(edit)));
        cx.notify();
    }

    /// Wechselt das Theme und zeichnet neu.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }
}

impl Render for SongPage {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let border = Hsla::from(t.border);
        let header = track_list::header(&t, self.insert_window, self.send_window, cx);
        let rows = track_list::rows(&self.project, &t, self.insert_window, self.send_window, cx);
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
        let left = div()
            .relative()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(TRACK_LIST_W))
            .h_full()
            .bg(Hsla::from(t.surface))
            .border_r_1()
            .border_color(Hsla::from(t.border_strong))
            // Neben dem Lineal der Zeitleiste bleibt die Spurliste leer.
            .child(
                div()
                    .flex_none()
                    .h(px(RULER_H))
                    .bg(Hsla::from(t.ruler))
                    .border_b_1()
                    .border_color(border),
            )
            .child(header)
            .child(
                div()
                    .id("track-rows")
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows),
            )
            .child(
                div()
                    .absolute()
                    .top(px(RULER_H))
                    .bottom_0()
                    .left_0()
                    .w(px(TRACK_LIST_W))
                    .child(separator(TRACK_NAME_W - 1.0))
                    .child(separator(TRACK_NAME_W + INSERTS_W - 1.0)),
            );
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(Hsla::from(t.background))
            // Platz der Werkzeugleiste über die ganze Breite, sie kommt mit einer späteren Aufgabe.
            .child(
                div()
                    .flex_none()
                    .w_full()
                    .h(px(TOOLSTRIP_H))
                    .bg(Hsla::from(t.surface))
                    .border_b_1()
                    .border_color(border),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(left)
                    // Fläche der Zeitleiste.
                    .child(div().flex_1().h_full().bg(Hsla::from(t.background))),
            )
    }
}
