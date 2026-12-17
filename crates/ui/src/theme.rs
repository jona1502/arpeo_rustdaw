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

    /// Mischt `self` mit `other`, `percent` Anteile von `other` (0 bis 100, größere Werte
    /// gelten als 100).
    pub const fn mix(self, other: Self, percent: u8) -> Self {
        let p = if percent > 100 { 100 } else { percent } as u32;
        const fn channel(a: u8, b: u8, p: u32) -> u8 {
            ((a as u32 * (100 - p) + b as u32 * p + 50) / 100) as u8
        }
        Self {
            r: channel(self.r, other.r, p),
            g: channel(self.g, other.g, p),
            b: channel(self.b, other.b, p),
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
    /// Gedimmter Text, etwa für inaktive Beschriftungen.
    pub text_dim: Color,
    /// Text und Symbole auf Flächen in `accent`.
    pub on_accent: Color,
    /// Bedienelemente wie Chips und Knöpfe.
    pub control: Color,
    /// Schwebende Flächen wie Popups.
    pub panel: Color,
    /// Rahmen schwebender Flächen und stark abgesetzter Bereiche.
    pub border_strong: Color,
    /// Trennlinie am unteren Rand jeder Spurzeile, in Liste und Zeitleiste.
    pub row_separator: Color,
    /// Fläche des Lineals.
    pub ruler: Color,
    /// Taktlinien im Raster der Zeitleiste.
    pub grid_bar: Color,
    /// Schlaglinien im Raster der Zeitleiste.
    pub grid_beat: Color,
    /// Linie und Kopf des Abspielkopfs.
    pub playhead: Color,
    /// Kopfzeilen der Sektionen.
    pub section_bg: Color,
    /// Fläche der Werkzeugleiste.
    pub toolstrip_bg: Color,
    /// Farben der Spuren und ihrer Clips, paarweise klar verschieden. Die ersten fünf sind
    /// Spurfarben des Entwurfs, die weiteren dazu abgeleitet (siehe ADR 0012).
    pub track_palette: [Color; TRACK_PALETTE_LEN],
    /// Mute, aktiv.
    pub mute: Color,
    /// Solo, aktiv.
    pub solo: Color,
    /// Aufnahme, Ring und Beschriftung.
    pub rec: Color,
    /// Aufnahme scharf, Füllung des Knopfs.
    pub rec_armed: Color,
    /// Pegelanzeige im normalen Bereich.
    pub meter_ok: Color,
    /// Pegelanzeige nahe der Übersteuerung.
    pub meter_warn: Color,
    /// Pegelanzeige bei Übersteuerung.
    pub meter_clip: Color,
    /// Hintergrund der Pegelanzeige und von Reglerbahnen.
    pub meter_bg: Color,
    /// Statusanzeige "in Ordnung", etwa Audio Gerät läuft.
    pub status_ok: Color,
}

/// Anteil der Spurfarbe an der Clip Füllung in Prozent, am Entwurf gemessen.
pub const CLIP_TINT_PERCENT: u8 = 12;

/// Anteil der Spurfarbe am 1 Pixel Rand eines Clips in Prozent. Gemessen am Piano Clip im
/// Entwurf: Randpixel `2c303c` über Hintergrund `161a1e` bei Spurfarbe `9381c6`.
pub const CLIP_BORDER_PERCENT: u8 = 20;

/// Anzahl der Farben in [`Theme::track_palette`].
pub const TRACK_PALETTE_LEN: usize = 16;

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
            accent: Color::hex(0xc2570a),
            text_dim: Color::hex(0x6b7280),
            on_accent: Color::hex(0xffffff),
            control: Color::hex(0xe6e9ef),
            panel: Color::hex(0xffffff),
            border_strong: Color::hex(0xa9b0bd),
            row_separator: Color::hex(0xb7bdc9),
            ruler: Color::hex(0xeceef3),
            grid_bar: Color::hex(0xd5d9e1),
            grid_beat: Color::hex(0xe4e7ec),
            playhead: Color::hex(0xc2570a),
            section_bg: Color::hex(0xd9dee6),
            toolstrip_bg: Color::hex(0xe9ecf1),
            track_palette: [
                Color::hex(0x2f7a74),
                Color::hex(0x3b6ea8),
                Color::hex(0x6f5bb0),
                Color::hex(0x9c6f1c),
                Color::hex(0xb4452f),
                Color::hex(0xa66537),
                Color::hex(0x915276),
                Color::hex(0x875695),
                Color::hex(0x2595b1),
                Color::hex(0x4e7c4f),
                Color::hex(0x7a823d),
                Color::hex(0x1e8f44),
                Color::hex(0x66707c),
                Color::hex(0x9c8b1c),
                Color::hex(0xc0589a),
                Color::hex(0x7d5238),
            ],
            mute: Color::hex(0x9a6a00),
            solo: Color::hex(0x1d6fb8),
            rec: Color::hex(0xc23a22),
            rec_armed: Color::hex(0xd4503c),
            meter_ok: Color::hex(0x2a8a4a),
            meter_warn: Color::hex(0xa87a00),
            meter_clip: Color::hex(0xc23a22),
            meter_bg: Color::hex(0xd0d5dd),
            status_ok: Color::hex(0x2a8a4a),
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
            background: Color::hex(0x161a1e),
            surface: Color::hex(0x181c21),
            border: Color::hex(0x282d32),
            text: Color::hex(0xf2f4f7),
            text_muted: Color::hex(0xb4b8bd),
            accent: Color::hex(0xfa9b4b),
            text_dim: Color::hex(0x8e949a),
            on_accent: Color::hex(0xffffff),
            control: Color::hex(0x23292d),
            panel: Color::hex(0x191e22),
            border_strong: Color::hex(0x3d444d),
            row_separator: Color::hex(0x333a42),
            ruler: Color::hex(0x191e22),
            grid_bar: Color::hex(0x1f242a),
            grid_beat: Color::hex(0x1a1e23),
            playhead: Color::hex(0xfa9b4b),
            section_bg: Color::hex(0x333d44),
            toolstrip_bg: Color::hex(0x1c2126),
            track_palette: [
                Color::hex(0x549893),
                Color::hex(0x5e8bc1),
                Color::hex(0x9381c6),
                Color::hex(0xcea159),
                Color::hex(0xd57767),
                Color::hex(0xe0884a),
                Color::hex(0xc46f9f),
                Color::hex(0xb774c9),
                Color::hex(0x4fb0c8),
                Color::hex(0x6aa86b),
                Color::hex(0xa5b052),
                Color::hex(0x7fcfa8),
                Color::hex(0x8a97a8),
                Color::hex(0xd8c060),
                Color::hex(0xd9a0c8),
                Color::hex(0xa8795a),
            ],
            mute: Color::hex(0xe5b94e),
            solo: Color::hex(0x62b4e8),
            rec: Color::hex(0xfa6b4c),
            rec_armed: Color::hex(0xb04c41),
            meter_ok: Color::hex(0x6bc082),
            meter_warn: Color::hex(0xe5c24e),
            meter_clip: Color::hex(0xfa6b4c),
            meter_bg: Color::hex(0x353c42),
            status_ok: Color::hex(0x6cc181),
        }
    }

    /// Füllfarbe eines Clips: die Spurfarbe leicht über den Hintergrund gelegt.
    pub const fn clip_fill(&self, track: Color) -> Color {
        self.background.mix(track, CLIP_TINT_PERCENT)
    }

    /// Randfarbe eines Clips: die Spurfarbe stärker als in [`Theme::clip_fill`] über den
    /// Hintergrund gelegt.
    pub const fn clip_border(&self, track: Color) -> Color {
        self.background.mix(track, CLIP_BORDER_PERCENT)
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
    fn row_separator_is_clearer_than_border_and_weaker_than_border_strong() {
        for mode in MODES {
            let t = Theme::for_mode(mode);
            let c = |x| Theme::contrast_ratio(x, t.surface);
            assert!(c(t.row_separator) > c(t.border), "{mode:?}");
            assert!(c(t.border_strong) > c(t.row_separator), "{mode:?}");
            assert!(c(t.row_separator) >= 1.4, "{mode:?}");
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

    #[test]
    fn mix_blends_by_percent() {
        let (a, b) = (Color::hex(0x000000), Color::hex(0xffffff));
        assert_eq!(a.mix(b, 0), a);
        assert_eq!(a.mix(b, 100), b);
        assert_eq!(a.mix(b, 200), b);
        assert_eq!(a.mix(b, 50), Color::hex(0x808080));
    }

    #[test]
    fn clip_fill_is_a_faint_tint_of_the_track_colour() {
        // Piano Clip im Entwurf: 0x232631 über Hintergrund 0x161a1e, Spurfarbe 0x9381c6.
        let t = Theme::dark();
        let fill = t.clip_fill(t.track_palette[2]);
        assert_ne!(fill, t.background);
        let d = |a: u8, b: u8| a.abs_diff(b);
        assert!(d(fill.r, 0x23) <= 3 && d(fill.g, 0x26) <= 3 && d(fill.b, 0x31) <= 3);
    }

    #[test]
    fn clip_border_sits_between_fill_and_track_colour() {
        // Randpixel des Piano Clips im Entwurf: 0x2c303c.
        let t = Theme::dark();
        let track = t.track_palette[2];
        let border = t.clip_border(track);
        let d = |a: u8, b: u8| a.abs_diff(b);
        assert!(d(border.r, 0x2c) <= 4 && d(border.g, 0x30) <= 4 && d(border.b, 0x3c) <= 4);
        let fill = t.clip_fill(track);
        assert!(border.b > fill.b && border.b < track.b);
    }

    #[test]
    fn song_text_colours_are_readable_in_both_themes() {
        for mode in MODES {
            let t = Theme::for_mode(mode);
            assert!(Theme::contrast_ratio(t.text, t.surface) >= 7.0, "{mode:?}");
            assert!(
                Theme::contrast_ratio(t.text_muted, t.surface) >= 4.5,
                "{mode:?}"
            );
            assert!(
                Theme::contrast_ratio(t.text_dim, t.background) >= 3.0,
                "{mode:?}"
            );
            assert!(Theme::contrast_ratio(t.text, t.control) >= 7.0, "{mode:?}");
            assert!(
                Theme::contrast_ratio(t.text, t.section_bg) >= 7.0,
                "{mode:?}"
            );
            assert!(
                Theme::contrast_ratio(t.text, t.toolstrip_bg) >= 7.0,
                "{mode:?}"
            );
            // Hinweis in der leeren Sektionsleiste.
            assert!(
                Theme::contrast_ratio(t.text_muted, t.background) >= 4.5,
                "{mode:?}"
            );
            assert!(Theme::contrast_ratio(t.text, t.panel) >= 7.0, "{mode:?}");
            assert!(
                Theme::contrast_ratio(t.text_muted, t.ruler) >= 4.5,
                "{mode:?}"
            );
            assert!(
                Theme::contrast_ratio(t.on_accent, t.accent) >= 1.8,
                "{mode:?}"
            );
        }
    }

    #[test]
    fn signal_colours_are_visible_against_the_background() {
        for mode in MODES {
            let t = Theme::for_mode(mode);
            let signals = [
                t.playhead,
                t.mute,
                t.solo,
                t.rec,
                t.meter_ok,
                t.meter_warn,
                t.meter_clip,
                t.status_ok,
            ];
            for c in signals {
                assert!(
                    Theme::contrast_ratio(c, t.background) >= 3.0,
                    "{mode:?} {c:?}"
                );
            }
        }
    }

    #[test]
    fn track_palette_has_sixteen_distinct_visible_colours() {
        for mode in MODES {
            let t = Theme::for_mode(mode);
            assert!(t.track_palette.len() >= 16, "{mode:?}");
            for (i, c) in t.track_palette.iter().enumerate() {
                assert!(
                    Theme::contrast_ratio(*c, t.background) >= 3.0,
                    "{mode:?} {i}"
                );
                for d in &t.track_palette[i + 1..] {
                    assert_ne!(c, d, "{mode:?}");
                }
            }
        }
    }

    #[test]
    fn the_first_colours_are_the_measured_ones() {
        // Die gemessenen Quadratfarben des Entwurfs (ADR 0012): Teal, Blau, Violett und Amber
        // stehen vorn, danach das Rot der Lead Vocal. Die fast gleichen Zweitfarben des Entwurfs
        // (Amber 2, Violett 2, Teal 2) sind durch gut unterscheidbare ersetzt.
        let measured = [0x549893, 0x5e8bc1, 0x9381c6, 0xcea159, 0xd57767];
        let dark = Theme::dark().track_palette;
        for (c, hex) in dark.iter().zip(measured) {
            assert_eq!(*c, Color::hex(hex));
        }
    }

    /// Farbabstand CIE76 (euklidisch im Lab Raum, D65). Etwa 2,3 ist gerade noch sichtbar, ab
    /// etwa 10 sind zwei Flächen nebeneinander klar verschieden.
    fn delta_e(a: Color, b: Color) -> f32 {
        fn lab(c: Color) -> [f32; 3] {
            let lin = |v: u8| {
                let v = f32::from(v) / 255.0;
                if v <= 0.040_45 {
                    v / 12.92
                } else {
                    ((v + 0.055) / 1.055).powf(2.4)
                }
            };
            let (r, g, bl) = (lin(c.r), lin(c.g), lin(c.b));
            let x = (0.412_456_4 * r + 0.357_576_1 * g + 0.180_437_5 * bl) / 0.950_47;
            let y = 0.212_672_9 * r + 0.715_152_2 * g + 0.072_175 * bl;
            let z = (0.019_333_9 * r + 0.119_192 * g + 0.950_304_1 * bl) / 1.088_83;
            let f = |t: f32| {
                if t > 0.008_856 {
                    t.cbrt()
                } else {
                    7.787 * t + 16.0 / 116.0
                }
            };
            [
                116.0 * f(y) - 16.0,
                500.0 * (f(x) - f(y)),
                200.0 * (f(y) - f(z)),
            ]
        }
        let (a, b) = (lab(a), lab(b));
        ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
    }

    /// Kleinster erlaubter Abstand zweier Palettenfarben. Die Quadrate sind nur 16 Pixel groß
    /// und stehen in der Spurliste untereinander, dazu kommen die Clips: der Wert liegt mit
    /// Reserve über der Schwelle "klar verschieden" (etwa 10).
    const MIN_PALETTE_DELTA_E: f32 = 15.0;

    #[test]
    fn all_palette_colours_are_clearly_different_from_each_other() {
        for mode in MODES {
            let t = Theme::for_mode(mode);
            for (i, a) in t.track_palette.iter().enumerate() {
                for (j, b) in t.track_palette.iter().enumerate().skip(i + 1) {
                    let d = delta_e(*a, *b);
                    assert!(d >= MIN_PALETTE_DELTA_E, "{mode:?} {i} {j}: {d:.1}");
                }
            }
        }
    }

    #[test]
    fn delta_e_is_zero_for_equal_colours_and_large_for_black_and_white() {
        let (black, white) = (Color::hex(0x000000), Color::hex(0xffffff));
        assert_eq!(delta_e(black, black), 0.0);
        assert!((delta_e(black, white) - 100.0).abs() < 0.5);
    }

    #[test]
    fn song_surfaces_are_distinct_from_the_background() {
        for mode in MODES {
            let t = Theme::for_mode(mode);
            assert_ne!(t.control, t.background, "{mode:?}");
            assert_ne!(t.panel, t.background, "{mode:?}");
            assert_ne!(t.section_bg, t.background, "{mode:?}");
            assert_ne!(t.grid_bar, t.background, "{mode:?}");
            assert_ne!(t.rec, t.accent, "{mode:?}");
            assert_ne!(t.rec, t.rec_armed, "{mode:?}");
        }
    }
}
