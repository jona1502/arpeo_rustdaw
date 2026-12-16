//! Browser in der linken Seitenleiste: abgelegte Audio Dateien und ein Ordnerbaum.
//!
//! Die Dateien werden nur gelistet, nicht geladen, analysiert oder abgespielt. Eine Audio Datei
//! lässt sich als `DragPayload::Files` in die Zeitleiste ziehen, wie vom Desktop.

use std::path::{Path, PathBuf};

pub mod nav;
pub mod tree;

use tree::{RowKind, TreeState, default_places};

use gpui::{
    AppContext, Context, ExternalPaths, Hsla, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, StatefulInteractiveElement, Styled, Window, div, px,
};

use crate::assets::{Icon, icon};
use crate::dnd::{DragPayload, DropZone, accepts, drop_message, is_audio_path};
use crate::theme::Theme;

/// Ergebnis eines Hinzufügens von Dateien zum Browser.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct AddOutcome {
    /// Neu in die Liste aufgenommene Audio Dateien.
    pub added: usize,
    /// Audio Dateien, die schon in der Liste standen.
    pub duplicates: usize,
    /// Verworfene Dateien ohne Audio Endung.
    pub ignored: usize,
}

impl AddOutcome {
    /// Alle angenommenen Audio Dateien, neue wie doppelte.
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

    /// Nimmt die Audio Dateien auf, übergeht Doppelte und zählt, was verworfen wurde.
    pub fn add(&mut self, paths: &[PathBuf]) -> AddOutcome {
        let mut out = AddOutcome::default();
        for path in paths {
            if !is_audio_path(path) {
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

/// Eine ziehbare Audio Datei: gleiche Nutzlast, ob aus „Abgelegt“ oder aus dem Baum.
fn file_row(id: (&'static str, usize), path: &Path, depth: usize, t: Theme) -> impl IntoElement {
    let name = SharedString::from(BrowserState::display_name(path));
    let payload = DragPayload::Files(vec![path.to_path_buf()]);
    let preview_label = name.clone();
    div()
        .id(id)
        .px_1()
        .pl(px(INDENT * depth as f32 + INDENT))
        .text_sm()
        .truncate()
        .cursor_grab()
        .hover(|s| s.bg(Hsla::from(t.background)))
        .on_drag(payload, move |_payload, _pos, _window, cx| {
            let label = preview_label.clone();
            cx.new(|_| DragPreview { label, theme: t })
        })
        .child(name)
}

/// Ansicht der linken Seitenleiste: Dateiliste, nimmt Audio Dateien per Drop an.
pub struct Browser {
    theme: Theme,
    state: BrowserState,
    tree: TreeState,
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
            tree: TreeState::new(places),
        }
    }

    /// Setzt ein neues Theme, etwa nach dem Umschalten zwischen hell und dunkel.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Nimmt abgelegte Pfade auf und meldet das Ergebnis an die Shell.
    fn drop_paths(&mut self, paths: &[PathBuf], cx: &mut Context<Self>) {
        let mut folders = 0;
        let mut files = Vec::new();
        for path in paths {
            if path.is_dir() {
                folders += usize::from(self.tree.add_place(path));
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

impl Render for Browser {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let highlight = Hsla::from(t.accent);
        let mut list = div()
            .id("browser-list")
            .flex()
            .flex_col()
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(section_title("Abgelegt", t));
        if self.state.is_empty() {
            list = list.child(
                div()
                    .text_sm()
                    .text_color(Hsla::from(t.text_muted))
                    .child("Audio Dateien oder Ordner hierher ziehen"),
            );
        }
        for (ix, path) in self.state.files().iter().enumerate() {
            list = list.child(file_row(("browser-file", ix), path, 0, t));
        }
        list = list.child(div().mt_2().child(section_title("Orte", t)));
        for (ix, row) in self.tree.rows().into_iter().enumerate() {
            let indent = px(INDENT * row.depth as f32);
            match row.kind {
                RowKind::File => {
                    list = list.child(file_row(("browser-tree", ix), &row.path, row.depth, t));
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
                        .on_click(cx.listener(move |this, _, _window, cx| {
                            this.tree.toggle(&path);
                            cx.notify();
                        }))
                        .child(
                            icon(glyph)
                                .size(px(12.0))
                                .flex_none()
                                .text_color(Hsla::from(t.text_muted)),
                        )
                        .child(div().truncate().child(SharedString::from(row.name)));
                    if row.kind == RowKind::Place {
                        line = line.font_weight(gpui::FontWeight::SEMIBOLD);
                    }
                    list = list.child(line);
                }
            }
        }
        div()
            .id("browser")
            .flex()
            .flex_col()
            .size_full()
            .p_3()
            .gap_2()
            .border_2()
            .border_color(Hsla::from(t.surface))
            .child(div().flex_none().child("Browser"))
            .child(list)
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
    fn add_keeps_audio_and_counts_the_rest() {
        let mut b = BrowserState::new();
        let out = b.add(&[p("/a/kick.wav"), p("/a/notes.txt"), p("/a/snare.FLAC")]);
        assert_eq!(
            out,
            AddOutcome {
                added: 2,
                duplicates: 0,
                ignored: 1
            }
        );
        assert_eq!(b.files(), [p("/a/kick.wav"), p("/a/snare.FLAC")]);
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
