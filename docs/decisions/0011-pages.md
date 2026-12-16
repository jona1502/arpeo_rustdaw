# 0011 Seiten Song und Beat

## Kontext

Die Oberfläche bekommt zwei Seiten im Hauptbereich: Song (Arrangement entlang der Zeit) und Beat (das bisherige Step Grid). Ein Umschalter mit den Segmenten SONG und BEAT sitzt oben links in der Kopfleiste, so wie im Entwurf [`songidee1.png`](../design/songidee1.png).

## Entscheidung

* **Logik ohne gpui in `ui::pages`.** `Page` ist ein Enum mit `Song` und `Beat`, `Default` ist `Song`. `toggled` wechselt zur anderen Seite, `label` liefert den Anzeigenamen "SONG" oder "BEAT", `Page::ALL` die Reihenfolge der Segmente. Alles ist ohne Fenster testbar.
* **Die Shell hält die aktive Seite.** Sie besitzt beide Seiten als Entities und zeigt nur die aktive im Hauptbereich. Das Step Grid bleibt Eigentum der Shell, weil Engine Ereignisse und Undo es auch dann nachführen müssen, wenn die Beat Seite verborgen ist. `BeatPage` hängt es nur ein, `step_grid.rs` ist unverändert.
* **Song Seite als Platzhalter (überholt, siehe Nachtrag Aufbau der Song Seite).** `SongPage` ist eine leere Fläche im Theme Hintergrund mit einem Hinweis. Der Inhalt kommt mit späteren Aufgaben.
* **Umschalter.** `pages::switcher::view` zeichnet zwei Segmente, das aktive in der Akzentfarbe des Themes. Es gibt noch keine eigenen Farbfelder, die genaue Gestaltung folgt mit den Design Tokens.
* **Drop Fläche bleibt in der Shell.** Das Ablegen von Dateien im Arrangement gilt für beide Seiten, weil die Fläche um die Seite liegt.
* **Befehle.** `view.page_song`, `view.page_beat` und `view.toggle_page` stehen in der Befehlspalette. Neues Kürzel nur `tab` für `view.toggle_page` im Kontext "Shell". Die Palette liegt neben diesem Kontext und wertet Tasten selbst aus, es gibt kein Textfeld im Shell Kontext, und `tab` war nicht belegt.
* **Theme Wechsel** erreicht beide Seiten über `set_theme` in `Shell::toggle_theme`.

## Folgen

* Die aktive Seite wird nicht gespeichert, der Start zeigt immer Song.
* Fokus Navigation mit `tab` ist im Shell Kontext nicht mehr möglich. Kommt später ein Textfeld in den Hauptbereich, muss `tab` dort im eigenen Kontext Vorrang bekommen.
* Das Step Grid läuft unverändert weiter, auch wenn die Song Seite aktiv ist.

## Nachtrag Aufbau der Song Seite

Der Platzhalter ist ersetzt, die Song Seite ist jetzt so aufgebaut wie in [`songidee1.png`](../design/songidee1.png).

* **Anordnung.** Oben die Werkzeugleiste (`Toolstrip`, `TOOLSTRIP_H`) über die volle Breite. Darunter links die Spurliste (`TRACK_LIST_W`) und rechts die Zeitleiste (`TimelineView`, füllt den Rest). `SongPage` besitzt beide Ansichten als Entities und abonniert ihre Ereignisse.
* **Bündige Zeilen.** Die Spurliste beginnt mit leerem Platz neben dem Lineal (`RULER_H`) und der Kopfzeile (`TRACK_HEADER_H`), die Zeitleiste hat Lineal, Sektionen und Akkorde in `HEADER_H`. Beide Summen sind gleich (`const` Prüfung in `song::wiring`), beide Spalten nutzen `TRACK_ROW_H`, ein Test vergleicht die Oberkanten jeder Zeile bei beliebigem Scroll.
* **Ein senkrechter Scroll.** Die Position liegt nur in der Seite (`SharedScroll`). Die Spurliste nutzt nicht mehr gpuis eigenes Scrollen, sondern wird um diese Position verschoben. Mausrad über der Spurliste klemmt mit der Zeitleiste (sie kennt die Höhe des Zeilenbereichs) und setzt die Zeitleiste. Mausrad über der Zeitleiste scrollt sie selbst, `ScrollYChanged` führt die Spurliste nach. Die Spalte, von der die Bewegung kommt, wird nie zurückgestoßen.
* **Projekt.** Die Zeitleiste bekommt nach jeder Änderung (M, S, Rec, neue Spur, Undo, Redo) einen `Arc<Project>` als Kopie, deren Spuren in der Reihenfolge der Spurliste liegen (`list_tracks`: normale Spuren, darunter die Bus Spuren). Zeilen der Spurliste ohne Spur (heute "+ Send Spur", `song::wiring::TRAILING_ROWS`) haben rechts leere Zeilen gleicher Höhe (`TimelineView::set_extra_rows`), damit beide Spalten gleich weit scrollen. Die Kopie kostet einen Klon des Projekts pro Edit, für den UI Thread bei Songgrößen der v1 vertretbar.
* **Abspielkopf.** Die Shell reicht die Engine Ereignisse an die Seite weiter. `Playhead { step }` wird mit `step_to_tick` (ein Step ist ein Sechzehntel) zum Tick, ein gestoppter Transport setzt auf den Songanfang. Das gilt auch, wenn die Beat Seite aktiv ist. Ein Klick ins Lineal (`TimelineEvent::Seek`) setzt nur die Anzeige der Zeitleiste, denn die Engine kennt kein Springen und die Zeitanzeige der Transportleiste liest den Step des Step Grids. Das nächste Engine Ereignis überschreibt den Kopf.
* **Auswahl, Werkzeug, Theme.** `TimelineEvent::Select` merkt sich die Seite (`SongPage::selected`), weiter passiert nichts. Eine Auswahl, die ein Undo entfernt, wird verworfen. Snap und Zoom der Werkzeugleiste gehen an die Zeitleiste, das Werkzeug hat noch keine Wirkung. `set_theme` der Seite reicht das Theme an beide Ansichten weiter.
