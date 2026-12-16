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

// Send Fenster ("Lead Vocal · Send A"), gemessen im Entwurf bei 796..1303 mal 728..876.
// Alle Positionen sind Abstände von der äußeren linken oberen Ecke des Rahmens.

/// Breite des Send Fensters einschließlich Rahmen.
pub const POPUP_W: f32 = 508.0;
/// Höhe des Send Fensters einschließlich Rahmen.
pub const POPUP_H: f32 = 149.0;
/// Eckenradius des Send Fensters.
pub const POPUP_RADIUS: f32 = 12.0;
/// Höhe der Titelzeile bis zur Trennlinie.
pub const POPUP_HEADER_H: f32 = 33.0;
/// Linker Rand des Inhalts.
pub const POPUP_PAD_X: f32 = 20.0;
/// Obere Kante der ersten Zeile (Ziel, PRE/POST) unter dem Rahmen.
pub const POPUP_ROW1_Y: f32 = 43.0;
/// Obere Kante des Level Wertfelds.
pub const POPUP_LEVEL_Y: f32 = 80.0;
/// Obere Kante des Pan Wertfelds.
pub const POPUP_PAN_Y: f32 = 109.0;
/// Linke Kante der Segmentwahl PRE/POST.
pub const POPUP_SEGMENTED_X: f32 = 256.0;
/// Linke Kante der Reglerbahnen.
pub const POPUP_SLIDER_X: f32 = 79.0;
/// Linke Kante der Wertfelder.
pub const POPUP_VALUE_X: f32 = 288.0;
/// Linke Kante der Pegelanzeige.
pub const POPUP_METER_X: f32 = 388.0;
/// Obere Kante der Pegelanzeige.
pub const POPUP_METER_Y: f32 = 59.0;
/// Linke Kante des Mute Kästchens.
pub const POPUP_MUTE_X: f32 = 437.0;
/// Obere Kante des Mute Kästchens.
pub const POPUP_MUTE_Y: f32 = 91.0;

/// Breite des Auswahlfelds (Dropdown) im Send Fenster.
pub const DROPDOWN_W: f32 = 214.0;
/// Höhe eines Auswahlfelds.
pub const DROPDOWN_H: f32 = 28.0;
/// Eckenradius von Feldern, Auswahlfeld und Segmentwahl.
pub const FIELD_RADIUS: f32 = 6.0;
/// Breite der Segmentwahl PRE/POST.
pub const SEGMENTED_W: f32 = 110.0;
/// Höhe der Segmentwahl.
pub const SEGMENTED_H: f32 = 26.0;
/// Länge einer Reglerbahn.
pub const SLIDER_W: f32 = 196.0;
/// Dicke der Reglerbahn und ihrer Füllung.
pub const SLIDER_TRACK_H: f32 = 4.0;
/// Durchmesser des Reglergriffs einschließlich Ring.
pub const SLIDER_THUMB: f32 = 12.0;
/// Dicke des Rings um den Reglergriff.
pub const SLIDER_THUMB_RING: f32 = 2.0;
/// Breite eines Wertfelds.
pub const VALUE_FIELD_W: f32 = 70.0;
/// Höhe eines Wertfelds.
pub const VALUE_FIELD_H: f32 = 27.0;
/// Breite eines Balkens der kleinen Pegelanzeige.
pub const MINI_METER_BAR_W: f32 = 8.0;
/// Abstand der beiden Balken.
pub const MINI_METER_GAP: f32 = 4.0;
/// Höhe der kleinen Pegelanzeige.
pub const MINI_METER_H: f32 = 70.0;
/// Kantenlänge des Kästchens einer Checkbox.
pub const CHECKBOX: f32 = 16.0;

/// Schriftgröße der Wertfelder ("-12.0 dB").
pub const FONT_VALUE: f32 = 12.5;
/// Schriftgröße des Titels im Send Fenster.
pub const FONT_POPUP_TITLE: f32 = 15.5;

const _: () = {
    assert!(TRACK_LIST_W == 656.0);
    assert!(TRACK_ROW_EXPANDED_H > TRACK_ROW_H);
    assert!(FONT_SMALL < FONT_CHIP && FONT_CHIP < FONT_RULER && FONT_RULER < FONT_LABEL);
    assert!(FONT_LABEL < FONT_TRACK && FONT_TRACK < FONT_TITLE && FONT_TITLE < FONT_TIME);
    assert!(TRACK_BUTTON < TRACK_ROW_H && CHIP_H < TRACK_ROW_H);
    assert!(POPUP_PAD_X + DROPDOWN_W < POPUP_SEGMENTED_X);
    assert!(POPUP_SEGMENTED_X + SEGMENTED_W < POPUP_METER_X);
    assert!(POPUP_SLIDER_X + SLIDER_W < POPUP_VALUE_X);
    assert!(POPUP_VALUE_X + VALUE_FIELD_W < POPUP_METER_X);
    assert!(POPUP_METER_X + 2.0 * MINI_METER_BAR_W + MINI_METER_GAP < POPUP_MUTE_X);
    assert!(POPUP_PAN_Y + VALUE_FIELD_H < POPUP_H);
    assert!(POPUP_METER_Y + MINI_METER_H < POPUP_H);
    assert!(SLIDER_TRACK_H < SLIDER_THUMB);
};
