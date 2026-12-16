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
* **Große Ordner.** `read_listing` sammelt nur noch die ersten 500 Einträge in Lesereihenfolge und zählt den Rest, ohne ihn zu speichern. Die Zeile „… N weitere“ bleibt. Der Preis: Bei Ordnern über 500 Einträgen gilt die Sortierung nur für diese erste Auswahl, die Auswahl selbst hängt von der Reihenfolge des Dateisystems ab, und ein Ordner kann unter den weggelassenen liegen. Das Aufklappen bleibt dafür bei riesigen Ordnern schnell, denn es fällt kein Metadatenzugriff und keine Sortierung für den Rest an. Gewählt wurde das gegen die vollständig sortierte Ansicht, weil der Rest ohnehin nicht erreichbar war. Wer einen weggelassenen Eintrag braucht, zieht den Unterordner als Ort in den Browser. Ein Filter über Teilordner ist Sache von Version 2.
