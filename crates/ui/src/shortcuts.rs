//! Übersicht der Tastenkürzel ohne gpui.
//!
//! Die globalen Kürzel werden aus dem Befehlsregister ([`crate::commands::default_registry`])
//! erzeugt, nie von Hand wiederholt. Kürzel, die im Code einzelner Bereiche behandelt werden
//! (Piano Roll, Zeitleiste, Browser, Maus), stehen in [`CONTEXT_GROUPS`]. Ein Test stellt sicher,
//! dass kein Kürzel des Registers in der Übersicht fehlt.

use crate::commands::CommandRegistry;

/// Eine Zeile der Übersicht: Kürzel und Beschreibung.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutRow {
    /// Kürzel oder Geste in deutscher Schreibweise, mehrere getrennt durch " / ".
    pub keys: String,
    /// Was das Kürzel tut.
    pub text: String,
}

/// Ein Bereich der Übersicht mit seinen Zeilen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShortcutGroup {
    /// Name des Bereichs.
    pub title: String,
    /// Die Zeilen in fester Reihenfolge.
    pub rows: Vec<ShortcutRow>,
}

/// Ein Bereich mit Kürzeln, die im Code behandelt werden.
#[derive(Clone, Copy, Debug)]
pub struct ContextGroup {
    /// Name des Bereichs.
    pub title: &'static str,
    /// Paare aus Kürzel (deutsch) und Beschreibung.
    pub rows: &'static [(&'static str, &'static str)],
}

/// Kürzel und Gesten, die nicht im Befehlsregister stehen.
pub const CONTEXT_GROUPS: &[ContextGroup] = &[];

/// Macht aus einem Kürzel im gpui Format die deutsche Anzeige, etwa `ctrl-shift-p` zu
/// "Strg+Umschalt+P".
pub fn german_keys(_keys: &str) -> String {
    String::new()
}

/// Alle Gruppen: erst die globalen Befehle aus dem Register nach Kategorie, dann
/// [`CONTEXT_GROUPS`].
pub fn all_groups(_registry: &CommandRegistry) -> Vec<ShortcutGroup> {
    Vec::new()
}

/// Zustand der Übersicht: Filtertext und die dazu passenden Gruppen.
#[derive(Clone, Debug)]
pub struct ShortcutsState {
    groups: Vec<ShortcutGroup>,
    query: String,
}

impl ShortcutsState {
    /// Zustand mit leerem Filter, alles ist sichtbar.
    pub fn new(registry: &CommandRegistry) -> Self {
        Self {
            groups: all_groups(registry),
            query: String::new(),
        }
    }

    /// Der Filtertext.
    pub fn query(&self) -> &str {
        &self.query
    }

    /// Hängt Text an den Filter. Steuerzeichen werden ignoriert.
    pub fn push_text(&mut self, _text: &str) {}

    /// Löscht das letzte Zeichen des Filters.
    pub fn backspace(&mut self) {}

    /// Die Gruppen, die zum Filter passen. Leere Gruppen entfallen.
    pub fn visible(&self) -> Vec<ShortcutGroup> {
        // Stub: noch ohne Filter und ohne Daten.
        self.groups.iter().take(0).cloned().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::default_registry;

    fn rows_of<'a>(groups: &'a [ShortcutGroup], title: &str) -> &'a [ShortcutRow] {
        groups
            .iter()
            .find(|g| g.title == title)
            .map(|g| g.rows.as_slice())
            .unwrap_or_default()
    }

    fn has_row(rows: &[ShortcutRow], keys: &str) -> bool {
        rows.iter().any(|r| r.keys.split(" / ").any(|k| k == keys))
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn keys_are_shown_in_german() {
        assert_eq!(german_keys("ctrl-shift-p"), "Strg+Umschalt+P");
        assert_eq!(german_keys("space"), "Leertaste");
        assert_eq!(german_keys("f1"), "F1");
        assert_eq!(german_keys("delete"), "Entf");
        assert_eq!(german_keys("backspace"), "Rücktaste");
        assert_eq!(german_keys("up"), "Pfeil hoch");
        assert_eq!(german_keys("down"), "Pfeil runter");
        assert_eq!(german_keys("left"), "Pfeil links");
        assert_eq!(german_keys("right"), "Pfeil rechts");
        assert_eq!(german_keys("enter"), "Eingabe");
        assert_eq!(german_keys("escape"), "Esc");
        assert_eq!(german_keys("alt-tab"), "Alt+Tab");
        assert_eq!(german_keys(""), "");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn every_registry_key_appears_in_the_overview() {
        let registry = default_registry();
        let groups = all_groups(&registry);
        for info in registry.all() {
            for keys in info.default_keys {
                let shown = german_keys(keys);
                let found = groups
                    .iter()
                    .flat_map(|g| &g.rows)
                    .any(|r| r.text == info.title && r.keys.split(" / ").any(|k| k == shown));
                assert!(
                    found,
                    "{} ({keys}) fehlt in der Übersicht",
                    info.id.as_str()
                );
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn commands_without_keys_are_not_listed_and_f1_is_the_help_key() {
        let registry = default_registry();
        let groups = all_groups(&registry);
        let texts: Vec<&str> = groups
            .iter()
            .flat_map(|g| &g.rows)
            .map(|r| r.text.as_str())
            .collect();
        assert!(!texts.contains(&"Wiedergabe starten"));
        assert!(has_row(rows_of(&groups, "Hilfe"), "F1"));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn context_shortcuts_follow_the_global_ones() {
        let groups = all_groups(&default_registry());
        let titles: Vec<&str> = groups.iter().map(|g| g.title.as_str()).collect();
        let first_context = titles.iter().position(|t| *t == "Piano Roll");
        let last_global = titles.iter().rposition(|t| *t == "Transport");
        assert!(first_context > last_global, "{titles:?}");
        for title in ["Piano Roll", "Zeitleiste", "Browser", "Maus"] {
            assert!(titles.contains(&title), "{title} fehlt: {titles:?}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn piano_roll_lists_the_keys_handled_in_code() {
        let groups = all_groups(&default_registry());
        let rows = rows_of(&groups, "Piano Roll");
        for keys in [
            "Entf",
            "Rücktaste",
            "Q",
            "Strg+A",
            "Strg+C",
            "Strg+X",
            "Strg+V",
            "Strg+D",
            "Umschalt+Pfeil hoch",
            "Pfeil hoch",
            "Esc",
        ] {
            assert!(has_row(rows, keys), "{keys} fehlt: {rows:?}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn timeline_and_browser_list_their_keys() {
        let groups = all_groups(&default_registry());
        let timeline = rows_of(&groups, "Zeitleiste");
        assert!(has_row(timeline, "Strg+D"));
        assert!(has_row(timeline, "Entf"));
        let browser = rows_of(&groups, "Browser");
        assert!(has_row(browser, "Eingabe"));
        assert!(has_row(browser, "Pfeil hoch"));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn empty_filter_shows_everything() {
        let registry = default_registry();
        let state = ShortcutsState::new(&registry);
        assert_eq!(state.visible(), all_groups(&registry));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn filter_keeps_matching_rows_and_drops_empty_groups() {
        let mut state = ShortcutsState::new(&default_registry());
        state.push_text("quantis");
        let visible = state.visible();
        assert!(!visible.is_empty());
        assert!(visible.iter().all(|g| !g.rows.is_empty()));
        assert!(has_row(rows_of(&visible, "Piano Roll"), "Q"));
        assert!(rows_of(&visible, "Transport").is_empty());
        state.push_text("zzzqqq");
        assert!(state.visible().is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn filter_matches_the_key_text_and_backspace_widens_again() {
        let registry = default_registry();
        let mut state = ShortcutsState::new(&registry);
        state.push_text("f9");
        assert!(
            state
                .visible()
                .iter()
                .flat_map(|g| &g.rows)
                .any(|r| r.keys == "F9")
        );
        state.push_text("x\n");
        assert_eq!(state.query(), "f9x");
        state.backspace();
        state.backspace();
        state.backspace();
        assert_eq!(state.query(), "");
        assert_eq!(state.visible(), all_groups(&registry));
    }
}
