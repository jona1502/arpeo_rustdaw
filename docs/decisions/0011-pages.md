# 0011 Seiten Song und Beat

## Kontext

Die Oberfläche bekommt zwei Seiten im Hauptbereich: Song (Arrangement entlang der Zeit) und Beat (das bisherige Step Grid). Ein Umschalter mit den Segmenten SONG und BEAT sitzt oben links in der Kopfleiste, so wie im Entwurf [`songidee1.png`](../design/songidee1.png).

## Entscheidung

* **Logik ohne gpui in `ui::pages`.** `Page` ist ein Enum mit `Song` und `Beat`, `Default` ist `Song`. `toggled` wechselt zur anderen Seite, `label` liefert den Anzeigenamen "SONG" oder "BEAT", `Page::ALL` die Reihenfolge der Segmente. Alles ist ohne Fenster testbar.
* **Die Shell hält die aktive Seite.** Sie besitzt beide Seiten als Entities und zeigt nur die aktive im Hauptbereich. Das Step Grid bleibt Eigentum der Shell, weil Engine Ereignisse und Undo es auch dann nachführen müssen, wenn die Beat Seite verborgen ist. `BeatPage` hängt es nur ein, `step_grid.rs` ist unverändert.
* **Song Seite als Platzhalter (überholt, siehe Nachtrag Aufbau der Song Seite).** `SongPage` ist eine leere Fläche im Theme Hintergrund mit einem Hinweis. Der Inhalt kommt mit späteren Aufgaben.
* **Umschalter.** `pages::switcher::view` zeichnet zwei Segmente, das aktive in der Akzentfarbe des Themes. Es gibt noch keine eigenen Farbfelder, die genaue Gestaltung folgt mit den Design Tokens.
* **Drop Fläche bleibt in der Shell.** Das Ablegen von Dateien im Arrangement gilt für beide Seiten, weil die Fläche um die Seite liegt.
* **Befehle.** `view.page_song`, `view.page_beat` und `view.toggle_page` stehen in der Befehlspalette. Neues Kürzel nur `tab` für `view.toggle_page` im Kontext "Shell". Die Palette liegt neben diesem Kontext und wertet Tasten selbst aus, es gibt kein Textfeld im Shell Kontext, und `tab` war nicht belegt. Überholt, siehe Nachtrag Tab für den Mixer: heute `ctrl-tab`.
* **Theme Wechsel** erreicht beide Seiten über `set_theme` in `Shell::toggle_theme`.

## Folgen

* Die aktive Seite wird nicht gespeichert, der Start zeigt immer Song.
* Fokus Navigation mit `tab` ist im Shell Kontext nicht mehr möglich. Kommt später ein Textfeld in den Hauptbereich, muss `tab` dort im eigenen Kontext Vorrang bekommen.
* Das Step Grid läuft unverändert weiter, auch wenn die Song Seite aktiv ist.

## Nachtrag Aufbau der Song Seite

Der Platzhalter ist ersetzt, die Song Seite ist jetzt so aufgebaut wie in [`songidee1.png`](../design/songidee1.png).

* **Anordnung.** Oben die Werkzeugleiste (`Toolstrip`, `TOOLSTRIP_H`) über die volle Breite. Darunter links die Spurliste (`TRACK_LIST_W`) und rechts die Zeitleiste (`TimelineView`, füllt den Rest). `SongPage` besitzt beide Ansichten als Entities und abonniert ihre Ereignisse.
* **Bündige Zeilen.** Die Spurliste beginnt mit leerem Platz neben dem Lineal (`RULER_H`) und der Kopfzeile (`TRACK_HEADER_H`), die Zeitleiste hat Lineal und Sektionen in `HEADER_H` (die Akkordleiste ist am 16.12.2026 entfallen, siehe ADR 0010). Beide Summen sind gleich (`const` Prüfung in `song::wiring`), beide Spalten nutzen `TRACK_ROW_H`, ein Test vergleicht die Oberkanten jeder Zeile bei beliebigem Scroll.
* **Ein senkrechter Scroll.** Die Position liegt nur in der Seite (`SharedScroll`). Die Spurliste nutzt nicht mehr gpuis eigenes Scrollen, sondern wird um diese Position verschoben. Mausrad über der Spurliste klemmt mit der Zeitleiste (sie kennt die Höhe des Zeilenbereichs) und setzt die Zeitleiste. Mausrad über der Zeitleiste scrollt sie selbst, `ScrollYChanged` führt die Spurliste nach. Die Spalte, von der die Bewegung kommt, wird nie zurückgestoßen.
* **Projekt.** Die Zeitleiste bekommt nach jeder Änderung (M, S, Rec, neue Spur, Undo, Redo) einen `Arc<Project>` als Kopie, deren Spuren in der Reihenfolge der Spurliste liegen (`list_tracks`: normale Spuren, darunter die Bus Spuren). Zeilen der Spurliste ohne Spur (heute "+ Send Spur", `song::wiring::TRAILING_ROWS`) haben rechts leere Zeilen gleicher Höhe (`TimelineView::set_extra_rows`), damit beide Spalten gleich weit scrollen. Die Kopie kostet einen Klon des Projekts pro Edit, für den UI Thread bei Songgrößen der v1 vertretbar.
* **Abspielkopf.** Die Shell reicht die Engine Ereignisse an die Seite weiter. `Playhead { step }` wird mit `step_to_tick` (ein Step ist ein Sechzehntel) zum Tick, ein gestoppter Transport setzt auf den Songanfang. Das gilt auch, wenn die Beat Seite aktiv ist. Ein Klick ins Lineal (`TimelineEvent::Seek`) setzt nur die Anzeige der Zeitleiste, denn die Engine kennt kein Springen und die Zeitanzeige der Transportleiste liest den Step des Step Grids. Das nächste Engine Ereignis überschreibt den Kopf.
* **Auswahl, Werkzeug, Theme.** `TimelineEvent::Select` merkt sich die Seite (`SongPage::selected`), weiter passiert nichts. Eine Auswahl, die ein Undo entfernt, wird verworfen. Snap und Zoom der Werkzeugleiste gehen an die Zeitleiste, das Werkzeug hat noch keine Wirkung. `set_theme` der Seite reicht das Theme an beide Ansichten weiter.

## Nachtrag flüssiger Abspielkopf

Die Engine meldet `Event::Playhead { step }` nur einmal je Sechzehntel (Step 0 bis 15). Setzte die Oberfläche den Kopf nur dann, spränge er alle 240 Ticks sichtbar. Die Oberfläche rechnet deshalb zwischen den Ereignissen selbst weiter. Das ist ein Übergang, `protocol` bleibt unverändert.

* **`PlayheadClock`.** Reine Logik ohne gpui in `ui::song::playhead`. Sie hält den letzten bestätigten Tick samt Zeitpunkt, das Tempo und ob die Wiedergabe läuft. `now_tick(now)` rechnet linear mit Tempo und `PPQ` weiter. Die Zeit (`Instant`) kommt immer als Parameter, die Uhr liest nie die Systemzeit, die Tests brauchen kein `sleep`.
* **Sanfte Korrektur.** Kommt ein Ereignis, wird die Abweichung zwischen Kopf und Ereignis nicht ausgeglichen, indem der Kopf springt, sondern über mindestens 50 ms abgebaut. Liegt der Kopf vor dem Ereignis, dehnt sich die Dauer so, dass er höchstens auf halbe Geschwindigkeit fällt. Solange die Wiedergabe läuft, geht er nie rückwärts.
* **Harter Sprung.** Bei einer Abweichung ab einem Sechzehntel, bei jedem Rücksprung der Position (Wrap der Schleife von 15 auf 0, Seek) und bei Stop (Tick 0, Uhr steht). Dieselbe Position noch einmal ändert nichts.
* **Obergrenze.** Ohne neues Ereignis läuft der Kopf höchstens bis kurz vor das nächste Sechzehntel und wartet dort, statt über das Ende der Schleife hinauszulaufen.
* **Tempo.** Nur endliche Werte größer 0 zählen, sie werden auf 20 bis 400 geklemmt, alles andere behält das vorige Tempo. Ein Tempowechsel im Lauf ändert nur die Steigung, der Kopf springt nicht.
* **Bildfrequenz.** Die Uhr gehört der `TimelineView`. Deren `render` liest den Kopf aus der Uhr und fordert bei laufender Wiedergabe mit `Window::request_animation_frame` das nächste Bild an. Das ruft nur die Zeitleiste neu auf, nicht die Shell, und folgt der Bildwiederholrate des Fensters statt einem eigenen Timer. Im Stillstand endet die Kette, es gibt keine Animation und kein Dauerneuzeichnen. Ist die Beat Seite aktiv, wird die Zeitleiste nicht gezeichnet, die Uhr läuft über die Ereignisse trotzdem mit, und beim Zurückwechseln steht der Kopf richtig. Pegel Ereignisse zeichnen die Zeitleiste nicht neu.
* **Zeitanzeige.** Die Transportleiste zeigt den Tick der Zeitleiste (`SongPage::playhead_at`) im Raster des Sechzehntels statt den Step des Step Grids. Anzeige und Kopf stimmen so überein. Die Shell zeichnet bei Positions und Transport Ereignissen neu. Ein Seek per Klick ins Lineal bei gestopptem Transport erscheint erst beim nächsten Neuzeichnen der Shell in der Anzeige.
* **Subpixel.** Linie und Dreieck des Kopfes werden mit der Kommazahl gezeichnet, nicht auf ganze Pixel gerundet. Bei größtem Zoom ist ein Tick ein halbes Pixel.

### Grenzen

* Die Uhr schätzt. Die Meldung der Engine hängt um den Poll (16 ms) und den Audio Puffer hinter der hörbaren Position, die Linie ist also nicht sample genau. Der Fehler bleibt bei einem Sechzehntel oder darunter, größere Abweichungen springen.
* Die Länge der Schleife steht nicht in der Uhr. Der Wrap ist nur am Rücksprung der Position erkennbar.

### Saubere Lösung (Spur A, Protokoll Version 2)

Die Engine sollte die Position selbst liefern, mit Sample oder Tick Genauigkeit, also ein Ereignis wie `Event::Position { tick }` oder mit Sample Zähler, in kurzen Abständen, nicht je Sechzehntel. Das ist eine neue Variante und hebt `PROTOCOL_VERSION` auf 2 (siehe 0002), braucht die Zustimmung beider Personen und gehört zu Spur A. `PlayheadClock::on_position` nimmt solche Positionen schon heute an. Die Uhr bleibt dann als Glättung zwischen den Meldungen und gegen Jitter, die Extrapolation wird nur selten gebraucht.

## Nachtrag Songposition

Die Engine spielt nur ein Testmuster von 16 Steps (ein Takt) in einer Endlosschleife und meldet Step 0 bis 15. Der Abspielkopf sprang deshalb auf der Song Seite jeden Takt zurück auf Takt 1, erreichte die Audio Clips weiter rechts nie, und es sah aus, als stoppe die Wiedergabe. `engine` und `protocol` bleiben unverändert (Spur A, das Protokoll braucht die Zustimmung beider Personen). Die Oberfläche rollt die Takt Schleife der Engine deshalb als Übergang selbst auf, bis die Engine eine Songposition meldet.

* **`SongPosition`.** Reiner Typ ohne gpui in `ui::song::playhead`. Ein Wrap von einem höheren auf einen niedrigeren Step, während die Wiedergabe läuft, zählt als ein Takt weiter. Aus (Wraps, Step) wird ein absoluter Tick, 16 Steps sind eine Runde zu `16 * TICKS_PER_STEP` Ticks. Im Stillstand zählen Ereignisse keine Wraps.
* **Songlänge.** `song_length(&Project)`: Ende des letzten Clips über alle Spuren, aufgerundet auf einen ganzen Takt der Tempo Karte (die Taktart zählt), ohne Clips ein Takt, also das alte Verhalten. Die `TimelineView` reicht sie beim Anlegen und bei jedem `set_project` an die Uhr. Erreicht die Position das Songende, beginnt sie wieder bei 0, die ganze Song Schleife.
* **`PlayheadClock`.** Sie rechnet Step Ereignisse über `SongPosition` um, bevor sie sie glättet. Ein Wrap der Engine ist dadurch ein kleiner Schritt nach vorn und löst keinen harten Sprung mehr aus. Hart springt die Uhr nur noch bei einem echten Rücksprung: Songende, Stop und Seek. Das löst die Aussage der Grenzen im Nachtrag flüssiger Abspielkopf ab, nach der die Länge der Schleife nicht in der Uhr steht.
* **Play und Stop.** Stop setzt Position und Wrap Zähler auf 0 zurück. Play beginnt bei 0, weil die Engine ihr Muster bei Step 0 startet, sofern nicht vorher per Seek ein Ziel gesetzt wurde (siehe unten).
* **Seek.** Die Engine kann nicht springen. Ein Klick ins Lineal setzt den Kopf wie bisher hart auf das Ziel und verschiebt zusätzlich die Zuordnung (`SongPosition::rebase`, auf das Sechzehntel abgerundet), sodass die weiteren Step Ereignisse von dort aus weiterlaufen, statt zum alten Takt zurückzuspringen. Im Stillstand legt der Seek den Start des nächsten Play fest. Ein Ziel hinter dem Songende fällt beim nächsten Ereignis in die Schleife zurück.
* **Zeitanzeige.** Sie liest den Kopf der Uhr (`SongPage::playhead_at`) und zeigt damit ohne weitere Änderung die Songposition, in Takten oder als Uhrzeit. Das Step Grid der Beat Seite nutzt weiter den rohen Step der Engine.
* **Taktart.** Das Muster der Engine ist immer 16 Steps lang. Die Songlänge richtet sich nach den Takten der Tempo Karte, die Runden der Engine laufen unabhängig davon durch die Länge. Nur in 4/4 fällt eine Runde auf einen Takt.

### Grenzen

* Die Clips bleiben stumm, denn die Engine kann sie noch nicht abspielen. Der Kopf läuft jetzt über sie, hörbar ist weiterhin nur das Testmuster, das sich in jedem Takt wiederholt.
* Ein Wrap, der zwischen zwei Ereignissen ausfällt (die Runde würde ohne Ereignis durchlaufen), ist nicht erkennbar. Bei einer Meldung je Sechzehntel kommt das nur bei einem langen Stillstand der Oberfläche vor, danach springt die Uhr hart.
* Sobald die Engine die Songposition selbst meldet (siehe Saubere Lösung), entfällt `SongPosition`. `PlayheadClock::on_position` und die Glättung bleiben.

## Nachtrag Spaltenbreiten und einklappbare Spuren

Die Spurliste der Song Seite lässt sich in der Breite ziehen, und jede Spur lässt sich einklappen. Beides ist Zustand der Ansicht in der `SongPage`: es steht nicht in `model`, wird nicht gespeichert und hat keine Undo Schritte. `model` und `protocol` bleiben unverändert.

* **Spaltenbreiten.** Reine Logik ohne gpui in `ui::song::track_layout` (`ColumnWidths`, `BorderDrag`). Greifzonen von 6 px liegen auf den Grenzen TRACK | INSERTS, INSERTS | SENDS und am rechten Rand der Liste. Ziehen einer Spaltengrenze ändert die Spalte links davon, die Liste wird insgesamt breiter oder schmaler. Der rechte Rand ändert die Spalte SENDS. Doppelklick setzt die Spalte der Grenze auf die Standardbreite zurück (211, 234, 211 px).
* **Grenzen.** TRACK mindestens 170 px (Pfeil, Farbe, ein Rest Name, M, S, Rec), INSERTS und SENDS je mindestens 110 px (Titel und Umschalter A-E | F-J), der Zeitleiste bleiben mindestens 200 px. Wird das Fenster kleiner, nimmt die Liste Breite von rechts ab (erst SENDS, dann INSERTS, zuletzt TRACK). Passt beides nicht, gewinnen die Mindestbreiten. Schmale Spalten kürzen den Titel ("INS", "SND") und die Namen der Chips mit einer Ellipse.
* **Zeilenhöhen.** `ui::timeline::rows` hat das Merkmal `RowHeights`: eine Zahl (`f32`) steht für gleich hohe Zeilen, ein `RowLayout` für beliebige Höhen mit `top`, `height` und `index_at`. Die Funktionen in `timeline::geometry`, `input`, `edit`, die Ablage von Dateien und das Ziehen der Spuren rechnen darüber. Die Seite baut mit `track_layout::row_layout` ein einziges `RowLayout` in der Reihenfolge der Spurliste und gibt es der Zeitleiste (`TimelineView::set_rows`). Spurliste, Einfügemarke, Scrollen und Zeitleiste lesen dieselbe Quelle, die Zeilen bleiben bündig.
* **Einklappen.** Jede Spurzeile beginnt mit einem Pfeil (unten aufgeklappt, rechts eingeklappt). Eine eingeklappte Spur ist 28 px statt 54 px hoch, zeigt Pfeil, Farbe, Name und M, S, Rec, die Spalten INSERTS und SENDS zeigen nur die Anzahl ("3 Inserts"). Ihre Clips werden in der niedrigen Zeile gezeichnet. Der Zustand liegt je `TrackId` in `Collapsed` und wird beim Ändern des Projekts um gelöschte Spuren bereinigt. Die Befehle "Alle Spuren einklappen" und "Alle Spuren ausklappen" stehen in der Palette.
* **Grenzen dieser Lösung.** Die Zeilen "+ Spur" und "+ Send Spur" bleiben normal hoch. Die Breiten gelten nur für die laufende Sitzung.

## Nachtrag Schleifenbereich

Der Schalter "Schleife" der Transportleiste (`chrome.looping`) bekommt einen Bereich in der Song Seite. `engine`, `protocol` und `model` bleiben unverändert: der Bereich ist reiner Zustand der Oberfläche, er liegt in der `TimelineView`, wird nicht gespeichert und hat keine Undo Schritte. Mit dem Speichern von Projekten wandert er ins Modell (dann als Teil des Projekts mit Zustimmung beider Personen).

* **Bereich.** Reine Logik ohne gpui in `ui::timeline::looprange`: `LoopRange` (Beginn vor Ende, nie leer), `loop_hit` (Rand links, Rand rechts, Mitte, mit 3 px Fangbreite außerhalb), `LoopDrag` (neu aufziehen, Rand ändern, verschieben) und `default_range`. Alles rastet auf das Raster der Zeitleiste, mit Alt ist es frei. Ein Rand darf über den anderen gezogen werden, dann tauschen sie die Rollen. Ein leerer Bereich wird nicht übernommen, der letzte gültige bleibt.
* **Geste.** Ein einfacher Klick ins Lineal setzt den Abspielkopf (und die Sektionsleiste hat ihre eigenen Gesten). Der Bereich gehört deshalb dem oberen Streifen des Lineals (10 px, `LOOP_STRIP_H`): Ziehen legt ihn an, die Ränder ändern die Länge, die Mitte verschiebt ihn, Doppelklick auf den Bereich löscht ihn, Escape stellt ihn während des Ziehens wieder her. Die Beschriftungen des Lineals liegen darunter und bleiben frei.
* **Darstellung.** Band über die Höhe des Lineals mit kräftigem Streifen und Randgriffen, bei eingeschalteter Schleife zusätzlich eine zarte Tönung mit Randlinien über den Spuren. Bei ausgeschalteter Schleife bleibt nur das gedämpfte graue Band im Lineal.
* **Standardbereich.** Wird die Schleife eingeschaltet, ohne dass ein Bereich existiert, entsteht er aus der Ausdehnung der gewählten Clips, sonst aus den ersten vier Takten.
* **Uhr.** `SongPosition::set_loop` und `PlayheadClock::set_loop` springen am Ende des Bereichs hart auf den Beginn zurück, solange die Schleife eingeschaltet ist. Erkannt wird das Überschreiten des Endes von innen (die Position davor lag im Bereich), ein Seek oder Start hinter dem Ende wrappt nicht. Der Überhang eines Endes mitten in einem Sechzehntel bleibt erhalten, und die Zuordnung der Step Ereignisse wird verschoben, damit die weiteren Steps vom Beginn aus laufen. Die Uhr springt zwischen zwei Ereignissen selbst, damit der Kopf nicht bis zum nächsten Ereignis über das Ende hinausläuft. Ein Bereich über die Songlänge hinaus ist erlaubt. Play beginnt am Beginn des Bereichs, wenn der Kopf außerhalb steht. Ohne Schleife gilt unverändert das Songende.
* **Bedienung.** Die Taste L schaltet die Schleife im Tastaturkontext der Zeitleiste um (`ToggleLoop`, gebunden nur dort, damit sie beim Tippen nicht stört). Die Zeitleiste meldet `TimelineEvent::ToggleLoop`, die Seite `SongEvent::ToggleLoop`, und die Shell schaltet `chrome.looping` um und gibt es mit `SongPage::set_looping` zurück. Der Palettenbefehl "Schleife ein oder aus" (`transport.toggle_loop`) und der Knopf der Transportleiste nehmen denselben Weg.
* **Grenzen.** Die Engine spielt weiter ihr Testmuster, die Schleife wirkt nur auf den Abspielkopf der Oberfläche. Hörbar wird sie erst, wenn die Engine die Clips abspielt und die Songposition selbst führt (siehe Saubere Lösung), dann gehört der Sprung an das Ende des Bereichs in die Engine und `SongPosition::set_loop` entfällt.

## Nachtrag Mitlaufen und Zoom anpassen

Die Zeitleiste folgt dem Abspielkopf und lässt sich auf den Song oder die Auswahl zoomen. Beides ist Zustand der Oberfläche, `model`, `protocol` und `engine` bleiben unverändert.

* **Mitlaufen.** Reine Logik ohne gpui in `ui::timeline::follow` (`Follow`, `follow_target`), die Ansicht ruft sie einmal pro Bild. Standard ist an. Seitenweise: der Ausschnitt steht still, bis der Kopf 90 % der sichtbaren Breite überschreitet, dann steht der Kopf nach dem Sprung bei 10 %. Liegt der Kopf links vom Ausschnitt (Schleifen Wrap, Seek zurück) oder weit rechts (Seek vor), gilt dieselbe Landung bei 10 %, am Songanfang klemmt der Ausschnitt bei Tick 0. Ohne Wiedergabe bewegt sich der Ausschnitt nie.
* **Pause.** Waagrechtes Scrollen von Hand (Rad, Umschalt+Rad) während der Wiedergabe pausiert das Mitlaufen. Es läuft wieder, wenn der Kopf den Ausschnitt verlassen hat und wieder darin erscheint (durch Scrollen oder einen Wrap), wenn die Wiedergabe neu startet oder wenn Mitlaufen aus und wieder an geschaltet wird. Bleibt der Kopf beim Scrollen im Bild, gilt die Pause, bis er es einmal verlassen hat und zurück ist. Zoomen pausiert nicht.
* **Bedienung.** Taste F im Kontext der Zeitleiste, Knopf "Mitlaufen" in der Werkzeugleiste, Palettenbefehl "Mitlaufen ein oder aus" (`view.toggle_follow`). Die Zeitleiste meldet `TimelineEvent::FollowChanged`, die Seite gleicht den Knopf ab.
* **Zoom anpassen.** `ui::timeline::fit`: "Alles zeigen" (Taste Umschalt+Z, `view.fit_all`) füllt die Breite von Tick 0 bis zum Ende des letzten Clips, auf einen Takt aufgerundet und mindestens vier Takte, auch für ein leeres Projekt. "Auswahl zeigen" (Taste Z, `view.fit_selection`) zeigt die gewählten Clips mit 5 % Rand je Seite und mindestens einem Takt Länge, ein sehr kurzer Clip steht dann mittig. Ohne Auswahl zeigt sie den ganzen Song. Beide laufen über `Viewport::zoom_to_fit` und halten damit die Maßstabsgrenzen ein. Beides steht auch als Knöpfe in der Werkzeugleiste und im Menü View.
* **Bestand.** Das Mausrad zoomt mit Strg um den Zeiger (`Viewport::zoom_at` hält den Tick unter dem Zeiger fest, getestet), die Knöpfe Zoom ein und aus zoomen um die Mitte. Beides blieb unverändert.

## Nachtrag Marker

Marker benennen Stellen im Song, springen sie an und dienen als Grenzen für die Schleife. Wie Schleifenbereich und Mitlaufen sind sie reiner Zustand der Oberfläche: `model`, `protocol` und `engine` bleiben unverändert (das Modell kennt keine Marker). Sie liegen in der `TimelineView`, werden nicht gespeichert und sind **nicht rückgängig zu machen**: der `Edit` der Historie erzeugt nur Befehle an die Engine und ändert das `Project`, er kann keinen Zustand der Oberfläche tragen. Mit dem Speichern von Projekten wandern Marker ins Modell (mit Zustimmung beider Personen) und bekommen dann Undo Schritte.

* **Logik.** Ohne gpui in `ui::timeline::markers`: `Markers` (nach Tick sortiert, höchstens ein Marker je Tick, Kennungen werden nicht wiederverwendet), `next_name` ("Marker n" mit der kleinsten freien Zahl), Umbenennen (gekürzt, leer oder unverändert wird abgelehnt), Verschieben auf einen besetzten Tick wird abgelehnt, `prev_before` und `next_after` (echt davor und echt dahinter, an den Rändern `None`), `loop_to_next` (vom Marker bis zum nächsten, beim letzten bis zum Songende, davor `None`), Treffertest `marker_hit` und `drag_target` (Raster der Zeitleiste, mit Alt frei).
* **Darstellung.** Eigene Spur von 14 px (`MARKER_LANE_H`) zwischen den Taktstrichen des Lineals und der Sektionsleiste. Dafür rutscht die Sektionsleiste von y=47 auf y=61, `RULER_H` wächst von 50 auf 64 und `HEADER_H` von 73 auf 87. Der Kopf der Spurliste bleibt 23 px hoch (er ist die Differenz). Die Spur liegt unter dem Streifen des Schleifenbereichs (0 bis 10 px) und unter den Taktzahlen, nichts überdeckt sich. Ein Marker ist eine Stange mit Fähnchen in `accent` und dem Namen. Ein Fähnchen endet 1 px vor der Stange des nächsten Markers, der Name wird dort abgeschnitten.
* **Bedienung.** Taste M setzt einen Marker am Abspielkopf (`AddMarker`, Komma und Punkt springen zum vorigen und nächsten, `PrevMarker`, `NextMarker`), alle drei nur im Tastaturkontext der Zeitleiste, damit sie beim Tippen nicht stören. Klick auf ein Fähnchen setzt den Abspielkopf (beim Loslassen, ein Weg über 3 px macht daraus einen Zug), Ziehen verschiebt auf das Raster (mit Alt frei, Escape stellt wieder her), Doppelklick benennt an Ort und Stelle um (wie Sektionen und Clips), Rechtsklick öffnet das Menü Umbenennen, Löschen, "Loop bis zum nächsten Marker". Das Letzte setzt den Schleifenbereich und schaltet die Schleife ein, falls sie aus ist (über `TimelineEvent::ToggleLoop`, der Schalter liegt bei der Shell). Ein Klick in der Markerspur neben einem Fähnchen setzt weiter den Abspielkopf.
* **Palette.** "Marker setzen" (`marker.add`), "Zum vorigen Marker springen" (`marker.prev`), "Zum nächsten Marker springen" (`marker.next`), Kategorie "Marker", ohne globale Taste. Zum Anspringen meldet die Zeitleiste `TimelineEvent::Seek`, wie ein Klick ins Lineal.
* **Grenzen.** Eine Liste oder ein Auswahlmenü der Marker gibt es nicht. Marker bleiben beim Laden eines anderen Projekts stehen (wie der Schleifenbereich), bis sie mit dem Speichern ins Modell wandern. Die Breite eines Fähnchens kommt aus einer festen Zeichenbreite und nicht aus dem gesetzten Text, bei sehr breiten Zeichen kann ein Name früher abgeschnitten werden.

## Nachtrag Tab für den Mixer

Tab öffnet und schließt jetzt den Mixer, wie es [BEAT-TO-SONG.md](../concepts/BEAT-TO-SONG.md) vorsieht. Der Wechsel zwischen Song und Beat zieht auf Strg+Tab um.

* **Kürzel.** `view.mixer` hat die Tasten `tab` und `f9`, beide lösen `ShowMixer` aus (`bottom_panel::show_tab`: zeigt den Mixer, ist er schon sichtbar, blendet sich das Dock aus). `view.toggle_page` hat `ctrl-tab` (`TogglePage`). Beide Befehle bleiben im Menü View und in der Palette, die Übersicht der Kürzel und das Menü lesen die Tasten aus dem Register. `ctrl-tab` war nirgends belegt.
* **Eingaben.** Die Kontexte `ArrangeInput` und `BrowserFilter` binden `tab` und `ctrl-tab` auf `NoAction`. Die Namensfelder der Spurliste (`TrackRename`) und des Mixers (`MixerRename`) schlucken `TogglePage` und `ShowMixer`, damit Tippen weder den Mixer öffnet noch die Seite wechselt. Damit gehört dem Feld auch F9. Palette, Übersicht, Einstellungen, Audio Einstellungen und der BPM Dialog liegen neben dem Shell Kontext und bekommen Tab nicht.
* **Folge.** Fokus Navigation mit Tab gibt es im Shell Kontext weiterhin nicht.
