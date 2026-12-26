//! Übersicht der Tastenkürzel ohne gpui.
//!
//! Die globalen Kürzel werden aus dem Befehlsregister ([`crate::commands::default_registry`])
//! erzeugt, nie von Hand wiederholt. Kürzel, die im Code einzelner Bereiche behandelt werden
//! (Piano Roll, Zeitleiste, Browser, Maus), stehen in [`CONTEXT_GROUPS`]. Ein Test stellt sicher,
//! dass kein Kürzel des Registers in der Übersicht fehlt.

use crate::commands::{CommandRegistry, fuzzy_score};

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
pub const CONTEXT_GROUPS: &[ContextGroup] = &[
    ContextGroup {
        title: "Piano Roll",
        rows: &[
            ("Entf / Rücktaste", "Gewählte Noten löschen"),
            ("Q", "Gewählte Noten quantisieren"),
            (
                "Strg+Q / Umschalt+Q",
                "Quantisieren Dialog: Raster, Stärke, Swing, Anfänge oder Enden (Umschalt+Q nicht bei Schritteingabe und Tastaturklavier)",
            ),
            (
                "Strg+L",
                "Legato Dialog: Noten bis zum nächsten Anfang verlängern oder auf Rasterlänge setzen",
            ),
            (
                "Alt+Ziehen in der Velocity Spur",
                "Linie ziehen: die Noten unter der Linie bekommen deren Velocity",
            ),
            (
                "Rechtsklick in der Velocity Spur",
                "Menü: Velocity skalieren, fest setzen, Crescendo, Decrescendo",
            ),
            (
                "Enter / Esc (Werkzeug Dialog)",
                "Dialog anwenden oder schließen",
            ),
            ("Strg+A", "Alle Noten wählen"),
            ("Strg+C", "Auswahl kopieren"),
            ("Strg+X", "Auswahl ausschneiden"),
            ("Strg+V", "Einfügen (bei Schritteingabe am Cursor)"),
            (
                "Strg+D",
                "Auswahl direkt hinter sich duplizieren, der Clip wächst mit",
            ),
            (
                "Alt+2 / Alt+3 / Alt+4 / Alt+6 / Alt+8",
                "Gewählte Noten in gleiche Teile schneiden",
            ),
            (
                "Rechtsklick auf eine Note",
                "Menü: in 2, 3, 4, 6 oder 8 Teile schneiden",
            ),
            (
                "Ziehen im leeren Raster",
                "Gummiband: Noten im Rechteck wählen (mit Umschalt zur Auswahl hinzufügen)",
            ),
            (
                "Umschalt+Klick auf eine Note",
                "Note zur Auswahl hinzufügen oder aus ihr nehmen",
            ),
            (
                "Klick auf eine Taste",
                "Ton über das Instrument der Spur spielen",
            ),
            (
                "Doppelklick auf eine Taste",
                "Alle Noten dieser Tonhöhe wählen",
            ),
            (
                "Pfeil hoch / Pfeil runter",
                "Auswahl um einen Halbton verschieben",
            ),
            (
                "Umschalt+Pfeil hoch / Umschalt+Pfeil runter",
                "Auswahl um eine Oktave verschieben",
            ),
            (
                "Pfeil links / Pfeil rechts",
                "Auswahl um einen Rasterschritt verschieben",
            ),
            ("Esc", "Ziehen abbrechen"),
            (
                "Alt beim Ziehen",
                "Noten und Clip Länge frei verschieben, ohne Raster",
            ),
            ("F", "Ansicht an die Noten anpassen"),
            (
                "Klick ins Lineal der Piano Roll",
                "Abspielkopf auf das Raster setzen (mit Alt genau)",
            ),
            (
                "Strg+Klick auf eine Ghost Note",
                "Clip der Ghost Note in der Piano Roll öffnen",
            ),
            (
                "Alt+Mausrad / Strg+Umschalt+Mausrad",
                "Zeilenhöhe ändern (senkrecht zoomen)",
            ),
            (
                "Y S X D C V G B H N J M , L . Ö -",
                "Schritteingabe: Noten der unteren Tastenreihe setzen",
            ),
            (
                "Q 2 W 3 E R 5 T 6 Z 7 U I 9 O 0 P",
                "Schritteingabe: Noten der oberen Tastenreihe setzen (eine Oktave höher)",
            ),
            (
                "Pfeil hoch / Pfeil runter",
                "Schritteingabe: Oktave wechseln",
            ),
            (
                "Pfeil links / Pfeil rechts / Rücktaste",
                "Schritteingabe: Cursor bewegen",
            ),
            (
                "Strg+K",
                "Tastaturklavier ein oder aus (leuchtet auf der Klaviatur, nimmt bei Wiedergabe und scharfer Aufnahme auf)",
            ),
            (
                "Pfeil hoch / Pfeil runter (Tastaturklavier)",
                "Tastaturklavier: Oktave wechseln",
            ),
            (
                "Bild hoch / Bild runter (Tastaturklavier)",
                "Tastaturklavier: Velocity erhöhen oder senken",
            ),
        ],
    },
    ContextGroup {
        title: "Zeitleiste",
        rows: &[
            ("Entf / Rücktaste", "Gewählte Clips löschen"),
            ("Strg+A", "Alle Clips wählen"),
            (
                "Strg+C / Strg+X",
                "Gewählte Clips kopieren oder ausschneiden",
            ),
            (
                "Strg+V",
                "Clips am Abspielkopf einfügen (bei gewählter Spur ab dieser, nur auf gleiche Spurart)",
            ),
            (
                "Strg+D",
                "Gewählte Clips direkt hinter der Auswahl duplizieren",
            ),
            ("S", "Gewählten Clip am Abspielkopf teilen"),
            ("E", "Radierer wählen"),
            ("L", "Schleife ein oder aus"),
            ("F", "Mitlaufen mit dem Abspielkopf ein oder aus"),
            ("Z", "Gewählte Clips zeigen"),
            ("Umschalt+Z", "Ganzen Song zeigen"),
            ("M", "Marker am Abspielkopf setzen"),
            (",", "Zum vorigen Marker springen"),
            (".", "Zum nächsten Marker springen"),
            (
                "Mausrad waagrecht bei laufender Wiedergabe",
                "Scrollen von Hand pausiert das Mitlaufen, bis der Abspielkopf wieder im Bild ist",
            ),
            (
                "Esc",
                "Laufenden Zug oder offenes Clip Menü abbrechen, sonst Auswahl aufheben",
            ),
            (
                "Alt beim Ziehen",
                "Clip oder Sektion frei verschieben oder kürzen, ohne Raster",
            ),
            ("Strg beim Loslassen eines Clip Zugs", "Clip kopieren"),
            ("1 / 2 / 3 / 4", "Edit Modus Grid, Slip, Shuffle oder Spot"),
            (
                "P",
                "Gewählten Clip an eine eingetippte Position setzen (Spot)",
            ),
            (
                "Strg+Alt beim Ziehen im Clip",
                "Inhalt eines Audio Clips verschieben, Beginn und Länge bleiben",
            ),
            (
                "Umschalt beim Ziehen am Gain Griff",
                "Clip Gain in feinen Schritten ändern",
            ),
            ("Eingabe", "Sektionsnamen übernehmen"),
        ],
    },
    ContextGroup {
        title: "Spurliste",
        rows: &[
            (
                "Pfeil hoch / Pfeil runter",
                "Vorige oder nächste Spur wählen",
            ),
            ("Pos1 / Ende", "Erste oder letzte Spur wählen"),
            (
                "Strg+Umschalt+Pfeil hoch / Strg+Umschalt+Pfeil runter",
                "Gewählte Spur nach oben oder unten verschieben",
            ),
            (
                "Pfeil links / Pfeil rechts",
                "Gewählte Spur einklappen oder ausklappen",
            ),
            ("Umschalt+M", "Gewählte Spur stumm schalten"),
            ("Umschalt+S", "Solo der gewählten Spur umschalten"),
            ("Umschalt+R", "Aufnahme der gewählten Spur scharf schalten"),
            ("Strg+Umschalt+D", "Gewählte Spur duplizieren"),
        ],
    },
    ContextGroup {
        title: "Beat",
        rows: &[
            (
                "Ziehen über Steps",
                "Steps setzen oder löschen (ein Undo Schritt)",
            ),
            (
                "Rechtsklick auf einen Spurnamen",
                "Menü: Leeren, Jeder 2. Step, Jeder 4. Step, Umkehren, Verschieben",
            ),
            ("Pfeiltasten", "Cursor im Grid bewegen"),
            ("Eingabe / X", "Step unter dem Cursor umschalten"),
            ("1 bis 9", "Zeile des Cursors wählen"),
        ],
    },
    ContextGroup {
        title: "Browser",
        rows: &[
            ("Pfeil hoch / Pfeil runter", "Auswahl bewegen"),
            ("Pfeil rechts / Pfeil links", "Ordner öffnen oder schließen"),
            ("Eingabe", "Auswahl öffnen"),
            ("Esc", "Filter leeren"),
            ("Text eingeben", "Liste filtern"),
            ("Rechtsklick auf einen Ordner", "Zu Favoriten hinzufügen"),
            ("Rechtsklick auf einen Favoriten", "Aus Favoriten entfernen"),
        ],
    },
    ContextGroup {
        title: "Verlauf",
        rows: &[
            (
                "Klick auf einen Schritt",
                "Zu diesem Zustand zurück oder vor springen",
            ),
            (
                "Pfeil hoch / Pfeil runter",
                "Einen Schritt rückgängig machen / wiederholen",
            ),
            ("Pos1 / Ende", "Zum Ausgangszustand / zum letzten Schritt"),
        ],
    },
    ContextGroup {
        title: "Mixer",
        rows: &[
            ("Klick auf einen Kanalzug", "Spur auf der Song Seite wählen"),
            ("Doppelklick auf den Namen", "Spur am Ort umbenennen"),
            (
                "Rechtsklick auf einen Kanalzug",
                "Menü mit Umbenennen, Farbe, Stumm, Solo und Zurücksetzen von Fader und Pan",
            ),
            (
                "Eingabe / Esc beim Umbenennen",
                "Name übernehmen / abbrechen",
            ),
            (
                "Rechtsklick auf einen Insert Platz",
                "Effekt wählen oder entfernen",
            ),
            ("Doppelklick auf Fader", "Fader auf 0 dB zurücksetzen"),
            (
                "Klick auf die Peak Zahl",
                "Peak Anzeige und Haltelinien des Kanalzugs zurücksetzen",
            ),
            (
                "Klick auf die Clip Lampe",
                "Clip-Anzeige des Kanalzugs löschen",
            ),
            (
                "Befehlspalette: Clip-Anzeigen zurücksetzen",
                "Alle Clip-Anzeigen im Mixer löschen",
            ),
        ],
    },
    ContextGroup {
        title: "Mixer im Vollbild",
        rows: &[
            (
                "Esc / Tab",
                "Vollbild Mixer schließen, zurück zur Seite davor",
            ),
            (
                "Klick auf Channels / Inserts / Sends / Routing",
                "Abschnitte der Kanalzüge wählen: alles kompakt, alle Inserts, alle Sends, Send Ziele",
            ),
            (
                "Klick auf einen Kanalzug",
                "Spur wählen (wie in der Spurliste)",
            ),
            (
                "Klick auf den Ring eines Inserts",
                "Bypass des Effekts ein oder aus",
            ),
            (
                "Klick auf + bei Inserts / Rechtsklick auf einen Insert",
                "Effekt einsetzen / entfernen",
            ),
            (
                "Klick auf + bei Sends / Rechtsklick auf einen Send",
                "Send auf eine Send Spur anlegen / entfernen",
            ),
            ("Mausrad über einem Send", "Send Pegel in 0,5 dB Schritten"),
            (
                "Ziehen / Mausrad / Doppelklick am Pan Regler",
                "Pan ändern (Umschalt fein) / auf Mitte setzen",
            ),
            (
                "Ziehen / Doppelklick am Fader",
                "Lautstärke ändern (Umschalt fein) / auf 0 dB setzen",
            ),
        ],
    },
    ContextGroup {
        title: "Maus",
        rows: &[
            ("Klick auf die Zeitanzeige", "Zeitformat umschalten"),
            ("Rechtsklick auf das Tempo", "Popup mit Auto BPM"),
            (
                "Rechtsklick auf die Taktart",
                "Popup mit Raster und Einrasten",
            ),
            (
                "Mausrad auf dem Tempo",
                "Tempo ändern (mit Umschalt schneller)",
            ),
            ("Doppelklick auf einen MIDI Clip", "Piano Roll öffnen"),
            (
                "Umschalt oder Strg und Klick auf einen Clip",
                "Clip zur Auswahl hinzufügen oder aus ihr entfernen",
            ),
            (
                "Ziehen auf leerer Fläche",
                "Rahmen aufziehen und alle Clips darin wählen (mit Umschalt ergänzen)",
            ),
            (
                "Ziehen mit dem Rahmenwerkzeug",
                "Rahmen aufziehen, auch von einem Clip aus",
            ),
            (
                "Klick oder Ziehen mit dem Radierer",
                "Berührte Clips löschen, ein Undo Schritt (Escape beim Ziehen bricht ab)",
            ),
            (
                "Klick auf einen Clip im Modus Spot",
                "Startposition in Takt und Zählzeit oder als Zeit eintippen",
            ),
            (
                "Klick mit der Schere",
                "Clip an der Maus teilen, eingerastet (mit Alt frei)",
            ),
            (
                "Ziehen am Gain Griff eines Audio Clips",
                "Clip Gain ändern, bei einer Auswahl für alle gewählten Audio Clips",
            ),
            (
                "Doppelklick auf den Gain Griff",
                "Clip Gain auf 0 dB zurücksetzen",
            ),
            (
                "Rechtsklick auf einen Clip",
                "Menü: Umbenennen, Ausschneiden, Kopieren, Einfügen, Duplizieren, Teilen, Löschen, Farbe, Clip Gain zurücksetzen",
            ),
            (
                "Audiodatei ablegen",
                "Neue Spur mit dem Dateinamen (leere Audiospur wird übernommen)",
            ),
            (
                "Alt beim Ablegen",
                "Clip auf die Spur unter der Maus legen, ohne neue Spur",
            ),
            (
                "Ziehen im oberen Streifen des Lineals",
                "Schleifenbereich aufziehen (mit Alt frei), seine Ränder ändern die Länge, die Mitte verschiebt ihn",
            ),
            (
                "Doppelklick auf den Schleifenbereich",
                "Schleifenbereich löschen",
            ),
            (
                "Klick auf einen Marker",
                "Abspielkopf auf den Marker setzen",
            ),
            (
                "Ziehen eines Markers",
                "Marker verschieben (mit Alt frei, Esc bricht ab)",
            ),
            ("Doppelklick auf einen Marker", "Marker am Ort umbenennen"),
            (
                "Rechtsklick auf einen Marker",
                "Menü mit Umbenennen, Löschen und Schleife bis zum nächsten Marker",
            ),
            (
                "Doppelklick auf einen Spurkopf",
                "Spur Einstellungen öffnen",
            ),
            ("Doppelklick auf eine leere Spur", "Clip anlegen"),
            (
                "Doppelklick auf die leere Sektionsleiste",
                "Sektion anlegen",
            ),
            ("Doppelklick auf eine Sektion", "Sektion umbenennen"),
            ("Klick auf den Pfeil einer Spur", "Spur ein oder ausklappen"),
            (
                "Ziehen an einer Spaltengrenze der Spurliste",
                "Breite von Spur, Inserts, Sends oder der ganzen Liste ändern",
            ),
            (
                "Doppelklick auf eine Spaltengrenze",
                "Breite der Spalte zurücksetzen",
            ),
        ],
    },
    ContextGroup {
        title: "Effektfenster",
        rows: &[
            (
                "Ziehen an einem Regler",
                "Wert ändern, nach oben größer, nach unten kleiner",
            ),
            (
                "Umschalt beim Ziehen",
                "Feinmodus, ein Zehntel der Änderung",
            ),
            (
                "Doppelklick auf einen Regler",
                "Regler auf den Standardwert zurücksetzen",
            ),
            (
                "Mausrad auf einem Regler",
                "Wert in Stufen ändern, mit Umschalt fein",
            ),
            (
                "Zurücksetzen",
                "Knopf in der Titelleiste, setzt alle Regler des Effekts auf den Standard",
            ),
            ("Esc", "Effektfenster schließen"),
        ],
    },
];

/// Macht aus einem Kürzel im gpui Format die deutsche Anzeige, etwa `ctrl-shift-p` zu
/// "Strg+Umschalt+P".
pub fn german_keys(keys: &str) -> String {
    keys.split('-')
        .filter(|k| !k.is_empty())
        .map(|key| match key {
            "ctrl" => "Strg".to_owned(),
            "shift" => "Umschalt".to_owned(),
            "alt" => "Alt".to_owned(),
            "space" => "Leertaste".to_owned(),
            "enter" => "Eingabe".to_owned(),
            "escape" => "Esc".to_owned(),
            "delete" => "Entf".to_owned(),
            "backspace" => "Rücktaste".to_owned(),
            "up" => "Pfeil hoch".to_owned(),
            "down" => "Pfeil runter".to_owned(),
            "left" => "Pfeil links".to_owned(),
            "right" => "Pfeil rechts".to_owned(),
            other => {
                let mut chars = other.chars();
                chars
                    .next()
                    .map(|c| c.to_uppercase().chain(chars).collect())
                    .unwrap_or_default()
            }
        })
        .collect::<Vec<String>>()
        .join("+")
}

/// Alle Gruppen: erst die globalen Befehle aus dem Register nach Kategorie, dann
/// [`CONTEXT_GROUPS`].
pub fn all_groups(registry: &CommandRegistry) -> Vec<ShortcutGroup> {
    let mut groups: Vec<ShortcutGroup> = Vec::new();
    for info in registry.all().iter().filter(|c| !c.default_keys.is_empty()) {
        let row = ShortcutRow {
            keys: info
                .default_keys
                .iter()
                .map(|k| german_keys(k))
                .collect::<Vec<_>>()
                .join(" / "),
            text: info.title.to_owned(),
        };
        match groups.iter_mut().find(|g| g.title == info.category) {
            Some(group) => group.rows.push(row),
            None => groups.push(ShortcutGroup {
                title: info.category.to_owned(),
                rows: vec![row],
            }),
        }
    }
    groups.extend(CONTEXT_GROUPS.iter().map(|g| {
        ShortcutGroup {
            title: g.title.to_owned(),
            rows: g
                .rows
                .iter()
                .map(|(keys, text)| ShortcutRow {
                    keys: (*keys).to_owned(),
                    text: (*text).to_owned(),
                })
                .collect(),
        }
    }));
    groups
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
    pub fn push_text(&mut self, text: &str) {
        self.query.extend(text.chars().filter(|c| !c.is_control()));
    }

    /// Löscht das letzte Zeichen des Filters.
    pub fn backspace(&mut self) {
        self.query.pop();
    }

    /// Die Gruppen, die zum Filter passen. Leere Gruppen entfallen.
    pub fn visible(&self) -> Vec<ShortcutGroup> {
        self.groups
            .iter()
            .filter_map(|g| {
                let rows: Vec<ShortcutRow> = g
                    .rows
                    .iter()
                    .filter(|r| {
                        fuzzy_score(&self.query, &r.text).is_some()
                            || fuzzy_score(&self.query, &r.keys).is_some()
                    })
                    .cloned()
                    .collect();
                (!rows.is_empty()).then(|| ShortcutGroup {
                    title: g.title.clone(),
                    rows,
                })
            })
            .collect()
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
    fn the_timeline_group_lists_follow_and_fit() {
        let group = CONTEXT_GROUPS
            .iter()
            .find(|g| g.title == "Zeitleiste")
            .expect("Zeitleiste");
        let text = |keys: &str| group.rows.iter().find(|(k, _)| *k == keys).map(|(_, t)| *t);
        assert_eq!(
            text("F"),
            Some("Mitlaufen mit dem Abspielkopf ein oder aus")
        );
        assert_eq!(text("Umschalt+Z"), Some("Ganzen Song zeigen"));
        assert_eq!(text("Z"), Some("Gewählte Clips zeigen"));
    }

    #[test]
    fn the_track_list_group_lists_navigation_and_track_keys() {
        let group = CONTEXT_GROUPS
            .iter()
            .find(|g| g.title == "Spurliste")
            .expect("Spurliste");
        let text = |keys: &str| group.rows.iter().find(|(k, _)| *k == keys).map(|(_, t)| *t);
        assert_eq!(
            text("Pfeil hoch / Pfeil runter"),
            Some("Vorige oder nächste Spur wählen")
        );
        assert_eq!(text("Pos1 / Ende"), Some("Erste oder letzte Spur wählen"));
        assert_eq!(
            text("Strg+Umschalt+Pfeil hoch / Strg+Umschalt+Pfeil runter"),
            Some("Gewählte Spur nach oben oder unten verschieben")
        );
        assert_eq!(
            text("Pfeil links / Pfeil rechts"),
            Some("Gewählte Spur einklappen oder ausklappen")
        );
        assert_eq!(text("Umschalt+M"), Some("Gewählte Spur stumm schalten"));
        assert_eq!(
            text("Umschalt+S"),
            Some("Solo der gewählten Spur umschalten")
        );
        assert_eq!(
            text("Umschalt+R"),
            Some("Aufnahme der gewählten Spur scharf schalten")
        );
        assert_eq!(text("Strg+Umschalt+D"), Some("Gewählte Spur duplizieren"));
    }

    #[test]
    fn the_beat_group_lists_grid_keys_and_gestures() {
        let group = CONTEXT_GROUPS
            .iter()
            .find(|g| g.title == "Beat")
            .expect("Beat");
        let text = |keys: &str| group.rows.iter().find(|(k, _)| *k == keys).map(|(_, t)| *t);
        assert!(text("Pfeiltasten").is_some());
        assert!(text("Eingabe / X").is_some());
        assert!(text("1 bis 9").is_some());
        assert!(text("Ziehen über Steps").is_some());
        assert!(text("Rechtsklick auf einen Spurnamen").is_some());
    }

    #[test]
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
    fn the_settings_shortcut_is_in_the_overview() {
        let groups = all_groups(&default_registry());
        let row = groups
            .iter()
            .flat_map(|g| &g.rows)
            .find(|r| r.keys == "Strg+,")
            .expect("Kürzel fehlt");
        assert_eq!(row.text, "Einstellungen");
    }

    #[test]
    fn context_shortcuts_follow_the_global_ones() {
        let groups = all_groups(&default_registry());
        let titles: Vec<&str> = groups.iter().map(|g| g.title.as_str()).collect();
        let first_context = titles.iter().position(|t| *t == "Piano Roll");
        let last_global = titles.iter().rposition(|t| *t == "Transport");
        assert!(first_context > last_global, "{titles:?}");
        for title in ["Piano Roll", "Zeitleiste", "Browser", "Mixer", "Maus"] {
            assert!(titles.contains(&title), "{title} fehlt: {titles:?}");
        }
    }

    #[test]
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
            "Strg+K",
            "Bild hoch",
            "Umschalt+Pfeil hoch",
            "Pfeil hoch",
            "Esc",
        ] {
            assert!(has_row(rows, keys), "{keys} fehlt: {rows:?}");
        }
    }

    #[test]
    fn piano_roll_lists_the_note_tools() {
        let groups = all_groups(&default_registry());
        let rows = rows_of(&groups, "Piano Roll");
        for keys in [
            "Strg+Q",
            "Umschalt+Q",
            "Strg+L",
            "Alt+Ziehen in der Velocity Spur",
            "Rechtsklick in der Velocity Spur",
        ] {
            assert!(has_row(rows, keys), "{keys} fehlt: {rows:?}");
        }
    }

    #[test]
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
    fn timeline_lists_selection_marquee_and_scissors() {
        let groups = all_groups(&default_registry());
        let timeline = rows_of(&groups, "Zeitleiste");
        assert!(has_row(timeline, "Strg+A"));
        let mouse = rows_of(&groups, "Maus");
        assert!(has_row(
            mouse,
            "Umschalt oder Strg und Klick auf einen Clip"
        ));
        assert!(has_row(mouse, "Ziehen mit dem Rahmenwerkzeug"));
        assert!(has_row(mouse, "Klick mit der Schere"));
    }

    #[test]
    fn timeline_lists_the_split_key_and_the_clip_menu() {
        let groups = all_groups(&default_registry());
        assert!(has_row(rows_of(&groups, "Zeitleiste"), "S"));
        assert!(has_row(
            rows_of(&groups, "Maus"),
            "Rechtsklick auf einen Clip"
        ));
    }

    #[test]
    fn timeline_lists_the_clip_gain_handle() {
        let groups = all_groups(&default_registry());
        let mouse = rows_of(&groups, "Maus");
        assert!(has_row(mouse, "Ziehen am Gain Griff eines Audio Clips"));
        assert!(has_row(mouse, "Doppelklick auf den Gain Griff"));
        assert!(has_row(
            rows_of(&groups, "Zeitleiste"),
            "Umschalt beim Ziehen am Gain Griff"
        ));
    }

    #[test]
    fn timeline_lists_the_edit_modes_spot_and_content_slip() {
        let groups = all_groups(&default_registry());
        let timeline = rows_of(&groups, "Zeitleiste");
        for key in ["1", "2", "3", "4", "P"] {
            assert!(has_row(timeline, key), "{key}");
        }
        assert!(has_row(timeline, "Strg+Alt beim Ziehen im Clip"));
        assert!(has_row(
            rows_of(&groups, "Maus"),
            "Klick auf einen Clip im Modus Spot"
        ));
    }

    #[test]
    fn timeline_lists_the_loop_key_and_the_ruler_gestures() {
        let groups = all_groups(&default_registry());
        assert!(has_row(rows_of(&groups, "Zeitleiste"), "L"));
        let mouse = rows_of(&groups, "Maus");
        assert!(has_row(mouse, "Ziehen im oberen Streifen des Lineals"));
        assert!(has_row(mouse, "Doppelklick auf den Schleifenbereich"));
    }

    #[test]
    fn timeline_lists_the_marker_keys_and_gestures() {
        let groups = all_groups(&default_registry());
        let timeline = rows_of(&groups, "Zeitleiste");
        assert!(has_row(timeline, "M"));
        assert!(has_row(timeline, ","));
        assert!(has_row(timeline, "."));
        let mouse = rows_of(&groups, "Maus");
        assert!(has_row(mouse, "Klick auf einen Marker"));
        assert!(has_row(mouse, "Ziehen eines Markers"));
        assert!(has_row(mouse, "Doppelklick auf einen Marker"));
        assert!(has_row(mouse, "Rechtsklick auf einen Marker"));
    }

    #[test]
    fn empty_filter_shows_everything() {
        let registry = default_registry();
        let state = ShortcutsState::new(&registry);
        assert_eq!(state.visible(), all_groups(&registry));
    }

    #[test]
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

    #[test]
    fn full_mixer_group_explains_closing_and_the_strip_gestures() {
        let groups = all_groups(&default_registry());
        let rows = rows_of(&groups, "Mixer im Vollbild");
        assert!(has_row(rows, "Esc") && has_row(rows, "Tab"));
        let has = |text: &str| rows.iter().any(|r| r.text.contains(text));
        assert!(has("Bypass"));
        assert!(has("Send"));
        assert!(has("Pan"));
    }

    #[test]
    fn mixer_group_explains_the_meter_clicks_and_the_reset_command() {
        let groups = all_groups(&default_registry());
        let mixer = rows_of(&groups, "Mixer");
        let has = |text: &str| mixer.iter().any(|r| r.text.contains(text));
        assert!(has("Clip-Anzeige"));
        assert!(has("Peak"));
        assert!(
            mixer
                .iter()
                .any(|r| r.keys.contains("Clip-Anzeigen zurücksetzen"))
        );
    }

    #[test]
    fn history_panel_lists_its_keys() {
        let groups = all_groups(&default_registry());
        let rows = rows_of(&groups, "Verlauf");
        for keys in ["Klick auf einen Schritt", "Pfeil hoch", "Pos1", "Ende"] {
            assert!(
                rows.iter().any(|r| r.keys.contains(keys)),
                "{keys} fehlt: {rows:?}"
            );
        }
    }

    #[test]
    fn effect_window_lists_the_knob_gestures() {
        let groups = all_groups(&default_registry());
        let rows = rows_of(&groups, "Effektfenster");
        assert!(has_row(rows, "Ziehen an einem Regler"));
        assert!(has_row(rows, "Umschalt beim Ziehen"));
        assert!(has_row(rows, "Doppelklick auf einen Regler"));
        assert!(has_row(rows, "Mausrad auf einem Regler"));
        assert!(has_row(rows, "Zurücksetzen"));
    }
}
