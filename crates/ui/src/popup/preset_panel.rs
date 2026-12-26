//! Die Liste "Presets" eines Effektfensters (ADR 0068) und die Liste der Ketten (ADR 0073).
//!
//! Die Presets klappen unter der Titelleiste auf, die Ketten neben dem Menü des Platzes: oben die Werkseinstellung und die Werkspresets, darunter die
//! eigenen, unten das Feld zum Speichern. Die Ansicht liest und schreibt keine Dateien und kennt
//! keine Reglerwerte, sie meldet Wünsche ([`PresetPanelEvent`]) an die Shell. Überschreiben und
//! Löschen fragen vorher nach. Enter speichert oder bestätigt, Escape bricht die Frage ab, sonst
//! schließt es die Liste. Beim Öffnen und nach einem Klick in die Liste gehören die Tasten dem Feld,
//! nach dem Laden wieder dem Fenster.

use gpui::{
    AnyElement, App, Context, EventEmitter, FocusHandle, Focusable, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Render,
    StatefulInteractiveElement, Styled, TextOverflow, Window, div, px,
};

use crate::assets::FONT_FAMILY;
use crate::assets::{Icon, icon};
use crate::design::{FIELD_RADIUS, FONT_CHIP, FONT_SMALL, POPUP_RADIUS};
use crate::fx_presets::{Preset, PresetEntry, PresetList, clean_name};
use crate::theme::Theme;
use crate::widgets::caret::typed;
use crate::widgets::field_bg;

/// Breite der Liste in Pixeln.
pub const PANEL_W: f32 = 300.0;
/// Größte Höhe des Teils, der rollt.
const LIST_H: f32 = 340.0;
/// Platz für Überschrift, Meldung, Fußzeile und Rand der Liste. In kleinen Fenstern bleibt er frei.
const AROUND_LIST: f32 = 170.0;
const ROW_H: f32 = 24.0;
/// So viele übersprungene Dateien nennt die Liste einzeln.
const SKIPPED_SHOWN: usize = 3;
/// Name des Eintrags mit allen Vorgaben.
pub const DEFAULT_NAME: &str = "Werkseinstellung";

/// Die festen Teile der Liste.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PanelContent {
    /// Überschrift, `None` ohne.
    pub title: Option<String>,
    /// Ob es den Eintrag [`DEFAULT_NAME`] gibt.
    pub with_default: bool,
    /// Namen der Einträge ab Werk.
    pub factory: Vec<&'static str>,
}

/// Was geladen werden soll.
#[derive(Clone, Debug, PartialEq)]
pub enum Choice<T = Preset> {
    /// Alle Regler auf ihre Vorgabe.
    Default,
    /// Der Eintrag ab Werk mit diesem Index in [`PanelContent::factory`].
    Factory(usize),
    /// Ein eigener.
    Own(T),
}

/// Was die Liste der Shell meldet.
#[derive(Clone, Debug, PartialEq)]
pub enum PresetPanelEvent<T = Preset> {
    /// Laden.
    Load(Choice<T>),
    /// Laden und ersetzen, was da ist, die Rückfrage [`Question::Replace`] ist bestätigt.
    Replace(Choice<T>),
    /// Den jetzigen Stand unter diesem Namen speichern.
    Save {
        /// Gesäuberter Name.
        name: String,
        /// Ob der Nutzer das Ersetzen bestätigt hat.
        overwrite: bool,
    },
    /// Den eigenen Eintrag löschen, schon bestätigt.
    Delete(String),
    /// Liste schließen.
    Close,
}

/// Eine offene Rückfrage.
#[derive(Clone, Debug, PartialEq)]
pub enum Question<T = Preset> {
    /// Eigenen Eintrag mit diesem Namen ersetzen?
    Overwrite(String),
    /// Eigenen Eintrag mit diesem Namen löschen?
    Delete(String),
    /// Beim Laden ersetzen, was da ist?
    Replace {
        /// Was geladen werden soll.
        choice: Choice<T>,
        /// Die Frage, sie nennt, was verschwindet.
        text: String,
    },
}

/// Die Liste.
pub struct PresetPanel<T: PresetEntry = Preset> {
    content: PanelContent,
    /// Die eigenen, `None` solange gelesen wird.
    own: Option<PresetList<T>>,
    name: String,
    question: Option<Question<T>>,
    /// Ergebnis der letzten Handlung und ob es ein Fehler ist.
    message: Option<(String, bool)>,
    /// Name des zuletzt geladenen, für die Hervorhebung.
    loaded: Option<Choice<T>>,
    theme: Theme,
    focus: FocusHandle,
}

impl<T: PresetEntry> PresetPanel<T> {
    /// Neue Liste, die eigenen kommen mit [`Self::set_list`].
    pub fn new(content: PanelContent, theme: Theme, cx: &mut Context<Self>) -> Self {
        Self {
            content,
            own: None,
            name: String::new(),
            question: None,
            message: None,
            loaded: None,
            theme,
            focus: cx.focus_handle(),
        }
    }

    /// Die eigenen Einträge, `None` solange gelesen wird.
    pub fn own(&self) -> Option<&PresetList<T>> {
        self.own.as_ref()
    }

    /// Der zuletzt geladene Eintrag, den die Liste hervorhebt.
    pub fn loaded(&self) -> Option<&Choice<T>> {
        self.loaded.as_ref()
    }

    /// Undo oder Redo hat die Regler verstellt: nichts gilt mehr als geladen.
    pub fn clear_loaded(&mut self, cx: &mut Context<Self>) {
        if self.loaded.take().is_some() {
            cx.notify();
        }
    }

    /// Die offene Rückfrage.
    pub fn question(&self) -> Option<&Question<T>> {
        self.question.as_ref()
    }

    /// Die letzte Meldung und ob sie ein Fehler ist.
    pub fn message(&self) -> Option<(&str, bool)> {
        self.message.as_ref().map(|(m, bad)| (m.as_str(), *bad))
    }

    /// Setzt die Farben.
    pub fn set_theme(&mut self, theme: &Theme, cx: &mut Context<Self>) {
        if self.theme != *theme {
            self.theme = *theme;
            cx.notify();
        }
    }

    /// Zeigt die gelesenen Einträge oder warum das Lesen scheiterte.
    pub fn set_list(&mut self, list: Result<PresetList<T>, String>, cx: &mut Context<Self>) {
        self.own = Some(list.unwrap_or_else(|e| {
            self.message = Some((format!("Eigene nicht lesbar: {e}"), true));
            PresetList::default()
        }));
        cx.notify();
    }

    /// Meldet das Ergebnis einer Handlung.
    pub fn set_message(&mut self, text: String, error: bool, cx: &mut Context<Self>) {
        self.message = Some((text, error));
        cx.notify();
    }

    /// Stellt eine Rückfrage, etwa weil die Datei inzwischen da ist.
    pub fn ask(&mut self, question: Question<T>, cx: &mut Context<Self>) {
        self.message = None;
        if matches!(question, Question::Replace { .. }) {
            // Noch ist nichts geladen.
            self.loaded = None;
        }
        self.question = Some(question);
        cx.notify();
    }

    fn load(&mut self, choice: Choice<T>, cx: &mut Context<Self>) {
        self.question = None;
        self.message = None;
        self.loaded = Some(choice.clone());
        cx.emit(PresetPanelEvent::Load(choice));
        cx.notify();
    }

    /// Speichert unter dem eingegebenen Namen, ein vorhandener fragt erst nach.
    fn save(&mut self, cx: &mut Context<Self>) {
        let Some(name) = clean_name(&self.name) else {
            return self.set_message("Bitte einen Namen eingeben".into(), true, cx);
        };
        self.name.clone_from(&name);
        let known = self
            .own
            .as_ref()
            .is_some_and(|l| l.presets.iter().any(|p| p.name() == name));
        if known {
            return self.ask(Question::Overwrite(name), cx);
        }
        self.message = None;
        cx.emit(PresetPanelEvent::Save {
            name,
            overwrite: false,
        });
        cx.notify();
    }

    /// Die Rückfrage ist mit Ja beantwortet.
    fn confirm(&mut self, cx: &mut Context<Self>) {
        match self.question.take() {
            Some(Question::Overwrite(name)) => cx.emit(PresetPanelEvent::Save {
                name,
                overwrite: true,
            }),
            Some(Question::Delete(name)) => cx.emit(PresetPanelEvent::Delete(name)),
            Some(Question::Replace { choice, .. }) => cx.emit(PresetPanelEvent::Replace(choice)),
            None => {}
        }
        cx.notify();
    }

    /// Escape: erst die Rückfrage, dann die Liste.
    fn cancel(&mut self, cx: &mut Context<Self>) {
        if self.question.take().is_none() {
            cx.emit(PresetPanelEvent::Close);
        }
        cx.notify();
    }

    /// `true`, wenn die Taste der Liste gehört und das Fenster sie nicht mehr sehen soll.
    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &event.keystroke;
        let m = &k.modifiers;
        match k.key.as_str() {
            "escape" => self.cancel(cx),
            "enter" if self.question.is_some() => self.confirm(cx),
            "enter" => self.save(cx),
            _ if self.question.is_some() || m.control || m.alt || m.platform => return false,
            "backspace" => {
                self.name.pop();
                cx.notify();
            }
            _ => {
                let Some(text) = &k.key_char else {
                    return false;
                };
                self.name.extend(text.chars().filter(|c| !c.is_control()));
                cx.notify();
            }
        }
        true
    }
}

impl<T: PresetEntry> EventEmitter<PresetPanelEvent<T>> for PresetPanel<T> {}

impl<T: PresetEntry> Focusable for PresetPanel<T> {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// Ein Knopf, hervorgehoben mit Akzent oder schlicht.
fn button(id: &'static str, label: &str, primary: bool, t: &Theme) -> gpui::Stateful<gpui::Div> {
    let base = div()
        .id(id)
        .debug_selector(move || id.into())
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(ROW_H))
        .px(px(10.0))
        .rounded(px(FIELD_RADIUS))
        .text_size(px(FONT_CHIP))
        .cursor_pointer()
        .child(label.to_owned());
    if primary {
        base.bg(Hsla::from(t.accent))
            .text_color(Hsla::from(t.on_accent))
    } else {
        base.bg(Hsla::from(t.control))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
    }
}

/// Text, der mit Auslassung in eine Zeile passt.
fn one_line(text: String) -> gpui::Div {
    div()
        .flex_1()
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .text_overflow(TextOverflow::Truncate("…".into()))
        .child(text)
}

impl<T: PresetEntry> PresetPanel<T> {
    fn row(&self, id: String, name: &str, choice: Choice<T>, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme;
        let on = self.loaded.as_ref() == Some(&choice);
        let own = match &choice {
            Choice::Own(p) => Some(p.name().to_owned()),
            _ => None,
        };
        let selector = id.clone();
        let mut row = div()
            .id(id.clone())
            .debug_selector(move || selector)
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.0))
            .h(px(ROW_H))
            .px(px(8.0))
            .rounded(px(3.0))
            .cursor_pointer()
            .hover(|s| s.bg(Hsla::from(t.control)))
            .on_click(cx.listener(move |this, _, _, cx| this.load(choice.clone(), cx)))
            .child(one_line(name.to_owned()));
        if on {
            row = row
                .text_color(Hsla::from(t.accent))
                .font_weight(FontWeight::MEDIUM);
        }
        if let Some(name) = own {
            let selector = format!("{id}-delete");
            row = row.child(
                div()
                    .id(selector.clone())
                    .debug_selector(move || selector)
                    .flex_none()
                    .size(px(16.0))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.ask(Question::Delete(name.clone()), cx);
                    }))
                    .child(
                        icon(Icon::Close)
                            .size(px(16.0))
                            .text_color(Hsla::from(t.text_muted)),
                    ),
            );
        }
        row.into_any_element()
    }

    fn heading(&self, text: &'static str) -> gpui::Div {
        div()
            .flex_none()
            .px(px(8.0))
            .pt(px(6.0))
            .pb(px(2.0))
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(self.theme.text_muted))
            .child(text)
    }

    fn list(&self, room: Pixels, cx: &mut Context<Self>) -> AnyElement {
        let muted = Hsla::from(self.theme.text_muted);
        let mut list = div()
            .id("preset-list")
            .debug_selector(|| "preset-list".into())
            .flex()
            .flex_col()
            .max_h(room.min(px(LIST_H)).max(px(3.0 * ROW_H)))
            .overflow_y_scroll()
            .text_size(px(FONT_CHIP))
            .child(self.heading("Ab Werk"));
        if self.content.with_default {
            list = list.child(self.row("preset-default".into(), DEFAULT_NAME, Choice::Default, cx));
        }
        for (i, name) in self.content.factory.iter().enumerate() {
            let id = format!("preset-factory-{i}");
            list = list.child(self.row(id, name, Choice::Factory(i), cx));
        }
        list = list.child(self.heading("Eigene"));
        let note = |text: &'static str| {
            div()
                .flex_none()
                .px(px(8.0))
                .py(px(4.0))
                .text_color(muted)
                .child(text)
        };
        match &self.own {
            None => list = list.child(note("Lädt …")),
            Some(own) if own.presets.is_empty() => {
                list = list.child(note("Noch keine gespeichert"));
            }
            Some(own) => {
                for (i, p) in own.presets.iter().enumerate() {
                    let id = format!("preset-own-{i}");
                    list = list.child(self.row(id, p.name(), Choice::Own(p.clone()), cx));
                }
            }
        }
        list.into_any_element()
    }

    /// Die übersprungenen Dateien, die ersten mit Grund.
    fn skipped(&self) -> Option<gpui::Div> {
        let skipped = &self.own.as_ref()?.skipped;
        if skipped.is_empty() {
            return None;
        }
        let mut out = div()
            .flex()
            .flex_col()
            .px(px(8.0))
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(self.theme.meter_warn))
            .child(match skipped.len() {
                1 => "1 Datei übersprungen:".to_owned(),
                n => format!("{n} Dateien übersprungen:"),
            });
        for line in skipped.iter().take(SKIPPED_SHOWN) {
            out = out.child(one_line(line.clone()));
        }
        if skipped.len() > SKIPPED_SHOWN {
            out = out.child("…");
        }
        Some(out)
    }

    /// Unten: die Rückfrage oder das Feld zum Speichern.
    fn footer(&self, window: &Window, cx: &mut Context<Self>) -> gpui::Div {
        let t = self.theme;
        if let Some(question) = &self.question {
            let (text, yes) = match question {
                Question::Overwrite(n) => (
                    format!("\u{201e}{n}\u{201c} überschreiben?"),
                    "Überschreiben",
                ),
                Question::Delete(n) => (format!("\u{201e}{n}\u{201c} löschen?"), "Löschen"),
                Question::Replace { text, .. } => (text.clone(), "Ersetzen"),
            };
            return div()
                .flex()
                .flex_col()
                .gap(px(8.0))
                .child(div().text_size(px(FONT_CHIP)).child(text))
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.0))
                        .child(
                            button("preset-no", "Abbrechen", false, &t)
                                .on_click(cx.listener(|this, _, _, cx| this.cancel(cx))),
                        )
                        .child(
                            button("preset-yes", yes, true, &t)
                                .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                        ),
                );
        }
        let focused = self.focus.is_focused(window);
        let empty = self.name.is_empty();
        let shown = match (empty, focused) {
            (true, false) => one_line("Name".to_owned()),
            (_, true) => typed(self.name.clone()),
            _ => one_line(self.name.clone()),
        };
        let field = div()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .child(shown)
            .debug_selector(|| "preset-name".into())
            .flex()
            .items_center()
            .h(px(ROW_H))
            .px(px(8.0))
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(if focused { t.accent } else { t.border }))
            .bg(field_bg(&t))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(if empty { t.text_muted } else { t.text }));
        div().flex().items_center().gap(px(8.0)).child(field).child(
            button("preset-save", "Speichern", true, &t)
                .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
        )
    }
}

impl<T: PresetEntry> Render for PresetPanel<T> {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let message = self.message.as_ref().map(|(text, bad)| {
            let color = if *bad { t.meter_warn } else { t.text_muted };
            div()
                .px(px(8.0))
                .text_size(px(FONT_SMALL))
                .text_color(Hsla::from(color))
                .child(text.clone())
        });
        let room = window.viewport_size().height - px(AROUND_LIST);
        let title = self.content.title.clone().map(|title| {
            one_line(title)
                .flex_none()
                .px(px(8.0))
                .pt(px(4.0))
                .text_size(px(FONT_CHIP))
                .font_weight(FontWeight::MEDIUM)
        });
        div()
            .id("preset-panel")
            // Die Liste liegt neben der Wurzel der Shell, von dort erbt sie die Schrift nicht.
            .font_family(FONT_FAMILY)
            .key_context("PresetPanel")
            .track_focus(&self.focus)
            .occlude()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .w(px(PANEL_W))
            .p(px(8.0))
            .rounded(px(POPUP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .shadow_lg()
            .text_color(Hsla::from(t.text))
            .on_key_down(cx.listener(|this, event, _window, cx| {
                if this.on_key(event, cx) {
                    cx.stop_propagation();
                }
            }))
            // Das Fenster darunter nähme sich sonst den Fokus zurück.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    window.focus(&this.focus, cx);
                    cx.stop_propagation();
                }),
            )
            .children(title)
            .child(self.list(room, cx))
            .children(self.skipped())
            .children(message)
            .child(self.footer(window, cx))
    }
}
