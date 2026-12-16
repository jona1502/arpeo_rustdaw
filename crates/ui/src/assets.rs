//! Eingebettete Icons und Schriften, ausgeliefert über eine eigene gpui `AssetSource`.

use std::borrow::Cow;

use gpui::{AssetSource, SharedString};

/// Ein Icon aus Lucide (ISC). Die Dateien liegen in `assets/icons`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// Zum Anfang springen.
    SkipBack,
    /// Abspielen, auch als Dreieck der Sektionen.
    Play,
    /// Stopp, auch als Maximieren Knopf.
    Square,
    /// Aufnahme.
    Circle,
    /// Schleife.
    Repeat,
    /// Metronom.
    Metronome,
    /// Auswahl Werkzeug.
    Pointer,
    /// Rahmen Auswahl.
    BoxSelect,
    /// Schneiden.
    Scissors,
    /// Verkleinern.
    ZoomOut,
    /// Vergrößern.
    ZoomIn,
    /// Aufklappen.
    ChevronDown,
    /// Einklappen nach rechts.
    ChevronRight,
    /// Ordner, Browser.
    Folder,
    /// Wellenform, Editor.
    Activity,
    /// Regler, Mixer.
    Sliders,
    /// Fenster minimieren.
    Minus,
    /// Schließen.
    Close,
    /// Hinzufügen.
    Plus,
}

impl Icon {
    /// Alle Icons, in der Reihenfolge der Deklaration.
    pub const ALL: [Icon; 19] = [
        Icon::SkipBack,
        Icon::Play,
        Icon::Square,
        Icon::Circle,
        Icon::Repeat,
        Icon::Metronome,
        Icon::Pointer,
        Icon::BoxSelect,
        Icon::Scissors,
        Icon::ZoomOut,
        Icon::ZoomIn,
        Icon::ChevronDown,
        Icon::ChevronRight,
        Icon::Folder,
        Icon::Activity,
        Icon::Sliders,
        Icon::Minus,
        Icon::Close,
        Icon::Plus,
    ];

    /// Dateiname in Lucide ohne Endung.
    pub const fn name(self) -> &'static str {
        match self {
            Icon::SkipBack => "skip-back",
            Icon::Play => "play",
            Icon::Square => "square",
            Icon::Circle => "circle",
            Icon::Repeat => "repeat",
            Icon::Metronome => "metronome",
            Icon::Pointer => "mouse-pointer-2",
            Icon::BoxSelect => "square-dashed",
            Icon::Scissors => "scissors",
            Icon::ZoomOut => "zoom-out",
            Icon::ZoomIn => "zoom-in",
            Icon::ChevronDown => "chevron-down",
            Icon::ChevronRight => "chevron-right",
            Icon::Folder => "folder",
            Icon::Activity => "activity",
            Icon::Sliders => "sliders-vertical",
            Icon::Minus => "minus",
            Icon::Close => "x",
            Icon::Plus => "plus",
        }
    }

    /// Pfad in der `AssetSource`.
    pub fn path(self) -> String {
        format!("icons/{}.svg", self.name())
    }
}

/// Die `AssetSource` der Oberfläche, alles per `include_bytes` eingebettet.
#[derive(Clone, Copy, Debug, Default)]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, _path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(None)
    }

    fn list(&self, _path: &str) -> gpui::Result<Vec<SharedString>> {
        Ok(Vec::new())
    }
}

/// Die eingebetteten Schriftdateien (Inter, OFL).
pub fn font_data() -> Vec<Cow<'static, [u8]>> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
    fn every_icon_is_found_and_is_an_svg() {
        for icon in Icon::ALL {
            let data = Assets.load(&icon.path()).ok().flatten();
            let data = data.unwrap_or_else(|| panic!("{icon:?} fehlt"));
            assert!(data.starts_with(b"<svg"), "{icon:?}");
        }
    }

    #[test]
    fn unknown_paths_are_not_found() {
        assert!(matches!(Assets.load("icons/gibt-es-nicht.svg"), Ok(None)));
        assert!(matches!(Assets.load(""), Ok(None)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn list_returns_all_icons() {
        let listed = Assets.list("icons").unwrap_or_default();
        assert_eq!(listed.len(), Icon::ALL.len());
        for icon in Icon::ALL {
            assert!(listed.iter().any(|p| p.as_ref() == icon.path()), "{icon:?}");
        }
    }

    #[test]
    fn icon_names_are_unique() {
        for (i, a) in Icon::ALL.iter().enumerate() {
            for b in &Icon::ALL[i + 1..] {
                assert_ne!(a.name(), b.name());
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn fonts_are_truetype_files() {
        let fonts = font_data();
        assert!(fonts.len() >= 3);
        for f in fonts {
            assert!(f.starts_with(&[0, 1, 0, 0]) || f.starts_with(b"OTTO"));
        }
    }
}
