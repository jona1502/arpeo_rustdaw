# 0052 Unterspuren und Ordner Spuren (Vorschlag)

Status: Vorschlag, braucht beide Personen (ändert `model`). Baut auf `Track::output` und `Project::check_output` (Bus Routing) auf. Verwandt mit [0038-takes-und-comping.md](0038-takes-und-comping.md), ersetzt es nicht.

## Problem

Wer Spuren schichtet (zum Beispiel zwei Kicks, Gitarre doppelt), will einen Clip aus einer Spur nach unten ziehen und daraus eine neue Spur machen, die zur ursprünglichen gehört: eingerückt darunter, mit ihr zusammen klappbar, stumm und solo schaltbar und gemeinsam im Pegel regelbar. Heute gibt es nur flache Spuren. Ein Clip lässt sich nur auf eine vorhandene Spur ziehen.

## Entscheidung

### Modell

* `Track` bekommt `parent: Option<TrackId>`. `None` heißt oberste Ebene. Ein älterer Stand ohne die Angabe lädt als oberste Ebene.
* Eine Spur mit mindestens einer Unterspur ist eine Ordner Spur. Sie behält ihre eigenen Clips, ihre Art (Audio, MIDI) und ihren Kanal. Eine eigene `TrackKind` gibt es dafür nicht.
* Die Reihenfolge bleibt `Project::tracks`. Unterspuren stehen immer direkt nach ihrer Eltern Spur und deren übrigen Unterspuren, die Prüfung dafür liegt in `model`.
* Tiefe höchstens 2 Ebenen (Spur, Unterspur, Unter Unterspur). Kein Kreis: eine Spur ist nie ihr eigener Vorfahr, `check_parent` prüft das wie `check_output`.
* Klappzustand ist Sitzungszustand der Oberfläche, kein Projektinhalt.

### Klang

* Eine Unterspur ist eine normale Spur mit eigenem Kanal, Inserts und Sends.
* Ihr Ausgang geht beim Anlegen auf den Ausgang der Eltern Spur (gleiche Summe). So klingt das Schichten sofort wie vorher.
* Gemeinsame Regelung: Stumm und Solo der Eltern Spur wirken auf alle Unterspuren. Der Pegel der Eltern Spur wirkt als VCA artiger Faktor auf die Unterspuren (Summe der Dezibel), ohne ihr Signal umzuleiten. Das braucht in der Engine einen zusätzlichen Faktor pro Spur, keinen neuen Bus.
* Wer die Schicht als Summe bearbeiten will (ein Kompressor über alles), macht die Eltern Spur später zum Bus. Das ist ein eigener Schritt und nicht Teil dieses Vorschlags.

### Bedienung (Spur B)

* Einen Clip nach unten aus der eigenen Zeile auf die Lücke unter der Spur ziehen (oder unter die letzte Unterspur): eine neue Unterspur entsteht, der Clip liegt an derselben Zeit darauf. Name `<Eltern> 2`, `<Eltern> 3`, gleiche Farbe etwas heller, gleiche Art, gleiche Inserts als leere Plätze. Ein Undo Schritt.
* Strg beim Loslassen kopiert den Clip statt ihn zu verschieben.
* Im Spurkopf: Pfeil zum Auf und Zuklappen an der Eltern Spur, Einrückung der Unterspuren. Zugeklappt zeigt die Eltern Zeile die Clips der Unterspuren verkleinert.
* Kontextmenü: „Unterspur anlegen“, „Aus Ordner lösen“ (setzt `parent` auf `None`), „In Spur darüber einhängen“.
* Mixer: Unterspuren stehen rechts neben der Eltern Spur, zugeklappt ausgeblendet.

### Protokoll

* Neue Befehle `SetTrackParent { track, parent }` und das Anlegen einer Spur mit Eltern Spur. Die Engine braucht den Pegel Faktor und Stumm und Solo der Vorfahren, sie berechnet beides beim Bau des Plans.

## Umsetzung

1. `model` und `protocol` (beide Personen): `parent`, Prüfung von Reihenfolge, Tiefe und Kreis, Befehle.
2. Engine (Spur A): Faktor und Stumm und Solo der Vorfahren im Plan.
3. Oberfläche (Spur B): Ziehen nach unten, Einrückung, Klappen, Menü, Mixer.

## Folgen

* Schichten geht mit einer Bewegung und bleibt geordnet.
* Jede Unterspur kostet einen Kanal wie jede Spur.
* Projekte ohne Unterspuren ändern sich nicht.
