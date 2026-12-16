//! Spurliste der Song Seite: Spalten TRACK, INSERTS und SENDS.
//!
//! Dieser Teil ist reine Logik ohne gpui: welche Spuren, welche Plätze und welche Texte
//! gezeigt werden.

use std::ops::Range;

use gpui::{
    Anchor, AnyElement, Context, Div, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Stateful, StatefulInteractiveElement,
    Styled, anchored, deferred, div, point, prelude::FluentBuilder, px,
};
use rustdaw_model::{Project, Rgb, Slot, Track, TrackId, TrackKind};

use crate::assets::{Icon, icon};
use crate::design::{
    CHIP_GAP, CHIP_H, CHIP_PAD_X, CHIP_RADIUS, FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_SMALL,
    HEADER_INSERTS_TOGGLE_PAD_R, HEADER_LABEL_H, HEADER_SENDS_TOGGLE_PAD_R, HEADER_TRACK_PAD_L,
    ICON_S, INSERT_MENU_ITEM_H, INSERT_MENU_PAD_X, INSERT_MENU_W, INSERTS_PAD_L, PICKER_CELL,
    PICKER_COLUMNS, PICKER_DOT, PICKER_GAP, PICKER_OFFSET, PICKER_PAD, PICKER_RING, PLUS_MIN_W,
    PLUS_W, REC_RING, SEND_CHIP_GAP, SEND_CHIP_H, SEND_CHIP_PAD_X, SENDS_PAD_L, TRACK_BUTTON,
    TRACK_BUTTON_GAP, TRACK_BUTTON_PAD_R, TRACK_NAME_GAP, TRACK_PAD_L, TRACK_ROW_H, TRACK_SWATCH,
};
use crate::history::{TrackFlag, TrackFlagEdit};
use crate::pages::song::{InsertMenu, SongPage};
use crate::song::colors::swatches;
use crate::song::inserts::{self, EFFECTS, chip_menu, is_bypassed};
use crate::song::send_overlay::SendUi;
use crate::song::sends::{Rect, can_have_sends, nth_free_slot};
use crate::song::track_layout::{COLLAPSED_ROW_H, ColumnWidths};
use crate::song::track_manage_view::{self, RowUi};
use crate::song::track_volume;
use crate::song::track_volume_view;
use crate::theme::Theme;

/// Anzahl der Plätze, die eine Spalte auf einmal zeigt.
pub const VISIBLE_SLOTS: usize = 5;

/// Welche Hälfte der zehn Plätze eine Spalte zeigt: A bis E oder F bis J.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SlotWindow {
    /// Plätze A bis E (Index 0 bis 4), die Voreinstellung.
    #[default]
    AE,
    /// Plätze F bis J (Index 5 bis 9).
    FJ,
}

impl SlotWindow {
    /// Beide Fenster in der Reihenfolge des Umschalters.
    pub const ALL: [SlotWindow; 2] = [SlotWindow::AE, SlotWindow::FJ];

    /// Indizes der gezeigten Plätze.
    pub const fn range(self) -> Range<usize> {
        match self {
            Self::AE => 0..VISIBLE_SLOTS,
            Self::FJ => VISIBLE_SLOTS..2 * VISIBLE_SLOTS,
        }
    }

    /// Beschriftung im Umschalter, "A-E" oder "F-J".
    pub const fn label(self) -> &'static str {
        match self {
            Self::AE => "A-E",
            Self::FJ => "F-J",
        }
    }
}

/// Ein Send Chip: Name des Ziels und fertig formatierter Pegel.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SendChip {
    /// Platz des Sends in der Spur, 0 bis 9.
    pub slot: usize,
    /// Name der Zielspur, `?` wenn sie fehlt.
    pub name: String,
    /// Pegel, etwa `-14.0 dB`.
    pub level: String,
}

/// Formatiert einen Pegel für die Chips: eine Nachkommastelle und " dB", also `-14.0 dB`.
/// Minus unendlich wird `-∞ dB`, kein Wert (NaN) `- dB`, ein Wert, der auf null rundet, `0.0 dB`.
pub fn db_label(db: f32) -> String {
    if db == f32::NEG_INFINITY {
        return "-∞ dB".to_string();
    }
    if db.is_nan() {
        return "- dB".to_string();
    }
    let text = format!("{db:.1}");
    // Kleine negative Werte runden auf "-0.0", das ist kein sinnvoller Anblick.
    let text = if text == "-0.0" { "0.0" } else { &text };
    format!("{text} dB")
}

/// Die Spuren der Spurliste von oben nach unten: erst alle normalen Spuren, darunter alle Bus
/// Spuren (Send Spuren), jeweils in der Reihenfolge der Projektliste.
pub fn list_tracks(project: &Project) -> impl Iterator<Item = &Track> {
    let normal = project.tracks.iter().filter(|t| t.kind != TrackKind::Bus);
    let buses = project.tracks.iter().filter(|t| t.kind == TrackKind::Bus);
    normal.chain(buses)
}

/// Eine Zeile der Spurliste von oben nach unten (siehe [`list_rows`]).
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ListRow<'a> {
    /// Eine Spur, normal oder Bus.
    Track(&'a Track),
    /// Die Zeile "+ Spur" hinter der letzten normalen Spur.
    AddTrack,
    /// Die Zeile "+ Send Spur" ganz unten.
    AddSend,
}

/// Alle Zeilen der Spurliste von oben nach unten: die normalen Spuren, "+ Spur", die Bus
/// Spuren und "+ Send Spur". Die Ansicht und die Zeitleiste (siehe `song::wiring`) legen ihre
/// Zeilen nach dieser einen Liste.
pub fn list_rows(project: &Project) -> Vec<ListRow<'_>> {
    let mut rows: Vec<ListRow<'_>> = list_tracks(project)
        .filter(|t| t.kind != TrackKind::Bus)
        .map(ListRow::Track)
        .collect();
    rows.push(ListRow::AddTrack);
    rows.extend(
        list_tracks(project)
            .filter(|t| t.kind == TrackKind::Bus)
            .map(ListRow::Track),
    );
    rows.push(ListRow::AddSend);
    rows
}

/// Die Insert Plätze im Fenster: der Name des Plugins oder `None` für einen freien Platz.
/// Immer [`VISIBLE_SLOTS`] Einträge.
pub fn insert_cells(track: &Track, window: SlotWindow) -> Vec<Option<&str>> {
    window
        .range()
        .map(|i| match track.inserts.get(i) {
            Some(Slot::Plugin { name, .. }) => Some(name.as_str()),
            _ => None,
        })
        .collect()
}

/// Ob die Zeile einen Aufnahme Knopf hat. Bus Spuren nehmen nichts auf.
pub fn has_rec_button(track: &Track) -> bool {
    track.kind != TrackKind::Bus
}

/// Wie viele "+" Felder die Send Spalte zeigt. Ohne Chips ein Feld pro freiem Platz (fünf
/// leere Felder wie bei den Inserts), mit Chips nur ein "+" am Ende, solange ein Platz frei ist.
pub fn send_plus_count(track: &Track, window: SlotWindow) -> usize {
    let free = window
        .range()
        .filter(|&i| track.sends.get(i).is_some_and(|s| s.target.is_none()))
        .count();
    let chips = window.range().count() - free.min(window.range().count());
    if chips == 0 { free } else { free.min(1) }
}

/// Die belegten Sends im Fenster in Platz Reihenfolge. Freie Plätze zeigt die Liste nicht,
/// am Ende steht ein einziges "+".
pub fn send_chips(project: &Project, track: &Track, window: SlotWindow) -> Vec<SendChip> {
    window
        .range()
        .filter_map(|slot| {
            let send = track.sends.get(slot)?;
            let target = send.target?;
            Some(SendChip {
                slot,
                name: project
                    .track(target)
                    .map_or_else(|| "?".to_string(), |t| t.name.clone()),
                level: db_label(send.level_db),
            })
        })
        .collect()
}

/// Ob der Schalter der Spur gerade gesetzt ist.
pub fn flag_value(track: &Track, flag: TrackFlag) -> bool {
    match flag {
        TrackFlag::Mute => track.mute,
        TrackFlag::Solo => track.solo,
        TrackFlag::RecArm => track.rec_arm,
    }
}

/// Der Edit, der den Schalter der Spur umlegt, `None` wenn es die Spur nicht gibt.
pub fn toggle_edit(project: &Project, track: TrackId, flag: TrackFlag) -> Option<TrackFlagEdit> {
    let t = project.track(track)?;
    Some(TrackFlagEdit {
        track,
        name: t.name.clone(),
        flag,
        value: !flag_value(t, flag),
    })
}

// ---- Ansicht ----------------------------------------------------------------------------

/// Kopfzeile der Spurliste: TRACK, INSERTS und SENDS mit je einem Umschalter A-E / F-J.
///
/// Der Titel der Spalten folgt dem gewählten Fenster ("INSERTS F-J"). Ein Klick auf A-E oder
/// F-J schaltet das Fenster der Spalte in der Seite um.
pub fn header(
    theme: &Theme,
    height: f32,
    inserts: SlotWindow,
    sends: SlotWindow,
    cols: ColumnWidths,
    cx: &mut Context<SongPage>,
) -> Div {
    let t = *theme;
    let column = |w: f32| {
        div()
            .relative()
            .flex_none()
            .w(px(w))
            .h_full()
            .overflow_hidden()
            .text_size(px(FONT_LABEL))
            .text_color(Hsla::from(t.text))
    };
    let label = |text: String, pad_l: f32| {
        div()
            .flex()
            .items_center()
            .h(px(HEADER_LABEL_H.min(height)))
            .pl(px(pad_l))
            .whitespace_nowrap()
            .child(text)
    };
    div()
        .flex()
        .flex_none()
        .w(px(cols.total()))
        .h(px(height))
        .bg(Hsla::from(t.surface))
        .border_b_1()
        .border_color(Hsla::from(t.border))
        .child(column(cols.track).child(label("TRACK".to_string(), HEADER_TRACK_PAD_L)))
        .child(
            column(cols.inserts)
                .children(
                    header_label("INSERTS", "INS", inserts, cols.inserts)
                        .map(|text| label(text, INSERTS_PAD_L)),
                )
                .child(window_toggle(
                    "inserts-window",
                    inserts,
                    HEADER_INSERTS_TOGGLE_PAD_R,
                    HEADER_LABEL_H.min(height),
                    &t,
                    cx,
                    SongPage::set_insert_window,
                )),
        )
        .child(
            column(cols.sends)
                .children(
                    header_label("SENDS", "SND", sends, cols.sends)
                        .map(|text| label(text, SENDS_PAD_L)),
                )
                .child(window_toggle(
                    "sends-window",
                    sends,
                    HEADER_SENDS_TOGGLE_PAD_R,
                    HEADER_LABEL_H.min(height),
                    &t,
                    cx,
                    SongPage::set_send_window,
                )),
        )
}

/// Der Umschalter "A-E | F-J": das aktive Fenster in Akzentfarbe und unterstrichen, das
/// andere gedämpft. `pick` setzt das Fenster in der Seite.
fn window_toggle(
    id: &'static str,
    active: SlotWindow,
    pad_r: f32,
    row_h: f32,
    t: &Theme,
    cx: &mut Context<SongPage>,
    pick: fn(&mut SongPage, SlotWindow, &mut Context<SongPage>),
) -> Div {
    let t = *t;
    let mut row = div()
        .absolute()
        .top_0()
        .right(px(pad_r))
        .flex()
        .items_center()
        .h(px(row_h))
        .gap(px(8.0));
    for (i, window) in SlotWindow::ALL.into_iter().enumerate() {
        if i > 0 {
            row = row.child(
                div()
                    .w(px(1.0))
                    .h(px(FONT_LABEL))
                    .bg(Hsla::from(t.border_strong)),
            );
        }
        let selected = window == active;
        let item = div()
            .id(format!("{id}-{}", window.label()))
            .cursor_pointer()
            .whitespace_nowrap()
            .pb(px(1.0))
            .child(window.label());
        let item = if selected {
            item.text_color(Hsla::from(t.accent))
                .border_b_2()
                .border_color(Hsla::from(t.accent))
        } else {
            item.text_color(Hsla::from(t.text_dim))
                .border_b_2()
                .border_color(gpui::transparent_black())
                .hover(|s| s.text_color(Hsla::from(t.text)))
        };
        row = row.child(item.on_click(cx.listener(move |page, _, _window, cx| {
            pick(page, window, cx);
        })));
    }
    row
}

/// Die Zeilen der Spurliste von oben nach unten, alle [`TRACK_ROW_H`] hoch: die normalen
/// Spuren, direkt darunter "+ Spur", dann die Send Spuren (Busse) und ganz unten "+ Send Spur".
/// Bei leerem Projekt steht "+ Spur" ganz oben.
///
/// Der Entwurf zeigt die Lead Vocal Zeile höher (darunter liegen Takes). Takes und Comping
/// gehören nicht zu v1, deshalb haben alle Zeilen dieselbe Höhe.
pub fn rows(
    project: &Project,
    theme: &Theme,
    inserts: SlotWindow,
    sends: SlotWindow,
    cx: &mut Context<SongPage>,
) -> Vec<Stateful<Div>> {
    rows_with_ui(
        project,
        theme,
        inserts,
        sends,
        &RowUi::default(),
        &SendUi::default(),
        cx,
    )
}

/// Wie [`rows`], dazu mit Auswahl, Namenseingabe und Farbauswahl der Spurverwaltung.
pub fn rows_with_ui(
    project: &Project,
    theme: &Theme,
    inserts: SlotWindow,
    sends: SlotWindow,
    ui: &RowUi,
    send_ui: &SendUi,
    cx: &mut Context<SongPage>,
) -> Vec<Stateful<Div>> {
    list_rows(project)
        .into_iter()
        .map(|entry| match entry {
            ListRow::Track(track) => row(project, track, theme, inserts, sends, ui, send_ui, cx),
            ListRow::AddTrack => add_row("add-track", "Spur", ui.cols.total(), theme)
                .on_click(cx.listener(|page, _, _window, cx| page.add_track(TrackKind::Audio, cx))),
            ListRow::AddSend => add_row("add-send-track", "Send Spur", ui.cols.total(), theme)
                .on_click(cx.listener(|page, _, _window, cx| page.add_send_track(cx))),
        })
        .collect()
}

/// Eine Zeile "+ <Text>" am Ende einer Gruppe, der Aufrufer hängt den Klick an.
fn add_row(id: &'static str, label: &'static str, width: f32, theme: &Theme) -> Stateful<Div> {
    let t = *theme;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(TRACK_NAME_GAP))
        .w(px(width))
        .h(px(TRACK_ROW_H))
        .pl(px(TRACK_PAD_L))
        .border_b_1()
        .border_color(Hsla::from(t.border))
        .cursor_pointer()
        .text_size(px(FONT_CHIP))
        .text_color(Hsla::from(t.text_muted))
        .hover(|s| s.text_color(Hsla::from(t.text)))
        .child(
            icon(Icon::Plus)
                .size(px(ICON_S))
                .flex_none()
                .text_color(Hsla::from(t.text_muted)),
        )
        .child(label)
}

/// Das Farbquadrat der Spur. Gedrückt hält man darin die Spur zum Ziehen (siehe
/// [`track_manage_view::swatch`]), ein Klick ohne Bewegung öffnet oder schließt die Farbauswahl,
/// die als Popover unter dem Quadrat hängt.
fn swatch(
    project: &Project,
    track: &Track,
    theme: &Theme,
    ui: &RowUi,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *theme;
    let id = track.id;
    let square = track_manage_view::swatch(track, cx)
        .relative()
        .on_click(cx.listener(move |page, _, window, cx| {
            page.toggle_color_picker(id, window, cx);
        }));
    match ui.picker {
        Some((open, focus)) if open == id => square.child(color_picker(project, id, &t, focus, cx)),
        _ => square,
    }
}

/// Das Popover der Farbauswahl: ein Raster der Palettenfarben. Die Farbe der Spur trägt einen
/// Ring, Farben anderer Spuren einen kleinen Punkt (ein Klick darauf tauscht die Farben).
/// Escape oder ein Klick daneben schließt. Das Popover wird zuletzt gezeichnet und nicht von der
/// scrollenden Liste abgeschnitten.
fn color_picker(
    project: &Project,
    track: TrackId,
    t: &Theme,
    focus: &FocusHandle,
    cx: &mut Context<SongPage>,
) -> AnyElement {
    let t = *t;
    let columns = PICKER_COLUMNS as f32;
    let grid_w = columns * PICKER_CELL + (columns - 1.0) * PICKER_GAP;
    let mut grid = div().flex().flex_wrap().gap(px(PICKER_GAP)).w(px(grid_w));
    for (i, cell) in swatches(project, &t.track_palette, track)
        .into_iter()
        .enumerate()
    {
        let color = cell.color;
        let mut face = div()
            .flex()
            .items_center()
            .justify_center()
            .size_full()
            .rounded(px(CHIP_RADIUS - 1.0))
            .bg(rgb_hsla(color));
        if cell.used_by.is_some() {
            face = face.child(
                div()
                    .size(px(PICKER_DOT))
                    .rounded_full()
                    .bg(Hsla::from(t.background)),
            );
        }
        let ring = if cell.current {
            Hsla::from(t.text)
        } else {
            gpui::transparent_black()
        };
        grid = grid.child(
            div()
                .id(format!("track-color-{}-{i}", track.0))
                .flex_none()
                .size(px(PICKER_CELL))
                .p(px(PICKER_RING))
                .rounded(px(CHIP_RADIUS + 1.0))
                .border_2()
                .border_color(ring)
                .cursor_pointer()
                .hover(|s| s.border_color(Hsla::from(t.text_muted)))
                .child(face)
                .on_click(cx.listener(move |page, _, _window, cx| {
                    page.set_track_color(track, color, cx);
                })),
        );
    }
    let panel = div()
        .id("color-picker")
        .key_context("ColorPicker")
        .track_focus(focus)
        .on_key_down(cx.listener(|page, event: &KeyDownEvent, _window, cx| {
            if event.keystroke.key == "escape" {
                page.close_color_picker(cx);
            }
        }))
        // Der erste Klick daneben schließt nur und erreicht nichts darunter, auch nicht das
        // Farbquadrat selbst (sonst würde es die Auswahl sofort wieder öffnen).
        .on_mouse_down_out(cx.listener(|page, _, _window, cx| {
            page.close_color_picker(cx);
            cx.stop_propagation();
        }))
        .occlude()
        .p(px(PICKER_PAD))
        .rounded(px(CHIP_RADIUS + 2.0))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .bg(Hsla::from(t.panel))
        .shadow_lg()
        .child(grid);
    deferred(
        anchored()
            .anchor(Anchor::TopLeft)
            .offset(point(px(-PICKER_PAD), px(TRACK_SWATCH + PICKER_OFFSET)))
            .snap_to_window_with_margin(px(8.0))
            .child(panel),
    )
    .with_priority(4)
    .into_any_element()
}

// Eine Zeile braucht Projekt, Spur, Theme, beide Fenster und beide Ansicht Zustände: sie zu
// bündeln würde nur eine Struktur für einen einzigen Aufrufer anlegen.
#[allow(clippy::too_many_arguments)]
fn row(
    project: &Project,
    track: &Track,
    theme: &Theme,
    inserts: SlotWindow,
    sends: SlotWindow,
    ui: &RowUi,
    send_ui: &SendUi,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *theme;
    let id = track.id;
    let cols = ui.cols;
    let collapsed = ui.is_collapsed(id);
    let name = track_manage_view::name(track, ui, &t, cx);
    // Eingeklappt oder zu schmal gibt es keinen Lautstärke Regler, dann bleibt der Name allein.
    let volume_w = if collapsed {
        None
    } else {
        track_volume::slider_width(cols.track)
    };
    let name = match volume_w {
        None => name,
        Some(width) => {
            let dragging = ui.volume_drag == Some(id);
            let bounds = ui.volume_bounds.cloned().unwrap_or_default();
            div()
                .flex()
                .flex_col()
                .justify_center()
                .flex_1()
                .min_w_0()
                .h_full()
                .gap(px(VOLUME_GAP))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .min_w_0()
                        .child(name)
                        .when(dragging || ui.volume_hover == Some(id), |d| {
                            d.child(track_volume_view::value(track, dragging, &t))
                        }),
                )
                .child(
                    div()
                        .ml(px(TRACK_NAME_GAP))
                        .child(track_volume_view::slider(
                            track, width, dragging, &bounds, &t, cx,
                        )),
                )
                .into_any_element()
        }
    };
    let name_cell = div()
        .flex()
        .flex_none()
        .items_center()
        .w(px(cols.track))
        .h_full()
        .pl(px(CHEVRON_PAD_L))
        .pr(px(TRACK_BUTTON_PAD_R))
        .child(chevron(id, collapsed, &t, cx))
        .child(swatch(project, track, &t, ui, cx))
        .child(name)
        .child(
            div()
                .flex()
                .flex_none()
                .gap(px(TRACK_BUTTON_GAP))
                .child(flag_button(track, TrackFlag::Mute, &t, cx))
                .child(flag_button(track, TrackFlag::Solo, &t, cx))
                .child(if has_rec_button(track) {
                    flag_button(track, TrackFlag::RecArm, &t, cx).into_any_element()
                } else {
                    // Leeres Feld, damit M und S bei Bussen an derselben Stelle bleiben.
                    div().size(px(TRACK_BUTTON)).into_any_element()
                }),
        );

    let mut insert_cell = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(CHIP_GAP))
        .w(px(cols.inserts))
        .h_full()
        .pl(px(INSERTS_PAD_L))
        .overflow_hidden();
    if collapsed {
        // Eingeklappt zählt die Spalte nur noch, statt die Chips zu zeigen.
        let used = track
            .inserts
            .iter()
            .filter(|s| matches!(s, Slot::Plugin { .. }))
            .count();
        insert_cell = insert_cell.child(count_label(used, "Insert", "Inserts", &t));
    } else {
        for (cell, name) in insert_cells(track, inserts).into_iter().enumerate() {
            let Some(slot) = inserts::slot_of_cell(inserts, cell) else {
                continue;
            };
            insert_cell = match name {
                Some(name) => insert_cell.child(insert_chip(
                    id,
                    slot,
                    name,
                    is_bypassed(track, slot),
                    &t,
                    cx,
                )),
                None => insert_cell.child(insert_plus(id, slot, &t, cx)),
            };
        }
    }

    let mut send_cell = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(CHIP_GAP))
        .w(px(cols.sends))
        .h_full()
        .pl(px(SENDS_PAD_L))
        .overflow_hidden();
    if collapsed {
        // Send Spuren haben keine Sends, dort bleibt die Spalte leer.
        if can_have_sends(track) {
            let used = track.sends.iter().filter(|s| s.target.is_some()).count();
            send_cell = send_cell.child(count_label(used, "Send", "Sends", &t));
        }
    } else {
        let chips = send_chips(project, track, sends);
        for send in chips {
            let selected = send_ui.open == Some((id, send.slot));
            send_cell = send_cell.child(send_chip(id, &send, selected, send_ui, &t, cx));
        }
        // Send Spuren haben keine Sends (keine Schleifen), also auch kein "+".
        if can_have_sends(track) {
            for n in 0..send_plus_count(track, sends) {
                send_cell = send_cell.child(match nth_free_slot(track, sends, n) {
                    Some(slot) => send_plus(id, slot, send_ui, &t, cx).into_any_element(),
                    None => plus(&t).into_any_element(),
                });
            }
        }
    }

    let row = div()
        .id(format!("track-row-{}", id.0))
        .flex()
        .flex_none()
        .w(px(cols.total()))
        .h(px(if collapsed {
            COLLAPSED_ROW_H
        } else {
            TRACK_ROW_H
        }))
        .border_b_1()
        .border_color(Hsla::from(t.border))
        .text_color(Hsla::from(t.text))
        .when(ui.selected == Some(id), |d| {
            d.bg(track_manage_view::selected_bg(&t))
        })
        .child(name_cell)
        .child(insert_cell)
        .child(send_cell);
    track_manage_view::row_handlers(row, id, cx)
}

/// Abstand des Pfeils vom linken Rand der Zeile.
pub(crate) const CHEVRON_PAD_L: f32 = 6.0;
/// Senkrechter Abstand zwischen Name und Lautstärke Regler.
const VOLUME_GAP: f32 = 2.0;
/// Breite und Höhe der Klickfläche des Pfeils.
pub(crate) const CHEVRON_W: f32 = 16.0;
/// Abstand zwischen Pfeil und Farbquadrat.
pub(crate) const CHEVRON_GAP: f32 = 4.0;
/// Ab dieser Spaltenbreite steht der Titel mit Fenster ("INSERTS A-E"), darunter gekürzt.
const HEADER_FULL_TITLE_W: f32 = 200.0;

/// Ab dieser Breite steht der kurze Titel ("INS") neben dem Umschalter, darunter kein Titel.
const HEADER_SHORT_TITLE_W: f32 = 150.0;

/// Titel einer Spalte, `None` wenn neben dem Umschalter kein Platz mehr ist.
/// Lang mit Fenster ("INSERTS A-E"), kurz ("INS") oder gar nicht: der Umschalter zeigt das
/// Fenster ohnehin, der Titel darf nie unter ihn laufen.
fn header_label(long: &str, short: &str, window: SlotWindow, width: f32) -> Option<String> {
    if width >= HEADER_FULL_TITLE_W {
        Some(format!("{long} {}", window.label()))
    } else if width >= HEADER_SHORT_TITLE_W {
        Some(short.to_string())
    } else {
        None
    }
}

/// Der Pfeil am Anfang der Spurzeile: nach unten bei aufgeklappter, nach rechts bei
/// eingeklappter Spur. Ein Klick klappt um.
fn chevron(
    track: TrackId,
    collapsed: bool,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *t;
    div()
        .id(format!("track-chevron-{}", track.0))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(CHEVRON_W))
        .mr(px(CHEVRON_GAP))
        .rounded(px(CHIP_RADIUS))
        .cursor_pointer()
        .hover(|s| s.bg(Hsla::from(t.control)))
        .child(
            icon(if collapsed {
                Icon::ChevronRight
            } else {
                Icon::ChevronDown
            })
            .size(px(ICON_S))
            .text_color(Hsla::from(t.text_muted)),
        )
        .on_click(cx.listener(move |page, _, _window, cx| page.toggle_collapsed(track, cx)))
}

/// Die Zahl in einer eingeklappten Spalte, etwa "3 Inserts". Schmale Spalten kürzen sie.
fn count_label(n: usize, one: &str, many: &str, t: &Theme) -> Div {
    div()
        .min_w_0()
        .truncate()
        .text_size(px(FONT_CHIP))
        .text_color(Hsla::from(t.text_muted))
        .child(format!("{n} {}", if n == 1 { one } else { many }))
}

/// Ein Knopf M, S oder Rec. Gesetzt ist Mute gelb, Solo blau und Rec mit dunkelrotem Grund
/// (so zeigt der Entwurf die scharfe Lead Vocal). Ein Klick legt den Schalter um.
fn flag_button(
    track: &Track,
    flag: TrackFlag,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *t;
    let on = flag_value(track, flag);
    let id = track.id;
    let tag = match flag {
        TrackFlag::Mute => "mute",
        TrackFlag::Solo => "solo",
        TrackFlag::RecArm => "rec",
    };
    let button = div()
        .id(format!("track-{tag}-{}", id.0))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(TRACK_BUTTON))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border))
        .cursor_pointer()
        .text_size(px(FONT_LABEL));
    let button = match flag {
        TrackFlag::Mute | TrackFlag::Solo => {
            let (letter, active) = if flag == TrackFlag::Mute {
                ("M", t.mute)
            } else {
                ("S", t.solo)
            };
            if on {
                button
                    .bg(Hsla::from(active))
                    .border_color(Hsla::from(active))
                    .text_color(Hsla::from(t.background))
                    .child(letter)
            } else {
                button
                    .bg(Hsla::from(t.control))
                    .text_color(Hsla::from(t.text))
                    .child(letter)
            }
        }
        TrackFlag::RecArm => {
            let ring = div()
                .size(px(REC_RING))
                .rounded_full()
                .border_2()
                .border_color(Hsla::from(if on { t.text } else { t.rec }));
            if on {
                button
                    .bg(Hsla::from(t.rec_armed))
                    .border_color(Hsla::from(t.rec_armed))
                    .child(ring)
            } else {
                button.bg(Hsla::from(t.control)).child(ring)
            }
        }
    };
    button
        .hover(|s| s.border_color(Hsla::from(t.border_strong)))
        .on_click(cx.listener(move |page, _, _window, cx| page.toggle_flag(id, flag, cx)))
}

/// Ein anklickbarer Insert Chip: Linksklick öffnet das Effektfenster, Rechtsklick das Chip
/// Menü (Bypass, Verschieben, Entfernen). Ein umgangenes Plugin (Bypass) ist gedimmt.
fn insert_chip(
    track: TrackId,
    slot: usize,
    name: &str,
    bypassed: bool,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let tc = *t;
    let mut c = chip(name, t)
        .id(format!("insert-chip-{}-{slot}", track.0))
        .cursor_pointer()
        .hover(|s| s.border_color(Hsla::from(tc.border_strong)));
    if bypassed {
        c = c.text_color(Hsla::from(t.text_dim));
    }
    c.on_click(cx.listener(move |page, _: &gpui::ClickEvent, _window, cx| {
        page.open_effect(track, slot, cx);
    }))
    .on_mouse_down(
        MouseButton::Right,
        cx.listener(move |page, e: &MouseDownEvent, _window, cx| {
            page.open_insert_menu(track, slot, e.position, cx);
        }),
    )
}

/// Das anklickbare Plus Feld eines freien Insert Platzes, es öffnet die Effektauswahl.
fn insert_plus(
    track: TrackId,
    slot: usize,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let tc = *t;
    plus(t)
        .id(format!("insert-plus-{}-{slot}", track.0))
        .cursor_pointer()
        .hover(|s| s.bg(Hsla::from(tc.control)))
        .on_click(cx.listener(move |page, e: &gpui::ClickEvent, _window, cx| {
            page.open_insert_menu(track, slot, e.position(), cx);
        }))
}

/// Das kleine Menü am Insert Platz: bei freiem Platz die Liste der Effekte, bei belegtem das
/// Chip Menü. `None`, wenn Spur oder Platz nicht mehr passen (etwa nach einem Undo).
pub fn insert_menu(
    project: &Project,
    menu: &InsertMenu,
    theme: &Theme,
    cx: &mut Context<SongPage>,
) -> Option<gpui::AnyElement> {
    let t = *theme;
    let track = project.track(menu.track)?;
    let slot = menu.slot;
    let row = |id: String, enabled: bool| {
        let r = div()
            .id(id)
            .flex()
            .items_center()
            .justify_between()
            .h(px(INSERT_MENU_ITEM_H))
            .px(px(INSERT_MENU_PAD_X))
            .text_size(px(FONT_CHIP));
        if enabled {
            r.cursor_pointer()
                .text_color(Hsla::from(t.text))
                .hover(|s| s.bg(Hsla::from(t.control)))
        } else {
            r.text_color(Hsla::from(t.text_dim))
        }
    };
    let panel = div()
        .flex()
        .flex_col()
        .w(px(INSERT_MENU_W))
        .py_1()
        .occlude()
        .rounded(px(FIELD_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .bg(Hsla::from(t.panel))
        .on_mouse_down_out(cx.listener(|page, _: &MouseDownEvent, _window, cx| {
            page.close_insert_menu(cx);
        }));
    let panel = if matches!(track.inserts.get(slot), Some(Slot::Plugin { .. })) {
        let mut p = panel;
        for entry in chip_menu(track, slot) {
            let action = entry.action;
            let r = row(format!("insert-menu-{action:?}"), entry.enabled).child(entry.label);
            p = p.child(if entry.enabled {
                r.on_click(cx.listener(move |page, _, _window, cx| page.chip_action(action, cx)))
                    .into_any_element()
            } else {
                r.into_any_element()
            });
        }
        p
    } else {
        let mut p = panel;
        for (i, effect) in EFFECTS.iter().enumerate() {
            p = p.child(
                row(format!("insert-menu-effect-{i}"), true)
                    .child(effect.short)
                    .child(
                        div()
                            .text_size(px(FONT_SMALL))
                            .text_color(Hsla::from(t.text_muted))
                            .child(effect.long),
                    )
                    .on_click(cx.listener(move |page, _, _window, cx| page.pick_effect(i, cx))),
            );
        }
        p
    };
    Some(
        deferred(
            anchored()
                .position(menu.at)
                .anchor(Anchor::TopLeft)
                .snap_to_window_with_margin(px(8.0))
                .child(panel),
        )
        .with_priority(4)
        .into_any_element(),
    )
}

/// Kleinste Breite eines Insert Chips, schmale Spalten kürzen den Namen darauf.
const CHIP_MIN_W: f32 = 28.0;

/// Ein Insert Chip mit dem Namen des Plugins.
fn chip(name: &str, t: &Theme) -> Div {
    div()
        .flex()
        .flex_shrink_1()
        .min_w(px(CHIP_MIN_W))
        .overflow_hidden()
        .items_center()
        .h(px(CHIP_H))
        .px(px(CHIP_PAD_X))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border))
        .bg(Hsla::from(t.control))
        .text_size(px(FONT_CHIP))
        .text_color(Hsla::from(t.text))
        .child(div().min_w_0().truncate().child(name.to_string()))
}

/// Kleinste Breite eines Send Chips in einer schmalen Spalte.
const SEND_CHIP_MIN_W: f32 = 44.0;

/// Ein Send Chip: Name des Ziels und der Pegel in kleiner Schrift. Ein Klick öffnet das Send
/// Fenster, ein Rechtsklick das Menü zum Entfernen. Solange das Fenster offen ist, hat der
/// Chip einen Akzentrahmen (`selected`).
fn send_chip(
    track: TrackId,
    send: &SendChip,
    selected: bool,
    ui: &SendUi,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let slot = send.slot;
    div()
        .id(format!("send-chip-{}-{slot}", track.0))
        .relative()
        .flex()
        .flex_shrink_1()
        .min_w(px(SEND_CHIP_MIN_W))
        .overflow_hidden()
        .items_center()
        .gap(px(SEND_CHIP_GAP))
        .h(px(SEND_CHIP_H))
        .px(px(SEND_CHIP_PAD_X))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(if selected { t.accent } else { t.border }))
        .bg(Hsla::from(t.control))
        .whitespace_nowrap()
        .cursor_pointer()
        .child(
            div()
                .min_w_0()
                .truncate()
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text))
                .child(send.name.clone()),
        )
        .child(
            div()
                .text_size(px(FONT_SMALL))
                .text_color(Hsla::from(t.text_muted))
                .child(send.level.clone()),
        )
        .child(ui.bounds.measure(track, slot))
        .on_click(cx.listener(move |page, _, window, cx| {
            page.open_send_popup(track, slot, window, cx);
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |page, event: &MouseDownEvent, window, cx| {
                let at = Rect {
                    x: f32::from(event.position.x),
                    y: f32::from(event.position.y),
                    w: 0.0,
                    h: 0.0,
                };
                page.open_send_chip_menu(track, slot, at, window, cx);
            }),
        )
}

/// Das "+" eines freien Send Platzes: ein Klick öffnet die Auswahl der Send Spuren.
fn send_plus(
    track: TrackId,
    slot: usize,
    ui: &SendUi,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *t;
    plus(&t)
        .id(format!("send-plus-{}-{slot}", track.0))
        .relative()
        .cursor_pointer()
        .hover(|s| s.bg(Hsla::from(t.control)))
        .child(ui.bounds.measure(track, slot))
        .on_click(cx.listener(move |page, _, window, cx| {
            page.open_send_menu(track, slot, window, cx);
        }))
}

/// Das Plus Feld für einen freien Platz. Es schrumpft, wenn die Chips den Platz brauchen.
fn plus(t: &Theme) -> Div {
    div()
        .flex()
        .flex_shrink_1()
        .items_center()
        .justify_center()
        .w(px(PLUS_W))
        .min_w(px(PLUS_MIN_W))
        .h(px(CHIP_H))
        .overflow_hidden()
        .child(
            icon(Icon::Plus)
                .size(px(ICON_S))
                .flex_none()
                .text_color(Hsla::from(t.text_muted)),
        )
}

/// Eine Modellfarbe als gpui Farbe.
pub(crate) fn rgb_hsla(c: Rgb) -> Hsla {
    gpui::rgb(u32::from(c.0) << 16 | u32::from(c.1) << 8 | u32::from(c.2)).into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::demo::demo_project;
    use rustdaw_model::{Rgb, Send, Slot, TrackId, TrackKind};

    /// Das Demo Projekt mit den Effekten aus dem Entwurf: Inserts und Sends belegt, dazu die
    /// vier Bus Spuren als Send Ziele. Das Demo selbst startet bewusst leer, die Chips müssen
    /// aber weiter getestet sein.
    fn fixture() -> Project {
        let mut p = demo_project();
        let buses: Vec<TrackId> = ["Room", "Para", "Plate", "Delay"]
            .into_iter()
            .map(|name| {
                let id = p.next_track_id();
                p.tracks
                    .push(Track::new(id, name, Rgb(0x8e, 0x94, 0x9a), TrackKind::Bus));
                id
            })
            .collect();
        let (room, para, plate, delay) = (buses[0], buses[1], buses[2], buses[3]);
        #[allow(clippy::type_complexity)]
        let table: [(&str, &[&str], [(TrackId, f32); 2]); 8] = [
            (
                "Drums",
                &["EQ", "Comp", "Sat"],
                [(room, -14.0), (para, -18.0)],
            ),
            ("Bass", &["EQ", "Comp"], [(room, -16.0), (plate, -20.0)]),
            ("Piano", &["EQ", "Reverb"], [(room, -18.0), (delay, -22.0)]),
            (
                "Guitar L",
                &["EQ", "Comp", "Sat"],
                [(room, -15.0), (plate, -19.0)],
            ),
            ("Guitar R", &["EQ", "Comp"], [(room, -15.0), (plate, -19.0)]),
            (
                "Lead Vocal",
                &["EQ", "Comp", "DeEss", "Reverb"],
                [(room, -12.0), (delay, -18.0)],
            ),
            (
                "Harmony",
                &["EQ", "Comp", "Reverb"],
                [(room, -17.0), (plate, -20.0)],
            ),
            ("Strings", &["Reverb"], [(room, -20.0), (delay, -24.0)]),
        ];
        for (name, plugins, sends) in table {
            let Some(t) = p.tracks.iter_mut().find(|t| t.name == name) else {
                panic!("{name} fehlt")
            };
            for (slot, plugin) in t.inserts.iter_mut().zip(plugins) {
                *slot = Slot::Plugin {
                    name: (*plugin).to_string(),
                    bypass: false,
                };
            }
            for (slot, (target, level_db)) in t.sends.iter_mut().zip(sends) {
                *slot = Send {
                    target: Some(target),
                    level_db,
                    ..Send::default()
                };
            }
        }
        p
    }

    fn row_names(p: &Project) -> Vec<String> {
        list_rows(p)
            .into_iter()
            .map(|r| match r {
                ListRow::Track(t) => t.name.clone(),
                ListRow::AddTrack => "+Spur".to_string(),
                ListRow::AddSend => "+Send".to_string(),
            })
            .collect()
    }

    #[test]
    fn header_titles_shrink_and_vanish_in_narrow_columns() {
        let w = SlotWindow::ALL[0];
        assert_eq!(
            header_label("INSERTS", "INS", w, 234.0),
            Some(format!("INSERTS {}", w.label()))
        );
        assert_eq!(
            header_label("INSERTS", "INS", w, HEADER_SHORT_TITLE_W),
            Some("INS".to_string())
        );
        // Darunter passt neben dem Umschalter kein Titel mehr, er fällt weg.
        assert_eq!(header_label("INSERTS", "INS", w, 110.0), None);
    }

    #[test]
    fn an_empty_project_lists_the_two_add_rows() {
        assert_eq!(row_names(&Project::new("t")), ["+Spur", "+Send"]);
    }

    #[test]
    fn add_track_sits_between_the_normal_tracks_and_the_buses() {
        let mut p = fixture();
        assert_eq!(row_names(&p).iter().filter(|n| *n == "+Spur").count(), 1);
        let names = row_names(&p);
        let tail: Vec<&str> = names[names.len() - 7..names.len() - 1]
            .iter()
            .map(String::as_str)
            .collect();
        assert_eq!(tail, ["Strings", "+Spur", "Room", "Para", "Plate", "Delay"]);
        assert_eq!(names.last().map(String::as_str), Some("+Send"));
        // Nur Busse: "+ Spur" steht ganz oben.
        p.tracks.retain(|t| t.kind == TrackKind::Bus);
        assert_eq!(
            row_names(&p),
            ["+Spur", "Room", "Para", "Plate", "Delay", "+Send"]
        );
    }

    #[test]
    fn windows_cover_slots_zero_to_five_and_five_to_ten() {
        assert_eq!(SlotWindow::AE.range(), 0..5);
        assert_eq!(SlotWindow::FJ.range(), 5..10);
        assert_eq!(SlotWindow::AE.range().len(), VISIBLE_SLOTS);
        assert_eq!(SlotWindow::FJ.range().end, rustdaw_model::INSERT_SLOTS);
    }

    #[test]
    fn window_labels_and_default() {
        assert_eq!(SlotWindow::AE.label(), "A-E");
        assert_eq!(SlotWindow::FJ.label(), "F-J");
        assert_eq!(SlotWindow::default(), SlotWindow::AE);
        assert_eq!(SlotWindow::ALL, [SlotWindow::AE, SlotWindow::FJ]);
    }

    #[test]
    fn db_label_has_one_decimal_and_unit() {
        assert_eq!(db_label(-14.0), "-14.0 dB");
        assert_eq!(db_label(-18.0), "-18.0 dB");
        assert_eq!(db_label(-22.04), "-22.0 dB");
        assert_eq!(db_label(-22.06), "-22.1 dB");
        assert_eq!(db_label(3.0), "3.0 dB");
        assert_eq!(db_label(0.0), "0.0 dB");
    }

    #[test]
    fn db_label_never_shows_negative_zero_and_handles_non_finite_values() {
        assert_eq!(db_label(-0.0), "0.0 dB");
        assert_eq!(db_label(-0.04), "0.0 dB");
        assert_eq!(db_label(f32::NEG_INFINITY), "-∞ dB");
        assert_eq!(db_label(f32::NAN), "- dB");
    }

    #[test]
    fn list_tracks_puts_buses_after_the_normal_tracks() {
        let mut p = fixture();
        // Ein Bus mitten zwischen den Spuren und eine Spur am Ende.
        let id = p.next_track_id();
        p.tracks
            .insert(2, Track::new(id, "Mitte", Rgb(1, 1, 1), TrackKind::Bus));
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "Ende", Rgb(1, 1, 1), TrackKind::Audio));
        let names: Vec<&str> = list_tracks(&p).map(|t| t.name.as_str()).collect();
        assert_eq!(names.len(), p.tracks.len());
        assert_eq!(names[8], "Ende");
        // Innerhalb der Gruppen bleibt die Reihenfolge der Liste.
        assert_eq!(&names[9..], ["Mitte", "Room", "Para", "Plate", "Delay"]);
        assert_eq!(&names[..3], ["Drums", "Bass", "Piano"]);
    }

    #[test]
    fn only_buses_lack_the_rec_button() {
        let p = fixture();
        for t in &p.tracks {
            assert_eq!(has_rec_button(t), t.kind != TrackKind::Bus, "{}", t.name);
        }
    }

    #[test]
    fn list_tracks_without_buses_keeps_the_order() {
        let p = demo_project();
        assert_eq!(list_tracks(&p).count(), 8);
        assert_eq!(
            list_tracks(&p).next().map(|t| t.name.as_str()),
            Some("Drums")
        );
        assert!(list_tracks(&p).all(|t| t.kind != TrackKind::Bus));
        assert_eq!(list_tracks(&Project::new("leer")).count(), 0);
    }

    fn drums(p: &Project) -> &Track {
        p.tracks
            .iter()
            .find(|t| t.name == "Drums")
            .unwrap_or_else(|| panic!("Drums fehlt"))
    }

    #[test]
    fn insert_cells_show_plugins_then_free_slots() {
        let p = fixture();
        assert_eq!(
            insert_cells(drums(&p), SlotWindow::AE),
            [Some("EQ"), Some("Comp"), Some("Sat"), None, None]
        );
        assert_eq!(insert_cells(drums(&p), SlotWindow::FJ), [None; 5]);
    }

    #[test]
    fn insert_cells_follow_the_window_for_plugins_in_f_to_j() {
        let mut t = Track::new(TrackId(0), "T", Rgb(0, 0, 0), TrackKind::Audio);
        t.inserts[5] = Slot::Plugin {
            name: "Limiter".into(),
            bypass: false,
        };
        t.inserts[4] = Slot::Plugin {
            name: "Sat".into(),
            bypass: true,
        };
        assert_eq!(
            insert_cells(&t, SlotWindow::AE),
            [None, None, None, None, Some("Sat")]
        );
        assert_eq!(
            insert_cells(&t, SlotWindow::FJ),
            [Some("Limiter"), None, None, None, None]
        );
    }

    #[test]
    fn send_chips_name_the_bus_and_format_the_level() {
        let p = fixture();
        let chips = send_chips(&p, drums(&p), SlotWindow::AE);
        assert_eq!(
            chips,
            [
                SendChip {
                    slot: 0,
                    name: "Room".into(),
                    level: "-14.0 dB".into()
                },
                SendChip {
                    slot: 1,
                    name: "Para".into(),
                    level: "-18.0 dB".into()
                },
            ]
        );
        assert!(send_chips(&p, drums(&p), SlotWindow::FJ).is_empty());
    }

    #[test]
    fn send_chips_skip_free_slots_and_survive_a_missing_target() {
        let p = fixture();
        let mut t = drums(&p).clone();
        t.sends[0] = Send::default();
        t.sends[7] = Send {
            target: Some(TrackId(999)),
            level_db: -6.0,
            ..Send::default()
        };
        let ae = send_chips(&p, &t, SlotWindow::AE);
        assert_eq!(ae.len(), 1);
        assert_eq!(ae[0].slot, 1);
        let fj = send_chips(&p, &t, SlotWindow::FJ);
        assert_eq!(fj.len(), 1);
        assert_eq!((fj[0].slot, fj[0].name.as_str()), (7, "?"));
    }

    #[test]
    fn flag_value_reads_the_matching_field() {
        let p = fixture();
        let vocal = p.tracks.iter().find(|t| t.name == "Lead Vocal");
        let Some(vocal) = vocal else {
            panic!("Lead Vocal fehlt")
        };
        assert!(flag_value(vocal, TrackFlag::RecArm));
        assert!(!flag_value(vocal, TrackFlag::Mute));
        assert!(!flag_value(vocal, TrackFlag::Solo));
    }

    #[test]
    fn toggle_edit_sets_the_opposite_value_and_names_the_track() {
        let p = fixture();
        let drums = drums(&p).id;
        let edit = toggle_edit(&p, drums, TrackFlag::Mute);
        assert_eq!(
            edit,
            Some(TrackFlagEdit {
                track: drums,
                name: "Drums".into(),
                flag: TrackFlag::Mute,
                value: true,
            })
        );
        let vocal = p.tracks.iter().find(|t| t.rec_arm).map(|t| t.id);
        let Some(vocal) = vocal else {
            panic!("keine scharfe Spur")
        };
        let off = toggle_edit(&p, vocal, TrackFlag::RecArm);
        assert_eq!(off.map(|e| e.value), Some(false));
    }

    #[test]
    fn toggle_edit_for_a_missing_track_is_none() {
        let p = fixture();
        assert_eq!(toggle_edit(&p, TrackId(999), TrackFlag::Solo), None);
    }

    fn plus_count(p: &Project, name: &str, window: SlotWindow) -> usize {
        let Some(t) = p.tracks.iter().find(|t| t.name == name) else {
            panic!("{name} fehlt")
        };
        send_plus_count(t, window)
    }

    #[test]
    fn empty_sends_show_five_plus_fields() {
        let p = demo_project();
        assert_eq!(plus_count(&p, "Drums", SlotWindow::AE), 5);
        assert_eq!(plus_count(&p, "Drums", SlotWindow::FJ), 5);
    }

    #[test]
    fn sends_with_chips_end_in_a_single_plus_while_a_slot_is_free() {
        let p = fixture();
        assert_eq!(plus_count(&p, "Drums", SlotWindow::AE), 1);
        // Im Fenster F-J ist nichts belegt: wieder fünf freie Felder.
        assert_eq!(plus_count(&p, "Drums", SlotWindow::FJ), 5);
    }

    #[test]
    fn a_full_send_window_has_no_plus() {
        let mut p = fixture();
        let Some(t) = p.tracks.iter_mut().find(|t| t.name == "Drums") else {
            panic!("Drums fehlt")
        };
        for send in &mut t.sends[..5] {
            send.target = Some(TrackId(8));
        }
        assert_eq!(plus_count(&p, "Drums", SlotWindow::AE), 0);
    }
}
