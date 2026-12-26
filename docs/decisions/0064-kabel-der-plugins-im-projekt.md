# 0064 Kabel der Plugins im Projekt

Status: Vorgeschlagen. Ergänzt [0063](0063-sidechain-und-ausgaenge.md). Ändert `model` und braucht deshalb die Zustimmung beider Personen. `protocol` bleibt unverändert.

## Kontext

Engine und Host können Sidechain und weitere Ausgänge, es fehlt die Wahl von Quelle und Zielspur.

## Entscheidung

* `PluginRef` bekommt das Feld `cables` mit `sidechain` (eine Spur) und `outputs` (eine Zielspur je weiterem Ausgang). Die Kabel gehören damit zum Plugin und wandern beim Verschieben mit. Ohne Kabel fehlt das Feld in der Datei, ältere Dateien bleiben gültig.
* `Project::check_sidechain` und `check_plugin_output` verhindern Kreise. Ziel eines Ausgangs ist eine Audio Spur oder ein Bus.
* Zeigt ein Kabel auf eine gelöschte Spur, tut es nichts. Undo bringt es mit der Spur zurück.
* Schließt ein später gelegter Ausgang oder Send einen Kreis, geht er vor. Das Kabel wirkt dann nicht, im Fenster steht der Grund daneben.
* Gewählt wird im Effektfenster, jede Wahl ist ein Undo Schritt.
* Der Host schaltet nur ein, was gelegt ist. Das gilt auch beim Export, und die Datei einer einzelnen Spur enthält den Sidechain.
* Eine Spur, an der ein Kabel hängt, lässt sich nicht einfrieren. Als Quelle eines Sidechains geht es.

## Folgen

* Am Master gibt es keine Kabel.
* Die eingebauten Kompressoren und Gates hören im Song weiter nur auf ihre eigene Spur. Die Engine könnte es, das Modell kennt es nur für Plugins.
* Ein älteres Arpeo verliert die Kabel beim Speichern.
* Eingefrorene Spuren mit Plugins aus einer älteren Version laufen nach dem Öffnen wieder live und sind neu einzufrieren, weil ihre Prüfsumme das neue Feld enthält.
