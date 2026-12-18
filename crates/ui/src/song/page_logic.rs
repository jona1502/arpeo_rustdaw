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
