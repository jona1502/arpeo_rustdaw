//! Bausteine aller Effektfenster (ADR 0070): Hauptwahl, Anzeigefläche, Karte, Schalter, Feld mit
//! Name und Fußzeile.
//!
//! Die Maße und der Aufbau stehen in [`crate::fx_look`], die Farben kommen aus dem Theme. Kein
//! Effekt bringt eigenen Code für sein Aussehen mit, nur eine Beschreibung.

use gpui::{
    AnyElement, App, Div, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, SharedString, Styled, Window, div, prelude::FluentBuilder, px,
};

use crate::design::{DROPDOWN_H, FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_SMALL};
use crate::fx_look::{
    CARD_PAD, Card, FOOTER_H, GAP, ITEM_GAP, Item, SIMPLE_ROW_H, STAR_PAD, SWITCH_H, TITLE_H,
    span_w,
};
use crate::mixer::view::NameTip;
use crate::theme::Theme;
use crate::tune::LIVE;
use crate::widgets::field_bg;
use crate::widgets::floating::Floating;
use crate::widgets::knob::KNOB_TEXT_H;
use crate::widgets::segmented::segmented_sized;

/// Rundung von Karten und Anzeigeflächen in Pixeln.
pub const CARD_RADIUS: f32 = 8.0;
/// Deckkraft eines Reglers, der im gewählten Modus nichts bewirkt.
pub const IDLE_OPACITY: f32 = 0.4;

/// Hinweis beim Darüberfahren über "Live".
const LIVE_TIP: &str = "Ohne Verzögerung zum Einsingen. Aus ist genauer, gut fürs Mischen.";

/// Farbe der Schrift auf einer Fläche in der Akzentfarbe, wie bei der Segmentwahl.
pub fn on_accent(t: &Theme) -> Hsla {
    Hsla::from(t.background)
}

/// Kleiner, zurückhaltender Text.
pub fn small(text: impl Into<SharedString>, t: &Theme) -> Div {
    div()
        .whitespace_nowrap()
        .text_size(px(FONT_SMALL))
        .text_color(Hsla::from(t.text_muted))
        .child(text.into())
}

/// Fläche mit fester Größe, für Karten und Anzeigen.
pub fn surface(width: f32, height: f32, t: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .flex_col()
        .w(px(width))
        .h(px(height))
        .rounded(px(CARD_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border))
        .bg(field_bg(t))
        .overflow_hidden()
}

/// Anzeigefläche oben im Fenster, der Inhalt steht in der Mitte.
pub fn display(width: f32, height: f32, content: AnyElement, t: &Theme) -> AnyElement {
    surface(width, height, t)
        .justify_center()
        .p(px(CARD_PAD))
        .child(content)
        .into_any_element()
}

/// Karte mit Überschrift.
pub fn card(title: &'static str, span: usize, height: f32, t: &Theme) -> Div {
    surface(span_w(span), height, t).p(px(CARD_PAD)).child(
        small(title, t)
            .flex_none()
            .h(px(TITLE_H))
            .font_weight(FontWeight::SEMIBOLD),
    )
}

/// Karte mit ihren Bedienelementen, `cell` baut eines davon.
pub fn control_card(
    plan: &Card,
    height: f32,
    t: &Theme,
    cell: &mut impl FnMut(&Item) -> Option<AnyElement>,
) -> Div {
    let lines = plan.lines.iter().enumerate().map(|(at, line)| {
        div()
            .flex()
            .flex_none()
            // Die Namen unter Reglern und Feldern stehen auf einer Linie.
            .items_end()
            .justify_center()
            .gap(px(ITEM_GAP))
            .h(px(plan.line_height(at)))
            .children(line.iter().map(|item| {
                div()
                    .flex()
                    .flex_none()
                    .justify_center()
                    .w(px(item.size.0))
                    .children(cell(item))
            }))
    });
    card(plan.title, plan.span, height, t).child(
        div()
            .flex()
            .flex_1()
            .flex_col()
            .gap(px(ITEM_GAP))
            .children(lines),
    )
}

/// Eine Zeile aus Karten oder Anzeigen.
pub fn row(children: impl IntoIterator<Item = AnyElement>) -> Div {
    div().flex().flex_none().gap(px(GAP)).children(children)
}

/// Feld mit seinem Namen darunter, zusammen `height` hoch. Es steht auf der Mittellinie der
/// Regler daneben, sein Name auf der Linie ihrer Namen.
pub fn field(name: &'static str, control: AnyElement, height: f32, t: &Theme) -> AnyElement {
    div()
        .flex()
        .flex_col()
        .items_center()
        .justify_between()
        .h(px(height))
        .child(
            div()
                .flex()
                .items_center()
                .h(px((height - KNOB_TEXT_H).max(DROPDOWN_H)))
                .child(control),
        )
        .child(small(name, t).line_height(px(15.0)))
        .into_any_element()
}

/// Schalter als Knopf, an ist er gefüllt.
pub fn switch(
    id: usize,
    name: &'static str,
    on: bool,
    t: &Theme,
    set: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let (bg, border, text) = if on {
        (Hsla::from(t.accent), Hsla::from(t.accent), on_accent(t))
    } else {
        (
            Hsla::from(t.control),
            Hsla::from(t.border),
            Hsla::from(t.text),
        )
    };
    div()
        .id(("fx-switch", id))
        .flex()
        .w_full()
        .items_center()
        .justify_center()
        .h(px(SWITCH_H))
        .rounded(px(FIELD_RADIUS))
        .border_1()
        .border_color(border)
        .bg(bg)
        .cursor_pointer()
        .whitespace_nowrap()
        .text_size(px(FONT_CHIP))
        .font_weight(FontWeight::MEDIUM)
        .text_color(text)
        .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, window, cx| {
            set(!on, window, cx);
        })
        .child(name)
        .into_any_element()
}

/// Die Hauptwahl als große Umschalter über die ganze Breite. `hints` erklärt die Einträge.
pub fn main_choice(
    labels: &'static [&'static str],
    hints: &[(&str, &'static str)],
    chosen: usize,
    height: f32,
    t: &Theme,
    set: impl Fn(usize, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let t = *t;
    let set = std::rc::Rc::new(set);
    let buttons = labels.iter().enumerate().map(|(at, label)| {
        let on = at == chosen;
        let (bg, border, title, muted) = if on {
            let text = on_accent(&t);
            (Hsla::from(t.accent), Hsla::from(t.accent), text, text)
        } else {
            (
                Hsla::from(t.control),
                Hsla::from(t.border),
                Hsla::from(t.text),
                Hsla::from(t.text_muted),
            )
        };
        let hint = hints.iter().find(|(l, _)| l == label).map(|(_, h)| *h);
        let set = set.clone();
        div()
            .id(("fx-main", at))
            .debug_selector(move || format!("fx-main-{at}"))
            .flex()
            .flex_1()
            .flex_col()
            .items_center()
            .justify_center()
            .h(px(height))
            .rounded(px(CARD_RADIUS))
            .border_1()
            .border_color(border)
            .bg(bg)
            .cursor_pointer()
            .when(!on, |d| {
                d.hover(|s| s.border_color(Hsla::from(t.border_strong)))
            })
            .on_mouse_down(MouseButton::Left, move |_: &MouseDownEvent, window, cx| {
                set(at, window, cx);
            })
            .child(
                div()
                    .text_size(px(FONT_LABEL))
                    .line_height(px(19.0))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(title)
                    .child(*label),
            )
            .children(hint.map(|hint| small(hint, &t).line_height(px(15.0)).text_color(muted)))
            .into_any_element()
    });
    row(buttons).w_full().into_any_element()
}

/// Die einfache Ansicht: je Eintrag von `heads` eine flache Zeile, darunter die Anzeige und je Zeile
/// von `knobs` die Regler gleich groß nebeneinander. Was fehlt, nimmt keinen Platz ein.
pub fn simple_view(
    heads: Vec<Vec<AnyElement>>,
    display: Option<AnyElement>,
    knobs: Vec<Vec<AnyElement>>,
) -> AnyElement {
    let knobs = knobs.into_iter().map(|row| {
        let cells = row.into_iter();
        let cells = cells.map(|knob| div().flex().flex_1().justify_center().child(knob));
        div().flex().children(cells)
    });
    div()
        .flex()
        .flex_col()
        .gap(px(GAP))
        .children(
            heads
                .into_iter()
                .filter(|head| !head.is_empty())
                .map(|head| {
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .h(px(SIMPLE_ROW_H))
                        .children(head)
                }),
        )
        .children(display)
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(STAR_PAD))
                .py(px(STAR_PAD))
                .children(knobs),
        )
        .into_any_element()
}

/// Umschalter "Einfach" und "Erweitert" der Titelleiste. `noted` sind Regler, die in der einfachen
/// Ansicht fehlen und trotzdem wirken, eine Marke weist auf sie hin.
pub fn view_switch(
    advanced: bool,
    noted: &[&str],
    t: &Theme,
    set: impl Fn(bool, &mut Window, &mut App) + 'static,
) -> AnyElement {
    let t = *t;
    let mark = !advanced && !noted.is_empty();
    let tip = SharedString::from(format!("Wirkt in Erweitert: {}", noted.join(", ")));
    div()
        .id("effect-view")
        .debug_selector(|| "effect-view".into())
        .relative()
        .flex_none()
        .child(segmented_sized(
            "effect-view-part",
            &["Einfach", "Erweitert"],
            usize::from(advanced),
            144.0,
            &t,
            move |at, window, cx| set(at == 1, window, cx),
        ))
        .when(mark, |d| {
            d.hint(move || NameTip(tip.clone(), t)).child(
                div()
                    .debug_selector(|| "effect-view-mark".into())
                    .absolute()
                    .top(px(-3.0))
                    .right(px(-3.0))
                    .size(px(9.0))
                    .rounded_full()
                    .border_1()
                    .border_color(Hsla::from(t.panel))
                    .bg(Hsla::from(t.accent)),
            )
        })
        .into_any_element()
}

/// Schalter "Live" mit der Verzögerung `delay` als kleiner Zahl daneben.
pub fn live_switch(
    on: bool,
    delay: Option<String>,
    t: &Theme,
    flip: impl Fn(&mut App) + 'static,
) -> AnyElement {
    let t = *t;
    let button = switch(0, LIVE, on, &t, move |_, _, cx| flip(cx));
    div()
        .id("tune-live")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.0))
        .hint(move || NameTip(LIVE_TIP.into(), t))
        .child(
            div()
                .debug_selector(|| "tune-live".into())
                .w(px(48.0))
                .child(button),
        )
        // Feste Breite, damit beim Umschalten nichts springt.
        .child(
            div()
                .w(px(40.0))
                .children(delay.map(|text| small(text, &t))),
        )
        .into_any_element()
}

/// Fußzeile mit einem Hinweis links und einem Knopf rechts.
pub fn footer(hint: Option<AnyElement>, button: Option<impl IntoElement>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_between()
        .gap(px(GAP))
        .h(px(FOOTER_H))
        .child(div().flex_1().min_w_0().children(hint))
        .children(button)
}
