# 0011 Seiten Song und Beat

## Kontext

Die Oberfläche bekommt zwei Seiten im Hauptbereich: Song (Arrangement entlang der Zeit) und Beat (das bisherige Step Grid). Ein Umschalter mit den Segmenten SONG und BEAT sitzt oben links in der Kopfleiste, so wie im Entwurf [`songidee1.png`](../design/songidee1.png).

## Entscheidung

* **Logik ohne gpui in `ui::pages`.** `Page` ist ein Enum mit `Song` und `Beat`, `Default` ist `Song`. `toggled` wechselt zur anderen Seite, `label` liefert den Anzeigenamen "SONG" oder "BEAT", `Page::ALL` die Reihenfolge der Segmente. Alles ist ohne Fenster testbar.
* **Die Shell hält die aktive Seite.** Sie besitzt beide Seiten als Entities und zeigt nur die aktive im Hauptbereich. Das Step Grid bleibt Eigentum der Shell, weil Engine Ereignisse und Undo es auch dann nachführen müssen, wenn die Beat Seite verborgen ist. `BeatPage` hängt es nur ein, `step_grid.rs` ist unverändert.
* **Song Seite als Platzhalter.** `SongPage` ist eine leere Fläche im Theme Hintergrund mit einem Hinweis. Der Inhalt kommt mit späteren Aufgaben.
* **Umschalter.** `pages::switcher::view` zeichnet zwei Segmente, das aktive in der Akzentfarbe des Themes. Es gibt noch keine eigenen Farbfelder, die genaue Gestaltung folgt mit den Design Tokens.
* **Drop Fläche bleibt in der Shell.** Das Ablegen von Dateien im Arrangement gilt für beide Seiten, weil die Fläche um die Seite liegt.
* **Befehle.** `view.page_song`, `view.page_beat` und `view.toggle_page` stehen in der Befehlspalette. Neues Kürzel nur `tab` für `view.toggle_page` im Kontext "Shell". Die Palette liegt neben diesem Kontext und wertet Tasten selbst aus, es gibt kein Textfeld im Shell Kontext, und `tab` war nicht belegt.
* **Theme Wechsel** erreicht beide Seiten über `set_theme` in `Shell::toggle_theme`.

## Folgen

* Die aktive Seite wird nicht gespeichert, der Start zeigt immer Song.
* Fokus Navigation mit `tab` ist im Shell Kontext nicht mehr möglich. Kommt später ein Textfeld in den Hauptbereich, muss `tab` dort im eigenen Kontext Vorrang bekommen.
* Das Step Grid läuft unverändert weiter, auch wenn die Song Seite aktiv ist.
