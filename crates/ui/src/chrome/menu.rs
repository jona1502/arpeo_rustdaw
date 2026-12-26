//! Menüs der Titelleiste (File, Edit, View, Track, Tools) ohne gpui.
//!
//! Ein Eintrag verweist auf einen Befehl aus [`crate::commands::default_registry`] oder ist ein
//! deaktivierter Platzhalter für Funktionen, die es noch nicht gibt. Die Shell führt Befehle
//! über dieselbe Kennung aus wie die Befehlspalette.

use crate::commands::{
    AUDIO_SETTINGS, CommandId, EDIT_ALIGN_TO_BEAT, EDIT_CAPTURE_MIDI, EDIT_COPY, EDIT_CUT,
    EDIT_MODE_GRID, EDIT_MODE_SHUFFLE, EDIT_MODE_SLIP, EDIT_MODE_SPOT, EDIT_PASTE,
    EDIT_QUANTIZE_AUDIO, EDIT_REDO, EDIT_SNAP_TO_SCALE, EDIT_SPLIT_TRANSIENTS, EDIT_SPOT_CLIP,
    EDIT_TOGGLE_SCALE_LOCK, EDIT_UNDO, FILE_EXPORT, FILE_EXPORT_MIDI, FILE_EXPORT_STEMS,
    FILE_IMPORT_MIDI, FILE_LOAD_DEMO, FILE_NEW_PROJECT, FILE_OPEN, FILE_SAVE, FILE_SAVE_AS,
    HELP_SHORTCUTS, RECORD_MASTER_TOGGLE, SETTINGS_OPEN, TOOLS_DETECT_TEMPO, TOOLS_SAVE_AUDIO_LOG,
    TRACK_ADD_AUDIO, TRACK_ADD_MIDI, TRACK_ADD_SEND, TRACK_COLLAPSE_ALL, TRACK_DELETE,
    TRACK_DUPLICATE, TRACK_EXPAND_ALL, TRACK_RENAME, TRACK_SETTINGS, VIEW_CHORDS, VIEW_FIT_ALL,
    VIEW_FIT_SELECTION, VIEW_HISTORY, VIEW_METERING, VIEW_MIXER, VIEW_MIXER_FULL, VIEW_PAGE_BEAT,
    VIEW_PAGE_SONG, VIEW_TOGGLE_BOTTOM_DOCK, VIEW_TOGGLE_CHORD_TRACK, VIEW_TOGGLE_FOLLOW,
    VIEW_TOGGLE_GHOSTS, VIEW_TOGGLE_LEFT_DOCK, VIEW_TOGGLE_OVERVIEW, VIEW_TOGGLE_PAGE,
    VIEW_TOGGLE_RIGHT_DOCK, VIEW_TOGGLE_TEMPO_TRACK, VIEW_TOGGLE_THEME, VIEW_TOGGLE_TRANSIENTS,
};

/// Ein Menü der Titelleiste.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Menu {
    /// Projekt Datei Funktionen.
    File,
    /// Bearbeiten.
    Edit,
    /// Ansicht.
    View,
    /// Spuren.
    Track,
    /// Werkzeuge.
    Tools,
}

/// Ein Eintrag im Aufklappmenü.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MenuItem {
    /// Führt den Befehl aus, Titel und Kürzel stehen im Befehlsregister.
    Command(CommandId),
    /// Platzhalter, grau und ohne Wirkung, bis es die Funktion gibt.
    Disabled(&'static str),
    /// Trennlinie zwischen Gruppen.
    Separator,
}

impl Menu {
    /// Alle Menüs in der Reihenfolge der Titelleiste.
    pub const ALL: [Menu; 5] = [Menu::File, Menu::Edit, Menu::View, Menu::Track, Menu::Tools];

    /// Name in der Titelleiste, wie im Entwurf englisch.
    pub const fn label(self) -> &'static str {
        match self {
            Menu::File => "File",
            Menu::Edit => "Edit",
            Menu::View => "View",
            Menu::Track => "Track",
            Menu::Tools => "Tools",
        }
    }

    /// Die Einträge des Menüs von oben nach unten.
    pub fn items(self) -> &'static [MenuItem] {
        use MenuItem::{Command, Separator};
        match self {
            Menu::File => &[
                Command(FILE_NEW_PROJECT),
                Command(FILE_LOAD_DEMO),
                Separator,
                Command(FILE_OPEN),
                Separator,
                Command(FILE_SAVE),
                Command(FILE_SAVE_AS),
                Separator,
                Command(FILE_IMPORT_MIDI),
                Separator,
                Command(FILE_EXPORT),
                Command(FILE_EXPORT_STEMS),
                Command(FILE_EXPORT_MIDI),
            ],
            Menu::Edit => &[
                Command(EDIT_UNDO),
                Command(EDIT_REDO),
                Separator,
                Command(EDIT_CUT),
                Command(EDIT_COPY),
                Command(EDIT_PASTE),
                Separator,
                Command(EDIT_MODE_GRID),
                Command(EDIT_MODE_SLIP),
                Command(EDIT_MODE_SHUFFLE),
                Command(EDIT_MODE_SPOT),
                Separator,
                Command(EDIT_SPOT_CLIP),
                Separator,
                Command(EDIT_SPLIT_TRANSIENTS),
                Command(EDIT_QUANTIZE_AUDIO),
                Command(EDIT_ALIGN_TO_BEAT),
                Separator,
                Command(EDIT_CAPTURE_MIDI),
                Command(EDIT_TOGGLE_SCALE_LOCK),
                Command(EDIT_SNAP_TO_SCALE),
            ],
            Menu::View => &[
                Command(VIEW_TOGGLE_THEME),
                Separator,
                Command(VIEW_TOGGLE_LEFT_DOCK),
                Command(VIEW_TOGGLE_RIGHT_DOCK),
                Command(VIEW_TOGGLE_BOTTOM_DOCK),
                Command(VIEW_MIXER_FULL),
                Command(VIEW_MIXER),
                Command(VIEW_HISTORY),
                Separator,
                Command(VIEW_PAGE_SONG),
                Command(VIEW_PAGE_BEAT),
                Command(VIEW_TOGGLE_PAGE),
                Separator,
                Command(VIEW_TOGGLE_FOLLOW),
                Command(VIEW_TOGGLE_OVERVIEW),
                Command(VIEW_TOGGLE_TRANSIENTS),
                Command(VIEW_TOGGLE_CHORD_TRACK),
                Command(VIEW_TOGGLE_TEMPO_TRACK),
                Command(VIEW_FIT_ALL),
                Command(VIEW_FIT_SELECTION),
                Separator,
                Command(VIEW_TOGGLE_GHOSTS),
            ],
            Menu::Track => &[
                Command(TRACK_ADD_AUDIO),
                Command(TRACK_ADD_MIDI),
                Command(TRACK_DUPLICATE),
                Command(TRACK_DELETE),
                Command(TRACK_RENAME),
                Command(TRACK_SETTINGS),
                Separator,
                Command(TRACK_ADD_SEND),
                Separator,
                Command(TRACK_COLLAPSE_ALL),
                Command(TRACK_EXPAND_ALL),
            ],
            Menu::Tools => &[
                Command(TOOLS_DETECT_TEMPO),
                Command(VIEW_METERING),
                Command(VIEW_CHORDS),
                Command(TOOLS_SAVE_AUDIO_LOG),
                Command(RECORD_MASTER_TOGGLE),
                Command(AUDIO_SETTINGS),
                Command(SETTINGS_OPEN),
                Separator,
                Command(HELP_SHORTCUTS),
            ],
        }
    }
}

/// Kürzel im gpui Format als Text für das Menü, etwa `ctrl-shift-z` als "Strg+Umschalt+Z".
pub fn shortcut_text(keys: &str) -> String {
    keys.split('-')
        .filter(|k| !k.is_empty())
        .map(|key| match key {
            "ctrl" => "Strg".to_owned(),
            "shift" => "Umschalt".to_owned(),
            "alt" => "Alt".to_owned(),
            "space" => "Leertaste".to_owned(),
            "tab" => "Tab".to_owned(),
            "enter" => "Eingabe".to_owned(),
            "escape" => "Esc".to_owned(),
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::default_registry;

    #[test]
    fn menus_are_named_like_the_design() {
        let labels: Vec<&str> = Menu::ALL.iter().map(|m| m.label()).collect();
        assert_eq!(labels, ["File", "Edit", "View", "Track", "Tools"]);
    }

    #[test]
    fn every_command_entry_exists_in_the_registry() {
        let registry = default_registry();
        for menu in Menu::ALL {
            for item in menu.items() {
                if let MenuItem::Command(id) = item {
                    assert!(
                        registry.get(*id).is_some(),
                        "{menu:?} verweist auf unbekannten Befehl {}",
                        id.as_str()
                    );
                }
            }
        }
    }

    #[test]
    fn edit_menu_offers_the_edit_modes_spot_and_the_scale_commands() {
        use MenuItem::{Command, Separator};
        assert_eq!(
            Menu::Edit.items(),
            [
                Command(EDIT_UNDO),
                Command(EDIT_REDO),
                Separator,
                Command(crate::commands::EDIT_CUT),
                Command(crate::commands::EDIT_COPY),
                Command(crate::commands::EDIT_PASTE),
                Separator,
                Command(EDIT_MODE_GRID),
                Command(EDIT_MODE_SLIP),
                Command(EDIT_MODE_SHUFFLE),
                Command(EDIT_MODE_SPOT),
                Separator,
                Command(EDIT_SPOT_CLIP),
                Separator,
                Command(EDIT_SPLIT_TRANSIENTS),
                Command(EDIT_QUANTIZE_AUDIO),
                Command(EDIT_ALIGN_TO_BEAT),
                Separator,
                Command(EDIT_CAPTURE_MIDI),
                Command(EDIT_TOGGLE_SCALE_LOCK),
                Command(EDIT_SNAP_TO_SCALE),
            ]
        );
    }

    #[test]
    fn view_menu_offers_the_transient_toggle_after_the_overview() {
        let items = Menu::View.items();
        let pos = |id: CommandId| items.iter().position(|i| *i == MenuItem::Command(id));
        assert_eq!(
            pos(VIEW_TOGGLE_TRANSIENTS),
            pos(VIEW_TOGGLE_OVERVIEW).map(|p| p + 1)
        );
    }

    #[test]
    fn view_menu_offers_the_chord_track_toggle_after_the_transients() {
        let items = Menu::View.items();
        let pos = |id: CommandId| items.iter().position(|i| *i == MenuItem::Command(id));
        assert_eq!(
            pos(VIEW_TOGGLE_CHORD_TRACK),
            pos(VIEW_TOGGLE_TRANSIENTS).map(|p| p + 1)
        );
    }

    #[test]
    fn view_menu_offers_the_tempo_track_toggle_after_the_chord_track() {
        let items = Menu::View.items();
        let pos = |id: CommandId| items.iter().position(|i| *i == MenuItem::Command(id));
        assert_eq!(
            pos(VIEW_TOGGLE_TEMPO_TRACK),
            pos(VIEW_TOGGLE_CHORD_TRACK).map(|p| p + 1)
        );
    }

    #[test]
    fn edit_has_undo_and_redo_and_view_has_theme_docks_and_pages() {
        let has = |menu: Menu, id: CommandId| menu.items().contains(&MenuItem::Command(id));
        assert!(has(Menu::Edit, EDIT_UNDO));
        assert!(has(Menu::Edit, EDIT_REDO));
        for id in [
            VIEW_TOGGLE_THEME,
            VIEW_TOGGLE_LEFT_DOCK,
            VIEW_TOGGLE_RIGHT_DOCK,
            VIEW_TOGGLE_BOTTOM_DOCK,
            VIEW_PAGE_SONG,
            VIEW_PAGE_BEAT,
            VIEW_TOGGLE_PAGE,
        ] {
            assert!(has(Menu::View, id), "View ohne {}", id.as_str());
        }
    }

    #[test]
    fn view_menu_offers_follow_and_fit_after_the_pages() {
        use crate::commands::{VIEW_FIT_ALL, VIEW_FIT_SELECTION, VIEW_TOGGLE_FOLLOW};
        let items = Menu::View.items();
        let pos = |id| items.iter().position(|i| *i == MenuItem::Command(id));
        let page = pos(VIEW_TOGGLE_PAGE).expect("Seite");
        for id in [VIEW_TOGGLE_FOLLOW, VIEW_FIT_ALL, VIEW_FIT_SELECTION] {
            assert!(pos(id).expect("im Menü") > page, "{}", id.as_str());
        }
    }

    #[test]
    fn track_menu_offers_the_track_commands_in_groups() {
        use MenuItem::{Command, Separator};
        assert_eq!(
            Menu::Track.items(),
            [
                Command(TRACK_ADD_AUDIO),
                Command(TRACK_ADD_MIDI),
                Command(TRACK_DUPLICATE),
                Command(TRACK_DELETE),
                Command(TRACK_RENAME),
                Command(TRACK_SETTINGS),
                Separator,
                Command(TRACK_ADD_SEND),
                Separator,
                Command(TRACK_COLLAPSE_ALL),
                Command(TRACK_EXPAND_ALL),
            ]
        );
    }

    #[test]
    fn file_starts_with_new_project_and_lists_the_demo() {
        use crate::commands::{FILE_LOAD_DEMO, FILE_NEW_PROJECT};
        let items = Menu::File.items();
        assert_eq!(items.first(), Some(&MenuItem::Command(FILE_NEW_PROJECT)));
        assert!(items.contains(&MenuItem::Command(FILE_LOAD_DEMO)));
        assert!(
            !items
                .iter()
                .any(|i| matches!(i, MenuItem::Disabled("Neues Projekt")))
        );
    }

    #[test]
    fn file_offers_opening_and_saving() {
        use crate::commands::{FILE_OPEN, FILE_SAVE, FILE_SAVE_AS};
        let items = Menu::File.items();
        for id in [FILE_OPEN, FILE_SAVE, FILE_SAVE_AS] {
            assert!(items.contains(&MenuItem::Command(id)), "{id:?} fehlt");
        }
    }

    #[test]
    fn file_offers_the_export() {
        let items = Menu::File.items();
        let at = |id| items.iter().position(|i| *i == MenuItem::Command(id));
        let export = at(FILE_EXPORT).expect("Exportieren");
        assert_eq!(at(FILE_EXPORT_STEMS), Some(export + 1), "direkt darunter");
    }

    #[test]
    fn file_offers_midi_import_and_export() {
        let items = Menu::File.items();
        let pos = |id| items.iter().position(|i| *i == MenuItem::Command(id));
        assert!(pos(FILE_IMPORT_MIDI) < pos(FILE_EXPORT) && pos(FILE_IMPORT_MIDI).is_some());
        assert_eq!(pos(FILE_EXPORT_MIDI), pos(FILE_EXPORT_STEMS).map(|p| p + 1));
    }

    #[test]
    fn no_menu_starts_or_ends_with_a_separator_or_repeats_one() {
        for menu in Menu::ALL {
            let items = menu.items();
            assert_ne!(items.first(), Some(&MenuItem::Separator), "{menu:?}");
            assert_ne!(items.last(), Some(&MenuItem::Separator), "{menu:?}");
            assert!(
                items
                    .windows(2)
                    .all(|w| w != [MenuItem::Separator, MenuItem::Separator]),
                "{menu:?}"
            );
        }
    }

    #[test]
    fn a_command_appears_at_most_once_per_menu() {
        for menu in Menu::ALL {
            let ids: Vec<CommandId> = menu
                .items()
                .iter()
                .filter_map(|i| match i {
                    MenuItem::Command(id) => Some(*id),
                    _ => None,
                })
                .collect();
            for (i, id) in ids.iter().enumerate() {
                assert!(
                    !ids[i + 1..].contains(id),
                    "{menu:?} doppelt {}",
                    id.as_str()
                );
            }
        }
    }

    #[test]
    fn shortcuts_are_shown_in_german_with_plus() {
        assert_eq!(shortcut_text("ctrl-z"), "Strg+Z");
        assert_eq!(shortcut_text("ctrl-shift-z"), "Strg+Umschalt+Z");
        assert_eq!(shortcut_text("space"), "Leertaste");
        assert_eq!(shortcut_text("tab"), "Tab");
        assert_eq!(shortcut_text("ctrl-tab"), "Strg+Tab");
        assert_eq!(shortcut_text("ctrl-b"), "Strg+B");
        assert_eq!(shortcut_text(""), "");
    }

    #[test]
    fn tools_opens_the_audio_settings() {
        use crate::commands::AUDIO_SETTINGS;
        assert!(
            Menu::Tools
                .items()
                .contains(&MenuItem::Command(AUDIO_SETTINGS))
        );
    }

    #[test]
    fn tools_opens_the_settings_before_the_help_group() {
        use crate::commands::{HELP_SHORTCUTS, SETTINGS_OPEN};
        let items = Menu::Tools.items();
        let at = items
            .iter()
            .position(|i| *i == MenuItem::Command(SETTINGS_OPEN))
            .expect("Eintrag fehlt");
        let help = items
            .iter()
            .position(|i| *i == MenuItem::Command(HELP_SHORTCUTS))
            .expect("Eintrag fehlt");
        assert!(at < help);
    }

    #[test]
    fn tools_lists_the_shortcut_overview_after_a_separator() {
        use crate::commands::HELP_SHORTCUTS;
        let items = Menu::Tools.items();
        let at = items
            .iter()
            .position(|i| *i == MenuItem::Command(HELP_SHORTCUTS))
            .expect("Eintrag fehlt");
        assert_eq!(items[at - 1], MenuItem::Separator);
    }

    #[test]
    fn edit_offers_the_beat_alignment_after_quantize() {
        let items = Menu::Edit.items();
        let at = items
            .iter()
            .position(|i| *i == MenuItem::Command(crate::commands::EDIT_QUANTIZE_AUDIO))
            .expect("Eintrag fehlt");
        assert_eq!(
            items[at + 1],
            MenuItem::Command(crate::commands::EDIT_ALIGN_TO_BEAT)
        );
    }

    #[test]
    fn tools_starts_with_the_enabled_tempo_detection() {
        use crate::commands::TOOLS_DETECT_TEMPO;
        let items = Menu::Tools.items();
        assert_eq!(items.first(), Some(&MenuItem::Command(TOOLS_DETECT_TEMPO)));
        assert!(!items.iter().any(|i| matches!(i, MenuItem::Disabled(_))));
    }

    #[test]
    fn tools_offers_the_master_recording_switch() {
        assert!(
            Menu::Tools
                .items()
                .contains(&MenuItem::Command(crate::commands::RECORD_MASTER_TOGGLE))
        );
    }

    #[test]
    fn tools_offers_saving_the_audio_log() {
        assert!(
            Menu::Tools
                .items()
                .contains(&MenuItem::Command(crate::commands::TOOLS_SAVE_AUDIO_LOG))
        );
    }

    #[test]
    fn view_menu_offers_both_mixers() {
        let items = Menu::View.items();
        let pos = |id| items.iter().position(|i| *i == MenuItem::Command(id));
        let full = pos(VIEW_MIXER_FULL).expect("Mixer im Vollbild");
        let bottom = pos(VIEW_MIXER).expect("Mixer unten");
        assert_eq!(bottom, full + 1);
    }

    #[test]
    fn view_menu_offers_the_history_panel() {
        let items = Menu::View.items();
        assert!(items.contains(&MenuItem::Command(CommandId("view.history"))));
    }
}
