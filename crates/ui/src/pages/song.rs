//! Song Seite: links die Spurliste, rechts die Fläche der Zeitleiste (kommt später).
//!
//! Die Seite besitzt das Projekt (ADR 0010). Änderungen der Spurliste (M, S, Rec) wendet sie
//! sofort an und meldet sie als [`SongEvent`], die Shell legt sie in ihre Historie.

use gpui::{
    Context, EventEmitter, Hsla, InteractiveElement, IntoElement, ParentElement, Render,
    ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use rustdaw_model::{Project, TrackId};

use crate::design::{INSERTS_W, RULER_H, TOOLSTRIP_H, TRACK_LIST_W, TRACK_NAME_W};
use crate::history::{AddTrackEdit, Edit, TrackFlag, TrackFlagEdit};
use crate::song::demo::demo_project;
use crate::song::send_overlay::SendsView;
use crate::song::send_track::new_send_edit;
use crate::song::sends::{AddSendTrackEdit, SetSendEdit};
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
    /// Die Seite hat einen Send geändert (anlegen, ändern, entfernen). Schon angewendet.
    SetSend(SetSendEdit),
    /// Die Seite hat eine Send Spur samt Send angelegt, ein Schritt. Schon angewendet.
    AddSendTrack(Box<AddSendTrackEdit>),
}

/// Die Song Seite mit Spurliste.
pub struct SongPage {
    pub(crate) theme: Theme,
    pub(crate) project: Project,
    insert_window: SlotWindow,
    send_window: SlotWindow,
    /// Vertikaler Scroll Zustand der Spurliste. Die Zeitleiste teilt ihn später, damit beide
    /// Spalten zusammen laufen.
    scroll: ScrollHandle,
    /// Menüs und Send Fenster an den Send Feldern der Spurliste.
    pub(crate) sends: SendsView,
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
            project,
            insert_window: SlotWindow::default(),
            send_window: SlotWindow::default(),
            scroll: ScrollHandle::new(),
            sends: SendsView::default(),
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_send_overlay(window, cx);
        let send_ui = self.sends.ui();
        let t = self.theme;
        let border = Hsla::from(t.border);
        let header = track_list::header(&t, self.insert_window, self.send_window, cx);
        let rows = track_list::rows(
            &self.project,
            &t,
            self.insert_window,
            self.send_window,
            &send_ui,
            cx,
        );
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
            .children(self.send_overlay(window, cx))
    }
}
