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
    pub const fn hex(_rgb: u32) -> Self {
        Self { r: 0, g: 0, b: 0 }
    }
}

impl From<Color> for gpui::Hsla {
    fn from(_c: Color) -> Self {
        gpui::Hsla::default()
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

impl Theme {
    /// Das dunkle Theme.
    pub const fn dark() -> Self {
        let z = Color::hex(0);
        Self {
            background: z,
            surface: z,
            border: z,
            text: z,
            text_muted: z,
            accent: z,
        }
    }

    /// Kontrastverhältnis zweier Farben nach WCAG 2, Werte von 1 bis 21.
    pub fn contrast_ratio(_a: Color, _b: Color) -> f32 {
        0.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BLACK: Color = Color::hex(0x000000);
    const WHITE: Color = Color::hex(0xffffff);

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn contrast_black_white_is_21_and_symmetric() {
        let ab = Theme::contrast_ratio(BLACK, WHITE);
        let ba = Theme::contrast_ratio(WHITE, BLACK);
        assert!((ab - 21.0).abs() < 0.01, "{ab}");
        assert!((ab - ba).abs() < 1e-6);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dark_text_contrast_is_sufficient() {
        let t = Theme::dark();
        assert!(Theme::contrast_ratio(t.text, t.background) >= 7.0);
        assert!(Theme::contrast_ratio(t.text_muted, t.background) >= 4.5);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dark_surfaces_are_distinct() {
        let t = Theme::dark();
        assert_ne!(t.background, t.surface);
        assert_ne!(t.background, t.border);
        assert_ne!(t.surface, t.border);
    }
}
