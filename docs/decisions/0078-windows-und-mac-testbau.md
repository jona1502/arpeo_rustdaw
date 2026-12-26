# 0078 Testbau für Windows und macOS

Status: Vorschlag. Berührt weder `model` noch `protocol` und bringt keine neue Abhängigkeit.

Die Roadmap führt Windows und macOS unter "Danach". Damit bis dahin nichts dazukommt, was dort nicht baut, soll die CI beide Systeme schon jetzt mitprüfen. Zwei Dinge standen im Weg: die LV2 Bibliotheken (`lilv`, `lv2-sys`) bauen dort nicht, und der Plugin Prozess hängt an Linux (memfd, futex, Prozessgruppen, X11).

## Entscheidung

* **Ein CI Job je System.** `windows` und `macos` prüfen Clippy, Build und Tests des ganzen Workspace mit allen Features. Eine Auslieferung gibt es noch nicht.
* **Fremde Plugins gibt es vorerst nur unter Linux.** Die Abhängigkeiten von `plugins` gelten nur dort. Anderswo ersetzen `client_off.rs` und `scanner_off.rs` die beiden Module mit derselben Schnittstelle. Der Start eines Plugins und der Scan melden einen Fehler, die `app` bleibt ohne Sonderfälle.
* **Gemeinsame Typen stehen getrennt** in `client_types.rs` und `scan_types.rs`, damit es sie nur einmal gibt.
* **Dateirechte.** Neue Ordner und Dateien bekommen 0700 und 0600 nur auf Unix. Unter Windows gelten die Rechte des Nutzerordners. Das Sichern des Ordners nach dem Umbenennen entfällt dort, Windows kennt es nicht.
* **Echtzeit Priorität** über rtkit gibt es nur unter Linux. Anderswo gilt, was cpal und das System vorgeben.

## Folgen

* Neuer Code muss auf drei Systemen bauen. Was nur unter Linux geht, braucht ein `cfg`.
* Tests, die Linux Rechte oder Links brauchen, laufen auf den anderen Systemen nicht.
* Die Referenz Hashes der Engine gelten nur unter Linux, weil `sin` und `exp` anderswo in der letzten Stelle anders runden.
* Arpeo ist damit auf Windows und macOS nicht benutzbar: Ordner für Einstellungen und Projekte, Geräteliste, Tastenkürzel und Plugins fehlen dort noch. Ob ein Prozess noch läuft, erkennt Arpeo nur über `/proc`, ein zweites offenes Fenster gälte dort als Absturz.
