# 0012 Design Tokens, Icons und Schrift

## Kontext

Die Song Seite soll dem Eigenentwurf [`songidee1.png`](../design/songidee1.png) in Anordnung, Farben, Abständen, Schriftgrößen und Icons genau entsprechen (abpausen ist gewollt). Dafür braucht die Oberfläche gemessene Farben und Maße, Icons und eine Schrift. [TECHSTACK.md](../project/TECHSTACK.md) nennt Inter (OFL) und Lucide (ISC) und verlangt Lizenzhinweise im Repository.

## Entscheidung

* Das Bild (1672 mal 941 Pixel, RGB, 8 Bit) ist verrauscht. Farben sind Medianwerte flacher Flächen. Bei Text und Linien steht der hellste Pixel, bei Akzenten der gesättigtste. Gemessen mit einem PNG Leser aus Python stdlib, der Filter 0 bis 4 dekodiert.
* Das Bild wird 1 zu 1 als logische Pixel gelesen (Skalierung 1,0). Ob der Entwurf eigentlich mit anderem Faktor skaliert ist, lässt sich dem Bild nicht entnehmen. Alle Maße stehen in `crates/ui/src/design.rs` an einer Stelle, ein Faktor wäre dort leicht nachzuziehen.
* `Theme` bekommt neue Felder: `text_dim`, `on_accent`, `control`, `panel`, `border_strong`, `ruler`, `grid_bar`, `grid_beat`, `playhead`, `section_bg`, `toolstrip_bg`, `track_palette` (8 Farben), `mute`, `solo`, `rec`, `rec_armed`, `meter_ok`, `meter_warn`, `meter_clip`, `meter_bg`, `status_ok`. Bestehende Felder bleiben, nur die Dunkelwerte ändern sich.
* Clip Füllung ist die Spurfarbe zu 12 Prozent über dem Hintergrund (`Theme::clip_fill`). Gemessen: Piano Clip `232631`, Strings Clip `1c2a2c`.
* Hell: gleiche Farbtöne, dunklere Varianten, damit sie auf hellem Grund lesbar bleiben (Akzent `c2570a` statt `fa9b4b`).
* Icons: Lucide (Lizenz ISC, einige Icons zusätzlich MIT nach Feather, beide Hinweise stehen in `crates/ui/assets/icons/LICENSE`), Stand Repository `main` vom 16.12.2026. Schrift: Inter 4.1 Regular, Medium, SemiBold, Bold, Lizenz SIL OFL 1.1 (`crates/ui/assets/fonts/OFL.txt`). Beides ist per `include_bytes` eingebettet (`crates/ui/src/assets.rs`), kein neues Crate.
* Eine eigene `AssetSource` (`Assets`) liefert die Icons unter `icons/<name>.svg`. `icon(Icon::Play)` gibt ein gpui `Svg` zurück. `install_fonts` lädt Inter über `text_system().add_fonts`, die Shell setzt `font_family("Inter")` an der Wurzel.
* Icons im Entwurf und Lucide Namen: Zum Anfang `skip-back`, Abspielen `play`, Stopp `square`, Aufnahme `circle`, Schleife `repeat`, Metronom `metronome`, Auswahl `mouse-pointer-2`, Rahmenauswahl `square-dashed`, Schneiden `scissors`, Zoom `zoom-out` und `zoom-in`, Aufklappen `chevron-down`, Sektion `chevron-right` (im Entwurf ein gefülltes Dreieck, wird mit `play` gefüllt gezeichnet), Browser `folder`, Editor `activity`, Mixer `sliders-vertical`, Fenster `minus`, `square`, `x`, Hinzufügen `plus`.

## Messtabelle Farben

Koordinaten in Pixeln des Bildes (x, y). "Median" heißt Median einer kleinen flachen Fläche um den Punkt.

| Token | Koordinate | Hex | Art |
| --- | --- | --- | --- |
| `background` (Zeitleiste, Zeilen) | 1100,420 bis 1170,440 | `161a1e` | Modus |
| `surface` (Titel, Transport, Spurliste) | 5,330 bis 20,350 | `181c21` | Modus |
| `border` (Spaltentrenner) | 211,330 und 445,330 | `282d32` | Pixel |
| `border` (Zeilentrenner) | 120,281 | `1f242a` bis `24292e` | Pixel |
| Rahmen unter Titelleiste | 300,45 | `2e363d` | Pixel |
| `border_strong` (Popup Rahmen) | 796,800 | `3d444d` | Pixel |
| `text` | Spurname, Titel, Takt | `ffffff` hellster Pixel, gewählt `f2f4f7` | hellster |
| `text_muted` (dB Werte der Sends) | 507,307 | `b7b7b6`, gewählt `b4b8bd` | hellster |
| `text_dim` (F-J Umschalter) | 421,239 | `9ca2a7`, gewählt `8e949a` | hellster |
| `accent` Abspielen Icon | 97,77 | `fd9c50` | gesättigtster |
| `accent` Auswahlrahmen Clip | 784,560 | `ffa749` | gesättigtster |
| `accent` Regler Füllung | 900,821 | `f69a46` | gesättigtster |
| `accent` POST Knopf | 1121,785 | `ff9f41` | gesättigtster |
| `accent` A-E, Logo | 377,230 und 37,27 | `f08a3f`, `ff9834` | gesättigtster |
| `accent` SONG Knopf | 1060,66 bis 1085,72 | `df914e` | Median |
| `accent` und `playhead` gewählt | Mittel der Werte oben | `fa9b4b` | Auswahl |
| Abspielkopf Linie | 764..765,800 | `e99968`, `de9d70` | Pixel (unscharf) |
| `on_accent` (SONG, POST Text) | im Bild weiß | `ffffff` | Auswahl |
| `control` (Chips, Knöpfe, Felder) | M 132,303; Insert 224,303; Send 458,303 | `25292e`, `23292d`, `21272b` | Median |
| `panel` (Popup Fläche) | 1000,760 bis 1100,770 | `191e22` | Median |
| `ruler` | 1000,160 bis 1100,166 | `1a1e23`, gewählt `191e22` | Median |
| `section_bg` (Sektionskopf) | 660,210 bis 860,230 | `333d44` | Median |
| `toolstrip_bg` (Werkzeugleiste, früher `chord_bg`) | 850,244 bis 900,248 | `1c2126` | Median |
| `grid_bar` (Taktlinie) | 812,900 | `1f242a` | Pixel |
| `grid_beat` | im Bild nicht sichtbar | `1a1e23` | abgeleitet |
| Meter Hintergrund, Reglerbahn | 1184,790 und 1000,818 | `353c42`, `2f3539` | Median |
| `meter_ok` links, rechts | 1190,840 und 1202,820 | `6bc082`, `6bbb82` | gesättigtster |
| `status_ok` (Audio Punkt, CPU Balken) | 1048,22 und 1456,19 | `6cc181`, `6cc581` | gesättigtster |
| `rec` (Ring Aufnahme, Rec Knopf) | 229,87 | `fa6b4c` | gesättigtster |
| `rec_armed` (Füllung Lead Vocal) | 195,583 | `b04c41` | gesättigtster |
| `mute`, `solo`, `meter_warn`, `meter_clip` | im Bild nicht aktiv zu sehen | `e5b94e`, `62b4e8`, `e5c24e`, `fa6b4c` | gewählt |

Spurfarben (Quadrat links neben dem Namen, Median 8 mal 8 Pixel) und Clip Wellenform (Median aller Pixel mit Sättigung über 50):

| Spur | Quadrat | Koordinate | Wellenform |
| --- | --- | --- | --- |
| Drums | `549893` | 26,310 | `519289` |
| Bass | `5e8bc1` | 26,366 | `5888bf` |
| Piano | `9381c6` | 26,421 | `9380c5` |
| Guitar L | `cea159` | 26,475 | `be9653` |
| Guitar R | `cd9f5b` | 26,527 | `c09752` |
| Lead Vocal | `d57767` | 26,585 | `d17365` |
| Harmony | `917cc4` | 26,664 | `987dc7` |
| Strings | `569d98` | 26,712 | `60a797` |

`track_palette` nimmt die Quadratfarben in dieser Reihenfolge. Das Bild nutzt nur fünf Farbfamilien (Teal, Blau, Violett, Amber, Rot), die acht Einträge sind die gemessenen Werte, darunter zwei fast gleiche Paare.

## Messtabelle Maße

Gemessen an Farbsprüngen und Helligkeitsgrenzen, in Pixeln des Bildes gleich logische Pixel.

| Maß | Messung | Wert |
| --- | --- | --- |
| Titelleiste | Trenner bei y=45 | 45 |
| Transportleiste | y=46 bis 108 | 62 |
| Werkzeugleiste | y=109 bis 158 | 50 |
| Lineal | y=160 bis 210 | 50 |
| Sektionsleiste | y=207 bis 233 | 26 |
| Akkordspur | y=233 bis 270 | 37, grob |
| Kopf der Spurliste | y=212 bis 281 | 69 |
| Spurzeile | Trenner y=281, 338, 392, 448, 501, 554 | 54 im Mittel |
| Lead Vocal aufgeklappt | y=554 bis 640 | 86 |
| Spurliste Spalten | Trenner x=211, 445, 656 | 211, 234, 211, zusammen 656 |
| Takt | Taktlinien x=812, 864, 916, 968, 1020, 1072 | 52 |
| Spurfarbe Quadrat | 18..33 mal 302..317 | 16 |
| Knöpfe M, S, Rec | Zeichen 10 mal 10, Knopf ca. 22 | 22, grob |
| Chip | 223..258 mal 298..321 | 24 |
| Icons Transport | Abspielen 97..114 mal 67..87 | 24 |
| Popup | 796..1309 mal 730..877 | 513 mal 147 |

Schriftgrößen aus der Versalhöhe (Inter 0,727 em): Spurname "D" 12 Pixel gleich 16, Projektname "N" 13 gleich 18, Positionsanzeige Ziffern 21 gleich 28, "TRACK" und Sektion 10 gleich 14, Taktzahlen und Akkorde 9 bis 10 gleich 13, Chips 9 gleich 12, dB Werte 8 gleich 11.

## Folgen

* Neue Ansichten lesen Farben aus `Theme`, Maße aus `design`, Icons aus `Icon`. Nichts wird fest verdrahtet.
* Die Binärgröße wächst um etwa 1,7 MB durch Inter. Weitere Schnitte nur bei Bedarf.
* Mute, Solo und die Meter Warnfarben sind Entwurfsentscheidungen, weil das Bild sie nicht aktiv zeigt. Der Nutzer kann sie korrigieren.
* Die Messwerte stammen aus einem verrauschten Bild, Abweichungen um wenige Stufen sind möglich.
* Das Dreieck der Sektionen ist im Entwurf gefüllt, Lucide liefert nur Umrisse. Die Ansicht setzt `fill` oder nimmt ein eigenes Dreieck.

## Nachtrag Spurpalette

Neue Spuren bekommen je eine eigene Farbe (siehe Nachtrag Spuren und Farben in [0010](0010-song-data-model.md)), die Palette hat deshalb 16 statt 8 Einträge (`TRACK_PALETTE_LEN`). Der erste Entwurf dieses Nachtrags hielt die acht gemessenen Farben vorn. Das hatte einen Nachteil: der Entwurf zeigt drei Paare fast gleicher Farben (Teal 1 und 8, Violett 3 und 7, Amber 4 und 5, CIE ΔE 1,9 bis 2,7), die vierte und fünfte neue Spur sahen also gleich aus. Deshalb gilt jetzt:

* **Mindestabstand.** Alle 16 Farben unterscheiden sich paarweise um mindestens ΔE 15 (CIE76, Lab D65) in beiden Themes (Test `all_palette_colours_are_clearly_different_from_each_other`). Etwa 2,3 ist gerade noch sichtbar, etwa 10 sind zwei Flächen nebeneinander klar verschieden. Die Quadrate sind nur 16 Pixel groß und stehen untereinander, dazu kommen die Clips, daher Reserve auf 15. Der tatsächlich kleinste Abstand ist 16,5 (dunkel) und 16,5 (hell).
* **Anfang.** Die ersten fünf Einträge sind gemessene Quadratfarben: Teal (Drums), Blau (Bass), Violett (Piano), Amber (Guitar L) und das Rot der Lead Vocal. Die gemessenen Zweitfarben Amber 2 (Guitar R), Violett 2 (Harmony) und Teal 2 (Strings) sind nicht mehr in der Palette, sie lagen nur ΔE 2 bis 3 neben Amber, Violett und Teal. Die übrigen elf sind abgeleitet und gehen um den Farbkreis (Orange, Rosa, Orchidee, Cyan, Grün, Limette, Mint, Schiefer, Gold, Rosé, Braun) mit ähnlicher Sättigung (HSL meist 0,3 bis 0,6) und Helligkeit (0,46 bis 0,73) wie die gemessenen. Gesamteindruck bleibt: dunkler Grund, gedeckte, leicht entsättigte Töne.
* **Das Demo nimmt die gemessenen Originalwerte** aus einer eigenen Liste (`TRACK_COLORS` in `song/demo.rs`, Tabelle oben), damit der Sichtvergleich mit dem Bild stimmt. Die Demo Spuren Guitar R, Harmony und Strings tragen dadurch Farben, die nicht in der Palette stehen, und die Palette hat andere Farben als das Demo.
* **Hell:** gleiche Farbtöne, dunkler, damit sie auf `f4f5f8` lesbar bleiben (Kontrast mindestens 3 zu 1, Test `track_palette_has_sixteen_distinct_visible_colours`).
* Kontrast (WCAG 2) gegen den Hintergrund und kleinster Abstand ΔE zu allen anderen Palettenfarben stehen in der Tabelle.

| Nr. | Farbton | Herkunft | Dunkel | Kontrast | ΔE min | Hell | Kontrast | ΔE min |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1 | Teal | Drums | `549893` | 5.2 | 18.9 | `2f7a74` | 4.6 | 22.6 |
| 2 | Blau | Bass | `5e8bc1` | 4.9 | 21.7 | `3b6ea8` | 4.8 | 27.3 |
| 3 | Violett | Piano | `9381c6` | 5.2 | 18.9 | `6f5bb0` | 5.1 | 16.5 |
| 4 | Amber | Guitar L | `cea159` | 7.4 | 16.5 | `9c6f1c` | 4.1 | 17.4 |
| 5 | Rot | Lead Vocal | `d57767` | 5.6 | 21.3 | `b4452f` | 5.0 | 22.4 |
| 6 | Orange | abgeleitet | `e0884a` | 6.5 | 20.6 | `a66537` | 4.2 | 17.4 |
| 7 | Rosa | abgeleitet | `c46f9f` | 5.1 | 19.2 | `915276` | 5.2 | 17.5 |
| 8 | Orchidee | abgeleitet | `b774c9` | 5.3 | 18.9 | `875695` | 5.1 | 16.5 |
| 9 | Cyan | abgeleitet | `4fb0c8` | 7.0 | 18.9 | `2595b1` | 3.2 | 22.6 |
| 10 | Grün | abgeleitet | `6aa86b` | 6.2 | 19.4 | `4e7c4f` | 4.5 | 20.7 |
| 11 | Limette | abgeleitet | `a5b052` | 7.4 | 17.3 | `7a823d` | 3.8 | 20.7 |
| 12 | Mint | abgeleitet | `7fcfa8` | 9.5 | 19.4 | `1e8f44` | 3.8 | 25.0 |
| 13 | Schiefer | abgeleitet | `8a97a8` | 5.9 | 23.0 | `66707c` | 4.6 | 23.8 |
| 14 | Gold | abgeleitet | `d8c060` | 9.7 | 16.5 | `9c8b1c` | 3.1 | 18.7 |
| 15 | Rosé | abgeleitet | `d9a0c8` | 8.2 | 19.2 | `c0589a` | 3.8 | 21.6 |
| 16 | Braun | abgeleitet | `a8795a` | 4.6 | 21.3 | `7d5238` | 6.1 | 18.6 |
