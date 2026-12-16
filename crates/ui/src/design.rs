//! Maße der Song Seite in logischen Pixeln, gemessen am Entwurf `docs/design/songidee1.png`.
//!
//! Das Bild ist 1672 mal 941 Pixel groß und wird 1 zu 1 als logische Pixel gelesen. Die
//! Zahlen stehen mit Messstellen in `docs/decisions/0012-design-tokens.md`.

/// Höhe der Titelleiste mit Logo, Projektname, Menü und Status.
pub const TITLEBAR_H: f32 = 45.0;
/// Höhe der Transportleiste.
pub const TRANSPORT_H: f32 = 62.0;
/// Höhe der Werkzeugleiste mit Auswahl, Schneiden, Snap und Zoom.
pub const TOOLSTRIP_H: f32 = 50.0;
/// Höhe des Lineals mit den Taktzahlen.
pub const RULER_H: f32 = 50.0;
/// Höhe der Sektionsleiste.
pub const SECTION_H: f32 = 26.0;
/// Höhe der Akkordspur.
pub const CHORD_H: f32 = 37.0;
/// Höhe der Kopfzeile der Spurliste (TRACK, INSERTS, SENDS).
pub const TRACK_HEADER_H: f32 = 69.0;
/// Höhe einer Spurzeile.
pub const TRACK_ROW_H: f32 = 54.0;
/// Höhe der aufgeklappten Spur (Lead Vocal mit Hüllkurven Zeile).
pub const TRACK_ROW_EXPANDED_H: f32 = 86.0;

/// Breite des Spurnamen Bereichs mit Farbe, Name, M, S und Rec.
pub const TRACK_NAME_W: f32 = 211.0;
/// Breite des Insert Bereichs.
pub const INSERTS_W: f32 = 234.0;
/// Breite des Send Bereichs.
pub const SENDS_W: f32 = 211.0;
/// Breite der gesamten Spurliste, Zeitleiste beginnt danach.
pub const TRACK_LIST_W: f32 = TRACK_NAME_W + INSERTS_W + SENDS_W;
/// Breite eines Takts bei der Standard Vergrößerung.
pub const BAR_W: f32 = 52.0;

/// Kantenlänge des Spurfarbe Quadrats.
pub const TRACK_SWATCH: f32 = 16.0;
/// Kantenlänge der Knöpfe M, S und Rec.
pub const TRACK_BUTTON: f32 = 22.0;
/// Höhe eines Insert oder Send Chips.
pub const CHIP_H: f32 = 24.0;
/// Kantenlänge eines Icons in der Transport und Werkzeugleiste.
pub const ICON_L: f32 = 24.0;
/// Kantenlänge kleiner Icons, etwa Pfeile der Sektionen.
pub const ICON_S: f32 = 14.0;

/// Schriftgröße Spurname.
pub const FONT_TRACK: f32 = 16.0;
/// Schriftgröße Projektname und Menü.
pub const FONT_TITLE: f32 = 18.0;
/// Schriftgröße der Positionsanzeige.
pub const FONT_TIME: f32 = 28.0;
/// Schriftgröße Sektionsname und Spaltenköpfe.
pub const FONT_LABEL: f32 = 14.0;
/// Schriftgröße Taktzahlen und Akkorde.
pub const FONT_RULER: f32 = 13.0;
/// Schriftgröße Chips.
pub const FONT_CHIP: f32 = 12.0;
/// Schriftgröße der dB Werte an den Sends.
pub const FONT_SMALL: f32 = 11.0;

const _: () = {
    assert!(TRACK_LIST_W == 656.0);
    assert!(TRACK_ROW_EXPANDED_H > TRACK_ROW_H);
    assert!(FONT_SMALL < FONT_CHIP && FONT_CHIP < FONT_RULER && FONT_RULER < FONT_LABEL);
    assert!(FONT_LABEL < FONT_TRACK && FONT_TRACK < FONT_TITLE && FONT_TITLE < FONT_TIME);
    assert!(TRACK_BUTTON < TRACK_ROW_H && CHIP_H < TRACK_ROW_H);
};
