# 0015 Browser Version 1

## Kontext

M2 Spur B verlangt einen Browser mit Dateien, Vorhören und Ziehen in den Channel Rack. Der Browser listete bisher nur Audio Dateien, die vom Desktop abgelegt wurden (ADR 0008). Man konnte keine Ordner durchsuchen. Der Channel Rack existiert noch nicht, und Vorhören braucht die Engine.

## Entscheidung

* **Orte und Baum.** `browser::tree` enthält die Logik ohne gpui. Orte sind `$HOME`, der Musikordner (`XDG_MUSIC_DIR` mit führendem `$HOME`, sonst `~/Musik` oder `~/Music`, nur wenn vorhanden) und jeder Ordner, der auf den Browser fällt. Keine neue Abhängigkeit, die Umgebung wird mit `std::env` gelesen.
* **Lazy Aufklappen.** Ein Ordner wird erst beim Klick auf den Pfeil gelesen, auf dem UI Thread. Zuklappen vergisst den Inhalt samt aufgeklappten Unterordnern, Aufklappen liest neu und zeigt damit den aktuellen Stand.
* **Was erscheint.** Ordner und Audio Dateien (`dnd::is_audio_path`), Ordner zuerst, dann nach Name ohne Rücksicht auf Groß und Kleinschreibung. Versteckte Einträge (Punkt am Anfang) fehlen. Pro Ordner höchstens 500 Einträge, der Rest erscheint als Zeile „… N weitere“. Ein nicht lesbarer Ordner zeigt eine gedämpfte Zeile „nicht lesbar“, es gibt keinen Panic.
* **Abgelegt bleibt.** Die Liste der abgelegten Dateien steht als Abschnitt „Abgelegt“ über den Orten.
* **Ziehen in die Zeitleiste.** Eine Datei aus dem Baum trägt dieselbe `DragPayload::Files` wie eine abgelegte. Die Zeitleiste nimmt sie über den vorhandenen Drop Pfad an (`on_drop_files`), es entsteht derselbe Clip wie beim Ablegen vom Desktop.
* **Kein Filterfeld.** Suche und Tags gehören zu Browser Version 2. (Ein einfacher Namensfilter kam später, siehe Nachtrag.)
* **Keine Änderung an `model` und `protocol`.**

## Abgrenzung zu Spur A

* Vorhören braucht die Engine (Wiedergabe einer Datei außerhalb des Projekts) und ist nicht Teil dieser Entscheidung.
* Ziehen in den Channel Rack folgt, sobald es den Channel Rack gibt. Bis dahin ist die Zeitleiste das Ziel.

## Folgen

* Ein sehr großer Ordner wird beim Aufklappen komplett gelesen, bevor auf 500 Einträge gekürzt wird. Das ist auf dem UI Thread spürbar, aber bis dahin unkritisch.
* Orte aus Drops gelten nur für die laufende Sitzung.
* Der Baum ist nicht per Screenshot geprüft.

## Nachtrag: Filter, Tastatur und große Ordner

* **Namensfilter.** Ein Feld oben im Browser filtert ohne Rücksicht auf Groß und Kleinschreibung nach Namen. „Abgelegt“ filtert nach Dateiname. Im Baum bleibt eine Datei, wenn ihr Name trifft, und ein Ordner, wenn er selbst trifft oder ein bereits geladener Eintrag darunter. Zugeklappte Ordner werden beim Filtern nicht gelesen, ihr Inhalt wird also nicht gefunden, bis man sie aufklappt. Hinweiszeilen entfallen beim Filtern. Escape leert den Filter. Tags und Suche über Ordner hinweg bleiben Browser Version 2.
* **Tastatur.** Mit Fokus im Browser bewegen Pfeil hoch und runter die markierte Zeile, Pfeil rechts klappt einen Ordner auf oder geht hinein, Pfeil links klappt zu oder geht zum übergeordneten Ordner, Enter schaltet einen Ordner um. Tippen füllt den Filter, Leertaste und Tab bleiben dabei Text.
* **Große Ordner.** `read_listing` liest den Dateityp aus dem Verzeichniseintrag statt mit einem eigenen Zugriff pro Datei und folgt nur Verknüpfungen. Es liest alle Einträge, sortiert sie und kürzt erst dann auf 500, die Zeile „… N weitere“ bleibt. Ordner stehen damit auch in sehr großen Ordnern immer oben. Ein früheres Abbrechen nach 500 Einträgen wurde verworfen, weil dann Ordner unter den weggelassenen liegen könnten.

## Nachtrag: Favoriten

* **Orte aus Drops bleiben.** Ein Ordner, der auf den Browser fällt, wird ein Favorit und überlebt den Neustart. Das ersetzt die Aussage „Orte aus Drops gelten nur für die laufende Sitzung“ weiter oben. Home und Musikordner bleiben feste Orte, sie sind keine Favoriten und lassen sich nicht entfernen.
* **Speichern.** Die Liste steht in `ui.conf` als eine Zeile `favorite=<Pfad>` je Eintrag (siehe ADR 0018, Nachtrag) und wird über `Preferences::favorites` und `set_favorites` gelesen und geschrieben. Die Shell reicht den Speicher beim Start an den Browser weiter, `ui` greift weiter nicht auf Dateien zu. Pfade mit Zeilenumbruch, relative Pfade, Pfade ohne UTF-8 und solche mit Leerraum am Rand lassen sich nicht sicher in einer Zeile ablegen und werden nicht als Favorit angenommen.
* **Menü.** Rechtsklick auf einen beliebigen Ordner im Baum bietet „Zu Favoriten hinzufügen“, Rechtsklick auf einen Favoriten (Wurzel) „Aus Favoriten entfernen“. Home, Musikordner, ein schon vorhandener Favorit als Unterordner, Dateien und Hinweiszeilen bieten kein Menü. Escape oder ein Klick daneben schließt es.
* **Fehlende Ordner.** Ein Favorit, den es auf der Platte nicht mehr gibt, bleibt in der Liste, gedämpft und mit „(fehlt)“, klappt nicht auf und lässt sich entfernen. Geprüft wird beim Start und nach jeder Änderung der Liste, nicht laufend.
* **Reihenfolge.** Erst Home und Musik, dann die Favoriten in der Reihenfolge, in der sie hinzukamen. Ein Favorit, der gleich einem festen Ort ist, erscheint nur einmal.
* **Offen.** Welche Ordner aufgeklappt waren, wird nicht gemerkt. Die Meldung nach einem Drop heißt weiter „Ordner als Ort hinzugefügt“.
* Die Logik ohne gpui steht in `browser::favorites`, `TreeState::set_places` tauscht die Wurzeln und behält offene Ordner unter bleibenden Orten.

