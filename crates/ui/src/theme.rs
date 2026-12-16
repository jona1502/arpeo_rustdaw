//! Farben der Oberfläche. Öffentliche Felder nutzen keine gpui Typen.

/// Eine sRGB Farbe mit 8 Bit je Kanal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    /// Rotanteil.
    pub r: u8,
    /// Grünanteil.
    pub g: u8,
    /// Blauanteil.
    pub b: u8,
}

impl Color {
    /// Zerlegt einen Wert der Form `0xRRGGBB`.
    pub const fn hex(rgb: u32) -> Self {
        Self {
            r: (rgb >> 16) as u8,
            g: (rgb >> 8) as u8,
            b: rgb as u8,
        }
    }

    /// Relative Luminanz nach WCAG 2 (0 schwarz, 1 weiß).
    fn luminance(self) -> f32 {
        fn linear(c: u8) -> f32 {
            let c = f32::from(c) / 255.0;
            if c <= 0.039_28 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            }
        }
        0.2126 * linear(self.r) + 0.7152 * linear(self.g) + 0.0722 * linear(self.b)
    }
}

impl From<Color> for gpui::Hsla {
    fn from(c: Color) -> Self {
        gpui::rgb(u32::from(c.r) << 16 | u32::from(c.g) << 8 | u32::from(c.b)).into()
    }
}

/// Farbsatz der Oberfläche.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Theme {
    /// Grundfläche des Fensters.
    pub background: Color,
    /// Flächen von Leisten und Seitenleiste.
    pub surface: Color,
    /// Linien zwischen Bereichen.
    pub border: Color,
    /// Normaler Text.
    pub text: Color,
    /// Zurückhaltender Text.
    pub text_muted: Color,
    /// Hervorhebung.
    pub accent: Color,
}

/// Darstellungsmodus der Oberfläche.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ThemeMode {
    /// Dunkles Theme, der Start Modus.
    #[default]
    Dark,
    /// Helles Theme.
    Light,
}

impl ThemeMode {
    /// Der jeweils andere Modus.
    pub const fn toggled(self) -> Self {
        match self {
            Self::Dark => Self::Light,
            Self::Light => Self::Dark,
        }
    }
}

impl Theme {
    /// Das helle Theme.
    pub const fn light() -> Self {
        Self {
            background: Color::hex(0xf4f5f8),
            surface: Color::hex(0xffffff),
            border: Color::hex(0xc3c8d3),
            text: Color::hex(0x14171d),
            text_muted: Color::hex(0x4a5161),
            accent: Color::hex(0x2358d6),
        }
    }

    /// Das Theme zum Modus.
    pub const fn for_mode(mode: ThemeMode) -> Self {
        match mode {
            ThemeMode::Dark => Self::dark(),
            ThemeMode::Light => Self::light(),
        }
    }

    /// Das dunkle Theme.
    pub const fn dark() -> Self {
        Self {
            background: Color::hex(0x16181d),
            surface: Color::hex(0x1f2229),
            border: Color::hex(0x343842),
            text: Color::hex(0xe6e8ee),
            text_muted: Color::hex(0xa0a6b4),
            accent: Color::hex(0x4f8cff),
        }
    }

    /// Kontrastverhältnis zweier Farben nach WCAG 2, Werte von 1 bis 21.
    pub fn contrast_ratio(a: Color, b: Color) -> f32 {
        let (la, lb) = (a.luminance(), b.luminance());
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Color = Color::hex(0x000000);
    const WHITE: Color = Color::hex(0xffffff);

    #[test]
    fn hex_splits_channels() {
        assert_eq!(
            Color::hex(0x1234ab),
            Color {
                r: 0x12,
                g: 0x34,
                b: 0xab
            }
        );
    }

    #[test]
    fn contrast_black_white_is_21_and_symmetric() {
        let ab = Theme::contrast_ratio(BLACK, WHITE);
        let ba = Theme::contrast_ratio(WHITE, BLACK);
        assert!((ab - 21.0).abs() < 0.01, "{ab}");
        assert!((ab - ba).abs() < 1e-6);
    }

    const MODES: [ThemeMode; 2] = [ThemeMode::Dark, ThemeMode::Light];

    #[test]
    fn text_contrast_is_sufficient_in_both_themes() {
        for mode in MODES {
            let t = Theme::for_mode(mode);
            assert!(
                Theme::contrast_ratio(t.text, t.background) >= 7.0,
                "{mode:?}"
            );
            assert!(
                Theme::contrast_ratio(t.text_muted, t.background) >= 4.5,
                "{mode:?}"
            );
            assert!(
                Theme::contrast_ratio(t.accent, t.background) >= 3.0,
                "{mode:?}"
            );
        }
    }

    #[test]
    fn surfaces_are_distinct_in_both_themes() {
        for mode in MODES {
            let t = Theme::for_mode(mode);
            assert_ne!(t.background, t.surface, "{mode:?}");
            assert_ne!(t.background, t.border, "{mode:?}");
            assert_ne!(t.surface, t.border, "{mode:?}");
        }
    }

    #[test]
    fn dark_theme_is_unchanged_by_the_mode_lookup() {
        assert_eq!(Theme::for_mode(ThemeMode::Dark), Theme::dark());
    }

    #[test]
    fn light_theme_differs_from_dark_and_is_brighter() {
        let (d, l) = (Theme::dark(), Theme::light());
        assert_ne!(d, l);
        assert_eq!(Theme::for_mode(ThemeMode::Light), l);
        assert!(l.background.luminance() > d.background.luminance());
        assert!(l.text.luminance() < d.text.luminance());
    }

    #[test]
    fn default_mode_is_dark() {
        assert_eq!(ThemeMode::default(), ThemeMode::Dark);
    }

    #[test]
    fn toggled_flips_and_is_an_involution() {
        assert_eq!(ThemeMode::Dark.toggled(), ThemeMode::Light);
        assert_eq!(ThemeMode::Light.toggled(), ThemeMode::Dark);
        for mode in MODES {
            assert_eq!(mode.toggled().toggled(), mode);
        }
    }
}
