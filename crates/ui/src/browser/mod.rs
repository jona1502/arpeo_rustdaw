//! Browser in der linken Seitenleiste: abgelegte Audio und MIDI Dateien und ein Ordnerbaum.
//!
//! Die Dateien werden nur gelistet, nicht geladen, analysiert oder abgespielt. Eine Datei
//! lässt sich als `DragPayload::Files` in die Zeitleiste ziehen, wie vom Desktop.

use std::path::{Path, PathBuf};
use std::rc::Rc;

pub mod favorites;
pub mod nav;
pub mod tree;

use favorites::{AddResult, FavAction, action_for, place_label};
use nav::{Item, Selection, Step};
use tree::{RowKind, TreeState, default_places, name_matches};

use gpui::{
    App, ClickEvent, Context, ExternalPaths, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Pixels, Point, Render, ScrollHandle,
    SharedString, StatefulInteractiveElement, Styled, Window, anchored, deferred, div,
    prelude::FluentBuilder, px,
};

use crate::assets::{Icon, icon};
use crate::dnd::{DragPayload, DropZone, accepts, drop_message, is_song_file};
use crate::fxdrop::{self, FxDrag, FxSource};
use crate::prefs::{MemoryPreferences, Preferences};
use crate::song::effect_folders::{Folders, Row as FxRow, RowId, RowKind as FxRowKind};
use crate::song::effect_menu::chevron;
use crate::song::plugin_choice::Choice;
use crate::theme::Theme;
use crate::widgets::caret::typed;
use crate::widgets::floating::Floating;

/// Ergebnis eines Hinzufügens von Dateien zum Browser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AddOutcome {
    /// Neu in die Liste aufgenommene Dateien.
    pub added: usize,
    /// Dateien, die schon in der Liste standen.
    pub duplicates: usize,
    /// Verworfene Dateien, weder Audio noch MIDI.
    pub ignored: usize,
}

impl AddOutcome {
    /// Alle angenommenen Dateien, neue wie doppelte.
    pub fn dropped(&self) -> usize {
        self.added + self.duplicates
    }
}

/// Zustand des Browsers ohne gpui.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct BrowserState {
    files: Vec<PathBuf>,
}

impl BrowserState {
    /// Leerer Browser.
    pub fn new() -> Self {
        Self::default()
    }

    /// Die gelisteten Dateien in der Reihenfolge, in der sie hinzukamen.
    pub fn files(&self) -> &[PathBuf] {
        &self.files
    }

    /// Ob noch nichts abgelegt wurde.
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// Nimmt Audio und MIDI Dateien auf, übergeht Doppelte und zählt, was verworfen wurde.
    pub fn add(&mut self, paths: &[PathBuf]) -> AddOutcome {
        let mut out = AddOutcome::default();
        for path in paths {
            if !is_song_file(path) {
                out.ignored += 1;
            } else if self.files.contains(path) {
                out.duplicates += 1;
            } else {
                self.files.push(path.clone());
                out.added += 1;
            }
        }
        out
    }

    /// Der Anzeigename eines Eintrags: nur der Dateiname.
    pub fn display_name(path: &Path) -> String {
        path.file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned()
    }
}

/// Einrückung pro Ebene im Baum in Pixeln.
const INDENT: f32 = 14.0;

/// Meldung nach einem Drop, der Ordner enthielt: Ordner werden zu Orten, Dateien wie bisher gezählt.
///
/// `folders` sind die neu angelegten Orte, `dropped` und `ignored` zählen wie bei [`drop_message`].
pub fn folder_message(folders: usize, dropped: usize, ignored: usize) -> String {
    if folders == 0 {
        return drop_message(dropped, ignored);
    }
    let places = if folders == 1 {
        "1 Ordner als Ort hinzugefügt".to_string()
    } else {
        format!("{folders} Ordner als Orte hinzugefügt")
    };
    if dropped == 0 && ignored == 0 {
        places
    } else {
        format!("{places}, {}", drop_message(dropped, ignored))
    }
}

/// Meldung für die Statusleiste, die der Browser nach einem Drop ausgibt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StatusMessage(pub String);

/// Ein Effekt soll in die gewählte Spur (Doppelklick oder Eingabe), Index in
/// [`crate::song::plugin_choice`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PickEffect(pub usize);

/// Kleines Vorschau Element, das beim Ziehen am Mauszeiger hängt.
struct DragPreview {
    label: SharedString,
    theme: Theme,
}

impl Render for DragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .px_2()
            .py_1()
            .text_sm()
            .bg(Hsla::from(t.accent))
            .text_color(Hsla::from(t.background))
            .child(self.label.clone())
    }
}

/// Überschrift eines Abschnitts im Browser.
fn section_title(label: &'static str, t: Theme) -> impl IntoElement {
    div()
        .text_xs()
        .text_color(Hsla::from(t.text_muted))
        .child(label)
}

/// Zeile für Ordner und Effekte, `depth` rückt sie ein.
fn effect_line(id: String, depth: usize, selected: bool, t: Theme) -> gpui::Stateful<gpui::Div> {
    let selector = id.clone();
    div()
        .id(id)
        .debug_selector(move || selector)
        .flex()
        .items_center()
        .gap_1()
        .pr_1()
        .pl(px(INDENT * depth as f32))
        .text_sm()
        .map(|d| {
            if selected {
                d.bg(Hsla::from(t.accent))
                    .text_color(Hsla::from(t.on_accent))
            } else {
                d.hover(|s| s.bg(Hsla::from(t.background)))
            }
        })
}

/// Eine ziehbare Zeile für einen Effekt oder ein Plugin: auf Spurkopf, Kanalzug, Master oder
/// Insert Platz ablegen.
fn effect_row(
    index: usize,
    depth: usize,
    effect: &Choice,
    selected: bool,
    t: Theme,
) -> gpui::Stateful<gpui::Div> {
    let drag = FxDrag {
        source: FxSource::Kind(index),
        label: effect.short(),
    };
    let muted = Hsla::from(if selected { t.on_accent } else { t.text_muted });
    let row = effect_line(format!("browser-effect-{index}"), depth.max(1), selected, t)
        .cursor_grab()
        .child(div().flex_none().child(effect.short()))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_xs()
                .text_color(muted)
                .child(effect.detail()),
        );
    fxdrop::drag_source(row, drag, t)
}

/// Eine ziehbare Datei: gleiche Nutzlast, ob aus „Abgelegt“ oder aus dem Baum.
///
/// `selected` zeichnet die Zeile markiert, ein Klick ruft `on_click`.
fn file_row(
    id: (&'static str, usize),
    path: &Path,
    depth: usize,
    selected: bool,
    t: Theme,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let name = SharedString::from(BrowserState::display_name(path));
    let payload = DragPayload::Files(vec![path.to_path_buf()]);
    let preview_label = name.clone();
    let selector = format!("{}-{}", id.0, id.1);
    let mut row = div()
        .id(id)
        .debug_selector(move || selector)
        .px_1()
        .pl(px(INDENT * depth as f32 + INDENT))
        .text_sm()
        .truncate()
        .cursor_grab()
        .hover(|s| s.bg(Hsla::from(t.background)))
        .on_click(on_click)
        .drag_image(payload, move |_| DragPreview {
            label: preview_label.clone(),
            theme: t,
        })
        .child(name);
    if selected {
        row = row
            .bg(Hsla::from(t.accent))
            .text_color(Hsla::from(t.on_accent));
    }
    row
}

/// Das offene Kontextmenü: wo es steht und was es für welchen Ordner anbietet.
struct FavMenu {
    at: Point<Pixels>,
    path: PathBuf,
    action: FavAction,
}

/// Breite des Kontextmenüs.
const MENU_W: f32 = 190.0;

/// Ansicht der linken Seitenleiste: Dateiliste, nimmt Dateien per Drop an.
pub struct Browser {
    theme: Theme,
    state: BrowserState,
    tree: TreeState,
    /// Fokus der Liste, entsteht beim ersten Zeichnen. Pfeile und Enter gelten ihr, alles andere
    /// der Shell, also spielt die Leertaste ab.
    focus: Option<FocusHandle>,
    /// Fokus des Filterfelds, nur dort wird getippt.
    filter_focus: Option<FocusHandle>,
    /// Filtertext, leer zeigt alles.
    filter: String,
    /// Markierte Zeile für die Tastatur.
    selected: Option<Selection>,
    /// Ordner der Effekte. Ist hier etwas markiert, dann in `selected` nichts.
    effects: Folders,
    scroll: ScrollHandle,
    /// Ob die markierte Zeile beim nächsten Zeichnen in den Blick gerollt wird.
    reveal: bool,
    /// Speicher der Favoriten, ohne `set_preferences` nur im Arbeitsspeicher.
    prefs: Rc<dyn Preferences>,
    /// Home und Musikordner, nicht entfernbar.
    defaults: Vec<PathBuf>,
    /// Die Favoriten in ihrer Reihenfolge.
    favorites: Vec<PathBuf>,
    /// Favoriten, die auf der Platte fehlen (gedämpft mit „(fehlt)“).
    missing: Vec<PathBuf>,
    /// Das Kontextmenü, wenn offen.
    menu: Option<FavMenu>,
}

impl Browser {
    /// Browser mit dem dunklen Theme, mit Home und Musikordner als Orten.
    pub fn new() -> Self {
        let home = std::env::var_os("HOME").map(PathBuf::from);
        let xdg = std::env::var("XDG_MUSIC_DIR").ok();
        let places = default_places(home.as_deref(), xdg.as_deref(), |p| p.is_dir());
        Self {
            theme: Theme::dark(),
            state: BrowserState::new(),
            tree: TreeState::new(places.clone()),
            focus: None,
            filter_focus: None,
            filter: String::new(),
            selected: None,
            effects: Folders::default(),
            scroll: ScrollHandle::new(),
            reveal: false,
            prefs: Rc::new(MemoryPreferences::default()),
            defaults: places,
            favorites: Vec::new(),
            missing: Vec::new(),
            menu: None,
        }
    }

    /// Nimmt den Speicher für Einstellungen und stellt die gemerkten Favoriten wieder her.
    pub fn set_preferences(&mut self, prefs: Rc<dyn Preferences>, cx: &mut Context<Self>) {
        self.favorites = favorites::sanitize(prefs.favorites());
        self.prefs = prefs;
        self.refresh_places();
        cx.notify();
    }

    /// Liest die Favoriten neu aus dem Speicher, nachdem ein anderer Teil der Oberfläche (das
    /// Einstellungsfenster) sie geändert hat.
    pub fn reload_favorites(&mut self, cx: &mut Context<Self>) {
        self.favorites = favorites::sanitize(self.prefs.favorites());
        self.refresh_places();
        cx.notify();
    }

    /// Setzt Orte und fehlende Favoriten nach einer Änderung der Liste neu.
    fn refresh_places(&mut self) {
        self.tree
            .set_places(favorites::places(&self.defaults, &self.favorites));
        self.missing = favorites::missing(&self.favorites, |p| p.is_dir());
        self.drop_stale_selection();
    }

    /// Merkt einen Ordner als Favoriten. `false`, wenn er kein Ordner ist, schon dasteht oder
    /// sich nicht speichern lässt.
    fn add_favorite(&mut self, path: &Path) -> bool {
        if !path.is_dir()
            || favorites::add(&mut self.favorites, &self.defaults, path) != AddResult::Added
        {
            return false;
        }
        self.prefs.set_favorites(&self.favorites);
        self.refresh_places();
        true
    }

    /// Entfernt einen Favoriten.
    fn remove_favorite(&mut self, path: &Path) -> bool {
        if !favorites::remove(&mut self.favorites, path) {
            return false;
        }
        self.prefs.set_favorites(&self.favorites);
        self.refresh_places();
        true
    }

    /// Öffnet das Kontextmenü an `at`, wenn die Zeile eines anbietet.
    fn open_menu(&mut self, kind: RowKind, path: PathBuf, at: Point<Pixels>) {
        self.menu = action_for(kind, &path, &self.defaults, &self.favorites)
            .map(|action| FavMenu { at, path, action });
    }

    /// Führt den Menüeintrag aus und schließt das Menü.
    fn pick_menu(&mut self, cx: &mut Context<Self>) {
        let Some(FavMenu { path, action, .. }) = self.menu.take() else {
            return;
        };
        let name = BrowserState::display_name(&path);
        let message = match action {
            FavAction::Add if self.add_favorite(&path) => {
                Some(format!("„{name}“ zu Favoriten hinzugefügt"))
            }
            FavAction::Remove if self.remove_favorite(&path) => {
                Some(format!("„{name}“ aus Favoriten entfernt"))
            }
            _ => None,
        };
        if let Some(message) = message {
            cx.emit(StatusMessage(message));
        }
        cx.notify();
    }

    /// Das Kontextmenü als Overlay, `None` ohne offenes Menü.
    fn menu_view(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let menu = self.menu.as_ref()?;
        let t = self.theme;
        let item = div()
            .id("browser-menu-item")
            .flex()
            .items_center()
            .h(px(26.0))
            .px_3()
            .cursor_pointer()
            .text_sm()
            .text_color(Hsla::from(t.text))
            .hover(|s| s.bg(Hsla::from(t.control)))
            .child(menu.action.label())
            // Beim Drücken, nicht beim Loslassen: das Menü schließt sich schon beim Drücken.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.pick_menu(cx)),
            );
        Some(
            deferred(
                anchored().position(menu.at).snap_to_window().child(
                    div()
                        .id("browser-menu")
                        .w(px(MENU_W))
                        .py_1()
                        .occlude()
                        .border_1()
                        .border_color(Hsla::from(t.border_strong))
                        .bg(Hsla::from(t.panel))
                        .child(item)
                        .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                            this.menu = None;
                            cx.notify();
                        })),
                ),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }

    /// Der Filtertext.
    #[cfg(test)]
    pub(crate) fn filter(&self) -> &str {
        &self.filter
    }

    /// Setzt ein neues Theme, etwa nach dem Umschalten zwischen hell und dunkel.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Die sichtbaren Zeilen nach Filter: erst „Abgelegt“, dann der Baum.
    fn items(&self) -> Vec<Item> {
        let placed: Vec<PathBuf> = self
            .state
            .files()
            .iter()
            .filter(|p| name_matches(&BrowserState::display_name(p), &self.filter))
            .cloned()
            .collect();
        nav::items(&placed, self.tree.rows_filtered(&self.filter))
    }

    /// Lässt die Markierung los, wenn ihre Zeile nicht mehr sichtbar ist.
    fn drop_stale_selection(&mut self) {
        let items = self.items();
        if nav::position(&items, self.selected.as_ref()).is_none() {
            self.selected = None;
        }
        if self.effects.position(&self.effect_rows()).is_none() {
            self.effects.selected = None;
        }
    }

    /// Die sichtbaren Zeilen der Effekte, dieselben wie im Menü eines Platzes.
    fn effect_rows(&self) -> Vec<FxRow> {
        self.effects.rows(true, &self.filter)
    }

    /// Pfeil hoch und runter: durch Dateien und Ordner und weiter in die Effekte darunter.
    fn step(&mut self, items: &[Item], down: bool) {
        let rows = self.effect_rows();
        self.reveal = true;
        let sel = self.selected.as_ref();
        if self.effects.selected.is_some() || (sel.is_none() && !down) {
            if !self.effects.step(&rows, down) && !down {
                self.selected = nav::move_selection(items, None, -1);
                if self.selected.is_some() {
                    self.effects.selected = None;
                }
            }
            return;
        }
        let next = nav::move_selection(items, sel, if down { 1 } else { -1 });
        if down && next.as_ref() == sel && self.effects.step(&rows, true) {
            self.selected = None;
        } else if next.is_some() {
            self.selected = next;
        }
    }

    /// Führt einen Tastaturschritt aus.
    fn apply(&mut self, step: Step) {
        match step {
            Step::Stay => {}
            Step::Select(sel) => {
                self.selected = Some(sel);
                self.reveal = true;
            }
            Step::Toggle(path) => {
                self.tree.toggle(&path);
                self.drop_stale_selection();
            }
        }
    }

    /// Eine Taste in der Liste oder, mit `typing`, im Filterfeld.
    fn on_key(&mut self, event: &KeyDownEvent, typing: bool, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let m = &k.modifiers;
        if k.key == "escape" && self.menu.take().is_some() {
            cx.notify();
            return;
        }
        let items = self.items();
        let sel = self.selected.as_ref();
        match k.key.as_str() {
            "escape" => {
                self.filter.clear();
                self.drop_stale_selection();
            }
            "backspace" if typing => {
                self.filter.pop();
                self.drop_stale_selection();
            }
            "up" | "down" => self.step(&items, k.key == "down"),
            "right" if self.effects.selected.is_some() => {
                let rows = self.effect_rows();
                self.effects.enter_folder(&rows);
                self.reveal = true;
            }
            "left" if self.effects.selected.is_some() => {
                let rows = self.effect_rows();
                self.effects.leave_folder(&rows);
                self.reveal = true;
            }
            "enter" if self.effects.selected.is_some() => {
                let rows = self.effect_rows();
                if let Some(index) = self.effects.activate(&rows) {
                    cx.emit(PickEffect(index));
                }
            }
            "right" => self.apply(nav::key_right(&items, sel)),
            "left" => self.apply(nav::key_left(&items, sel)),
            "enter" => self.apply(nav::key_enter(&items, sel)),
            _ => {
                if typing
                    && !(m.control || m.alt || m.platform)
                    && let Some(text) = &k.key_char
                    && !text.chars().any(char::is_control)
                {
                    self.filter.push_str(text);
                    self.drop_stale_selection();
                    self.reveal = true;
                } else {
                    return;
                }
            }
        }
        cx.notify();
    }

    /// Nimmt abgelegte Pfade auf und meldet das Ergebnis an die Shell.
    fn drop_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let mut folders = 0;
        let mut files = Vec::new();
        for path in paths {
            if path.is_dir() {
                folders += usize::from(self.add_favorite(path));
            } else {
                files.push(path.clone());
            }
        }
        let out = self.state.add(&files);
        cx.emit(StatusMessage(folder_message(
            folders,
            out.dropped(),
            out.ignored,
        )));
        cx.notify();
    }
}

impl Default for Browser {
    fn default() -> Self {
        Self::new()
    }
}

impl gpui::EventEmitter<StatusMessage> for Browser {}
impl gpui::EventEmitter<PickEffect> for Browser {}

impl Render for Browser {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let focus = self.focus.get_or_insert_with(|| cx.focus_handle()).clone();
        let filter_focus = self
            .filter_focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let focused = filter_focus.is_focused(window);
        let highlight = Hsla::from(t.accent);
        let items = self.items();
        let filtering = !self.filter.is_empty();
        let is_selected = |placed: bool, path: &Path| {
            self.selected
                .as_ref()
                .is_some_and(|s| s.placed == placed && s.path == path)
        };
        // Index des markierten Kindes in `list`, für das Einrollen.
        let mut child = 0usize;
        let mut selected_child = None;
        let mut list = div()
            .id("browser-list")
            // Untereinander als Block: In einer Flex Spalte schrumpfen die Zeilen, statt zu rollen.
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll);
        let any_placed = items.iter().any(|i| i.placed);
        let any_tree = items.iter().any(|i| !i.placed);
        if !filtering || any_placed {
            list = list.child(section_title("Abgelegt", t));
            child += 1;
        }
        if self.state.is_empty() {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(Hsla::from(t.text_muted))
                    .child("Audio und MIDI Dateien oder Ordner hierher ziehen"),
            );
            child += 1;
        }
        let mut tree_title_done = false;
        for (ix, item) in items.into_iter().enumerate() {
            let Item { placed, row } = item;
            if !placed && !tree_title_done {
                tree_title_done = true;
                if !filtering || any_tree {
                    list = list.child(div().mt_2().child(section_title("Orte", t)));
                    child += 1;
                }
            }
            let selected = is_selected(placed, &row.path);
            if selected {
                selected_child = Some(child);
            }
            child += 1;
            let indent = px(INDENT * row.depth as f32);
            let select_here = {
                let sel = Selection {
                    placed,
                    path: row.path.clone(),
                };
                let focus = focus.clone();
                cx.listener(move |this, _: &ClickEvent, window, cx| {
                    window.focus(&focus, cx);
                    this.selected = Some(sel.clone());
                    this.effects.selected = None;
                    cx.notify();
                })
            };
            match row.kind {
                RowKind::File => {
                    let id = if placed {
                        "browser-file"
                    } else {
                        "browser-tree"
                    };
                    list = list.child(file_row(
                        (id, ix),
                        &row.path,
                        row.depth,
                        selected,
                        t,
                        move |e, w, cx| select_here(e, w, cx),
                    ));
                }
                RowKind::Unreadable | RowKind::More(_) => {
                    list = list.child(
                        div()
                            .pl(indent + px(INDENT))
                            .text_sm()
                            .text_color(Hsla::from(t.text_muted))
                            .child(SharedString::from(row.name)),
                    );
                }
                RowKind::Place | RowKind::Dir => {
                    let glyph = if row.expanded {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    };
                    let path = row.path.clone();
                    let menu_path = row.path.clone();
                    let kind = row.kind;
                    let missing = kind == RowKind::Place && self.missing.contains(&row.path);
                    let name = if kind == RowKind::Place {
                        place_label(&row.name, missing)
                    } else {
                        row.name
                    };
                    let focus_menu = focus.clone();
                    let mut line = div()
                        .id(("browser-tree", ix))
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .pl(indent)
                        .text_sm()
                        .cursor_pointer()
                        .hover(|s| s.bg(Hsla::from(t.background)))
                        .on_click(cx.listener({
                            let focus = focus.clone();
                            move |this, _, window, cx| {
                                window.focus(&focus, cx);
                                this.selected = Some(Selection {
                                    placed: false,
                                    path: path.clone(),
                                });
                                this.effects.selected = None;
                                // Ein fehlender Ordner lässt sich nicht aufklappen.
                                if !missing {
                                    this.tree.toggle(&path);
                                }
                                this.drop_stale_selection();
                                cx.notify();
                            }
                        }))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                window.focus(&focus_menu, cx);
                                this.open_menu(kind, menu_path.clone(), event.position);
                                cx.notify();
                            }),
                        )
                        .child(
                            icon(glyph)
                                .size(px(12.0))
                                .flex_none()
                                .text_color(Hsla::from(t.text_muted)),
                        )
                        .child(div().truncate().child(SharedString::from(name)));
                    if kind == RowKind::Place {
                        line = line.font_weight(gpui::FontWeight::SEMIBOLD);
                    }
                    if missing {
                        line = line.text_color(Hsla::from(t.text_muted));
                    }
                    if selected {
                        line = line
                            .bg(Hsla::from(t.accent))
                            .text_color(Hsla::from(t.on_accent));
                    }
                    list = list.child(line);
                }
            }
        }
        let effects = self.effect_rows();
        let any_effect = !effects.is_empty();
        if any_effect {
            list = list.child(div().mt_2().child(section_title("Effekte", t)));
            child += 1;
        }
        let marked = self.effects.position(&effects);
        for (at, row) in effects.into_iter().enumerate() {
            let selected = marked == Some(at);
            if selected {
                selected_child = Some(child + at);
            }
            let focus = focus.clone();
            let line = match (row.id, row.kind) {
                (RowId::Effect(index), FxRowKind::Effect(effect)) => effect_row(
                    index, row.depth, &effect, selected, t,
                )
                .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                    window.focus(&focus, cx);
                    this.selected = None;
                    this.effects.selected = Some(RowId::Effect(index));
                    if event.click_count() == 2 {
                        cx.emit(PickEffect(index));
                    }
                    cx.notify();
                })),
                (RowId::Folder(key), FxRowKind::Folder { count, open }) => {
                    let muted = Hsla::from(if selected { t.on_accent } else { t.text_muted });
                    effect_line(
                        format!("browser-folder-{}", row.label),
                        row.depth,
                        selected,
                        t,
                    )
                    .cursor_pointer()
                    .child(chevron(open, muted))
                    .child(div().flex_1().min_w_0().truncate().child(row.label))
                    .child(
                        div()
                            .flex_none()
                            .text_xs()
                            .text_color(muted)
                            .child(count.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&focus, cx);
                        this.selected = None;
                        this.effects.toggle(&key);
                        cx.notify();
                    }))
                }
                _ => continue,
            };
            list = list.child(line);
        }
        if filtering && !any_placed && !any_tree && !any_effect {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(Hsla::from(t.text_muted))
                    .child("Keine Treffer"),
            );
        }
        if std::mem::take(&mut self.reveal)
            && let Some(ix) = selected_child
        {
            self.scroll.scroll_to_item(ix);
        }
        let field = if focused {
            typed(self.filter.clone())
        } else if filtering {
            div().child(self.filter.clone())
        } else {
            div().text_color(Hsla::from(t.text_muted)).child("Filter")
        };
        let field = div()
            .debug_selector(|| "browser-filter".into())
            .flex_none()
            .px_2()
            .py_1()
            .text_sm()
            .border_1()
            .border_color(Hsla::from(if focused { t.accent } else { t.border }))
            .cursor_text()
            .key_context("BrowserFilter")
            .track_focus(&filter_focus)
            .on_mouse_down(MouseButton::Left, {
                let focus = filter_focus.clone();
                move |_, window, cx| {
                    window.focus(&focus, cx);
                    // Sonst nähme die Liste darum den Fokus.
                    cx.stop_propagation();
                }
            })
            .child(field);
        div()
            .id("browser")
            .flex()
            .flex_col()
            .size_full()
            .p_3()
            .gap_2()
            .border_2()
            .border_color(Hsla::from(t.surface))
            .key_context("Browser")
            .track_focus(&focus)
            .on_key_down(cx.listener(move |this, event, window, cx| {
                this.on_key(event, filter_focus.is_focused(window), cx)
            }))
            .on_mouse_down(MouseButton::Left, {
                let focus = focus.clone();
                move |_, window, cx| window.focus(&focus, cx)
            })
            .child(div().flex_none().child("Browser"))
            .child(field)
            .child(list)
            .children(self.menu_view(cx))
            .can_drop(|value, _window, _cx| {
                value
                    .downcast_ref::<DragPayload>()
                    .is_none_or(|p| accepts(DropZone::Browser, p))
            })
            .drag_over::<ExternalPaths>(move |s, _, _, _| s.border_color(highlight))
            .drag_over::<DragPayload>(move |s, payload, _, _| {
                if accepts(DropZone::Browser, payload) {
                    s.border_color(highlight)
                } else {
                    s
                }
            })
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _window, cx| {
                this.drop_paths(paths.paths(), cx);
            }))
            .on_drop(cx.listener(|this, payload: &DragPayload, _window, cx| {
                if let DragPayload::Files(paths) = payload {
                    this.drop_paths(paths, cx);
                }
            }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    #[test]
    fn starts_empty() {
        let b = BrowserState::new();
        assert!(b.is_empty());
        assert!(b.files().is_empty());
    }

    #[test]
    fn add_keeps_audio_and_midi_and_counts_the_rest() {
        let mut b = BrowserState::new();
        let out = b.add(&[p("/a/kick.wav"), p("/a/notes.txt"), p("/a/riff.MID")]);
        assert_eq!(
            out,
            AddOutcome {
                added: 2,
                duplicates: 0,
                ignored: 1
            }
        );
        assert_eq!(b.files(), [p("/a/kick.wav"), p("/a/riff.MID")]);
        assert!(!b.is_empty());
    }

    #[test]
    fn duplicates_are_listed_once_and_counted() {
        let mut b = BrowserState::new();
        b.add(&[p("/a/kick.wav")]);
        let out = b.add(&[p("/a/kick.wav"), p("/a/hat.wav"), p("/a/hat.wav")]);
        assert_eq!(
            out,
            AddOutcome {
                added: 1,
                duplicates: 2,
                ignored: 0
            }
        );
        assert_eq!(b.files(), [p("/a/kick.wav"), p("/a/hat.wav")]);
    }

    #[test]
    fn order_is_the_order_of_arrival() {
        let mut b = BrowserState::new();
        b.add(&[p("/z.wav"), p("/a.wav")]);
        b.add(&[p("/m.wav")]);
        assert_eq!(b.files(), [p("/z.wav"), p("/a.wav"), p("/m.wav")]);
    }

    #[test]
    fn only_non_audio_leaves_the_list_empty() {
        let mut b = BrowserState::new();
        let out = b.add(&[p("/a.txt"), p("/b")]);
        assert_eq!(out.ignored, 2);
        assert_eq!(out.dropped(), 0);
        assert!(b.is_empty());
    }

    #[test]
    fn dropped_counts_new_and_duplicate_files() {
        let out = AddOutcome {
            added: 1,
            duplicates: 2,
            ignored: 4,
        };
        assert_eq!(out.dropped(), 3);
    }

    #[test]
    fn folder_message_names_places_and_files() {
        assert_eq!(folder_message(0, 2, 1), "2 Dateien abgelegt, 1 ignoriert");
        assert_eq!(folder_message(1, 0, 0), "1 Ordner als Ort hinzugefügt");
        assert_eq!(folder_message(3, 0, 0), "3 Ordner als Orte hinzugefügt");
        assert_eq!(
            folder_message(1, 1, 0),
            "1 Ordner als Ort hinzugefügt, 1 Datei abgelegt"
        );
    }

    #[test]
    fn display_name_is_the_file_name_only() {
        assert_eq!(
            BrowserState::display_name(Path::new("/a/b/kick.wav")),
            "kick.wav"
        );
        assert_eq!(
            BrowserState::display_name(Path::new("kick.wav")),
            "kick.wav"
        );
    }
}
