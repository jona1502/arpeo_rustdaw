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
/// Höhe des Lineals mit den Taktzahlen und der Markerspur (die Sektionsleiste ragt 3 Pixel
/// hinein).
pub const RULER_H: f32 = SECTION_TOP + 3.0;
/// Höhe der Sektionsleiste.
pub const SECTION_H: f32 = 26.0;
/// Höhe der Kopfzeile der Spurliste (TRACK, INSERTS, SENDS): [`HEADER_H`] ohne das Lineal.
pub const TRACK_HEADER_H: f32 = HEADER_H - RULER_H;
/// Höhe einer Spurzeile ohne Plätze untereinander: Zeilen "+ Spur", die Beat Seite und der
/// Standard der Zeitleiste.
pub const TRACK_ROW_H: f32 = 54.0;
/// Höhe der schmalen Spurzeile neben den Kanalzügen (ADR 0103).
pub const TRACK_SLIM_ROW_H: f32 = 60.0;
/// Höhe der großen Spurzeile der Song Seite, die Standardansicht jeder Spur (ADR 0086).
pub const TRACK_BIG_ROW_H: f32 = 128.0;
/// Höhe der großen Spurzeile mit zehn Plätzen untereinander (Wahl "A-J", ADR 0092): fünf
/// Plätze von 20 px samt 3 px Abstand mehr.
pub const TRACK_TALL_ROW_H: f32 = TRACK_BIG_ROW_H + 5.0 * 23.0;
/// Höhe der aufgeklappten Spur (Lead Vocal mit Hüllkurven Zeile).
pub const TRACK_ROW_EXPANDED_H: f32 = 86.0;

/// Breite des Spurnamen Bereichs mit Farbe, Name, M, S, Rec und I.
pub const TRACK_NAME_W: f32 = 239.0;
/// Breite des Insert Bereichs samt Leiste neben den Plätzen (ADR 0092).
pub const INSERTS_W: f32 = 134.0;
/// Breite des Send Bereichs samt Leiste neben den Plätzen (ADR 0092).
pub const SENDS_W: f32 = 134.0;
/// Breite der Spalte I/O der großen Spurzeile. Sie lässt sich nicht ziehen.
pub const IO_W: f32 = 112.0;
/// Breite der Spalten TRACK, INSERTS und SENDS zusammen.
pub const TRACK_LIST_W: f32 = TRACK_NAME_W + INSERTS_W + SENDS_W;
/// Breite eines Takts bei der Standard Vergrößerung.
pub const BAR_W: f32 = 52.0;

/// Abstand der Sektionsleiste vom oberen Rand der Zeitleiste. Im Entwurf beginnt sie bei y=207,
/// das Lineal bei y=160, sie ragt also 3 Pixel in das Lineal hinein. Die Markerspur schiebt sie
/// um [`MARKER_LANE_H`] nach unten (siehe ADR 0011, Nachtrag Marker).
pub const SECTION_TOP: f32 = MARKER_LANE_TOP + MARKER_LANE_H;
/// Obere Kante der Markerspur, direkt unter den Taktstrichen des Lineals.
pub const MARKER_LANE_TOP: f32 = 47.0;
/// Höhe der Markerspur zwischen Taktstrichen und Sektionsleiste.
pub const MARKER_LANE_H: f32 = 14.0;
/// Höhe des Kopfbereichs der Zeitleiste über den Spurzeilen (Lineal und Sektionen). Gleich
/// hoch wie der Kopf der Spurliste samt Lineal Platz, damit die Zeilen beider Seiten auf einer
/// Höhe beginnen.
pub const HEADER_H: f32 = SECTION_TOP + SECTION_H;
/// Höhe der Akkord Spur (Tonart Streifen und Akkorde, ADR 0042) unter den Sektionen. Sie vergrößert
/// den Kopfbereich der Zeitleiste und der Spurliste nur, solange sie eingeschaltet ist.
pub const CHORD_LANE_H: f32 = 34.0;
/// Höhe der Tempo Spur (Tempo Punkte und Taktart Wechsel, ADR 0041) unter der Akkord Spur. Sie
/// vergrößert den Kopfbereich der Zeitleiste und der Spurliste nur, solange sie eingeschaltet
/// ist.
pub const TEMPO_LANE_H: f32 = 52.0;
/// Höhe des Streifens für Taktart Wechsel am unteren Rand der Tempo Spur.
pub const TEMPO_SIG_H: f32 = 12.0;
/// Rand oben und unten um die Tempo Linie in der Tempo Spur.
pub const TEMPO_PAD: f32 = 7.0;
/// Höhe einer Automation Zeile unter einer Spur (ADR 0040), Spurliste und Zeitleiste gleich.
pub const LANE_ROW_H: f32 = 64.0;
/// Höhe der Zeile "+ Lane" unter den Automation Zeilen einer Spur.
pub const LANE_ADD_ROW_H: f32 = 28.0;
/// Höhe der Zeile eines Takes (ADR 0038), Spurliste und Zeitleiste gleich.
pub const TAKE_ROW_H: f32 = 40.0;
/// Höhe der Fußzeile unter den Takes einer Gruppe.
pub const TAKE_FOOT_H: f32 = 26.0;
/// Rand oben und unten um die Kurve einer Automation Zeile.
pub const LANE_PAD: f32 = 8.0;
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
/// Schriftgröße Taktzahlen.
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
// Kopf der Song Seite (Titelleiste und Transportleiste), gemessen am Entwurf. Die Mitten und
// Abstände der Elemente stehen in `chrome::titlebar` und `chrome::transport_bar`.

/// Schriftgröße des Logos "Arpeo" (Breite 77 Pixel, Inter Medium).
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
/// Höhe von Feldern der Transportleiste (Umschalter SONG und BEAT).
pub const FIELD_H: f32 = 34.0;
/// Breite eines Segments im Umschalter SONG und BEAT.
pub const SEGMENT_W: f32 = 94.0;
/// Eckenradius von Feldern, Umschalter und Menüs.
pub const FIELD_RADIUS: f32 = 6.0;
/// Durchmesser des Audio Punkts in der Titelleiste.
pub const STATUS_DOT: f32 = 14.0;
/// Schriftgröße der beiden Zeilen CPU und RAM, klein, damit sie übereinander passen.
pub const FONT_LOAD: f32 = 11.0;
/// Zeilenhöhe der beiden Zeilen CPU und RAM.
pub const LOAD_LINE_H: f32 = 14.0;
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
/// Darunter rückt die Transportleiste noch enger zusammen, sonst stoßen die Knöpfe an den Rand.
pub const TIGHT_BELOW: f32 = 1360.0;
/// Bahn des Lautstärkereglers in der engen Transportleiste.
pub const VOLUME_TRACK_W_TIGHT: f32 = 70.0;
/// Segment SONG oder BEAT in der engen Transportleiste.
pub const SEGMENT_W_TIGHT: f32 = 76.0;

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
/// Breite des kleinen Menüs an einem Insert Platz (Effektauswahl und Chip Menü).
pub const INSERT_MENU_W: f32 = 236.0;
/// Größte Höhe eines Menüs mit Effekten und Plugins, danach rollt es.
pub const MENU_MAX_H: f32 = 420.0;
/// Höhe einer Zeile im Insert Menü.
pub const INSERT_MENU_ITEM_H: f32 = 26.0;
/// Seitlicher Innenabstand einer Zeile im Insert Menü.
pub const INSERT_MENU_PAD_X: f32 = 10.0;
/// Abstand der Titel und Knöpfe der Spurspalte vom linken Rand.
pub const HEADER_TRACK_PAD_L: f32 = 23.0;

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
    assert!(TRACK_LIST_W == 507.0);
    assert!(TRACK_BIG_ROW_H > TRACK_ROW_H);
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
    assert!(RULER_H < HEADER_H);
    assert!(SECTION_TOP < RULER_H);
    assert!(RULER_TICK_TOP + RULER_TICK_H <= MARKER_LANE_TOP);
    assert!(MARKER_LANE_TOP + MARKER_LANE_H == SECTION_TOP);
    assert!(PLAYHEAD_TRI_TOP + PLAYHEAD_TRI_H <= RULER_TICK_TOP + RULER_TICK_H);
    assert!(2.0 * CLIP_INSET_Y < TRACK_ROW_H);
    assert!(TOOL_BUTTON_H < TOOLSTRIP_H && SNAP_FIELD_H < TOOLSTRIP_H);
    assert!(VOLUME_HANDLE > VOLUME_TRACK_H && VOLUME_HANDLE < VOLUME_HIT_H);
    assert!(VOLUME_TRACK_W_COMPACT < VOLUME_TRACK_W);
    assert!(TRANSPORT_BUTTON <= TRANSPORT_H && FIELD_H < TRANSPORT_H);
    assert!(PICKER_CELL > 4.0 * PICKER_RING && PICKER_DOT < PICKER_CELL - 4.0 * PICKER_RING);
    assert!(WINDOW_BUTTON_W > ICON_WINDOW && ICON_XL < TRANSPORT_BUTTON);
};
