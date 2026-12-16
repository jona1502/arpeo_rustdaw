//! Befehlsregister und unscharfe Suche ohne gpui.
//!
//! Jeder Befehl der Oberfläche hat eine stabile [`CommandId`], einen Titel, eine Kategorie und
//! Standardkürzel. Die Befehlspalette durchsucht dieses Register, die Shell bildet die Ids auf
//! ihre Aktionen ab. Neue Befehle sind eine Zeile in [`default_registry`].

use std::fmt;

/// Stabile Kennung eines Befehls, etwa `transport.toggle_play`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CommandId(pub &'static str);

impl CommandId {
    /// Die Kennung als Text.
    pub fn as_str(&self) -> &'static str {
        self.0
    }
}

/// Beschreibung eines Befehls für Suche und Anzeige.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandInfo {
    /// Eindeutige Kennung.
    pub id: CommandId,
    /// Anzeigetitel, Deutsch.
    pub title: &'static str,
    /// Kategorie zur Gruppierung, etwa `Transport`.
    pub category: &'static str,
    /// Standardkürzel im gpui Format, etwa `ctrl-shift-p`. Leer, wenn es keines gibt.
    pub default_keys: &'static [&'static str],
}

/// Fehler beim Registrieren: die Kennung ist schon vergeben.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DuplicateCommand(pub CommandId);

impl fmt::Display for DuplicateCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Befehl {} ist schon registriert", self.0.0)
    }
}

impl std::error::Error for DuplicateCommand {}

/// Alle bekannten Befehle in der Reihenfolge der Registrierung.
#[derive(Clone, Debug, Default)]
pub struct CommandRegistry {
    commands: Vec<CommandInfo>,
}

impl CommandRegistry {
    /// Leeres Register.
    pub fn new() -> Self {
        Self::default()
    }

    /// Nimmt einen Befehl auf. Eine doppelte Kennung wird abgelehnt, das Register bleibt dann
    /// unverändert.
    pub fn register(&mut self, info: CommandInfo) -> Result<(), DuplicateCommand> {
        let _ = info;
        Ok(())
    }

    /// Der Befehl zur Kennung, falls bekannt.
    pub fn get(&self, id: CommandId) -> Option<&CommandInfo> {
        let _ = id;
        None
    }

    /// Alle Befehle in stabiler Reihenfolge (Registrierung).
    pub fn all(&self) -> &[CommandInfo] {
        &self.commands
    }
}

/// Kennung: Wiedergabe umschalten.
pub const TRANSPORT_TOGGLE_PLAY: CommandId = CommandId("transport.toggle_play");
/// Kennung: Wiedergabe starten.
pub const TRANSPORT_PLAY: CommandId = CommandId("transport.play");
/// Kennung: Wiedergabe stoppen.
pub const TRANSPORT_STOP: CommandId = CommandId("transport.stop");
/// Kennung: Befehlspalette öffnen.
pub const VIEW_COMMAND_PALETTE: CommandId = CommandId("view.command_palette");

/// Das Register mit allen Befehlen, die es heute gibt. Ein neuer Befehl ist eine Zeile.
pub fn default_registry() -> CommandRegistry {
    CommandRegistry::new()
}

/// Bewertet, wie gut `query` auf `text` passt. `None`, wenn nicht alle Zeichen der Anfrage in
/// Reihenfolge vorkommen. Je höher, desto besser. Eine leere Anfrage passt auf alles mit 0.
pub fn fuzzy_score(query: &str, text: &str) -> Option<u32> {
    let _ = (query, text);
    None
}

/// Befehle, die zur Anfrage passen, bester Treffer zuerst, bei Gleichstand nach Titel.
pub fn search(registry: &CommandRegistry, query: &str) -> Vec<CommandId> {
    let _ = (registry, query);
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(id: &'static str, title: &'static str) -> CommandInfo {
        CommandInfo {
            id: CommandId(id),
            title,
            category: "Test",
            default_keys: &[],
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn duplicate_id_is_rejected_and_registry_unchanged() {
        let mut r = CommandRegistry::new();
        assert_eq!(r.register(info("a.b", "Eins")), Ok(()));
        assert_eq!(
            r.register(info("a.b", "Zwei")),
            Err(DuplicateCommand(CommandId("a.b")))
        );
        assert_eq!(r.all().len(), 1);
        assert_eq!(r.get(CommandId("a.b")).map(|c| c.title), Some("Eins"));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn order_is_stable_and_get_finds_commands() {
        let mut r = CommandRegistry::new();
        for (id, t) in [("c", "C"), ("a", "A"), ("b", "B")] {
            assert!(r.register(info(id, t)).is_ok());
        }
        let ids: Vec<_> = r.all().iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["c", "a", "b"]);
        assert!(r.get(CommandId("zzz")).is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn default_registry_has_the_transport_and_palette_commands() {
        let r = default_registry();
        for id in [
            TRANSPORT_TOGGLE_PLAY,
            TRANSPORT_PLAY,
            TRANSPORT_STOP,
            VIEW_COMMAND_PALETTE,
        ] {
            assert!(r.get(id).is_some(), "{} fehlt", id.as_str());
        }
        assert_eq!(
            r.get(TRANSPORT_TOGGLE_PLAY).map(|c| c.default_keys),
            Some(&["space"][..])
        );
        assert_eq!(
            r.get(VIEW_COMMAND_PALETTE).map(|c| c.default_keys),
            Some(&["ctrl-shift-p"][..])
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn fuzzy_matches_in_order_only() {
        assert!(fuzzy_score("wsx", "Wiedergabe starten").is_some());
        assert!(fuzzy_score("xw", "Wiedergabe starten").is_none());
        assert!(fuzzy_score("zzz", "Wiedergabe").is_none());
        assert!(fuzzy_score("aa", "a").is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn fuzzy_ignores_case_including_unicode() {
        assert!(fuzzy_score("WIE", "wiedergabe").is_some());
        assert!(fuzzy_score("befehl", "Befehlspalette").is_some());
        assert!(fuzzy_score("ÄÖ", "äöl").is_some());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn word_start_beats_middle_and_contiguous_beats_scattered() {
        let start = fuzzy_score("s", "Stop");
        let middle = fuzzy_score("s", "Mist");
        assert!(start > middle, "{start:?} {middle:?}");
        let word = fuzzy_score("p", "Wiedergabe play");
        let mid = fuzzy_score("p", "Wiedergabe apl");
        assert!(word > mid, "{word:?} {mid:?}");
        let tight = fuzzy_score("ab", "xxabxx");
        let loose = fuzzy_score("ab", "xaxxbx");
        assert!(tight > loose, "{tight:?} {loose:?}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn empty_query_matches_everything_with_zero() {
        assert_eq!(fuzzy_score("", "irgendwas"), Some(0));
        assert_eq!(fuzzy_score("", ""), Some(0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn search_sorts_by_score_then_title() {
        let mut r = CommandRegistry::new();
        assert!(r.register(info("m", "Mist")).is_ok());
        assert!(r.register(info("s2", "Stop B")).is_ok());
        assert!(r.register(info("s1", "Stop A")).is_ok());
        let ids: Vec<_> = search(&r, "s").iter().map(|c| c.as_str()).collect();
        // Wortanfang zuerst, bei Gleichstand nach Titel.
        assert_eq!(ids, ["s1", "s2", "m"]);
        assert_eq!(search(&r, "qqq"), Vec::<CommandId>::new());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn empty_search_lists_everything_sorted_by_title() {
        let mut r = CommandRegistry::new();
        assert!(r.register(info("b", "Beta")).is_ok());
        assert!(r.register(info("a", "Alpha")).is_ok());
        let ids: Vec<_> = search(&r, "").iter().map(|c| c.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
    }
}
