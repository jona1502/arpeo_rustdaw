# 0064 Kabel der Plugins im Projekt

Status: Angenommen, Zustimmung am 24.12.2026. Ergänzt [0063](0063-sidechain-und-ausgaenge.md). Ändert `model`, `protocol` bleibt unverändert.

## Kontext

Engine und Host können Sidechain und weitere Ausgänge, es fehlt die Wahl von Quelle und Zielspur.

## Entscheidung

* `PluginRef` bekommt das Feld `cables` mit `sidechain` (eine Spur) und `outputs` (eine Zielspur je weiterem Ausgang). Die Kabel gehören damit zum Plugin und wandern beim Verschieben mit. Ohne Kabel fehlt das Feld in der Datei, ältere Dateien bleiben gültig.
* `Project::check_sidechain` und `check_plugin_output` verhindern Kreise. Ziel eines Ausgangs ist eine Audio Spur oder ein Bus.
* Zeigt ein Kabel auf eine gelöschte Spur, tut es nichts. Undo bringt es mit der Spur zurück.
* Schließt ein später gelegter Ausgang oder Send einen Kreis, geht er vor. Das Kabel wirkt dann nicht, im Fenster steht der Grund daneben. Es sperrt auch kein anderes Kabel mehr.
* Gewählt wird im Effektfenster, jede Wahl ist ein Undo Schritt.
* Der Host schaltet nur ein, was gelegt ist. Das gilt auch beim Export, und die Datei einer einzelnen Spur enthält den Sidechain. Lehnt ein Plugin seine Kabel ab, spielt es live und im Export ohne sie weiter, der Export meldet es.
* Eine Spur, an der ein Kabel hängt, lässt sich nicht einfrieren. Als Quelle eines Sidechains geht es.

## Folgen

* Am Master gibt es keine Kabel.
* Ein älteres Arpeo verliert die Kabel beim Speichern.
* Eingefrorene Spuren mit Plugins aus einer älteren Version laufen nach dem Öffnen wieder live und sind neu einzufrieren, weil ihre Prüfsumme das neue Feld enthält.

## Nachtrag: Sidechain der eingebauten Dynamik

* `Slot::Plugin` bekommt das Feld `sidechain` (eine Spur) für eingebaute Effekte. Ohne Quelle fehlt es in der Datei. Alte Projekte laden unverändert, ihre eingefrorenen Spuren bleiben gültig, und der Klang bleibt bitgleich.
* Auf eine andere Spur hören Kompressor, Gate und Vintage. Bei den anderen Studio Effekten mit Dynamik bräuchte der Detektor eigene Bänder oder er regelt das Gate der eigenen Stimme mit, das bleibt vorerst so.
* Alles andere gilt wie bei Plugins: Prüfung auf Kreise, gelöschte Spuren, Undo, Latenzausgleich, Export und Einfrieren.
* Die Auswahl "Sidechain" steht in beiden Ansichten unten im Fenster. "Aus" heißt, der Effekt hört auf seine eigene Spur. Eine gesperrte Spur nennt den Grund.
* Beim Umstellen gleitet die Absenkung mit Attack und Release hinüber.
* Das Werkspreset "Pumpen zur Kick" stellt den Kompressor ein. Die Spur mit der Kick wählt man selbst dazu.
* Eine Kette aus Effekten merkt sich die Quelle nicht, sie gehört zum Song.
