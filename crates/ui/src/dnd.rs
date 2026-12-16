//! Drag and Drop ohne gpui: was gezogen werden kann, wohin es passt und wie die Meldung lautet.
//!
//! Hier steht nur das Regelwerk. Das Ziehen und Ablegen selbst übernimmt gpui in den Ansichten.

use std::path::{Path, PathBuf};

use rustdaw_model::TrackId;

/// Platzhalter für einen Effekt, bis `model` passende Kennungen hat.
///
/// Bewusst nicht in `model` angelegt: das ist ein Vertrag, den beide Personen freigeben müssen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EffectRef(pub u32);

/// Platzhalter für einen Clip, bis `model` passende Kennungen hat.
///
/// Bewusst nicht in `model` angelegt: das ist ein Vertrag, den beide Personen freigeben müssen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ClipRef(pub u32);

/// Das, was gerade gezogen wird.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DragPayload {
    /// Eine oder mehrere Dateien.
    Files(Vec<PathBuf>),
    /// Ein Effekt.
    Effect(EffectRef),
    /// Ein Clip.
    Clip(ClipRef),
}

/// Ein Bereich der Oberfläche, auf dem abgelegt werden kann.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DropZone {
    /// Die Dateiliste in der Seitenleiste.
    Browser,
    /// Der Hauptbereich.
    Arrangement,
    /// Eine einzelne Spur.
    Track(TrackId),
}

/// Ob `zone` die Art von `payload` annimmt.
///
/// Browser nimmt Dateien, Arrangement nimmt Dateien und Clips, eine Spur nimmt Effekte und Dateien.
pub fn accepts(_zone: DropZone, _payload: &DragPayload) -> bool {
    false
}

/// Ob der Pfad nach seiner Endung eine Audio Datei ist (wav, flac, mp3, ogg, aiff, aif).
///
/// Groß und Kleinschreibung zählt nicht. Der Inhalt wird nicht geprüft.
pub fn is_audio_path(_path: &Path) -> bool {
    false
}

/// Meldung für die Statusleiste nach einem Drop, etwa „2 Dateien abgelegt, 1 ignoriert“.
///
/// `dropped` sind die angenommenen Dateien, `ignored` die verworfenen. Ohne verworfene Dateien
/// entfällt der zweite Teil.
pub fn drop_message(_dropped: usize, _ignored: usize) -> String {
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn files() -> DragPayload {
        DragPayload::Files(vec![PathBuf::from("a.wav")])
    }

    fn effect() -> DragPayload {
        DragPayload::Effect(EffectRef(1))
    }

    fn clip() -> DragPayload {
        DragPayload::Clip(ClipRef(1))
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn accepts_follows_the_rule_table() {
        let track = DropZone::Track(TrackId(3));
        let table = [
            (DropZone::Browser, files(), true),
            (DropZone::Browser, effect(), false),
            (DropZone::Browser, clip(), false),
            (DropZone::Arrangement, files(), true),
            (DropZone::Arrangement, effect(), false),
            (DropZone::Arrangement, clip(), true),
            (track, files(), true),
            (track, effect(), true),
            (track, clip(), false),
        ];
        for (zone, payload, expected) in table {
            assert_eq!(accepts(zone, &payload), expected, "{zone:?} {payload:?}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn track_rule_does_not_depend_on_the_track() {
        assert!(accepts(DropZone::Track(TrackId(0)), &effect()));
        assert!(accepts(DropZone::Track(TrackId(99)), &effect()));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn audio_extensions_are_recognised() {
        for ext in ["wav", "flac", "mp3", "ogg", "aiff", "aif"] {
            assert!(is_audio_path(Path::new(&format!("/x/kick.{ext}"))), "{ext}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn extension_case_does_not_matter() {
        assert!(is_audio_path(Path::new("KICK.WAV")));
        assert!(is_audio_path(Path::new("kick.Flac")));
        assert!(is_audio_path(Path::new("kick.AiF")));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn other_extensions_are_rejected() {
        for name in ["notes.txt", "pic.png", "song.wav.bak", "kick.wave", "a.mid"] {
            assert!(!is_audio_path(Path::new(name)), "{name}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn path_without_extension_is_rejected() {
        assert!(!is_audio_path(Path::new("kick")));
        assert!(!is_audio_path(Path::new("/music/")));
        assert!(!is_audio_path(Path::new("")));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn hidden_file_without_extension_is_rejected_but_hidden_audio_is_not() {
        // „.wav“ ist ein Dateiname ohne Endung, nicht eine Endung ohne Namen.
        assert!(!is_audio_path(Path::new(".wav")));
        assert!(is_audio_path(Path::new(".hidden.wav")));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn message_uses_singular_and_plural() {
        assert_eq!(drop_message(1, 0), "1 Datei abgelegt");
        assert_eq!(drop_message(2, 0), "2 Dateien abgelegt");
        assert_eq!(drop_message(0, 0), "0 Dateien abgelegt");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn message_reports_ignored_files() {
        assert_eq!(drop_message(2, 1), "2 Dateien abgelegt, 1 ignoriert");
        assert_eq!(drop_message(1, 3), "1 Datei abgelegt, 3 ignoriert");
        assert_eq!(drop_message(0, 2), "0 Dateien abgelegt, 2 ignoriert");
    }
}
