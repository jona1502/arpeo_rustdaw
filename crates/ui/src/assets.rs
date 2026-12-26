//! Eingebettete Icons und Schriften, ausgeliefert über eine eigene gpui `AssetSource`.

use std::borrow::Cow;

use gpui::{App, AssetSource, SharedString, Svg, svg};

/// Ein Icon aus Lucide (ISC). Die Dateien liegen in `assets/icons`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Icon {
    /// Zum Anfang springen.
    SkipBack,
    /// Abspielen, auch als Dreieck der Sektionen.
    Play,
    /// Abspielen als ausgefülltes Dreieck, wie im Transport des Entwurfs.
    PlayFilled,
    /// Pause.
    Pause,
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
    /// Radieren.
    Eraser,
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
    /// Eingefrorene Spur. Eigene Zeichnung im Stil der anderen.
    Snowflake,
    /// Hinzufügen.
    Plus,
    /// Mitlaufen mit dem Abspielkopf.
    LocateFixed,
    /// Alles zeigen.
    Maximize,
    /// Auswahl zeigen.
    Focus,
    /// Tasten, Instrument einer Spur.
    Piano,
}

impl Icon {
    /// Alle Icons, in der Reihenfolge der Deklaration.
    pub const ALL: [Icon; 27] = [
        Icon::SkipBack,
        Icon::Play,
        Icon::PlayFilled,
        Icon::Pause,
        Icon::Square,
        Icon::Circle,
        Icon::Repeat,
        Icon::Metronome,
        Icon::Pointer,
        Icon::BoxSelect,
        Icon::Scissors,
        Icon::Eraser,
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
        Icon::LocateFixed,
        Icon::Maximize,
        Icon::Focus,
        Icon::Piano,
        Icon::Snowflake,
    ];

    /// Dateiname in Lucide ohne Endung.
    pub const fn name(self) -> &'static str {
        match self {
            Icon::SkipBack => "skip-back",
            Icon::Play => "play",
            Icon::PlayFilled => "play-filled",
            Icon::Pause => "pause",
            Icon::Square => "square",
            Icon::Circle => "circle",
            Icon::Repeat => "repeat",
            Icon::Metronome => "metronome",
            Icon::Pointer => "mouse-pointer-2",
            Icon::BoxSelect => "square-dashed",
            Icon::Scissors => "scissors",
            Icon::Eraser => "eraser",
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
            Icon::LocateFixed => "locate-fixed",
            Icon::Maximize => "maximize",
            Icon::Focus => "focus",
            Icon::Piano => "piano",
            Icon::Snowflake => "snowflake",
        }
    }

    /// Pfad in der `AssetSource`.
    pub fn path(self) -> String {
        format!("icons/{}.svg", self.name())
    }
}

/// Name der eingebetteten Schriftfamilie.
pub const FONT_FAMILY: &str = "Inter";

/// Alle Icons mit Pfad und Inhalt.
const ICON_FILES: &[(&str, &[u8])] = &[
    (
        "icons/snowflake.svg",
        include_bytes!("../assets/icons/snowflake.svg"),
    ),
    (
        "icons/skip-back.svg",
        include_bytes!("../assets/icons/skip-back.svg"),
    ),
    ("icons/play.svg", include_bytes!("../assets/icons/play.svg")),
    (
        "icons/play-filled.svg",
        include_bytes!("../assets/icons/play-filled.svg"),
    ),
    (
        "icons/pause.svg",
        include_bytes!("../assets/icons/pause.svg"),
    ),
    (
        "icons/square.svg",
        include_bytes!("../assets/icons/square.svg"),
    ),
    (
        "icons/circle.svg",
        include_bytes!("../assets/icons/circle.svg"),
    ),
    (
        "icons/repeat.svg",
        include_bytes!("../assets/icons/repeat.svg"),
    ),
    (
        "icons/metronome.svg",
        include_bytes!("../assets/icons/metronome.svg"),
    ),
    (
        "icons/mouse-pointer-2.svg",
        include_bytes!("../assets/icons/mouse-pointer-2.svg"),
    ),
    (
        "icons/square-dashed.svg",
        include_bytes!("../assets/icons/square-dashed.svg"),
    ),
    (
        "icons/scissors.svg",
        include_bytes!("../assets/icons/scissors.svg"),
    ),
    (
        "icons/eraser.svg",
        include_bytes!("../assets/icons/eraser.svg"),
    ),
    (
        "icons/zoom-out.svg",
        include_bytes!("../assets/icons/zoom-out.svg"),
    ),
    (
        "icons/zoom-in.svg",
        include_bytes!("../assets/icons/zoom-in.svg"),
    ),
    (
        "icons/chevron-down.svg",
        include_bytes!("../assets/icons/chevron-down.svg"),
    ),
    (
        "icons/chevron-right.svg",
        include_bytes!("../assets/icons/chevron-right.svg"),
    ),
    (
        "icons/folder.svg",
        include_bytes!("../assets/icons/folder.svg"),
    ),
    (
        "icons/activity.svg",
        include_bytes!("../assets/icons/activity.svg"),
    ),
    (
        "icons/sliders-vertical.svg",
        include_bytes!("../assets/icons/sliders-vertical.svg"),
    ),
    (
        "icons/minus.svg",
        include_bytes!("../assets/icons/minus.svg"),
    ),
    (
        "icons/piano.svg",
        include_bytes!("../assets/icons/piano.svg"),
    ),
    ("icons/x.svg", include_bytes!("../assets/icons/x.svg")),
    ("icons/plus.svg", include_bytes!("../assets/icons/plus.svg")),
    (
        "icons/locate-fixed.svg",
        include_bytes!("../assets/icons/locate-fixed.svg"),
    ),
    (
        "icons/maximize.svg",
        include_bytes!("../assets/icons/maximize.svg"),
    ),
    (
        "icons/focus.svg",
        include_bytes!("../assets/icons/focus.svg"),
    ),
];

/// Schriftschnitte von Inter: Regular, Medium, SemiBold, Bold.
const FONT_FILES: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Inter-Bold.ttf"),
];

/// Die `AssetSource` der Oberfläche, alles per `include_bytes` eingebettet.
#[derive(Clone, Copy, Debug, Default)]
pub struct Assets;

impl AssetSource for Assets {
    fn load(&self, path: &str) -> gpui::Result<Option<Cow<'static, [u8]>>> {
        Ok(ICON_FILES
            .iter()
            .find(|(p, _)| *p == path)
            .map(|(_, data)| Cow::Borrowed(*data)))
    }

    fn list(&self, path: &str) -> gpui::Result<Vec<SharedString>> {
        let prefix = if path.is_empty() || path.ends_with('/') {
            path.to_owned()
        } else {
            format!("{path}/")
        };
        Ok(ICON_FILES
            .iter()
            .filter(|(p, _)| p.starts_with(&prefix))
            .map(|(p, _)| SharedString::from(*p))
            .collect())
    }
}

/// Die eingebetteten Schriftdateien (Inter, OFL).
pub fn font_data() -> Vec<Cow<'static, [u8]>> {
    FONT_FILES.iter().map(|f| Cow::Borrowed(*f)).collect()
}

/// Registriert die eingebetteten Schriften beim Textsystem. Ein Fehler wird nur geloggt, die
/// Oberfläche fällt dann auf die Systemschrift zurück.
pub fn install_fonts(cx: &App) {
    if let Err(err) = cx.text_system().add_fonts(font_data()) {
        eprintln!("arpeo: Schrift Inter konnte nicht geladen werden: {err}");
    }
}

/// Ein Icon als Svg Element. Größe und Farbe setzt der Aufrufer, etwa
/// `icon(Icon::Play).size_4().text_color(farbe)`.
pub fn icon(icon: Icon) -> Svg {
    svg().path(icon.path())
}

#[cfg(test)]
mod glyph_tests;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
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
    fn fonts_are_truetype_files() {
        let fonts = font_data();
        assert!(fonts.len() >= 3);
        for f in fonts {
            assert!(f.starts_with(&[0, 1, 0, 0]) || f.starts_with(b"OTTO"));
        }
    }
}
