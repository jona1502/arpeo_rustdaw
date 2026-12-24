//! Die Auswahl eines Effekts für einen freien Insert Platz: "Ketten …", Suche und Ordner (ADR 0066).
//!
//! Spurliste, Master, beide Mixer und das Fenster der Spur zeigen dasselbe [`EffectMenu`]. Offener
//! Ordner, Suchtext und Markierung leben nur, solange das Menü gezeichnet wird. Beim Öffnen nimmt
//! es den Fokus, man kann also gleich tippen, beim Schließen gibt es ihn zurück.

use std::rc::Rc;

use gpui::{
    AnyElement, App, Context, Entity, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, RenderOnce, ScrollHandle, StatefulInteractiveElement,
    Styled, TextOverflow, Window, div, prelude::FluentBuilder, px,
};

use crate::assets::{Icon, icon};
use crate::design::{
    FIELD_RADIUS, FONT_CHIP, FONT_SMALL, INSERT_MENU_ITEM_H, INSERT_MENU_PAD_X, MENU_MAX_H,
};
use crate::fx_chains::CHAINS_ENTRY;
use crate::song::effect_folders::{Folders, Row, RowId, RowKind};
use crate::theme::Theme;
use crate::widgets::caret::{Caret, typed};

/// Tastatur Kontext: hier schreiben Buchstaben in die Suche.
pub const KEY_CONTEXT: &str = "EffectMenu";
/// Breite des Menüs, ein Name im Ordner passt neben seine Beschreibung.
const MENU_W: f32 = 272.0;
/// Einrückung je Ebene.
const INDENT: f32 = 16.0;
/// Höhe über der Liste: Ketten, Suche und Ränder.
const HEAD_H: f32 = 72.0;
/// Abstand des Menüs zum Fensterrand, oben und unten zusammen.
const MARGIN: f32 = 24.0;

type Listener<T> = Rc<dyn Fn(&T, &mut Window, &mut App)>;

/// Das Menü. Der Aufrufer stellt es an seinen Platz und führt die Wahl aus.
#[derive(IntoElement)]
pub struct EffectMenu {
    id: String,
    instruments: bool,
    inline: bool,
    theme: Theme,
    on_pick: Listener<usize>,
    on_chains: Option<Listener<()>>,
    on_close: Listener<()>,
}

impl EffectMenu {
    /// Menü mit der Kennung `id`, sie nennt auch den Platz: ein anderer Platz fängt von vorn an.
    /// `instruments` bietet Plugins an, die Noten brauchen. `on_pick` bekommt den Index in
    /// [`crate::song::plugin_choice`], `on_close` kommt bei Escape und einem Klick daneben.
    pub fn new(
        id: impl Into<String>,
        instruments: bool,
        theme: &Theme,
        on_pick: impl Fn(&usize, &mut Window, &mut App) + 'static,
        on_close: impl Fn(&(), &mut Window, &mut App) + 'static,
    ) -> Self {
        Self {
            id: id.into(),
            instruments,
            inline: false,
            theme: *theme,
            on_pick: Rc::new(on_pick),
            on_chains: None,
            on_close: Rc::new(on_close),
        }
    }

    /// Mit der Zeile "Ketten …" oben.
    pub fn with_chains(mut self, open: impl Fn(&(), &mut Window, &mut App) + 'static) -> Self {
        self.on_chains = Some(Rc::new(open));
        self
    }

    /// Als Teil eines Fensters statt darüber: volle Breite, ein Klick daneben schließt nicht.
    pub fn inline(mut self) -> Self {
        self.inline = true;
        self
    }
}

/// Was sich das offene Menü merkt.
struct MenuState {
    folders: Folders,
    query: String,
    focus: FocusHandle,
    /// Wer den Fokus vor dem Menü hatte.
    restore: Option<FocusHandle>,
    scroll: ScrollHandle,
    /// Noch nie gezeichnet, der Fokus fehlt noch.
    fresh: bool,
    /// Die Markierung beim nächsten Zeichnen in den Blick rollen.
    reveal: bool,
}

/// Was eine Taste im Menü auslöst.
enum Key {
    /// Nichts, die Taste gehört anderen.
    Pass,
    /// Nur das Menü selbst ändert sich.
    Done,
    /// Ein Eintrag ist gewählt.
    Pick(usize),
    /// Schließen.
    Close,
}

impl MenuState {
    fn new(window: &Window, cx: &mut Context<Self>) -> Self {
        Self {
            folders: Folders::default(),
            query: String::new(),
            focus: cx.focus_handle(),
            restore: window.focused(cx),
            scroll: ScrollHandle::new(),
            fresh: true,
            reveal: false,
        }
    }

    /// Setzt den Suchtext und markiert den ersten Treffer, Eingabe nimmt ihn dann.
    fn search(&mut self, query: String, instruments: bool) {
        self.query = query;
        self.folders.selected = None;
        if !self.query.trim().is_empty() {
            let rows = self.folders.rows(instruments, &self.query);
            self.folders.step(&rows, true);
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, instruments: bool) -> Key {
        let k = &event.keystroke;
        let m = &k.modifiers;
        let rows = self.folders.rows(instruments, &self.query);
        match k.key.as_str() {
            "escape" if self.query.is_empty() => return Key::Close,
            "escape" => self.search(String::new(), instruments),
            "backspace" => {
                let mut query = self.query.clone();
                query.pop();
                self.search(query, instruments);
            }
            "up" | "down" => {
                self.folders.step(&rows, k.key == "down");
            }
            "right" => self.folders.enter_folder(&rows),
            "left" => self.folders.leave_folder(&rows),
            "enter" => {
                if let Some(index) = self.folders.activate(&rows) {
                    return Key::Pick(index);
                }
            }
            _ => {
                let text = k.key_char.as_deref().unwrap_or_default();
                let typed = !text.is_empty() && !text.chars().any(char::is_control);
                if m.control || m.alt || m.platform || !typed {
                    return Key::Pass;
                }
                let query = format!("{}{text}", self.query);
                self.search(query, instruments);
            }
        }
        self.reveal = true;
        Key::Done
    }

    /// Gibt den Fokus zurück, wenn ihn noch das Menü hat.
    fn give_back(&mut self, window: &mut Window, cx: &mut App) {
        if !self.focus.is_focused(window) {
            return;
        }
        match self.restore.take() {
            Some(focus) => window.focus(&focus, cx),
            None => window.blur(cx),
        }
    }
}

/// Text, der mit Auslassung in eine Zeile passt.
fn one_line(text: String) -> gpui::Div {
    div()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_overflow(TextOverflow::Truncate("…".into()))
        .child(text)
}

impl RenderOnce for EffectMenu {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let t = self.theme;
        let instruments = self.instruments;
        let state: Entity<MenuState> =
            window.use_keyed_state(self.id.clone(), cx, |window, cx| MenuState::new(window, cx));
        let focus = state.read(cx).focus.clone();
        if state.read(cx).fresh {
            state.update(cx, |s, _| s.fresh = false);
            window.focus(&focus, cx);
        }
        let (rows, selected, query, scroll) = state.update(cx, |s, _| {
            let rows = s.folders.rows(instruments, &s.query);
            let selected = s.folders.position(&rows);
            if std::mem::take(&mut s.reveal)
                && let Some(at) = selected
            {
                s.scroll.scroll_to_item(at);
            }
            (rows, selected, s.query.clone(), s.scroll.clone())
        });

        // Jeder Weg hinaus gibt erst den Fokus zurück: was danach aufgeht, darf ihn sich nehmen.
        let leave = {
            let state = state.clone();
            move |window: &mut Window, cx: &mut App| {
                state.update(cx, |s, cx| s.give_back(window, cx));
            }
        };
        let pick: Listener<usize> = {
            let (leave, on_pick) = (leave.clone(), self.on_pick.clone());
            Rc::new(move |index, window, cx| {
                leave(window, cx);
                on_pick(index, window, cx);
            })
        };
        let close = {
            let (leave, on_close) = (leave.clone(), self.on_close.clone());
            move |window: &mut Window, cx: &mut App| {
                leave(window, cx);
                on_close(&(), window, cx);
            }
        };

        let id = self.id;
        let chains = self.on_chains.map(|open| {
            div()
                .id(format!("{id}-chains"))
                .debug_selector(|| "effect-menu-chains".into())
                .flex()
                .flex_none()
                .items_center()
                .h(px(INSERT_MENU_ITEM_H))
                .px(px(INSERT_MENU_PAD_X))
                .cursor_pointer()
                .hover(|s| s.bg(Hsla::from(t.control)))
                .child(CHAINS_ENTRY)
                .on_click(move |_, window, cx| {
                    leave(window, cx);
                    open(&(), window, cx);
                })
        });
        let empty = rows.is_empty();
        let room = f32::from(window.viewport_size().height) - MARGIN - HEAD_H;
        let list = div()
            .id(format!("{id}-list"))
            .debug_selector(|| "effect-menu-list".into())
            .max_h(px((MENU_MAX_H - HEAD_H)
                .min(room)
                .max(3.0 * INSERT_MENU_ITEM_H)))
            .overflow_y_scroll()
            .track_scroll(&scroll)
            .children(
                rows.into_iter()
                    .enumerate()
                    .map(|(at, row)| menu_row(&id, row, selected == Some(at), &state, &pick, &t)),
            )
            .when(empty, |d| {
                d.child(
                    div()
                        .px(px(INSERT_MENU_PAD_X))
                        .py(px(4.0))
                        .text_color(Hsla::from(t.text_muted))
                        .child("Keine Treffer"),
                )
            });
        let keys = {
            let (state, pick, close) = (state.clone(), pick.clone(), close.clone());
            move |event: &KeyDownEvent, window: &mut Window, cx: &mut App| {
                let key = state.update(cx, |s, cx| {
                    cx.notify();
                    s.on_key(event, instruments)
                });
                match key {
                    Key::Pass => return,
                    Key::Done => {}
                    Key::Pick(index) => pick(&index, window, cx),
                    Key::Close => close(window, cx),
                }
                cx.stop_propagation();
            }
        };
        let inline = self.inline;
        div()
            .id(id)
            .debug_selector(|| "effect-menu".into())
            .key_context(KEY_CONTEXT)
            .track_focus(&focus)
            .occlude()
            .flex()
            .flex_none()
            .flex_col()
            .when(!inline, |d| d.w(px(MENU_W)))
            .py(px(4.0))
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .on_key_down(keys)
            // Ein Klick ins Menü lässt den Fokus hier, das Fenster darunter nähme ihn sonst.
            .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                window.focus(&focus, cx);
                cx.stop_propagation();
            })
            .when(!inline, |d| {
                d.on_mouse_down_out(move |_, window, cx| close(window, cx))
            })
            .children(chains)
            .child(search_field(&query, &t))
            .child(list)
    }
}

/// Das Suchfeld. Den Fokus hat immer das ganze Menü, die Schreibmarke steht deshalb immer da.
fn search_field(query: &str, t: &Theme) -> gpui::Div {
    let text = if query.is_empty() {
        div()
            .flex()
            .items_center()
            .child(Caret)
            .child(div().text_color(Hsla::from(t.text_muted)).child("Suchen"))
    } else {
        // Bei langem Text bleibt das Ende sichtbar.
        div()
            .flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .whitespace_nowrap()
            .when(query.chars().count() > 30, |d| d.justify_end())
            .child(typed(query.to_owned()))
    };
    div()
        .debug_selector(|| "effect-menu-search".into())
        .flex()
        .flex_none()
        .items_center()
        .h(px(26.0))
        .mx(px(6.0))
        .my(px(4.0))
        .px(px(6.0))
        .rounded(px(FIELD_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.accent))
        .bg(Hsla::from(t.surface))
        .child(text)
}

/// Eine Zeile: Ordner mit Pfeil und Anzahl oder Eintrag mit Beschreibung.
fn menu_row(
    id: &str,
    row: Row,
    selected: bool,
    state: &Entity<MenuState>,
    pick: &Listener<usize>,
    t: &Theme,
) -> AnyElement {
    let t = *t;
    let selector = match &row.id {
        RowId::Folder(key) => match &key.vendor {
            Some(vendor) => format!("effect-menu-vendor-{vendor}"),
            None => format!("effect-menu-folder-{}", key.name),
        },
        RowId::Effect(index) => format!("effect-menu-effect-{index}"),
    };
    let line = div()
        .id(format!("{id}-{selector}"))
        .debug_selector(move || selector)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.0))
        .h(px(INSERT_MENU_ITEM_H))
        .pl(px(INSERT_MENU_PAD_X + INDENT * row.depth as f32))
        .pr(px(INSERT_MENU_PAD_X))
        .cursor_pointer()
        .map(|d| {
            if selected {
                d.bg(Hsla::from(t.accent))
                    .text_color(Hsla::from(t.on_accent))
            } else {
                d.hover(|s| s.bg(Hsla::from(t.control)))
            }
        });
    let muted = Hsla::from(if selected { t.on_accent } else { t.text_muted });
    match (row.id, row.kind) {
        (RowId::Folder(key), RowKind::Folder { count, open }) => {
            let state = state.clone();
            line.child(chevron(open, muted))
                .child(
                    one_line(row.label)
                        .flex_1()
                        .when(open && !selected, |d| d.text_color(Hsla::from(t.accent))),
                )
                .child(
                    div()
                        .flex_none()
                        .text_size(px(FONT_SMALL))
                        .text_color(muted)
                        .child(count.to_string()),
                )
                .on_click(move |_, _, cx| {
                    state.update(cx, |s, cx| {
                        s.folders.toggle(&key);
                        // Der Mauszeiger zeigt schon, wo man ist.
                        s.folders.selected = None;
                        cx.notify();
                    });
                })
                .into_any_element()
        }
        (RowId::Effect(index), RowKind::Effect(effect)) => {
            let pick = pick.clone();
            line.justify_between()
                .child(
                    one_line(row.label)
                        .flex_shrink_0()
                        .max_w(gpui::relative(0.65)),
                )
                .child(
                    one_line(effect.detail())
                        .text_size(px(FONT_SMALL))
                        .text_color(muted),
                )
                .on_click(move |_, window, cx| pick(&index, window, cx))
                .into_any_element()
        }
        _ => line.into_any_element(),
    }
}

/// Der Pfeil vor einem Ordner.
pub fn chevron(open: bool, color: Hsla) -> impl IntoElement {
    icon(if open {
        Icon::ChevronDown
    } else {
        Icon::ChevronRight
    })
    .size(px(12.0))
    .flex_none()
    .text_color(color)
}
