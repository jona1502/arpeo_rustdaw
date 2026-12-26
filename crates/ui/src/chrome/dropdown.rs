//! Aufklappmenü unter einem Menünamen der Titelleiste.

use std::path::{Path, PathBuf};

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, Hsla, InteractiveElement, IntoElement, MouseDownEvent, ParentElement, Pixels,
    StatefulInteractiveElement, Styled, anchored, div, px,
};

use super::menu::{Menu, MenuItem, shortcut_text};
use crate::commands::{CommandRegistry, EDIT_REDO, EDIT_UNDO, FILE_OPEN};
use crate::design::{FIELD_RADIUS, FONT_STATUS, TITLEBAR_H};
use crate::shell::{FileCommand, Shell};
use crate::theme::Theme;

/// Höhe einer Zeile im Menü.
const ROW_H: f32 = 30.0;
/// Mindestbreite des Menüs.
const MIN_W: f32 = 260.0;
/// Abstand des Menüs vom Rand des Fensters.
const MARGIN: f32 = 8.0;

/// Was das Menü über Undo und Redo wissen muss: Beschriftung des nächsten Schritts, sonst
/// ist der Eintrag grau.
#[derive(Clone, Debug, Default)]
pub struct HistoryLabels {
    /// Beschreibung des nächsten Undo Schritts.
    pub undo: Option<String>,
    /// Beschreibung des nächsten Redo Schritts.
    pub redo: Option<String>,
}

/// Zeichnet das Menü, absolut unter dem Namen. In einem Fenster der Höhe `window_h` rollt ein zu
/// langes Menü, statt nach oben über die Namen zu rücken. Ein Klick außerhalb unter der
/// Titelleiste schließt es, ein Klick auf einen Befehl führt ihn aus und schließt es.
pub fn view(
    menu: Menu,
    registry: &CommandRegistry,
    labels: &HistoryLabels,
    recent: &[PathBuf],
    window_h: Pixels,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> Div {
    let t = *theme;
    let rows: Vec<_> = menu
        .items()
        .iter()
        .enumerate()
        .map(|(ix, item)| match *item {
            MenuItem::Separator => div()
                .h(px(1.0))
                .my(px(4.0))
                .mx(px(8.0))
                .bg(Hsla::from(t.border))
                .into_any_element(),
            MenuItem::Disabled(label) => {
                row(ix, label.to_owned(), String::new(), false, &t).into_any_element()
            }
            MenuItem::Command(id) => {
                let info = registry.get(id);
                let title = info.map_or(id.as_str(), |i| i.title);
                let keys = info
                    .and_then(|i| i.default_keys.first())
                    .map(|k| shortcut_text(k))
                    .unwrap_or_default();
                let (label, enabled) = match id {
                    EDIT_UNDO => match &labels.undo {
                        Some(what) => (format!("{title}: {what}"), true),
                        None => (title.to_owned(), false),
                    },
                    EDIT_REDO => match &labels.redo {
                        Some(what) => (format!("{title}: {what}"), true),
                        None => (title.to_owned(), false),
                    },
                    _ => (title.to_owned(), true),
                };
                let item = row(ix, label, keys, enabled, &t);
                if enabled {
                    item.on_click(cx.listener(move |shell, _, _window, cx| {
                        shell.chrome.close_menu();
                        shell.run_command(id, cx);
                        cx.notify();
                    }))
                    .into_any_element()
                } else {
                    item.into_any_element()
                }
            }
        })
        .collect();
    let mut rows = rows;
    // Die zuletzt benutzten Projekte stehen direkt unter "Projekt öffnen".
    if let Some(at) = menu
        .items()
        .iter()
        .position(|item| *item == MenuItem::Command(FILE_OPEN))
    {
        let entries = recent
            .iter()
            .enumerate()
            .map(|(ix, file)| recent_row(ix, file, &t, cx).into_any_element());
        let entries: Vec<_> = entries.collect();
        rows.splice(at + 1..at + 1, entries);
    }
    let panel = div()
        .id("menu-dropdown")
        .debug_selector(|| "menu-dropdown".into())
        .min_w(px(MIN_W))
        .max_h(window_h - px(TITLEBAR_H - 1.0 + MARGIN))
        .overflow_y_scroll()
        .py(px(4.0))
        .rounded(px(FIELD_RADIUS))
        .bg(Hsla::from(t.panel))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .shadow_lg()
        .occlude()
        .text_size(px(FONT_STATUS))
        .on_mouse_down_out(cx.listener(|shell, event: &MouseDownEvent, _window, cx| {
            // Klicks in der Titelleiste regeln die Namen selbst, sonst schlösse das Menü
            // vor dem Umschalten und ginge sofort wieder auf.
            if f32::from(event.position.y) > TITLEBAR_H {
                shell.chrome.close_menu();
                cx.notify();
            }
        }))
        .children(rows);
    // `anchored` bleibt mit Rand im Fenster, auch beim letzten Menü am rechten Rand. Seine Stelle
    // gibt die Hülle vor: direkt im Menünamen säße es wie dessen Text senkrecht in der Mitte, ein
    // hohes Menü also über den Namen.
    div().absolute().left_0().top(px(TITLEBAR_H - 1.0)).child(
        anchored()
            .anchor(gpui::Anchor::TopLeft)
            .snap_to_window_with_margin(px(MARGIN))
            .child(panel),
    )
}

/// Eine Zeile mit Beschriftung links und Kürzel rechts. Ohne `enabled` grau und ohne Hover.
fn row(ix: usize, label: String, keys: String, enabled: bool, t: &Theme) -> gpui::Stateful<Div> {
    let (fg, hover_bg) = (
        if enabled { t.text } else { t.text_dim },
        Hsla::from(t.control),
    );
    div()
        .id(("menu-item", ix))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(24.0))
        .h(px(ROW_H))
        .px(px(12.0))
        .mx(px(4.0))
        .rounded(px(4.0))
        .text_color(Hsla::from(fg))
        .when(enabled, |d| d.cursor_pointer().hover(|s| s.bg(hover_bg)))
        .child(label)
        .child(div().text_color(Hsla::from(t.text_dim)).child(keys))
}

/// Eine Zeile für ein zuletzt benutztes Projekt: Name links, rechts der Ordner, in dem sein
/// Projekt Ordner liegt.
fn recent_row(ix: usize, file: &Path, t: &Theme, cx: &mut Context<Shell>) -> gpui::Stateful<Div> {
    let name = file
        .file_stem()
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let place = file
        .parent()
        .and_then(Path::parent)
        .and_then(Path::file_name)
        .map_or_else(String::new, |s| s.to_string_lossy().into_owned());
    let chosen = file.to_path_buf();
    let hover_bg = Hsla::from(t.control);
    div()
        .id(("menu-recent", ix))
        .flex()
        .items_center()
        .justify_between()
        .gap(px(24.0))
        .h(px(ROW_H))
        .pl(px(28.0))
        .pr(px(12.0))
        .mx(px(4.0))
        .rounded(px(4.0))
        .text_color(Hsla::from(t.text))
        .cursor_pointer()
        .hover(|s| s.bg(hover_bg))
        .child(name)
        .child(div().text_color(Hsla::from(t.text_dim)).child(place))
        .on_click(cx.listener(move |shell, _, _window, cx| {
            shell.chrome.close_menu();
            shell.file_command(FileCommand::Open(Some(chosen.clone())), cx);
        }))
}
