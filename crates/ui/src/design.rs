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
/// Höhe der Akkordspur. Im Entwurf füllt der Akkordstreifen von y=233 bis zum Beginn der
/// Spurzeilen bei y=281, die Akkordnamen liegen mittig darin (y=250 bis 261).
pub const CHORD_H: f32 = 46.0;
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

/// Abstand der Sektionsleiste vom oberen Rand der Zeitleiste. Im Entwurf beginnt sie bei y=207,
/// das Lineal bei y=160, sie ragt also 3 Pixel in das Lineal hinein.
pub const SECTION_TOP: f32 = 47.0;
/// Höhe des Kopfbereichs der Zeitleiste über den Spurzeilen (Lineal, Sektionen, Akkorde).
/// Gleich hoch wie der Kopf der Spurliste samt Lineal Platz, damit die Zeilen beider Seiten
/// auf einer Höhe beginnen.
pub const HEADER_H: f32 = RULER_H + TRACK_HEADER_H;
/// Lücke zwischen zwei Sektionsblöcken (Entwurf: Block endet bei x=864, nächster beginnt 866).
pub const SECTION_GAP: f32 = 2.0;
/// Eckenradius der Sektionsblöcke.
pub const SECTION_RADIUS: f32 = 4.0;
/// Breite des gefüllten Dreiecks vor dem Sektionsnamen (Entwurf x=668 bis 677).
pub const SECTION_TRI_W: f32 = 9.0;
/// Höhe des Sektionsdreiecks.
pub const SECTION_TRI_H: f32 = 10.0;
/// Abstand des Dreiecks vom linken Blockrand.
pub const SECTION_TRI_X: f32 = 9.0;
/// Abstand des Sektionsnamens vom linken Blockrand (Entwurf: Block bei x=659, Text bei x=686).
pub const SECTION_TEXT_X: f32 = 27.0;
/// Höhe der Trennstriche zwischen Akkorden (Entwurf y=247 bis 263).
pub const CHORD_SEP_H: f32 = 16.0;

/// Obere Kante der Taktstriche im Lineal (Entwurf y=195, Lineal ab y=160).
pub const RULER_TICK_TOP: f32 = 35.0;
/// Länge der Taktstriche im Lineal.
pub const RULER_TICK_H: f32 = 9.0;
/// Mitte der Taktzahlen im Lineal, von oben gemessen (Entwurf y=176,5).
pub const RULER_LABEL_CY: f32 = 16.5;

/// Breite der Abspielkopf Linie.
pub const PLAYHEAD_W: f32 = 2.0;
/// Breite des Dreiecks am Abspielkopf (Entwurf x=757 bis 771).
pub const PLAYHEAD_TRI_W: f32 = 14.0;
/// Höhe des Dreiecks am Abspielkopf (Entwurf y=192 bis 203).
pub const PLAYHEAD_TRI_H: f32 = 11.0;
/// Obere Kante des Dreiecks, von der Oberkante des Lineals gemessen.
pub const PLAYHEAD_TRI_TOP: f32 = 32.0;

/// Abstand eines Clips vom oberen und unteren Rand seiner Spurzeile. Im Entwurf ist ein Clip
/// 49 bis 50 Pixel hoch in einer 54 bis 57 Pixel hohen Zeile.
pub const CLIP_INSET_Y: f32 = 3.0;
/// Eckenradius der Clips.
pub const CLIP_RADIUS: f32 = 4.0;
/// Breite des Akzentrahmens um den gewählten Clip (Entwurf rund 2 Pixel).
pub const CLIP_SELECTED_BORDER: f32 = 2.0;
/// Höhe eines Notenstrichs in MIDI Clips (Entwurf rund 3 Pixel).
pub const NOTE_H: f32 = 3.0;

/// Linker Rand der Werkzeugleiste bis zum ersten Knopf (Entwurf x=20).
pub const TOOLSTRIP_PAD_X: f32 = 20.0;
/// Breite eines Werkzeug Knopfs (Entwurf x=20 bis 62).
pub const TOOL_BUTTON_W: f32 = 42.0;
/// Höhe eines Werkzeug Knopfs (Entwurf y=117 bis 151).
pub const TOOL_BUTTON_H: f32 = 34.0;
/// Abstand zwischen Werkzeug Knöpfen (Mitten im Entwurf 52 Pixel auseinander).
pub const TOOL_GAP: f32 = 10.0;
/// Höhe der senkrechten Trenner in der Werkzeugleiste (Entwurf y=122 bis 145).
pub const TOOLSTRIP_SEP_H: f32 = 22.0;
/// Breite des Snap Auswahlfelds (Entwurf x=280 bis 381).
pub const SNAP_FIELD_W: f32 = 101.0;
/// Höhe des Snap Auswahlfelds (Entwurf y=119 bis 148).
pub const SNAP_FIELD_H: f32 = 29.0;
/// Eckenradius der Werkzeug Knöpfe und des Snap Felds.
pub const TOOL_RADIUS: f32 = 5.0;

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
    assert!(SECTION_TOP + SECTION_H + CHORD_H == HEADER_H);
    assert!(SECTION_TOP < RULER_H);
    assert!(RULER_TICK_TOP + RULER_TICK_H <= SECTION_TOP);
    assert!(PLAYHEAD_TRI_TOP + PLAYHEAD_TRI_H <= RULER_TICK_TOP + RULER_TICK_H);
    assert!(2.0 * CLIP_INSET_Y < TRACK_ROW_H);
    assert!(TOOL_BUTTON_H < TOOLSTRIP_H && SNAP_FIELD_H < TOOLSTRIP_H);
};
