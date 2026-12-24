//! Was ein Scan über ein Plugin weiß: [`PluginInfo`].

use std::path::{Path, PathBuf};

/// Format einer Plugin Datei.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum PluginFormat {
    /// CLAP, eine `*.clap` Datei.
    Clap,
    /// LV2, ein Ordner `*.lv2`.
    Lv2,
    /// VST3, ein Ordner `*.vst3`.
    Vst3,
}

impl PluginFormat {
    /// Das Format nach der Endung. Alles Unbekannte gilt als CLAP, dessen Lader prüft selbst.
    pub fn of(path: &Path) -> Self {
        match path.extension().and_then(|e| e.to_str()) {
            Some("lv2") => Self::Lv2,
            Some("vst3") => Self::Vst3,
            _ => Self::Clap,
        }
    }

    /// Der Name im Text der Scanner Ausgabe und des Caches.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Clap => "clap",
            Self::Lv2 => "lv2",
            Self::Vst3 => "vst3",
        }
    }

    /// Liest [`PluginFormat::as_str`] zurück.
    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "clap" => Some(Self::Clap),
            "lv2" => Some(Self::Lv2),
            "vst3" => Some(Self::Vst3),
            _ => None,
        }
    }
}

/// Hauptkategorie eines Plugins, aus den CLAP Features abgeleitet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PluginKind {
    /// `instrument`: erzeugt Klang aus Noten.
    Instrument,
    /// `audio-effect`: bearbeitet Audio, gehört in einen Insert.
    AudioEffect,
    /// `note-effect`: bearbeitet Noten.
    NoteEffect,
    /// `note-detector`: macht aus Audio Noten.
    NoteDetector,
    /// `analyzer`: misst nur.
    Analyzer,
    /// Keine der Hauptkategorien.
    Other,
}

/// Zusammenfassung der Audio Ports. Bleibt in Stufe 1 leer, siehe ADR 0023.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AudioPortsSummary {
    /// Anzahl der Eingangs Ports.
    pub inputs: u32,
    /// Anzahl der Ausgangs Ports.
    pub outputs: u32,
    /// Kanäle des Haupt Eingangs, `None` ohne Haupt Eingang.
    pub main_input_channels: Option<u32>,
    /// Kanäle des Haupt Ausgangs, `None` ohne Haupt Ausgang.
    pub main_output_channels: Option<u32>,
}

/// Ein Plugin aus einer Plugin Datei. Eine Datei kann mehrere enthalten.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PluginInfo {
    /// Format der Datei.
    pub format: PluginFormat,
    /// Pfad der Datei.
    pub path: PathBuf,
    /// Eindeutige ID, bei CLAP etwa `com.u-he.diva`.
    pub id: String,
    /// Angezeigter Name.
    pub name: String,
    /// Hersteller, leer wenn unbekannt.
    pub vendor: String,
    /// Version, leer wenn unbekannt.
    pub version: String,
    /// Features in der Reihenfolge des Plugins, etwa `audio-effect`, `stereo`.
    pub features: Vec<String>,
    /// Audio Ports, `None` solange nicht ausgelesen.
    pub audio_ports: Option<AudioPortsSummary>,
}

impl PluginInfo {
    /// Die Hauptkategorie. Nennt ein Plugin mehrere, gilt die erste in der Reihenfolge
    /// Instrument, Audio Effekt, Noten Effekt, Noten Erkennung, Analyse.
    pub fn kind(&self) -> PluginKind {
        let has = |f: &str| self.features.iter().any(|x| x == f);
        if has("instrument") {
            PluginKind::Instrument
        } else if has("audio-effect") {
            PluginKind::AudioEffect
        } else if has("note-effect") {
            PluginKind::NoteEffect
        } else if has("note-detector") {
            PluginKind::NoteDetector
        } else if has("analyzer") {
            PluginKind::Analyzer
        } else {
            PluginKind::Other
        }
    }

    /// Ob das Plugin in einen Audio Insert passt: ein Audio Effekt oder eine Analyse.
    pub fn is_effect(&self) -> bool {
        self.features
            .iter()
            .any(|f| f == "audio-effect" || f == "analyzer")
    }

    /// Ob das Plugin ein Instrument ist.
    pub fn is_instrument(&self) -> bool {
        self.features.iter().any(|f| f == "instrument")
    }
}

#[cfg(test)]
pub(crate) fn sample(id: &str, features: &[&str]) -> PluginInfo {
    PluginInfo {
        format: PluginFormat::Clap,
        path: PathBuf::from("/plugins/a.clap"),
        id: id.to_owned(),
        name: format!("Name {id}"),
        vendor: "Vendor".to_owned(),
        version: "1.0".to_owned(),
        features: features.iter().map(|f| (*f).to_owned()).collect(),
        audio_ports: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kind_follows_the_main_category_order() {
        assert_eq!(
            sample("a", &["stereo", "audio-effect"]).kind(),
            PluginKind::AudioEffect
        );
        assert_eq!(
            sample("a", &["audio-effect", "instrument"]).kind(),
            PluginKind::Instrument
        );
        assert_eq!(sample("a", &["analyzer"]).kind(), PluginKind::Analyzer);
        assert_eq!(sample("a", &["stereo"]).kind(), PluginKind::Other);
    }

    #[test]
    fn effects_and_instruments_are_told_apart() {
        assert!(sample("a", &["audio-effect"]).is_effect());
        assert!(sample("a", &["analyzer"]).is_effect());
        assert!(!sample("a", &["instrument"]).is_effect());
        assert!(sample("a", &["instrument"]).is_instrument());
    }

    #[test]
    fn format_round_trips() {
        for format in [PluginFormat::Clap, PluginFormat::Lv2, PluginFormat::Vst3] {
            assert_eq!(PluginFormat::parse(format.as_str()), Some(format));
            let path = format!("/p/x.{}", format.as_str());
            assert_eq!(PluginFormat::of(Path::new(&path)), format);
        }
        assert_eq!(PluginFormat::of(Path::new("/p/x.so")), PluginFormat::Clap);
        assert_eq!(PluginFormat::parse("vst2"), None);
    }
}
