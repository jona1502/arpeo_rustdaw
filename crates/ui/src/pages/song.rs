//! Song Seite: oben die Werkzeugleiste, darunter links die Spurliste und rechts die Zeitleiste.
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

use std::sync::Arc;

use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, Hsla, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, Render, ScrollEvent, Styled, Subscription, Window, div, px,
};
use rustdaw_model::{ClipId, Project, Rgb, TrackId, TrackKind};
use rustdaw_protocol::Event;

use crate::design::{INSERTS_W, RULER_H, TRACK_LIST_W, TRACK_NAME_W};
use crate::history::{
    AddTrackEdit, Edit, ReplaceProjectEdit, SetTrackColorEdit, TrackFlag, TrackFlagEdit,
};
use crate::song::colors::set_color_edit;
use crate::song::demo::{demo_project, empty_project};
use crate::song::inserts::{self, ChipAction, EFFECTS, InsertEdit};
use crate::song::new_track::new_track_edit;
use crate::song::send_track::new_send_edit;
use crate::song::track_list::{self, SlotWindow, toggle_edit};
use crate::song::wiring::{
    SharedScroll, TRAILING_ROWS, clip_exists, ordered_project, playhead_from_event,
};
use crate::theme::Theme;
use crate::timeline::edit::ReplaceClipEdit;
use crate::timeline::input::WHEEL_LINE_PX;
use crate::timeline::toolstrip::{Toolstrip, ToolstripEvent};
use crate::timeline::view::{TimelineEvent, TimelineView};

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
    /// Die Seite hat einen Clip bearbeitet (verschoben, gekürzt, kopiert, gelöscht,
    /// dupliziert). Der Edit ist schon angewendet.
    ClipEdit(Box<ReplaceClipEdit>),
    /// Die Seite hat einen Insert Platz geändert (einsetzen, entfernen, Bypass, verschieben).
    /// Der Edit ist schon angewendet.
    Insert(Box<InsertEdit>),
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
    /// Werkzeugleiste über der ganzen Seite.
    toolstrip: Entity<Toolstrip>,
    /// Zeitleiste rechts neben der Spurliste.
    timeline: Entity<TimelineView>,
    /// Die eine Quelle der senkrechten Scroll Position von Spurliste und Zeitleiste.
    scroll: SharedScroll,
    /// Der gewählte Clip der Zeitleiste mit seiner Spur.
    selected: Option<(TrackId, ClipId)>,
    /// Offenes Menü an einem Insert Platz.
    insert_menu: Option<InsertMenu>,
    /// Die geöffnete Farbauswahl, höchstens eine.
    picker: Option<ColorPicker>,
    /// Fokus, den die nächste Zeichnung zurückgibt, nachdem die Farbauswahl geschlossen wurde.
    pending_focus: Option<FocusHandle>,
    /// Halten die Abos auf Werkzeugleiste und Zeitleiste am Leben.
    _subscriptions: [Subscription; 2],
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
        let timeline = cx.new(|cx| {
            let mut view = TimelineView::new(Arc::new(ordered_project(&project)), theme);
            view.set_extra_rows(TRAILING_ROWS, cx);
            view
        });
        let subscriptions = [
            cx.subscribe(&toolstrip, |page, _strip, event: &ToolstripEvent, cx| {
                page.on_toolstrip(event, cx)
            }),
            cx.subscribe(&timeline, |page, _timeline, event: &TimelineEvent, cx| {
                page.on_timeline(event, cx)
            }),
        ];
        Self {
            theme,
            project,
            insert_window: SlotWindow::default(),
            send_window: SlotWindow::default(),
            toolstrip,
            timeline,
            scroll: SharedScroll::default(),
            insert_menu: None,
            selected: None,
            picker: None,
            pending_focus: None,
            _subscriptions: subscriptions,
        }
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

    /// Das Projekt hat sich geändert: gibt der Zeitleiste den neuen Stand, übernimmt deren
    /// neu geklemmte Scroll Position, verwirft eine Auswahl, die es nicht mehr gibt, und
    /// zeichnet die Seite neu.
    pub fn project_edited(&mut self, cx: &mut Context<Self>) {
        let snapshot = Arc::new(ordered_project(&self.project));
        self.timeline
            .update(cx, |timeline, cx| timeline.set_project(snapshot, cx));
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

    /// Der gewählte Clip mit seiner Spur, `None` ohne Auswahl.
    pub fn selected(&self) -> Option<(TrackId, ClipId)> {
        self.selected
    }

    /// Senkrechte Scroll Position von Spurliste und Zeitleiste in Pixeln.
    pub fn scroll_y(&self) -> f32 {
        self.scroll.y()
    }

    /// Führt den Abspielkopf der Zeitleiste mit den Ereignissen der Engine nach. Das Ereignis
    /// zählt auch, wenn die Beat Seite zu sehen ist, so steht der Kopf beim Zurückwechseln
    /// richtig.
    pub fn apply_engine_events(&mut self, events: &[Event], cx: &mut Context<Self>) {
        if let Some(tick) = events.iter().rev().find_map(playhead_from_event) {
            self.timeline
                .update(cx, |timeline, cx| timeline.set_playhead(tick, cx));
        }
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
        self.project_edited(cx);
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
        self.drop_picker();
        if let Some(edit) = set_color_edit(&self.project, track, color) {
            edit.apply_project(&mut self.project);
            cx.emit(SongEvent::SetColor(Box::new(edit)));
        }
        self.project_edited(cx);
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
        self.project_edited(cx);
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

    /// Schließt die Farbauswahl und merkt vor, den Fokus zurückzugeben.
    fn drop_picker(&mut self) {
        if let Some(picker) = self.picker.take() {
            self.pending_focus = picker.restore;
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
    }

    /// Ereignisse der Zeitleiste: Klick ins Lineal, Auswahl und senkrechtes Scrollen.
    fn on_timeline(&mut self, event: &TimelineEvent, cx: &mut Context<Self>) {
        match event {
            // Die Engine kennt noch kein Springen, der Kopf wandert nur in der Anzeige. Der
            // nächste Ereignis der Engine setzt ihn wieder.
            TimelineEvent::Seek(tick) => self
                .timeline
                .update(cx, |timeline, cx| timeline.set_playhead(*tick, cx)),
            TimelineEvent::Select(selection) => self.selected = *selection,
            // Die Zeitleiste steht schon dort, nur die Spurliste muss folgen.
            TimelineEvent::ScrollYChanged(y) => {
                if self.scroll.from_timeline(*y) {
                    cx.notify();
                }
            }
            TimelineEvent::ViewportChanged(_) => {}
            // Die Zeitleiste hat die Kennung des neuen Clips aus ihrer Kopie vergeben, der
            // Zähler des Projekts muss daran vorbei. Danach gilt der Edit wie jeder andere.
            TimelineEvent::Edit(edit) => {
                edit.reserve_ids(&mut self.project);
                edit.apply_project(&mut self.project);
                cx.emit(SongEvent::ClipEdit(edit.clone()));
                self.project_edited(cx);
            }
        }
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
            .on_scroll(
                cx.listener(|page, event: &ScrollEvent, _window, cx| page.on_list_wheel(event, cx)),
            )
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
            // Die Zeilen liegen in einem Rahmen, der sie abschneidet. Die Scroll Position kommt
            // aus der Seite und nicht aus gpui, damit die Zeitleiste dieselbe nutzt.
            .child(
                div().flex_1().min_h_0().overflow_hidden().child(
                    div()
                        .relative()
                        .top(px(-self.scroll.y()))
                        .flex()
                        .flex_col()
                        .flex_none()
                        .children(rows),
                ),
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
            // Werkzeugleiste über die ganze Breite.
            .children(menu)
            .child(self.toolstrip.clone())
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(left)
                    // Die Zeitleiste füllt den Rest. Ihre Zeilen beginnen auf derselben Höhe wie
                    // die der Spurliste, siehe `song::wiring::LIST_ROWS_TOP`.
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .bg(Hsla::from(t.background))
                            .child(self.timeline.clone()),
                    ),
            )
    }
}
