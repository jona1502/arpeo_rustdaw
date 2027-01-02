//! Die Wahl A-E, F-J oder A-J einer Zeile (ADR 0092): die Leiste rechts neben den Plätzen und
//! die Zeilen in den Menüs.
//!
//! Die Leiste steht immer neben den Plätzen und verdeckt keinen. Schmale Spalten haben keine,
//! dort nennt eine kleine Marke ein Fenster, das vom Kopf abweicht.

use crate::i18n::{SongKey, SongMsg};
use gpui::{
    Context, Div, Hsla, InteractiveElement, MouseButton, ParentElement, SharedString, Stateful,
    Styled, div, prelude::FluentBuilder, px,
};
use rustdaw_model::TrackId;

use crate::design::{CHIP_RADIUS, FONT_CHIP};
use crate::mixer::view::NameTip;
use crate::pages::song::SongPage;
use crate::song::big_row::{FIELD_H, SLOT_GAP};
use crate::song::slot_choice::SlotColumn;
use crate::song::track_list::{SlotWindow, VISIBLE_SLOTS};
use crate::theme::Theme;
use crate::widgets::floating::Floating;

/// Niedrigere Zeilen bekommen weder Leiste noch Marke, dort bleiben Spurmenü und Kopf.
const MIN_STRIP_ROW_H: f32 = 72.0;
/// Schmalere Spalten bekommen keine Leiste, sie nähme den Namen zu viel Platz.
const MIN_STRIP_COL_W: f32 = 110.0;
/// Breite der Leiste und ihr Abstand zu den Plätzen.
const STRIP_W: f32 = 13.0;
const STRIP_GAP: f32 = 3.0;
/// Abstand der Knöpfe der Leiste untereinander.
const STRIP_BUTTON_GAP: f32 = 2.0;
/// Schrift der Knöpfe.
const FONT_STRIP: f32 = 10.0;
/// Breite eines Strichs auf dem Knopf für alle Plätze.
const STROKE_W: f32 = 7.0;
/// Deckkraft des Grunds eines ruhenden und des gewählten Knopfs.
const IDLE_OPACITY: f32 = 0.45;
const ACTIVE_OPACITY: f32 = 0.2;
/// Schrift der Marke in der Spalte, so hoch sind auch die Trennstriche im Menü.
const FONT_CHOICE: f32 = 9.0;

/// Was eine Spalte einer Zeile zur Wahl zeigt.
#[derive(Clone, Copy)]
pub struct RowChoice {
    /// INSERTS oder SENDS.
    pub column: SlotColumn,
    /// Die Spur, `None` ist der Master.
    pub owner: Option<TrackId>,
    /// Das gezeigte Fenster.
    pub active: SlotWindow,
    /// Es weicht vom Kopf ab.
    pub deviates: bool,
    /// Breite der Spalte.
    pub width: f32,
    /// Wie viele Plätze die Spalte untereinander zeigt.
    pub slots: usize,
}

fn owner_key(owner: Option<TrackId>) -> String {
    owner.map_or_else(|| "master".to_owned(), |id| id.0.to_string())
}

/// Setzt die Plätze `list` in die Spalte `cell` einer `row_h` hohen Zeile, rechts daneben die
/// Leiste.
pub fn attach(
    cell: Div,
    list: Div,
    choice: RowChoice,
    row_h: f32,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Div {
    if row_h < MIN_STRIP_ROW_H {
        return cell.child(list);
    }
    if choice.width < MIN_STRIP_COL_W {
        let cell = cell.child(list);
        return cell.when(choice.deviates, |cell| {
            cell.relative().child(mark(choice, t))
        });
    }
    cell.child(
        div()
            .flex()
            .flex_none()
            .items_start()
            .gap(px(STRIP_GAP))
            .child(list.flex_1().min_w_0())
            .child(strip(choice, t, cx)),
    )
}

/// Die Marke oben rechts: sie nennt das Fenster einer abweichenden Spalte ohne Leiste.
fn mark(choice: RowChoice, t: &Theme) -> Div {
    let id = format!(
        "slot-window-mark-{}-{}",
        choice.column.key(),
        owner_key(choice.owner)
    );
    div()
        .debug_selector(move || id.clone())
        .absolute()
        .top_0()
        .right(px(3.0))
        .px(px(2.0))
        .rounded(px(CHIP_RADIUS))
        .bg(Hsla::from(t.surface))
        .text_size(px(FONT_CHOICE))
        .line_height(px(FONT_CHOICE))
        .text_color(Hsla::from(t.text_muted))
        .child(choice.active.text(choice.column))
}

/// Die Leiste: drei Knöpfe untereinander, so hoch wie höchstens fünf Plätze. Wächst die Zeile
/// mit allen zehn, bleiben sie so an ihrer Stelle.
fn strip(choice: RowChoice, t: &Theme, cx: &mut Context<SongPage>) -> Div {
    let id = format!(
        "slot-window-{}-{}",
        choice.column.key(),
        owner_key(choice.owner)
    );
    let height = choice.slots.min(VISIBLE_SLOTS) as f32 * (FIELD_H + SLOT_GAP) - SLOT_GAP;
    let selector = id.clone();
    let mut strip = div()
        .debug_selector(move || selector.clone())
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(STRIP_BUTTON_GAP))
        .w(px(STRIP_W))
        .h(px(height));
    for window in SlotWindow::ALL {
        strip = strip.child(button(&id, choice, window, t, cx));
    }
    // Auch zwischen den Knöpfen trifft kein Klick die Zeile darunter.
    for mouse in [MouseButton::Left, MouseButton::Right] {
        strip = strip.on_mouse_down(mouse, |_, _, cx| cx.stop_propagation());
    }
    strip
}

/// Ein Knopf der Leiste: "1", "2" oder drei Striche für alle. Der gewählte ist in Akzentfarbe
/// hinterlegt, die anderen treten zurück.
fn button(
    strip_id: &str,
    choice: RowChoice,
    window: SlotWindow,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Stateful<Div> {
    let t = *t;
    let name = format!("{strip_id}-{}", window.label());
    let selector = name.clone();
    let range = window.text(choice.column);
    let tip = SharedString::from(match choice.column {
        SlotColumn::Inserts => SongMsg::InsertSlots { range }.text(),
        SlotColumn::Sends => SongMsg::SendSlots { range }.text(),
    });
    let (ground, color) = if window == choice.active {
        (Hsla::from(t.accent).opacity(ACTIVE_OPACITY), t.accent)
    } else {
        (Hsla::from(t.control).opacity(IDLE_OPACITY), t.text_dim)
    };
    let face = div()
        .id(name)
        .debug_selector(move || selector.clone())
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .items_center()
        .justify_center()
        .gap(px(2.0))
        .rounded(px(CHIP_RADIUS))
        .cursor_pointer()
        .hint(move || NameTip(tip.clone(), t))
        .bg(ground)
        .text_size(px(FONT_STRIP))
        .line_height(px(FONT_STRIP))
        .text_color(Hsla::from(color))
        .when(window != choice.active, |d| {
            d.hover(|s| s.bg(Hsla::from(t.control)))
        });
    // Gezeichnet statt geschrieben: das Zeichen dafür kann in der Schrift fehlen.
    let face = match window {
        SlotWindow::AE => face.child("1"),
        SlotWindow::FJ => face.child("2"),
        SlotWindow::All => {
            face.children((0..3).map(|_| div().w(px(STROKE_W)).h(px(1.0)).bg(Hsla::from(color))))
        }
    };
    let RowChoice { column, owner, .. } = choice;
    face.on_mouse_down(
        MouseButton::Left,
        cx.listener(move |page, _, _, cx| {
            cx.stop_propagation();
            page.pick_slot_window(column, owner, window, cx);
        }),
    )
}

/// "A-E | F-J | A-J" wie im Kopf: das gezeigte Fenster in Akzentfarbe und unterstrichen. Die
/// Einträge heißen `{id}-{Fenster}`, ein Druck darauf wählt.
fn items(
    id: &str,
    owner: Option<TrackId>,
    column: SlotColumn,
    active: SlotWindow,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Div {
    let t = *t;
    let mut row = div().flex().flex_none().items_center();
    for (i, window) in SlotWindow::ALL.into_iter().enumerate() {
        if i > 0 {
            row = row.child(
                div()
                    .w(px(1.0))
                    .h(px(FONT_CHOICE))
                    .bg(Hsla::from(t.border_strong)),
            );
        }
        let name = format!("{id}-{}", window.label());
        let item = div()
            .debug_selector(move || name.clone())
            .cursor_pointer()
            .whitespace_nowrap()
            .border_b_1()
            .child(window.text(column));
        let item = if window == active {
            item.text_color(Hsla::from(t.accent))
                .border_color(Hsla::from(t.accent))
        } else {
            item.text_color(Hsla::from(t.text_dim))
                .border_color(gpui::transparent_black())
                .hover(|s| s.text_color(Hsla::from(t.text)))
        };
        row = row.child(item.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |page, _, _, cx| {
                cx.stop_propagation();
                page.pick_slot_window(column, owner, window, cx);
            }),
        ));
    }
    row
}

/// Die Zeile "Inserts zeigen" oder "Sends zeigen" eines Menüs.
pub fn menu_row(
    owner: Option<TrackId>,
    column: SlotColumn,
    active: SlotWindow,
    t: &Theme,
    cx: &mut Context<SongPage>,
) -> Div {
    let label = match column {
        SlotColumn::Inserts => SongKey::ShowInserts.t(),
        SlotColumn::Sends => SongKey::ShowSends.t(),
    };
    let id = format!("menu-slots-{}", column.key());
    div()
        .flex()
        .items_center()
        .justify_between()
        .h(px(MENU_ROW_H))
        .px_3()
        .text_size(px(FONT_CHIP))
        .text_color(Hsla::from(t.text))
        .child(div().whitespace_nowrap().child(label))
        .child(items(&id, owner, column, active, t, cx).gap(px(6.0)))
}

/// Höhe einer Zeile im Menü.
const MENU_ROW_H: f32 = 28.0;
