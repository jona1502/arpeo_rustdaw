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

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AppContext, Context, Entity, EventEmitter, Hsla, InteractiveElement, IntoElement,
    ParentElement, Pixels, Point, Render, ScrollEvent, Styled, Subscription, Window, div, px,
};
use rustdaw_model::{ClipId, Project, TrackId};
use rustdaw_protocol::Event;

use crate::design::{INSERTS_W, RULER_H, TRACK_LIST_W, TRACK_NAME_W};
use crate::history::{AddTrackEdit, Edit, TrackFlag, TrackFlagEdit};
use crate::song::asset_peaks::AssetPeaks;
use crate::song::demo::demo_project;
use crate::song::import::{
    AssetTable, AudioProbe, DropTarget, ImportAudioEdit, ImportReport, NoProbe, plan_import,
    probe_files, target_rejects_audio,
};
use crate::song::inserts::{self, ChipAction, EFFECTS, InsertEdit};
use crate::song::send_track::new_send_edit;
use crate::song::track_list::{self, SlotWindow, toggle_edit};
use crate::song::wiring::{
    SharedScroll, TRAILING_ROWS, clip_exists, ordered_project, playhead_from_event,
};
use crate::theme::Theme;
use crate::timeline::edit::ReplaceClipEdit;
use crate::timeline::input::WHEEL_LINE_PX;
use crate::timeline::toolstrip::{Toolstrip, ToolstripEvent};
use crate::timeline::view::{FilesDropped, TimelineEvent, TimelineView};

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
    /// Die Seite hat einen Clip bearbeitet (verschoben, gekürzt, kopiert, gelöscht,
    /// dupliziert). Der Edit ist schon angewendet.
    ClipEdit(Box<ReplaceClipEdit>),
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
    /// Werkzeugleiste über der ganzen Seite.
    toolstrip: Entity<Toolstrip>,
    /// Zeitleiste rechts neben der Spurliste.
    timeline: Entity<TimelineView>,
    /// Die eine Quelle der senkrechten Scroll Position von Spurliste und Zeitleiste.
    scroll: SharedScroll,
    /// Der gewählte Clip der Zeitleiste mit seiner Spur.
    /// Offenes Menü an einem Insert Platz.
    insert_menu: Option<InsertMenu>,
    selected: Option<(TrackId, ClipId)>,
    /// Die Audio Dateien des Projekts: Pfad, Dauer und grobe Spitzenwerte je [`AssetId`].
    ///
    /// [`AssetId`]: rustdaw_model::AssetId
    assets: Rc<RefCell<AssetTable>>,
    /// Liest abgelegte Dateien, die app speist sie ein. Vorgabe: liest nichts.
    probe: Arc<dyn AudioProbe>,
    /// Halten die Abos auf Werkzeugleiste und Zeitleiste am Leben.
    _subscriptions: [Subscription; 3],
}

impl EventEmitter<SongEvent> for SongPage {}

impl SongPage {
    /// Song Seite im gegebenen Theme mit dem Demo Projekt.
    pub fn new(theme: Theme, cx: &mut Context<Self>) -> Self {
        Self::with_project(demo_project(), theme, cx)
    }

    /// Song Seite über einem eigenen Projekt.
    pub fn with_project(project: Project, theme: Theme, cx: &mut Context<Self>) -> Self {
        let toolstrip = cx.new(|_| Toolstrip::new(theme));
        let assets = Rc::new(RefCell::new(AssetTable::seeded_from(&project)));
        let timeline = cx.new(|cx| {
            let mut view = TimelineView::new(Arc::new(ordered_project(&project)), theme);
            view.set_extra_rows(TRAILING_ROWS, cx);
            // Importierte Clips zeigen die Wellenform ihrer Datei.
            view.set_peak_source(Box::new(AssetPeaks::new(assets.clone())), cx);
            view
        });
        let subscriptions = [
            cx.subscribe(&toolstrip, |page, _strip, event: &ToolstripEvent, cx| {
                page.on_toolstrip(event, cx)
            }),
            cx.subscribe(&timeline, |page, _timeline, event: &TimelineEvent, cx| {
                page.on_timeline(event, cx)
            }),
            cx.subscribe(&timeline, |page, _timeline, drop: &FilesDropped, cx| {
                page.import_files(drop.paths.clone(), drop.target, cx)
            }),
        ];
        Self {
            theme,
            assets,
            probe: Arc::new(NoProbe),
            project,
            insert_window: SlotWindow::default(),
            send_window: SlotWindow::default(),
            toolstrip,
            timeline,
            scroll: SharedScroll::default(),
            insert_menu: None,
            selected: None,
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

    /// Setzt die Leseschicht für abgelegte Audio Dateien (siehe [`AudioProbe`]).
    pub fn set_audio_probe(&mut self, probe: Arc<dyn AudioProbe>) {
        self.probe = probe;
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
        self.project_edited(cx);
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
