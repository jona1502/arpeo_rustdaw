//! Ansicht der Spurverwaltung: Auswahl, Namenseingabe am Ort, Kontextmenü und Einfügemarke.
//!
//! Die Logik liegt in [`crate::song::track_ops`], der Zustand in der `SongPage`. Hier stehen
//! nur die gpui Bausteine, die `track_list` in die Zeilen einhängt.

use gpui::{
    AnyElement, Context, Div, FocusHandle, Hsla, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Point, SharedString, Stateful, StatefulInteractiveElement, Styled, anchored,
    deferred, div, px,
};
use rustdaw_model::{Project, Track, TrackId};

use crate::design::{CHIP_RADIUS, FONT_CHIP, FONT_TRACK, TRACK_NAME_GAP, TRACK_SWATCH};
use crate::mixer::view::NameTip;
use crate::pages::song::SongPage;
use crate::palette::OpenCommandPalette;
use crate::shell::{Redo, ShowMixer, ToggleMixerFull, TogglePage, Undo};
use crate::song::lane_rows::LanesShown;
use crate::song::track_layout::{Collapsed, ColumnWidths};
use crate::song::track_list::rgb_hsla;
use crate::song::track_ops::TrackMenuItem;
use crate::song::track_volume_view::VolumeBounds;
use crate::theme::Theme;
use crate::timeline::plugin_params::PluginParams;
use crate::timeline::rows::{RowHeights, RowLayout};
use crate::transport::TogglePlay;
use crate::widgets::floating::Floating;
use crate::widgets::text_field::TextField;
use crate::widgets::track_label;

gpui::actions!(
    track,
    [
        /// Benennt die gewählte Spur um (F2).
        RenameTrack
    ]
);

/// Höhe eines Eintrags im Kontextmenü.
const MENU_ITEM_H: f32 = 28.0;
/// Breite des Kontextmenüs.
const MENU_W: f32 = 150.0;
/// Dicke der Einfügemarke.
const DROP_LINE_H: f32 = 2.0;
/// Anteil der Steuerfarbe an der Hinterlegung der gewählten Spur.
const SELECTED_OPACITY: f32 = 0.6;

/// Was die Zeilen der Spurliste über die Verwaltung wissen müssen.
#[derive(Clone, Copy, Default)]
pub struct RowUi<'a> {
    /// Die gewählte Spur.
    pub selected: Option<TrackId>,
    /// Die Spur, deren Name gerade geändert wird, mit Text und Fokus des Eingabefelds.
    pub rename: Option<(TrackId, &'a TextField, &'a FocusHandle)>,
    /// Die Spur mit offener Farbauswahl samt Fokus der Auswahl.
    pub picker: Option<(TrackId, &'a FocusHandle)>,
    /// Breiten der drei Spalten.
    pub cols: ColumnWidths,
    /// Die eingeklappten Spuren, `None` heißt: alle aufgeklappt.
    pub collapsed: Option<&'a Collapsed>,
    /// Die Spur, an deren Lautstärke Regler gerade gezogen wird.
    pub volume_drag: Option<TrackId>,
    /// Die Spur, deren Lautstärke Regler unter der Maus liegt.
    pub volume_hover: Option<TrackId>,
    /// Hier melden die Lautstärke Regler ihre Lage, `None` heißt: eine frische Ablage.
    pub volume_bounds: Option<&'a VolumeBounds>,
    /// Die eingefrorenen Spuren (ADR 0043), `None` heißt: keine.
    pub frozen: Option<&'a std::collections::HashSet<TrackId>>,
    /// Die Spuren mit "I" (Eingang mithören), `None` heißt: keine.
    pub monitored: Option<&'a std::collections::HashSet<TrackId>>,
    /// Die Spuren mit gezeigten Automation Zeilen, `None` heißt: keine.
    pub lanes: Option<&'a LanesShown>,
    /// Die Parameter der Plugins für die Namen der Lanes, `None` heißt: keine bekannt.
    pub params: Option<&'a PluginParams>,
}

impl RowUi<'_> {
    /// Ob "I" der Spur an ist.
    pub fn is_monitored(&self, track: TrackId) -> bool {
        self.monitored.is_some_and(|m| m.contains(&track))
    }

    /// Ob die Spur eingefroren ist.
    pub fn is_frozen(&self, track: TrackId) -> bool {
        self.frozen.is_some_and(|f| f.contains(&track))
    }

    /// Ob die Automation Zeilen der Spur gezeigt werden.
    pub fn lanes_shown(&self, track: TrackId) -> bool {
        self.lanes.is_some_and(|l| l.contains(track))
    }

    /// Ob die Spur eingeklappt ist.
    pub fn is_collapsed(&self, track: TrackId) -> bool {
        self.collapsed.is_some_and(|c| c.contains(track))
    }
}

/// Hinterlegung der gewählten Spur, `None` für die anderen.
pub fn selected_bg(theme: &Theme) -> Hsla {
    Hsla::from(theme.control).opacity(SELECTED_OPACITY)
}

/// Hängt die Auswahl (Linksdruck), die Seitenleiste (Linksklick, siehe `SongPage::row_click`)
/// und das Kontextmenü (Rechtsklick) an eine Zeile.
pub fn row_handlers(
    row: Stateful<Div>,
    id: TrackId,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let page = cx.entity().downgrade();
    let row = crate::fxdrop::drop_zone(row, t, move |drag, ctrl, _, cx| {
        let drag = drag.clone();
        page.update(cx, |_, cx| {
            cx.emit(crate::pages::song::SongEvent::FxDrop {
                target: crate::fxdrop::FxTarget::Track(id),
                drag,
                ctrl,
            });
        })
        .ok();
    });
    row.on_mouse_down(
        MouseButton::Left,
        cx.listener(move |page, _, window, cx| page.row_down(id, window, cx)),
    )
    .on_click(cx.listener(move |page, event: &gpui::ClickEvent, _, cx| {
        page.row_click(id, event.click_count(), cx)
    }))
    .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |page, event: &gpui::MouseDownEvent, _, cx| {
            page.open_menu(id, event.position, cx)
        }),
    )
}

/// Das Farbquadrat des Spurkopfs. Daran lässt sich die Spur greifen und ziehen.
pub fn swatch(track: &Track, cx: &mut Context<SongPage>) -> Stateful<Div> {
    let id = track.id;
    div()
        .id(format!("track-swatch-{}", id.0))
        .flex_none()
        .size(px(TRACK_SWATCH))
        .rounded(px(CHIP_RADIUS))
        .bg(rgb_hsla(track.color))
        .cursor_grab()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |page, event: &gpui::MouseDownEvent, _, cx| {
                page.begin_drag(id, f32::from(event.position.y), cx)
            }),
        )
}

/// Der Name der Spur: Text, den man greifen kann, oder das Eingabefeld in gleicher Schrift und
/// Größe. Zu lange Namen kürzt [`track_label`], der volle steht im Hinweis.
pub fn name(
    project: &Project,
    track: &Track,
    ui: &RowUi,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> AnyElement {
    let t = *t;
    let id = track.id;
    let base = div()
        .flex_1()
        .min_w_0()
        .ml(px(TRACK_NAME_GAP))
        .text_size(px(FONT_TRACK))
        .text_color(Hsla::from(t.text));
    match ui.rename {
        Some((rename_id, field, focus)) if rename_id == id => base
            .id(format!("track-name-input-{}", id.0))
            .key_context("TrackRename")
            .track_focus(focus)
            .flex()
            .justify_end()
            .overflow_hidden()
            .whitespace_nowrap()
            .rounded(px(CHIP_RADIUS))
            .bg(Hsla::from(t.control))
            .child(field.view(&t))
            .on_key_down(cx.listener(|page, event, _, cx| page.on_rename_key(event, cx)))
            // Der Eingabe gehören Leertaste, Tab, Strg+Tab, F9, Undo und die Palette, solange sie
            // läuft: sonst startet beim Tippen die Wiedergabe, der Mixer geht auf oder die Seite
            // wechselt.
            .on_action(cx.listener(|page, _: &TogglePlay, _, cx| page.type_text(" ", cx)))
            .on_action(cx.listener(|_, _: &TogglePage, _, _| {}))
            .on_action(cx.listener(|_, _: &ShowMixer, _, _| {}))
            .on_action(cx.listener(|_, _: &ToggleMixerFull, _, _| {}))
            .on_action(cx.listener(|_, _: &Undo, _, _| {}))
            .on_action(cx.listener(|_, _: &Redo, _, _| {}))
            .on_action(cx.listener(|_, _: &OpenCommandPalette, _, _| {}))
            .on_action(cx.listener(|_, _: &RenameTrack, _, _| {}))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|page, _, _, _| page.mark_row_control()),
            )
            .on_mouse_down_out(cx.listener(|page, _, _, cx| page.commit_rename(cx)))
            .into_any_element(),
        _ => {
            let full = SharedString::from(track.name.clone());
            let start = track_label::start_in(project, track);
            base.id(format!("track-name-{}", id.0))
                .debug_selector(|| format!("track-name-{}", id.0))
                .cursor_grab()
                .child(track_label::label(&track.name, start, FONT_TRACK))
                .hint(move || NameTip(full.clone(), t))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |page, event: &gpui::MouseDownEvent, _, cx| {
                        // Der Doppelklick gehört dem Einstellungsfenster, siehe `SongPage::row_click`.
                        if event.click_count < 2 {
                            page.begin_drag(id, f32::from(event.position.y), cx);
                        }
                    }),
                )
                .into_any_element()
        }
    }
}

/// Die Einfügemarke beim Ziehen: eine Linie in Akzentfarbe an der Linie `line` der Zeilen
/// (0 über der ersten Zeile, siehe [`line_for_gap`](crate::song::track_ops::line_for_gap)),
/// `width` breit. `offset` ist die Höhe der Automation Zeilen des Masters über der ersten Spur.
pub fn drop_marker(line: usize, rows: &RowLayout, offset: f32, width: f32, t: &Theme) -> Div {
    div()
        .absolute()
        .left_0()
        .top(px(offset + rows.top(line) - DROP_LINE_H / 2.0))
        .w(px(width))
        .h(px(DROP_LINE_H))
        .bg(Hsla::from(t.accent))
}

/// Das Kontextmenü an der Stelle `at` (Fensterkoordinaten).
///
/// `frozen` wählt zwischen "Spur einfrieren" und "Auftauen", `blocked` dämpft "Spur einfrieren"
/// (ein Klick nennt den Grund in der Statuszeile).
pub fn context_menu(
    at: Point<gpui::Pixels>,
    frozen: bool,
    blocked: bool,
    automation: bool,
    takes: Option<bool>,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> AnyElement {
    let t = *t;
    let items = TrackMenuItem::with_takes(TrackMenuItem::for_track(frozen, automation), takes)
        .into_iter()
        .enumerate()
        .map(|(i, item)| {
            let dim = blocked && item == TrackMenuItem::Freeze;
            div()
                .id(("track-menu-item", i))
                .flex()
                .items_center()
                .h(px(MENU_ITEM_H))
                .px_3()
                .cursor_pointer()
                .text_size(px(FONT_CHIP + 1.0))
                .text_color(Hsla::from(if dim { t.text_dim } else { t.text }))
                .hover(|s| s.bg(Hsla::from(t.control)))
                .child(item.label())
                // Beim Drücken, nicht beim Loslassen: das Menü schließt sich schon beim Drücken.
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |page, _, _, cx| page.pick_menu_item(item, cx)),
                )
        });
    deferred(
        anchored().position(at).snap_to_window().child(
            div()
                .id("track-menu")
                .w(px(MENU_W))
                .py_1()
                .occlude()
                .rounded(px(CHIP_RADIUS))
                .border_1()
                .border_color(Hsla::from(t.border_strong))
                .bg(Hsla::from(t.panel))
                .children(items)
                .on_mouse_down_out(cx.listener(|page, _, _, cx| page.close_menu(cx))),
        ),
    )
    .with_priority(4)
    .into_any_element()
}
