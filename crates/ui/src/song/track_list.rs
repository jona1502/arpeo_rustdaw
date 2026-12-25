//! Spurliste der Song Seite: Spalten TRACK, INSERTS und SENDS.
//!
//! Dieser Teil ist reine Logik ohne gpui: welche Spuren, welche Plätze und welche Texte
//! gezeigt werden.

use std::ops::Range;

use gpui::{
    Anchor, AnyElement, Context, Div, ExternalPaths, FocusHandle, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, anchored, deferred, div, point, prelude::FluentBuilder, px,
};
use rustdaw_model::{AutoLane, Project, Rgb, Slot, Take, TakeGroup, Track, TrackId, TrackKind};

use crate::assets::{Icon, icon};
use crate::design::{
    CHIP_GAP, CHIP_RADIUS, FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_SMALL,
    HEADER_INSERTS_TOGGLE_PAD_R, HEADER_LABEL_H, HEADER_SENDS_TOGGLE_PAD_R, HEADER_TRACK_PAD_L,
    ICON_S, INSERT_MENU_ITEM_H, INSERT_MENU_PAD_X, INSERT_MENU_W, INSERTS_PAD_L, MENU_MAX_H,
    PICKER_CELL, PICKER_COLUMNS, PICKER_DOT, PICKER_GAP, PICKER_OFFSET, PICKER_PAD, PICKER_RING,
    REC_RING, SENDS_PAD_L, TRACK_BUTTON, TRACK_BUTTON_GAP, TRACK_BUTTON_PAD_R, TRACK_NAME_GAP,
    TRACK_PAD_L, TRACK_ROW_H, TRACK_SWATCH,
};
use crate::dnd::DragPayload;
use crate::fx_chains::CHAINS_ENTRY;
use crate::history::{TrackFlag, TrackFlagEdit};
use crate::instrument;
use crate::mixer::view::NameTip;
use crate::monitor::{MONITOR_TIP, has_monitor_button};
use crate::pages::song::{InsertMenu, SongEvent, SongPage};
use crate::popup::effect_logic::InsertOwner;
use crate::song::colors::swatches;
use crate::song::inserts::{self, chip_menu, is_bypassed};
use crate::song::lane_rows::{LanesShown, has_add_row, visible_lanes, visible_master_lanes};
use crate::song::lane_rows_view;
use crate::song::plugin_choice::{choice, choices};
use crate::song::send_overlay::SendUi;
use crate::song::sends::{can_have_sends, nth_free_slot};
use crate::song::slot_widgets;
use crate::song::take_rows::take_rows;
use crate::song::take_rows_view;
use crate::song::track_layout::{COLLAPSED_ROW_H, ColumnWidths};
use crate::song::track_manage_view::{self, RowUi};
use crate::song::track_volume;
use crate::song::track_volume_view;
use crate::theme::Theme;
use crate::timeline::arrange::{SECTION_HINT, SECTION_LANE_LABEL};
use crate::timeline::lane_target::LaneOwner;
use crate::widgets::floating::Floating;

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
    /// Die Zeile eines Takes unter seiner Spur (ADR 0038).
    Take {
        /// Die Spur der Gruppe.
        track: &'a Track,
        /// Die Gruppe.
        group: &'a TakeGroup,
        /// Der Take.
        take: &'a Take,
    },
    /// Die Fußzeile unter den Takes einer Gruppe.
    TakeFooter {
        /// Die Spur der Gruppe.
        track: &'a Track,
        /// Die Gruppe.
        group: &'a TakeGroup,
    },
    /// Eine Automation Zeile unter ihrer Spur (ADR 0040).
    Lane {
        /// Die Spur, der die Lane gehört.
        track: &'a Track,
        /// Die Lane.
        lane: &'a AutoLane,
    },
    /// Die Zeile "+ Lane" unter den Automation Zeilen einer Spur.
    AddLane(&'a Track),
    /// Eine Automation Zeile des Masters, ganz oben unter der Master Zeile.
    MasterLane(&'a AutoLane),
    /// Die Zeile "+ Lane" des Masters.
    MasterAddLane,
    /// Die Zeile "+ Spur" hinter der letzten normalen Spur.
    AddTrack,
    /// Die Zeile "+ Send Spur" ganz unten.
    AddSend,
}

/// Alle Zeilen der Spurliste von oben nach unten: die normalen Spuren, "+ Spur", die Bus
/// Spuren und "+ Send Spur". Die Ansicht und die Zeitleiste (siehe `song::wiring`) legen ihre
/// Zeilen nach dieser einen Liste. Ohne Automation Zeilen, siehe [`list_rows_with`].
pub fn list_rows(project: &Project) -> Vec<ListRow<'_>> {
    list_rows_with(project, &LanesShown::default())
}

/// Wie [`list_rows`], dazu die Automation Zeilen der Spuren in `shown`: je Lane eine Zeile und
/// darunter "+ Lane", solange die Spur noch ein freies Ziel hat. Zeigt `shown` den Master, stehen
/// seine Zeilen ganz oben, vor der ersten Spur (unter der festen Master Zeile).
pub fn list_rows_with<'a>(project: &'a Project, shown: &LanesShown) -> Vec<ListRow<'a>> {
    let push_track = |rows: &mut Vec<ListRow<'a>>, t: &'a Track| {
        rows.push(ListRow::Track(t));
        if shown.takes_shown(t.id) {
            rows.extend(take_rows(t).map(|row| match row.take {
                Some(take) => ListRow::Take {
                    track: t,
                    group: row.group,
                    take,
                },
                None => ListRow::TakeFooter {
                    track: t,
                    group: row.group,
                },
            }));
        }
        if shown.contains(t.id) {
            rows.extend(visible_lanes(t).map(|lane| ListRow::Lane { track: t, lane }));
            if has_add_row(project, LaneOwner::Track(t.id)) {
                rows.push(ListRow::AddLane(t));
            }
        }
    };
    let mut rows: Vec<ListRow<'a>> = Vec::new();
    if shown.master() {
        rows.extend(visible_master_lanes(project).map(ListRow::MasterLane));
        if has_add_row(project, LaneOwner::Master) {
            rows.push(ListRow::MasterAddLane);
        }
    }
    for t in list_tracks(project).filter(|t| t.kind != TrackKind::Bus) {
        push_track(&mut rows, t);
    }
    rows.push(ListRow::AddTrack);
    for t in list_tracks(project).filter(|t| t.kind == TrackKind::Bus) {
        push_track(&mut rows, t);
    }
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
        .filter_map(|slot| send_chip_at(project, track, slot))
        .collect()
}

/// Der Chip des Sends auf `slot`, `None` für einen freien oder fehlenden Platz.
pub fn send_chip_at(project: &Project, track: &Track, slot: usize) -> Option<SendChip> {
    let send = track.sends.get(slot)?;
    let target = send.target?;
    Some(SendChip {
        slot,
        name: project
            .track(target)
            .map_or_else(|| "?".to_string(), |t| t.name.clone()),
        level: db_label(send.level_db),
    })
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
    playing: bool,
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
        .child(
            column(cols.track)
                .child(label("TRACK".to_string(), HEADER_TRACK_PAD_L))
                .child(section_lane_label(&t, height, playing, cx)),
        )
        // Ausgeblendete Spalten (0 breit) bekommen keinen Kopf.
        .when(cols.inserts > 0.0, |d| {
            d.child(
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
        })
        .when(cols.sends > 0.0, |d| {
            d.child(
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
        })
}

/// Beschriftung der Sektionsleiste mit dem Knopf der Pad Ansicht: steht am rechten Rand der Spaltenkopfzeile, die auf der Höhe
/// der Leiste liegt. Der Hinweis zum Doppelklick steht im Tooltip.
fn section_lane_label(
    theme: &Theme,
    height: f32,
    playing: bool,
    cx: &mut Context<SongPage>,
) -> impl IntoElement {
    let t = *theme;
    let pads = div()
        .id("pad-toggle")
        .mr(px(8.0))
        .px(px(4.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(Hsla::from(if playing { t.accent } else { t.border }))
        .when(playing, |d| d.text_color(Hsla::from(t.accent)))
        .child(if playing { "Pads \u{25CF}" } else { "Pads" })
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|page, event: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                page.toggle_pad_panel(event.position, cx);
            }),
        );
    div()
        .id("section-lane-label")
        .absolute()
        .top_0()
        .right(px(8.0))
        .h(px(HEADER_LABEL_H.min(height)))
        .flex()
        .items_center()
        .text_size(px(FONT_SMALL))
        .text_color(Hsla::from(t.text_muted))
        .child(pads)
        .child(SECTION_LANE_LABEL)
        .hint(move || NameTip(SECTION_HINT.into(), t))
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
    list_rows_with(project, ui.lanes.unwrap_or(&LanesShown::default()))
        .into_iter()
        .map(|entry| match entry {
            ListRow::Track(track) => row(project, track, theme, inserts, sends, ui, send_ui, cx),
            ListRow::Take { track, group, take } => {
                take_rows_view::take_row(track, group, take, ui, theme, cx)
            }
            ListRow::TakeFooter { track, group } => {
                take_rows_view::footer_row(track, group, ui, theme, cx)
            }
            ListRow::Lane { track, lane } => lane_rows_view::lane_row(
                project,
                LaneOwner::Track(track.id),
                lane,
                Some(track.color),
                ui,
                theme,
                cx,
            ),
            ListRow::AddLane(track) => {
                lane_rows_view::add_lane_row(project, LaneOwner::Track(track.id), ui, theme, cx)
            }
            ListRow::MasterLane(lane) => {
                lane_rows_view::lane_row(project, LaneOwner::Master, lane, None, ui, theme, cx)
            }
            ListRow::MasterAddLane => {
                lane_rows_view::add_lane_row(project, LaneOwner::Master, ui, theme, cx)
            }
            ListRow::AddTrack => add_row("add-track", "Spur", ui.cols.total(), theme)
                .on_click(cx.listener(|page, _, _window, cx| page.add_track(TrackKind::Audio, cx))),
            ListRow::AddSend => add_row("add-send-track", "Send Spur", ui.cols.total(), theme)
                .on_click(cx.listener(|page, _, _window, cx| page.add_send_track(cx))),
        })
        .collect()
}

/// Eine Zeile "+ <Text>" am Ende einer Gruppe, der Aufrufer hängt den Klick an.
fn add_row(id: &'static str, label: &'static str, width: f32, theme: &Theme) -> Stateful<Div> {
    // Am Ende einer Gruppe: dickere, stärkere Linie (siehe `timeline::rows::group_end_rows`).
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
        .border_b_2()
        .border_color(Hsla::from(t.border_strong))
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
        // Farbquadrat und Farbauswahl öffnen und schließen die Seitenleiste nicht.
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|page, _, _, _| page.mark_row_control()),
        )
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
    let frozen = ui.is_frozen(id);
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
        .when(frozen, |d| d.child(freeze_mark(&t)))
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
                })
                .child(if has_monitor_button(track) {
                    monitor_button(track, ui.is_monitored(id), &t, cx).into_any_element()
                } else if let Some(name) = instrument::name(track) {
                    instrument_button(track, name, &t, cx).into_any_element()
                } else {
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
    if cols.inserts <= 0.0 {
        // Ausgeblendete Spalte: nichts bauen, was niemand sieht.
    } else if collapsed {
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
                // Eingefroren wirken die Inserts nicht (ADR 0043), die Chips liegen gedämpft.
                Some(name) => insert_cell.child(
                    slot_widgets::insert_chip(id, slot, name, is_bypassed(track, slot), &t, cx)
                        .when(frozen, |c| c.opacity(FROZEN_CHIP_OPACITY)),
                ),
                None => insert_cell.child(slot_widgets::insert_plus(id, slot, &t, cx)),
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
    if cols.sends <= 0.0 {
        // Ausgeblendete Spalte: nichts bauen, was niemand sieht.
    } else if collapsed {
        // Send Spuren haben keine Sends, dort bleibt die Spalte leer.
        if can_have_sends(track) {
            let used = track.sends.iter().filter(|s| s.target.is_some()).count();
            send_cell = send_cell.child(count_label(used, "Send", "Sends", &t));
        }
    } else {
        let chips = send_chips(project, track, sends);
        for send in chips {
            let selected = send_ui.open == Some((id, send.slot));
            send_cell = send_cell.child(slot_widgets::send_chip(
                id,
                &send,
                selected,
                &send_ui.bounds,
                &t,
                cx,
            ));
        }
        // Send Spuren haben keine Sends (keine Schleifen), also auch kein "+".
        if can_have_sends(track) {
            for n in 0..send_plus_count(track, sends) {
                send_cell = send_cell.child(match nth_free_slot(track, sends, n) {
                    Some(slot) => slot_widgets::send_plus(id, slot, &send_ui.bounds, &t, cx)
                        .into_any_element(),
                    None => slot_widgets::plus(&t).into_any_element(),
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
        .border_color(Hsla::from(t.row_separator))
        .text_color(Hsla::from(t.text))
        .when(frozen, |d| {
            d.bg(Hsla::from(t.accent).opacity(FROZEN_ROW_TINT))
        })
        .when(ui.selected == Some(id), |d| {
            d.bg(track_manage_view::selected_bg(&t))
        })
        .child(if track.kind == TrackKind::Midi {
            sample_drop(name_cell, id, &t, cx)
        } else {
            name_cell
        })
        // Ausgeblendete Spalten fehlen ganz: ihr Innenabstand würde sonst Breite nehmen.
        .when(cols.inserts > 0.0, |d| d.child(insert_cell))
        .when(cols.sends > 0.0, |d| d.child(send_cell));
    track_manage_view::row_handlers(row, id, &t, cx)
}

/// Der Kopf einer MIDI Spur nimmt eine Audio Datei als Klang ihres Samplers. Auf der Zeitleiste
/// bleibt das Ablegen, wie es ist, dort wird sie ein Clip auf einer eigenen Spur.
fn sample_drop(cell: Div, track: TrackId, t: &Theme, cx: &mut Context<SongPage>) -> Div {
    let accent = Hsla::from(t.accent);
    let over = move |s: gpui::StyleRefinement| s.bg(accent.opacity(0.18));
    cell.drag_over::<ExternalPaths>(move |s, _, _, _| over(s))
        .drag_over::<DragPayload>(move |s, payload, _, _| match payload {
            DragPayload::Files(_) => over(s),
            _ => s,
        })
        .on_drop(cx.listener(move |_, paths: &ExternalPaths, _, cx| {
            let paths = paths.paths().to_vec();
            cx.emit(SongEvent::DropSample { track, paths });
        }))
        .on_drop(cx.listener(move |_, payload: &DragPayload, _, cx| {
            if let DragPayload::Files(paths) = payload {
                let paths = paths.clone();
                cx.emit(SongEvent::DropSample { track, paths });
            }
        }))
}

/// Deckkraft der Tönung einer eingefrorenen Zeile.
const FROZEN_ROW_TINT: f32 = 0.10;
/// Deckkraft der Insert Chips einer eingefrorenen Spur.
const FROZEN_CHIP_OPACITY: f32 = 0.4;

/// Schneeflocke im Spurkopf einer eingefrorenen Spur.
fn freeze_mark(t: &Theme) -> Div {
    div()
        .flex_none()
        .px(px(3.0))
        .text_size(px(FONT_LABEL))
        .text_color(Hsla::from(t.accent))
        .child(crate::timeline::canvas::FREEZE_MARK)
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
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|page, _, _, _| page.mark_row_control()),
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
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|page, _, _, _| page.mark_row_control()),
        )
        .on_click(cx.listener(move |page, _, _window, cx| page.toggle_flag(id, flag, cx)))
}

/// "I" neben der Aufnahme Taste: den Eingang der Spur mithören. Gesetzt ist der Knopf in der
/// Farbe `monitor`, anders als der rote Rec Knopf. Ein Klick meldet [`SongEvent::ToggleMonitor`].
fn monitor_button(track: &Track, on: bool, t: &Theme, cx: &mut Context<SongPage>) -> Stateful<Div> {
    let t = *t;
    let id = track.id;
    let button = div()
        .id(format!("track-monitor-{}", id.0))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(TRACK_BUTTON))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .cursor_pointer()
        .text_size(px(FONT_LABEL))
        .child("I");
    let button = if on {
        button
            .bg(Hsla::from(t.status_ok))
            .border_color(Hsla::from(t.status_ok))
            .text_color(Hsla::from(t.background))
    } else {
        button
            .bg(Hsla::from(t.control))
            .border_color(Hsla::from(t.border))
            .text_color(Hsla::from(t.text))
    };
    button
        .hover(|s| s.border_color(Hsla::from(t.border_strong)))
        .hint(move || NameTip(MONITOR_TIP.into(), t))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|page, _, _, _| page.mark_row_control()),
        )
        .on_click(cx.listener(move |_, _, _window, cx| cx.emit(SongEvent::ToggleMonitor(id))))
}

/// Der Knopf einer MIDI Spur an der Stelle von "I": er öffnet das Fenster ihres Instruments.
/// Spielt sie einen eigenen Klang, ist er in der Akzentfarbe.
fn instrument_button(
    track: &Track,
    name: &str,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *t;
    let id = track.id;
    let own = track.instrument.is_some();
    let tip = gpui::SharedString::from(format!("Instrument: {name}"));
    div()
        .id(format!("track-instrument-{}", id.0))
        .debug_selector(move || format!("track-instrument-{}", id.0))
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(TRACK_BUTTON))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border))
        .bg(Hsla::from(t.control))
        .cursor_pointer()
        .hover(|s| s.border_color(Hsla::from(t.border_strong)))
        .hint(move || NameTip(tip.clone(), t))
        .child(
            icon(Icon::Piano)
                .size(px(ICON_S))
                .text_color(Hsla::from(if own { t.accent } else { t.text })),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|page, _, _, _| page.mark_row_control()),
        )
        .on_click(cx.listener(move |_, _, _window, cx| cx.emit(SongEvent::OpenInstrument(id))))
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
        .id("insert-menu")
        .flex()
        .flex_col()
        .w(px(INSERT_MENU_W))
        .max_h(px(MENU_MAX_H))
        .overflow_y_scroll()
        .py_1()
        .occlude()
        .rounded(px(FIELD_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .bg(Hsla::from(t.panel))
        .on_mouse_down_out(cx.listener(|page, _: &MouseDownEvent, _window, cx| {
            page.close_insert_menu(cx);
        }));
    let (owner, at) = (InsertOwner::Track(track.id), menu.at);
    let chains = row("insert-menu-chains".into(), true)
        .debug_selector(|| "insert-menu-chains".into())
        .child(CHAINS_ENTRY)
        .on_click(cx.listener(move |page, _, _window, cx| {
            page.close_insert_menu(cx);
            cx.emit(SongEvent::OpenChains { owner, at });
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
        p.child(chains)
    } else {
        let mut p = panel.child(chains);
        for i in choices(track.kind == TrackKind::Midi) {
            let Some(effect) = choice(i) else { continue };
            p = p.child(
                row(format!("insert-menu-effect-{i}"), true)
                    .child(effect.short())
                    .child(
                        div()
                            .text_size(px(FONT_SMALL))
                            .text_color(Hsla::from(t.text_muted))
                            .child(effect.detail()),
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
                    external: None,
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
                ListRow::Lane { lane, .. } => format!("~{}", lane.id.0),
                ListRow::AddLane(t) => format!("+Lane {}", t.name),
                ListRow::MasterLane(l) => format!("M~{}", l.id.0),
                ListRow::MasterAddLane => "M+Lane".to_string(),
                ListRow::AddTrack => "+Spur".to_string(),
                ListRow::AddSend => "+Send".to_string(),
                ListRow::Take { take, .. } => take.name.clone(),
                ListRow::TakeFooter { .. } => "Fuß".to_string(),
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
            external: None,
        };
        t.inserts[4] = Slot::Plugin {
            name: "Sat".into(),
            bypass: true,
            external: None,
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
