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

// Kopf der Song Seite (Titelleiste und Transportleiste), gemessen am Entwurf. Die Mitten und
// Abstände der Elemente stehen in `chrome::titlebar` und `chrome::transport_bar`.

/// Schriftgröße des Logos "rustdaw" (Breite 77 Pixel, Inter Medium).
pub const FONT_LOGO: f32 = 20.0;
/// Schriftgröße der Audio Anzeige in der Titelleiste (Breite von "PipeWire" 63 Pixel).
pub const FONT_STATUS: f32 = 15.0;
/// Kantenlänge der Icons in der Transportleiste. Der Entwurf zeigt Glyphen von etwa 23 Pixeln
/// ohne Rand, Lucide füllt rund 83 Prozent der Fläche, daraus folgen 28.
pub const ICON_XL: f32 = 28.0;
/// Kantenlänge der Fenster Icons (Minus, Quadrat, Kreuz, Glyphen 14 Pixel).
pub const ICON_WINDOW: f32 = 18.0;
/// Kantenlänge eines Transportknopfs. Die Mitten liegen im Entwurf 63,4 Pixel auseinander.
pub const TRANSPORT_BUTTON: f32 = 44.0;
/// Breite eines Fensterknopfs, die Mitten im Entwurf liegen 38 Pixel auseinander.
pub const WINDOW_BUTTON_W: f32 = 38.0;
/// Höhe von Feldern der Transportleiste (Auto BPM, Umschalter SONG und BEAT).
pub const FIELD_H: f32 = 34.0;
/// Breite eines Segments im Umschalter SONG und BEAT.
pub const SEGMENT_W: f32 = 94.0;
/// Eckenradius von Feldern, Umschalter und Menüs.
pub const FIELD_RADIUS: f32 = 6.0;
/// Durchmesser des Audio Punkts in der Titelleiste.
pub const STATUS_DOT: f32 = 14.0;
/// Durchmesser des Punkts im Feld Auto BPM.
pub const FIELD_DOT: f32 = 11.0;
/// Breite des CPU Balkens.
pub const CPU_BAR_W: f32 = 86.0;
/// Höhe des CPU Balkens.
pub const CPU_BAR_H: f32 = 13.0;
/// Breite der kleinen Pegelanzeige neben dem CPU Balken. Im Entwurf gibt es sie nicht.
pub const MASTER_METER_W: f32 = 44.0;
/// Höhe eines der beiden Pegelbalken.
pub const MASTER_METER_H: f32 = 4.0;
/// Breite der unsichtbaren Zone am Fensterrand, an der sich die Größe ziehen lässt.
pub const RESIZE_EDGE: f32 = 5.0;

/// Länge der Reglerbahn der Master Lautstärke (Entwurf der Aufgabe: 120 bis 160 Pixel).
pub const VOLUME_TRACK_W: f32 = 140.0;
/// Bahnlänge in schmalen Fenstern.
pub const VOLUME_TRACK_W_COMPACT: f32 = 100.0;
/// Dicke der Bahn, wie die Regler im Send Fenster des Entwurfs (5 bis 6 Pixel).
pub const VOLUME_TRACK_H: f32 = 6.0;
/// Durchmesser des Griffs mit Ring, im Entwurf etwa 14 Pixel.
pub const VOLUME_HANDLE: f32 = 14.0;
/// Höhe der Fläche, auf der sich der Regler greifen lässt.
pub const VOLUME_HIT_H: f32 = 24.0;
/// Breite des Textes mit dem Pegel, Platz für "-60.0 dB".
pub const VOLUME_VALUE_W: f32 = 52.0;
/// Fenster schmaler als dieser Wert zeigen die Dock Knöpfe nur mit Icon.
pub const COMPACT_BELOW: f32 = 1450.0;

// Feinmaße der Spurliste, im Entwurf gemessen (Zeile Drums, y 281 bis 338, und Kopfzeile).

/// Höhe eines Send Chips (Entwurf: y 295 bis 324). Er ist höher als ein Insert Chip, weil er
/// den Pegel in kleiner Schrift neben dem Namen trägt.
pub const SEND_CHIP_H: f32 = 28.0;
/// Abstand des Farbquadrats vom linken Rand der Spurliste.
pub const TRACK_PAD_L: f32 = 18.0;
/// Abstand zwischen Farbquadrat und Spurname.
pub const TRACK_NAME_GAP: f32 = 12.0;
/// Abstand zwischen den Knöpfen M, S und Rec.
pub const TRACK_BUTTON_GAP: f32 = 6.0;
/// Abstand des Rec Knopfs zum rechten Rand der Namensspalte.
pub const TRACK_BUTTON_PAD_R: f32 = 6.0;
/// Durchmesser des Rec Rings im Knopf.
pub const REC_RING: f32 = 13.0;
/// Abstand des ersten Inserts zum linken Rand der Insert Spalte.
pub const INSERTS_PAD_L: f32 = 12.0;
/// Abstand des ersten Sends zum linken Rand der Send Spalte.
pub const SENDS_PAD_L: f32 = 11.0;
/// Abstand zwischen Chips und Plus Feldern.
pub const CHIP_GAP: f32 = 6.0;
/// Seitlicher Innenabstand eines Insert Chips.
pub const CHIP_PAD_X: f32 = 8.0;
/// Seitlicher Innenabstand eines Send Chips.
pub const SEND_CHIP_PAD_X: f32 = 6.0;
/// Abstand zwischen Name und Pegel im Send Chip.
pub const SEND_CHIP_GAP: f32 = 4.0;
/// Breite eines Plus Felds für einen freien Platz. Es darf bis `PLUS_MIN_W` schrumpfen,
/// wenn die Chips den Platz brauchen (Lead Vocal hat vier Inserts).
pub const PLUS_W: f32 = 34.0;
/// Kleinste Breite eines Plus Felds.
pub const PLUS_MIN_W: f32 = 12.0;
/// Eckenradius von Chips, Knöpfen und Farbquadrat.
pub const CHIP_RADIUS: f32 = 4.0;
/// Höhe des Bereichs der Spaltenköpfe, in dem die Beschriftung mittig sitzt. Die Beschriftung
/// liegt im Entwurf 23 Pixel unter der Oberkante der Kopfzeile.
pub const HEADER_LABEL_H: f32 = 46.0;
/// Abstand der Beschriftung TRACK vom linken Rand.
pub const HEADER_TRACK_PAD_L: f32 = 23.0;
/// Abstand des Umschalters A-E / F-J vom rechten Rand der Insert Spalte.
pub const HEADER_INSERTS_TOGGLE_PAD_R: f32 = 21.0;
/// Abstand des Umschalters A-E / F-J vom rechten Rand der Send Spalte.
pub const HEADER_SENDS_TOGGLE_PAD_R: f32 = 14.0;

/// Spalten im Raster der Farbauswahl einer Spur.
pub const PICKER_COLUMNS: usize = 4;
/// Kantenlänge einer Zelle der Farbauswahl samt Ring.
pub const PICKER_CELL: f32 = 26.0;
/// Abstand zwischen den Zellen der Farbauswahl.
pub const PICKER_GAP: f32 = 4.0;
/// Innenabstand des Popovers der Farbauswahl.
pub const PICKER_PAD: f32 = 8.0;
/// Breite des Rings um die aktuelle Farbe, auch Platz zwischen Ring und Farbfläche.
pub const PICKER_RING: f32 = 2.0;
/// Durchmesser des Punkts, der eine von einer anderen Spur genutzte Farbe markiert.
pub const PICKER_DOT: f32 = 6.0;
/// Abstand des Popovers unter dem Farbquadrat.
pub const PICKER_OFFSET: f32 = 6.0;

const _: () = {
    assert!(SEND_CHIP_H > CHIP_H && SEND_CHIP_H < TRACK_ROW_H);
    assert!(PLUS_MIN_W < PLUS_W);
    assert!(HEADER_LABEL_H < TRACK_HEADER_H);
    assert!(TRACK_LIST_W == 656.0);
    assert!(TRACK_ROW_EXPANDED_H > TRACK_ROW_H);
    assert!(FONT_SMALL < FONT_CHIP && FONT_CHIP < FONT_RULER && FONT_RULER < FONT_LABEL);
    assert!(FONT_LABEL < FONT_TRACK && FONT_TRACK < FONT_TITLE && FONT_TITLE < FONT_TIME);
    assert!(TRACK_BUTTON < TRACK_ROW_H && CHIP_H < TRACK_ROW_H);
    assert!(VOLUME_HANDLE > VOLUME_TRACK_H && VOLUME_HANDLE < VOLUME_HIT_H);
    assert!(VOLUME_TRACK_W_COMPACT < VOLUME_TRACK_W);
    assert!(TRANSPORT_BUTTON <= TRANSPORT_H && FIELD_H < TRANSPORT_H);
    assert!(PICKER_CELL > 4.0 * PICKER_RING && PICKER_DOT < PICKER_CELL - 4.0 * PICKER_RING);
    assert!(WINDOW_BUTTON_W > ICON_WINDOW && ICON_XL < TRANSPORT_BUTTON);
};
