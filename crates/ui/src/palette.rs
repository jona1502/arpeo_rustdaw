//! Befehlspalette: Zustand ohne gpui und die Ansicht darüber.

use std::ops::Range;

use gpui::{
    App, Context, EventEmitter, FocusHandle, Focusable, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, MouseButton, ParentElement, Render, Styled, Window, actions, div, px,
};

use crate::commands::{CommandId, CommandRegistry, search};
use crate::theme::Theme;
use crate::widgets::caret::typed;

/// Zustand der Palette: Anfrage, Treffer und Auswahl.
#[derive(Clone, Debug)]
pub struct PaletteState {
    registry: CommandRegistry,
    query: String,
    results: Vec<CommandId>,
    selected: usize,
}

impl PaletteState {
    /// Zustand mit leerer Anfrage, alle Befehle sind Treffer.
    pub fn new(registry: CommandRegistry) -> Self {
        let mut state = Self {
            registry,
            query: String::new(),
            results: Vec::new(),
            selected: 0,
        };
        state.refresh();
        state
    }

    /// Sucht neu und setzt die Auswahl auf den ersten Treffer.
    fn refresh(&mut self) {
        self.results = search(&self.registry, &self.query);
        self.selected = 0;
    }

    /// Das Register, das die Palette durchsucht.
    pub fn registry(&self) -> &CommandRegistry {
        &self.registry
    }

    /// Die aktuelle Anfrage.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Die Treffer, bester zuerst.
    pub fn results(&self) -> &[CommandId] {
        &self.results
    }

    /// Index der gewählten Zeile in den Treffern.
    pub fn selected_index(&self) -> usize {
        self.selected
    }

    /// Die gewählte Kennung, `None` ohne Treffer.
    pub fn selected(&self) -> Option<CommandId> {
        self.results.get(self.selected).copied()
    }

    /// Hängt Text an die Anfrage. Steuerzeichen werden ignoriert.
    pub fn push_text(&mut self, text: &str) {
        let before = self.query.len();
        self.query.extend(text.chars().filter(|c| !c.is_control()));
        if self.query.len() != before {
            self.refresh();
        }
    }

    /// Löscht das letzte Zeichen der Anfrage, bei leerer Anfrage passiert nichts.
    pub fn backspace(&mut self) {
        if self.query.pop().is_some() {
            self.refresh();
        }
    }

    /// Wählt die Zeile darüber, klemmt am Anfang.
    pub fn select_prev(&mut self) {
        self.selected = self.selected.saturating_sub(1);
    }

    /// Wählt die Zeile darunter, klemmt am Ende.
    pub fn select_next(&mut self) {
        if self.selected + 1 < self.results.len() {
            self.selected += 1;
        }
    }

    /// Der Ausschnitt der Treffer, den eine Liste mit `max` Zeilen zeigt und der die Auswahl
    /// enthält.
    pub fn visible_range(&self, max: usize) -> Range<usize> {
        if max == 0 {
            return 0..0;
        }
        let start = if self.selected < max {
            0
        } else {
            self.selected + 1 - max
        };
        start..self.results.len().min(start + max)
    }
}

/// Breite der Palette in logischen Pixeln.
const WIDTH: f32 = 560.0;
/// Abstand der Palette vom oberen Fensterrand.
const TOP_OFFSET: f32 = 80.0;
/// Höhe einer Zeile.
const ROW_HEIGHT: f32 = 28.0;
/// Höchstzahl sichtbarer Zeilen.
const MAX_ROWS: usize = 10;

actions!(
    rustdaw,
    [
        /// Öffnet die Befehlspalette oder schließt sie wieder (Strg+Umschalt+P).
        OpenCommandPalette
    ]
);

/// Was die Palette ihrem Besitzer meldet. Ausgeführt wird dort, nie in der Palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PaletteEvent {
    /// Der Nutzer hat diesen Befehl gewählt.
    Run(CommandId),
    /// Der Nutzer hat die Palette ohne Wahl geschlossen.
    Dismiss,
}

/// Macht aus einem Kürzel im gpui Format eine Anzeige, etwa `ctrl-shift-p` zu `Ctrl+Shift+P`.
pub fn display_keys(keys: &str) -> String {
    keys.split('-')
        .map(|part| {
            let mut chars = part.chars();
            match chars.next() {
                Some(first) => first.to_uppercase().chain(chars).collect::<String>(),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join("+")
}

/// Gpui Ansicht der Palette als Überlage mit Eingabefeld und Trefferliste.
///
/// Sie meldet die Wahl als [`PaletteEvent`] per [`EventEmitter`]. Die Eingabe ist ein
/// minimales Feld: Zeichen anhängen, Rücktaste, Pfeile, Enter und Escape.
pub struct Palette {
    state: PaletteState,
    theme: Theme,
    focus: FocusHandle,
}

impl Palette {
    /// Erzeugt die Palette über dem Register.
    pub fn new(registry: CommandRegistry, cx: &mut Context<Self>) -> Self {
        Self {
            state: PaletteState::new(registry),
            theme: Theme::dark(),
            focus: cx.focus_handle(),
        }
    }

    /// Setzt das Theme, damit die Palette zum hellen oder dunklen Modus der Shell passt.
    pub fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    /// Zustand der Palette, etwa für Tests der Einbindung.
    pub fn state(&self) -> &PaletteState {
        &self.state
    }

    fn run_selected(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.state.selected() {
            cx.emit(PaletteEvent::Run(id));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let m = &k.modifiers;
        match k.key.as_str() {
            "escape" => cx.emit(PaletteEvent::Dismiss),
            "enter" => self.run_selected(cx),
            "up" => self.state.select_prev(),
            "down" => self.state.select_next(),
            "backspace" => self.state.backspace(),
            // Dasselbe Kürzel schließt, was es geöffnet hat.
            "p" if m.control && m.shift => cx.emit(PaletteEvent::Dismiss),
            _ => {
                if !(m.control || m.alt || m.platform)
                    && let Some(text) = &k.key_char
                {
                    self.state.push_text(text);
                }
            }
        }
        cx.notify();
    }
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Focusable for Palette {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for Palette {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        let query = if self.state.query().is_empty() {
            div()
                .text_color(Hsla::from(t.text_muted))
                .child("Befehl suchen")
        } else {
            div().child(typed(self.state.query().to_owned()))
        };
        let range = self.state.visible_range(MAX_ROWS);
        let mut list = div().flex().flex_col();
        for ix in range {
            let Some(info) = self
                .state
                .results()
                .get(ix)
                .and_then(|id| self.state.registry().get(*id))
            else {
                continue;
            };
            let id = info.id;
            let selected = ix == self.state.selected_index();
            let keys = info
                .default_keys
                .first()
                .map(|k| display_keys(k))
                .unwrap_or_default();
            let mut row = div()
                .id(("palette-row", ix))
                .flex()
                .flex_row()
                .items_center()
                .gap_3()
                .px_3()
                .h(px(ROW_HEIGHT))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |_, _, _, cx| cx.emit(PaletteEvent::Run(id))),
                )
                .child(div().flex_1().child(info.title))
                .child(
                    div()
                        .text_xs()
                        .text_color(Hsla::from(t.text_muted))
                        .child(info.category),
                )
                .child(
                    div()
                        .w(px(96.0))
                        .flex()
                        .justify_end()
                        .text_xs()
                        .text_color(Hsla::from(t.text_muted))
                        .child(keys),
                );
            if selected {
                row = row.bg(Hsla::from(t.accent));
            }
            list = list.child(row);
        }
        if self.state.results().is_empty() {
            list = list.child(
                div()
                    .px_3()
                    .h(px(ROW_HEIGHT))
                    .flex()
                    .items_center()
                    .text_color(Hsla::from(t.text_muted))
                    .child("Kein Treffer"),
            );
        }
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .flex()
            .justify_center()
            .pt(px(TOP_OFFSET))
            .child(
                div()
                    .key_context("Palette")
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(|this, event, _window, cx| this.on_key(event, cx)))
                    .on_mouse_down_out(cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Dismiss)))
                    .flex()
                    .flex_col()
                    .w(px(WIDTH))
                    .h_auto()
                    .max_h(px(ROW_HEIGHT * (MAX_ROWS as f32 + 2.0)))
                    .bg(Hsla::from(t.surface))
                    .text_color(Hsla::from(t.text))
                    .border_1()
                    .border_color(Hsla::from(t.border))
                    .rounded_md()
                    .shadow_lg()
                    .child(
                        div()
                            .px_3()
                            .h(px(ROW_HEIGHT + 8.0))
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(Hsla::from(t.border))
                            .child(query),
                    )
                    .child(list),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::{CommandInfo, default_registry};

    fn info(id: &'static str, title: &'static str) -> CommandInfo {
        CommandInfo {
            id: CommandId(id),
            title,
            category: "Test",
            default_keys: &[],
        }
    }

    fn state() -> PaletteState {
        let mut r = CommandRegistry::new();
        for (id, t) in [("a", "Alpha"), ("b", "Beta"), ("c", "Gamma")] {
            assert!(r.register(info(id, t)).is_ok());
        }
        let mut s = PaletteState::new(r);
        s.push_text("");
        s
    }

    #[test]
    fn starts_with_everything_listed_and_first_selected() {
        let s = PaletteState::new(default_registry());
        assert_eq!(s.query(), "");
        assert_eq!(s.results().len(), default_registry().all().len());
        assert_eq!(s.selected_index(), 0);
        assert!(s.selected().is_some());
    }

    #[test]
    fn selection_clamps_at_both_ends() {
        let mut s = state();
        s.select_prev();
        assert_eq!(s.selected_index(), 0);
        for _ in 0..10 {
            s.select_next();
        }
        assert_eq!(s.selected_index(), 2);
        assert_eq!(s.selected(), Some(CommandId("c")));
        s.select_prev();
        assert_eq!(s.selected_index(), 1);
    }

    #[test]
    fn changing_the_query_resets_selection_to_zero() {
        let mut s = state();
        s.select_next();
        s.select_next();
        s.push_text("a");
        assert_eq!(s.selected_index(), 0);
        s.select_next();
        s.backspace();
        assert_eq!(s.selected_index(), 0);
    }

    #[test]
    fn typing_filters_and_no_match_selects_nothing() {
        let mut s = state();
        s.push_text("gam");
        assert_eq!(s.results(), [CommandId("c")]);
        s.push_text("zzz");
        assert!(s.results().is_empty());
        assert_eq!(s.selected(), None);
        s.select_next();
        assert_eq!(s.selected_index(), 0);
    }

    #[test]
    fn backspace_removes_one_char_and_stays_empty_on_empty_query() {
        let mut s = state();
        s.backspace();
        assert_eq!(s.query(), "");
        s.push_text("äb");
        s.backspace();
        assert_eq!(s.query(), "ä");
        s.backspace();
        s.backspace();
        assert_eq!(s.query(), "");
        assert_eq!(s.results().len(), 3);
    }

    #[test]
    fn control_characters_are_not_typed() {
        let mut s = state();
        s.push_text("\n\t\u{1b}");
        assert_eq!(s.query(), "");
    }

    #[test]
    fn visible_range_follows_the_selection() {
        let mut r = CommandRegistry::new();
        for id in ["a", "b", "c", "d", "e"] {
            assert!(r.register(info(id, id)).is_ok());
        }
        let mut s = PaletteState::new(r);
        s.push_text("");
        assert_eq!(s.visible_range(3), 0..3);
        for _ in 0..4 {
            s.select_next();
        }
        assert_eq!(s.visible_range(3), 2..5);
        assert_eq!(s.visible_range(0), 0..0);
        assert_eq!(s.visible_range(99), 0..5);
    }

    #[test]
    fn keys_are_shown_in_readable_form() {
        assert_eq!(display_keys("ctrl-shift-p"), "Ctrl+Shift+P");
        assert_eq!(display_keys("space"), "Space");
        assert_eq!(display_keys(""), "");
    }
}
