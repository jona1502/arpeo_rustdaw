//! Song Seite: links die Spurliste, rechts die Fläche der Zeitleiste (kommt später).
//!
//! Die Seite besitzt das Projekt (ADR 0010). Änderungen der Spurliste (M, S, Rec) wendet sie
//! sofort an und meldet sie als [`SongEvent`], die Shell legt sie in ihre Historie.

use gpui::{
    Context, EventEmitter, Hsla, InteractiveElement, IntoElement, ParentElement, Pixels, Point,
    Render, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use rustdaw_model::{Project, TrackId};

use crate::design::{INSERTS_W, RULER_H, TOOLSTRIP_H, TRACK_LIST_W, TRACK_NAME_W};
use crate::history::{AddTrackEdit, Edit, TrackFlag, TrackFlagEdit};
use crate::song::demo::demo_project;
use crate::song::inserts::{self, ChipAction, EFFECTS, InsertEdit};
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
    /// Die Seite hat einen Insert Platz geändert (einsetzen, entfernen, Bypass, verschieben).
    /// Der Edit ist schon angewendet.
    Insert(Box<InsertEdit>),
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
    theme: Theme,
    project: Project,
    insert_window: SlotWindow,
    send_window: SlotWindow,
    /// Vertikaler Scroll Zustand der Spurliste. Die Zeitleiste teilt ihn später, damit beide
    /// Spalten zusammen laufen.
    scroll: ScrollHandle,
    /// Offenes Menü an einem Insert Platz.
    insert_menu: Option<InsertMenu>,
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
            insert_menu: None,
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

    /// Öffnet das Menü am Insert Platz `slot` der Spur an der Stelle `at`.
    pub fn open_insert_menu(
        &mut self,
        track: TrackId,
        slot: usize,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.insert_menu = Some(InsertMenu { track, slot, at });
        cx.notify();
    }

    /// Schließt das Insert Menü.
    pub fn close_insert_menu(&mut self, cx: &mut Context<Self>) {
        if self.insert_menu.take().is_some() {
            cx.notify();
        }
    }

    /// Setzt den Effekt `effect` (Index in [`EFFECTS`]) in den Platz des offenen Menüs.
    ///
    /// Der Platz ist der angeklickte: Plus Felder stehen an ihrem Platz, ein Aufrücken nach
    /// links gäbe es nur auf Kosten der Reihenfolge der Kette.
    pub fn pick_effect(&mut self, effect: usize, cx: &mut Context<Self>) {
        let menu = self.insert_menu.take();
        cx.notify();
        let (Some(menu), Some(effect)) = (menu, EFFECTS.get(effect)) else {
            return;
        };
        if let Some(edit) = inserts::insert_edit(&self.project, menu.track, menu.slot, effect) {
            self.apply_insert(InsertEdit::Set(edit), cx);
        }
    }

    /// Führt die Aktion `action` am Platz des offenen Menüs aus.
    pub fn chip_action(&mut self, action: ChipAction, cx: &mut Context<Self>) {
        let menu = self.insert_menu.take();
        cx.notify();
        let Some(menu) = menu else { return };
        if let Some(edit) = inserts::action_edit(&self.project, menu.track, menu.slot, action) {
            self.apply_insert(edit, cx);
        }
    }

    /// Wendet einen Insert Edit an und meldet ihn.
    fn apply_insert(&mut self, edit: InsertEdit, cx: &mut Context<Self>) {
        match &edit {
            InsertEdit::Set(e) => e.apply_project(&mut self.project),
            InsertEdit::Move(e) => e.apply_project(&mut self.project),
        }
        cx.emit(SongEvent::Insert(Box::new(edit)));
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
        let menu = self
            .insert_menu
            .and_then(|m| track_list::insert_menu(&self.project, &m, &t, cx));
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(Hsla::from(t.background))
            .children(menu)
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
