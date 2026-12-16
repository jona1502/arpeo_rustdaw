//! Song Seite: links die Spurliste, rechts die Fläche der Zeitleiste (kommt später).
//!
//! Die Seite besitzt das Projekt (ADR 0010). Änderungen der Spurliste (M, S, Rec) wendet sie
//! sofort an und meldet sie als [`SongEvent`], die Shell legt sie in ihre Historie.

use gpui::{
    Context, EventEmitter, FocusHandle, Hsla, InteractiveElement, IntoElement, ParentElement,
    Render, ScrollHandle, StatefulInteractiveElement, Styled, Window, div, px,
};
use rustdaw_model::{Project, Rgb, TrackId, TrackKind};

use crate::design::{INSERTS_W, RULER_H, TOOLSTRIP_H, TRACK_LIST_W, TRACK_NAME_W};
use crate::history::{
    AddTrackEdit, Edit, ReplaceProjectEdit, SetTrackColorEdit, TrackFlag, TrackFlagEdit,
};
use crate::song::colors::set_color_edit;
use crate::song::demo::{demo_project, empty_project};
use crate::song::new_track::new_track_edit;
use crate::song::send_track::new_send_edit;
use crate::song::track_list::{self, SlotWindow, toggle_edit};
use crate::theme::Theme;

/// Ereignis der Song Seite an die Shell.
#[derive(Clone, Debug, PartialEq)]
pub enum SongEvent {
    /// Die Seite hat ihr Projekt geändert. Der Edit ist schon angewendet, die Shell zeichnet
    /// ihn nur noch in der Historie auf.
    Edit(TrackFlagEdit),
    /// Die Seite hat eine Spur angelegt (Audio, MIDI oder Send). Der Edit ist schon angewendet.
    AddTrack(Box<AddTrackEdit>),
    /// Die Seite hat die Farbe einer Spur geändert, eventuell mit Tausch. Der Edit ist schon
    /// angewendet.
    SetColor(Box<SetTrackColorEdit>),
    /// Die Seite hat das ganze Projekt ersetzt (Demo laden). Der Edit ist schon angewendet.
    ReplaceProject(Box<ReplaceProjectEdit>),
}

/// Die offene Farbauswahl einer Spur.
struct ColorPicker {
    /// Die Spur, deren Farbe gewählt wird.
    track: TrackId,
    /// Fokus der Auswahl, damit Escape sie schließen kann.
    focus: FocusHandle,
    /// Was vor dem Öffnen den Fokus hatte (die Shell). Beim Schließen bekommt es ihn zurück,
    /// sonst wären die Kürzel der Shell tot, bis der Nutzer irgendwo klickt.
    restore: Option<FocusHandle>,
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
    /// Die geöffnete Farbauswahl, höchstens eine.
    picker: Option<ColorPicker>,
    /// Fokus, den die nächste Zeichnung zurückgibt, nachdem die Farbauswahl geschlossen wurde.
    pending_focus: Option<FocusHandle>,
}

impl EventEmitter<SongEvent> for SongPage {}

impl SongPage {
    /// Song Seite im gegebenen Theme mit dem leeren Projekt (siehe [`empty_project`]). Das Demo
    /// Projekt lädt der Befehl "Demo Projekt laden".
    pub fn new(theme: Theme) -> Self {
        Self::with_project(empty_project(), theme)
    }

    /// Song Seite über einem eigenen Projekt.
    pub fn with_project(project: Project, theme: Theme) -> Self {
        Self {
            theme,
            project,
            insert_window: SlotWindow::default(),
            send_window: SlotWindow::default(),
            scroll: ScrollHandle::new(),
            picker: None,
            pending_focus: None,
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

    /// Legt eine neue Spur der Art `kind` hinter der letzten normalen Spur an (Bus kommt wie
    /// bei [`SongPage::add_send_track`] ans Ende): wendet den Edit an und meldet ihn.
    pub fn add_track(&mut self, kind: TrackKind, cx: &mut Context<Self>) {
        let edit = new_track_edit(&mut self.project, kind, &self.theme);
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::AddTrack(Box::new(edit)));
        cx.notify();
    }

    /// Setzt die Farbe einer Spur und schließt die Farbauswahl. Trägt eine andere Spur die
    /// Farbe schon, tauschen beide. Ändert sich nichts (gleiche Farbe, Spur fehlt), gibt es
    /// keinen Edit.
    pub fn set_track_color(&mut self, track: TrackId, color: Rgb, cx: &mut Context<Self>) {
        self.drop_picker();
        if let Some(edit) = set_color_edit(&self.project, track, color) {
            edit.apply_project(&mut self.project);
            cx.emit(SongEvent::SetColor(Box::new(edit)));
        }
        cx.notify();
    }

    /// Ersetzt das Projekt durch das Demo Projekt "Night Passage". Das ist ein Edit, Undo
    /// bringt das bisherige Projekt zurück.
    pub fn load_demo(&mut self, cx: &mut Context<Self>) {
        self.drop_picker();
        let edit = ReplaceProjectEdit {
            label: "Demo Projekt laden".to_string(),
            old: Box::new(self.project.clone()),
            new: Box::new(demo_project()),
        };
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::ReplaceProject(Box::new(edit)));
        cx.notify();
    }

    /// Die Spur, deren Farbauswahl offen ist.
    pub fn color_picker(&self) -> Option<TrackId> {
        self.picker.as_ref().map(|p| p.track)
    }

    /// Der Fokus der offenen Farbauswahl, an den die Ansicht ihr Popover bindet.
    pub fn picker_focus(&self) -> Option<&FocusHandle> {
        self.picker.as_ref().map(|p| &p.focus)
    }

    /// Öffnet die Farbauswahl der Spur mit Fokus darin, oder schließt sie, wenn sie dieser
    /// Spur schon offen ist. Eine Auswahl einer anderen Spur wird ersetzt.
    pub fn toggle_color_picker(
        &mut self,
        track: TrackId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.color_picker() == Some(track) {
            self.drop_picker();
        } else {
            let restore = window.focused(cx);
            let focus = cx.focus_handle();
            window.focus(&focus, cx);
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
        if self.picker.is_some() {
            self.drop_picker();
            cx.notify();
        }
    }

    /// Schließt die Farbauswahl und merkt vor, den Fokus zurückzugeben.
    fn drop_picker(&mut self) {
        if let Some(picker) = self.picker.take() {
            self.pending_focus = picker.restore;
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
        if let Some(focus) = self.pending_focus.take() {
            window.focus(&focus, cx);
        }
        let t = self.theme;
        let border = Hsla::from(t.border);
        let header = track_list::header(&t, self.insert_window, self.send_window, cx);
        let picker = self.picker.as_ref().map(|p| (p.track, &p.focus));
        let rows = track_list::rows(
            &self.project,
            &t,
            self.insert_window,
            self.send_window,
            picker,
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
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_page_starts_with_the_empty_project() {
        let page = SongPage::new(Theme::dark());
        assert_eq!(page.project().name, "Neues Projekt");
        assert!(page.project().tracks.is_empty());
    }
}
