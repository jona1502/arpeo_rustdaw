//! Song Seite: links die Spurliste, rechts die Fläche der Zeitleiste (kommt später).
//!
//! Die Seite besitzt das Projekt (ADR 0010). Änderungen der Spurliste (M, S, Rec) wendet sie
//! sofort an und meldet sie als [`SongEvent`], die Shell legt sie in ihre Historie.

use gpui::{
    Context, EventEmitter, FocusHandle, Hsla, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseMoveEvent, ParentElement, Pixels, Point, Render, ScrollHandle,
    StatefulInteractiveElement, Styled, Window, div, px,
};
use rustdaw_model::{Project, TrackId};

use crate::design::{INSERTS_W, RULER_H, TOOLSTRIP_H, TRACK_LIST_W, TRACK_NAME_W, TRACK_ROW_H};
use crate::history::{AddTrackEdit, Edit, TrackFlag, TrackFlagEdit};
use crate::song::demo::demo_project;
use crate::song::send_track::new_send_edit;
use crate::song::track_list::{self, SlotWindow, toggle_edit};
use crate::song::track_manage_view::{self, RowUi};
use crate::song::track_ops::{
    NameInput, TrackDrag, TrackManageEdit, TrackMenuItem, delete_edit, duplicate_edit,
    first_unused_color, rename_edit, selection_after_delete, theme_palette,
};
use crate::theme::Theme;

/// Ereignis der Song Seite an die Shell.
#[derive(Clone, Debug, PartialEq)]
pub enum SongEvent {
    /// Die Seite hat ihr Projekt geändert. Der Edit ist schon angewendet, die Shell zeichnet
    /// ihn nur noch in der Historie auf.
    Edit(TrackFlagEdit),
    /// Die Seite hat eine Spur angelegt (Send Spur). Der Edit ist schon angewendet.
    AddTrack(Box<AddTrackEdit>),
    /// Die Seite hat eine Spur umbenannt, gelöscht, dupliziert oder verschoben. Der Edit ist
    /// schon angewendet.
    Manage(Box<TrackManageEdit>),
}

/// Eine laufende Namenseingabe am Ort.
struct Renaming {
    track: TrackId,
    input: NameInput,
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
    /// Die gewählte Spur (Klick auf den Spurkopf).
    selected: Option<TrackId>,
    /// Die Spur, deren Name gerade geändert wird.
    rename: Option<Renaming>,
    /// Fokus des Eingabefelds, entsteht beim ersten Umbenennen.
    rename_focus: Option<FocusHandle>,
    /// Das Eingabefeld soll beim nächsten Zeichnen den Fokus nehmen.
    focus_pending: bool,
    /// Wer den Fokus vor der Eingabe hatte, dorthin geht er danach zurück.
    restore_focus: Option<FocusHandle>,
    /// Die Eingabe ist zu Ende, der Fokus soll beim nächsten Zeichnen zurück.
    release_focus: bool,
    /// Offenes Kontextmenü: Spur und Stelle im Fenster.
    menu: Option<(TrackId, Point<Pixels>)>,
    /// Laufendes Ziehen eines Spurkopfs.
    drag: Option<TrackDrag>,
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
            selected: None,
            rename: None,
            rename_focus: None,
            focus_pending: false,
            restore_focus: None,
            release_focus: false,
            menu: None,
            drag: None,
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

    /// Die gewählte Spur. Eine Spur, die es nicht mehr gibt (etwa nach Undo), gilt nicht.
    pub fn selected_track(&self) -> Option<TrackId> {
        self.selected.filter(|id| self.project.track(*id).is_some())
    }

    /// Wählt eine Spur oder hebt die Auswahl auf.
    pub fn select_track(&mut self, track: Option<TrackId>, cx: &mut Context<Self>) {
        if self.selected != track {
            self.selected = track;
            cx.notify();
        }
    }

    /// Wendet einen Edit der Spurverwaltung an und meldet ihn.
    fn apply_manage(&mut self, edit: TrackManageEdit, cx: &mut Context<Self>) {
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::Manage(Box::new(edit)));
        cx.notify();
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
        self.selected = Some(track);
        self.menu = None;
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
        match k.key.as_str() {
            "enter" => self.commit_rename(cx),
            "escape" => self.cancel_rename(cx),
            "backspace" => {
                if let Some(renaming) = &mut self.rename {
                    renaming.input.backspace();
                }
                cx.notify();
            }
            _ => {
                if !(m.control || m.alt || m.platform)
                    && let Some(text) = &k.key_char
                {
                    self.type_text(text, cx);
                }
            }
        }
    }

    /// Benennt die gewählte Spur um (Befehl `track.rename`, F2).
    pub fn rename_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.selected_track() {
            self.begin_rename(id, cx);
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
        if self.selected == Some(track) {
            self.selected = next;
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
        let color = first_unused_color(&self.project, &theme_palette(&self.theme));
        let Some(edit) = duplicate_edit(&mut self.project, track, color) else {
            return;
        };
        self.selected = Some(edit.track.id);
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
        self.selected = Some(track);
        self.menu = Some((track, at));
        self.drag = None;
        cx.notify();
    }

    /// Schließt das Kontextmenü.
    pub(crate) fn close_menu(&mut self, cx: &mut Context<Self>) {
        if self.menu.take().is_some() {
            cx.notify();
        }
    }

    /// Führt den gewählten Menüeintrag auf der Spur des Menüs aus.
    pub(crate) fn pick_menu_item(&mut self, item: TrackMenuItem, cx: &mut Context<Self>) {
        let Some((track, _)) = self.menu.take() else {
            return;
        };
        match item {
            TrackMenuItem::Rename => self.begin_rename(track, cx),
            TrackMenuItem::Duplicate => self.duplicate_track(track, cx),
            TrackMenuItem::Delete => self.delete_track(track, cx),
        }
        cx.notify();
    }

    /// Greift den Spurkopf bei Höhe `y` (Fenster): wählt die Spur, ob gezogen wird, zeigt sich
    /// erst bei der Bewegung.
    pub(crate) fn begin_drag(&mut self, track: TrackId, y: f32, cx: &mut Context<Self>) {
        self.selected = Some(track);
        self.drag = Some(TrackDrag::new(track, y));
        cx.notify();
    }

    /// Die Maus bewegt sich: führt ein laufendes Ziehen nach.
    fn drag_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        let Some(mut drag) = self.drag else {
            return;
        };
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde außerhalb losgelassen.
            self.drag = None;
            cx.notify();
            return;
        }
        let content_y = f32::from(event.position.y - self.scroll.bounds().origin.y)
            - f32::from(self.scroll.offset().y);
        drag.update(
            &self.project,
            f32::from(event.position.y),
            content_y,
            TRACK_ROW_H,
        );
        self.drag = Some(drag);
        cx.notify();
    }

    /// Die Maustaste ist oben: ein aktives Ziehen setzt die Spur um.
    fn drag_end(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        if let Some(edit) = drag.finish(&self.project) {
            self.apply_manage(TrackManageEdit::Move(edit), cx);
        } else {
            cx.notify();
        }
    }

    /// Wechselt das Theme und zeichnet neu.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }
}

impl Render for SongPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
        let header = track_list::header(&t, self.insert_window, self.send_window, cx);
        let ui = RowUi {
            selected: self.selected_track(),
            rename: self
                .rename
                .as_ref()
                .zip(self.rename_focus.as_ref())
                .map(|(r, focus)| (r.track, r.input.text(), focus)),
        };
        let rows = track_list::rows_with_ui(
            &self.project,
            &t,
            self.insert_window,
            self.send_window,
            &ui,
            cx,
        );
        let marker = self
            .drag
            .filter(TrackDrag::is_active)
            .map(|d| track_manage_view::drop_marker(d.gap(), &t));
        let menu = self
            .menu
            .map(|(_, at)| track_manage_view::context_menu(at, &t, cx));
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
                    .relative()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(rows)
                    .children(marker),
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
            .on_mouse_move(cx.listener(|page, event, _, cx| page.drag_move(event, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|page, _, _, cx| page.drag_end(cx)),
            )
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
            .children(menu)
    }
}
