//! Kleine Entscheidungen der Song Seite ohne gpui: Tasten im Namensfeld, Hover am Lautstärke
//! Regler, Clipname für die Dehnen Anfrage und der Statustext einer Aufnahme.

use rustdaw_model::{ClipId, Project, TrackId};

/// Was eine Taste im Namensfeld einer Spur bewirkt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RenameKey {
    /// Enter: den Namen übernehmen.
    Commit,
    /// Escape: abbrechen, der Name bleibt.
    Cancel,
    /// Backspace: das letzte Zeichen löschen.
    Backspace,
    /// Ein Zeichen oder Text tippen.
    Type(String),
    /// Die Taste tut nichts (Befehlstaste, Taste ohne Zeichen).
    Ignore,
}

/// Ordnet eine Taste (`key`, `key_char` des Tastendrucks und die Zustandstasten Strg, Alt und
/// Plattform) einer Aktion im Namensfeld zu.
pub fn rename_key(
    key: &str,
    key_char: Option<&str>,
    control: bool,
    alt: bool,
    platform: bool,
) -> RenameKey {
    match key {
        "enter" => RenameKey::Commit,
        "escape" => RenameKey::Cancel,
        "backspace" => RenameKey::Backspace,
        _ => match key_char {
            Some(text) if !(control || alt || platform) => RenameKey::Type(text.to_owned()),
            _ => RenameKey::Ignore,
        },
    }
}

/// Die Spur, über deren Regler die Maus steht, nachdem sie `track` betreten (`hovered`) oder
/// verlassen hat. Das Verlassen einer anderen Spur lässt den Stand unberührt.
pub fn hover_next(current: Option<TrackId>, track: TrackId, hovered: bool) -> Option<TrackId> {
    if hovered {
        Some(track)
    } else if current == Some(track) {
        None
    } else {
        current
    }
}

/// Der Name des Clips `clip`, leer wenn es ihn nicht gibt.
pub fn clip_name(project: &Project, clip: ClipId) -> String {
    project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .find(|c| c.id == clip)
        .map(|c| c.name.clone())
        .unwrap_or_default()
}

/// Der Statustext nach einer Aufnahme: `tracks` ist die Zahl der angelegten Spuren, `None` wenn
/// nichts angelegt wurde, `punch` ob ein Punch Bereich galt.
pub fn recording_status(tracks: Option<usize>, punch: bool) -> String {
    match tracks {
        Some(tracks) => format!("Aufnahme auf {tracks} Spur(en) angelegt"),
        None if punch => {
            "Aufnahme nicht angelegt: sie erreicht den Punch Bereich nicht, die Datei bleibt"
                .to_owned()
        }
        None => "Aufnahme nicht angelegt: keine scharfe Audio Spur oder Datei unlesbar".to_owned(),
    }
}

/// Meldung nach einer Aufnahme, während der die Songposition nie lief (Stopp im Vorzähler oder
/// beim Laden): ihr Material gehört an keine Stelle im Song. `note` ist der Hinweis zur Datei
/// (verlorene Samples, Fehler des Eingangs), er steht dahinter.
pub fn recording_not_played_status(path: &std::path::Path, note: Option<&str>) -> String {
    let mut text = format!(
        "Aufnahme ohne Clip: die Wiedergabe lief noch nicht, die Datei bleibt: {}",
        path.display()
    );
    if let Some(note) = note {
        text.push_str(". ");
        text.push_str(note);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::demo::demo_project;

    #[test]
    fn enter_escape_and_backspace_control_the_field() {
        assert_eq!(
            rename_key("enter", Some("\n"), false, false, false),
            RenameKey::Commit
        );
        assert_eq!(
            rename_key("escape", None, false, false, false),
            RenameKey::Cancel
        );
        assert_eq!(
            rename_key("backspace", None, false, false, false),
            RenameKey::Backspace
        );
    }

    #[test]
    fn plain_characters_are_typed() {
        assert_eq!(
            rename_key("a", Some("a"), false, false, false),
            RenameKey::Type("a".into())
        );
        assert_eq!(
            rename_key("a", Some("A"), false, false, false),
            RenameKey::Type("A".into())
        );
    }

    #[test]
    fn shortcuts_and_keys_without_a_character_are_ignored() {
        for (c, a, p) in [
            (true, false, false),
            (false, true, false),
            (false, false, true),
        ] {
            assert_eq!(rename_key("a", Some("a"), c, a, p), RenameKey::Ignore);
        }
        assert_eq!(
            rename_key("left", None, false, false, false),
            RenameKey::Ignore
        );
    }

    #[test]
    fn leaving_another_track_keeps_the_hover() {
        let (a, b) = (TrackId(1), TrackId(2));
        assert_eq!(hover_next(None, a, true), Some(a));
        assert_eq!(hover_next(Some(a), b, true), Some(b));
        assert_eq!(hover_next(Some(a), a, false), None);
        // Das späte Verlassen von b darf das neue Hover von a nicht löschen.
        assert_eq!(hover_next(Some(a), b, false), Some(a));
        assert_eq!(hover_next(None, b, false), None);
    }

    #[test]
    fn clip_name_finds_the_clip_in_any_track_and_defaults_to_empty() {
        let project = demo_project();
        let clip = project.tracks.iter().flat_map(|t| &t.clips).last().unwrap();
        assert_eq!(clip_name(&project, clip.id), clip.name);
        assert_eq!(clip_name(&project, ClipId(u32::MAX)), "");
    }

    #[test]
    fn recording_status_names_the_reason_when_nothing_was_created() {
        assert_eq!(
            recording_status(Some(2), false),
            "Aufnahme auf 2 Spur(en) angelegt"
        );
        assert_eq!(
            recording_status(Some(1), true),
            "Aufnahme auf 1 Spur(en) angelegt"
        );
        assert!(recording_status(None, true).contains("Punch Bereich"));
        assert!(recording_status(None, false).contains("keine scharfe Audio Spur"));
        let path = std::path::Path::new("/r/rec-1.wav");
        let text = recording_not_played_status(path, None);
        assert!(text.ends_with("/r/rec-1.wav") && text.contains("lief noch nicht"));
        let text = recording_not_played_status(path, Some("Aufnahme: Lücken"));
        assert!(text.ends_with("/r/rec-1.wav. Aufnahme: Lücken"), "{text}");
    }
}
