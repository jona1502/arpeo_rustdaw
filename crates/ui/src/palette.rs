//! Befehlspalette: Zustand ohne gpui und die Ansicht darüber.

use std::ops::Range;

use crate::commands::{CommandId, CommandRegistry};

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
        Self {
            registry,
            query: String::new(),
            results: Vec::new(),
            selected: 0,
        }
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
        let _ = text;
    }

    /// Löscht das letzte Zeichen der Anfrage, bei leerer Anfrage passiert nichts.
    pub fn backspace(&mut self) {}

    /// Wählt die Zeile darüber, klemmt am Anfang.
    pub fn select_prev(&mut self) {}

    /// Wählt die Zeile darunter, klemmt am Ende.
    pub fn select_next(&mut self) {}

    /// Der Ausschnitt der Treffer, den eine Liste mit `max` Zeilen zeigt und der die Auswahl
    /// enthält.
    pub fn visible_range(&self, max: usize) -> Range<usize> {
        let _ = max;
        0..0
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
    #[ignore = "implemented in next commit"]
    fn starts_with_everything_listed_and_first_selected() {
        let s = PaletteState::new(default_registry());
        assert_eq!(s.query(), "");
        assert_eq!(s.results().len(), default_registry().all().len());
        assert_eq!(s.selected_index(), 0);
        assert!(s.selected().is_some());
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn control_characters_are_not_typed() {
        let mut s = state();
        s.push_text("\n\t\u{1b}");
        assert_eq!(s.query(), "");
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
}
