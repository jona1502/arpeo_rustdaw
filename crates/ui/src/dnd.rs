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

/// Endungen, die als Audio Datei gelten, kleingeschrieben.
const AUDIO_EXTENSIONS: [&str; 6] = ["wav", "flac", "mp3", "ogg", "aiff", "aif"];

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
pub fn accepts(zone: DropZone, payload: &DragPayload) -> bool {
    matches!(
        (zone, payload),
        (DropZone::Browser, DragPayload::Files(_))
            | (
                DropZone::Arrangement,
                DragPayload::Files(_) | DragPayload::Clip(_)
            )
            | (
                DropZone::Track(_),
                DragPayload::Effect(_) | DragPayload::Files(_)
            )
    )
}

/// Ob der Pfad nach seiner Endung eine Audio Datei ist (wav, flac, mp3, ogg, aiff, aif).
///
/// Groß und Kleinschreibung zählt nicht. Der Inhalt wird nicht geprüft.
pub fn is_audio_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| AUDIO_EXTENSIONS.iter().any(|a| ext.eq_ignore_ascii_case(a)))
}

/// Ob der Pfad nach seiner Endung eine MIDI Datei ist (mid, midi), wie bei [`is_audio_path`].
pub fn is_midi_path(path: &Path) -> bool {
    path.extension()
        .and_then(|ext| ext.to_str())
        .is_some_and(|ext| ext.eq_ignore_ascii_case("mid") || ext.eq_ignore_ascii_case("midi"))
}

/// Ob die Song Seite mit der Datei etwas anfangen kann: Audio oder MIDI.
pub fn is_song_file(path: &Path) -> bool {
    is_audio_path(path) || is_midi_path(path)
}

/// Meldung für die Statusleiste nach einem Drop, etwa „2 Dateien abgelegt, 1 ignoriert“.
///
/// `dropped` sind die angenommenen Dateien, `ignored` die verworfenen. Ohne verworfene Dateien
/// entfällt der zweite Teil.
pub fn drop_message(dropped: usize, ignored: usize) -> String {
    let noun = if dropped == 1 { "Datei" } else { "Dateien" };
    if ignored == 0 {
        format!("{dropped} {noun} abgelegt")
    } else {
        format!("{dropped} {noun} abgelegt, {ignored} ignoriert")
    }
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
    fn track_rule_does_not_depend_on_the_track() {
        assert!(accepts(DropZone::Track(TrackId(0)), &effect()));
        assert!(accepts(DropZone::Track(TrackId(99)), &effect()));
    }

    #[test]
    fn audio_extensions_are_recognised() {
        for ext in ["wav", "flac", "mp3", "ogg", "aiff", "aif"] {
            assert!(is_audio_path(Path::new(&format!("/x/kick.{ext}"))), "{ext}");
        }
    }

    #[test]
    fn extension_case_does_not_matter() {
        assert!(is_audio_path(Path::new("KICK.WAV")));
        assert!(is_audio_path(Path::new("kick.Flac")));
        assert!(is_audio_path(Path::new("kick.AiF")));
    }

    #[test]
    fn other_extensions_are_rejected() {
        for name in ["notes.txt", "pic.png", "song.wav.bak", "kick.wave", "a.mid"] {
            assert!(!is_audio_path(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn midi_files_are_recognised_and_belong_to_the_song() {
        for name in ["a.mid", "a.MIDI", "b.wav"] {
            assert!(is_song_file(Path::new(name)), "{name}");
        }
        assert!(is_midi_path(Path::new("a.Mid")) && !is_midi_path(Path::new("b.wav")));
        for name in ["mid", ".mid", "a.mid.txt", "a.middle"] {
            assert!(!is_song_file(Path::new(name)), "{name}");
        }
    }

    #[test]
    fn path_without_extension_is_rejected() {
        assert!(!is_audio_path(Path::new("kick")));
        assert!(!is_audio_path(Path::new("/music/")));
        assert!(!is_audio_path(Path::new("")));
    }

    #[test]
    fn hidden_file_without_extension_is_rejected_but_hidden_audio_is_not() {
        // „.wav“ ist ein Dateiname ohne Endung, nicht eine Endung ohne Namen.
        assert!(!is_audio_path(Path::new(".wav")));
        assert!(is_audio_path(Path::new(".hidden.wav")));
    }

    #[test]
    fn message_uses_singular_and_plural() {
        assert_eq!(drop_message(1, 0), "1 Datei abgelegt");
        assert_eq!(drop_message(2, 0), "2 Dateien abgelegt");
        assert_eq!(drop_message(0, 0), "0 Dateien abgelegt");
    }

    #[test]
    fn message_reports_ignored_files() {
        assert_eq!(drop_message(2, 1), "2 Dateien abgelegt, 1 ignoriert");
        assert_eq!(drop_message(1, 3), "1 Datei abgelegt, 3 ignoriert");
        assert_eq!(drop_message(0, 2), "0 Dateien abgelegt, 2 ignoriert");
    }
}
