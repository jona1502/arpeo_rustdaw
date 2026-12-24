# 0065 Presets von CLAP und aus Dateien

Status: Umgesetzt. Ergänzt [0061](0061-presets-der-plugins.md). Der Nutzer hat die Umsetzung am 24.12.2026 beauftragt. `model` und `protocol` bleiben unverändert.

## Kontext

0061 kennt Presets aus LV2 Bündeln und aus den Programmlisten von VST3. Es fehlten Presets von CLAP und Dateien mit `.vstpreset`.

## Entscheidung

* **CLAP.** Der Host fragt die Fabrik `preset-discovery` in der Datei des Plugins und lädt über `preset-load`. Beides bietet `clack-extensions`, die Crate ist schon dabei. In der Liste stehen nur Presets für dieses Plugin oder ohne Angabe. Fehlt ein Name, gilt der Name der Datei.
* **`.vstpreset`.** Gesucht wird in den Ordnern aus der Beschreibung von VST3 (`~/.vst3/presets`, `/usr/share/vst3/presets`, `/usr/local/share/vst3/presets`), dazu in `presets` neben den Plugins. Ob eine Datei passt, sagt die Kennung in ihr, nicht der Ordner. Die Dateien stehen hinter den Programmen.
* **Grenzen.** Eine Suche folgt Links ohne Schleifen, acht Ebenen tief und über höchstens 50000 Einträge. Eine beschädigte Datei wird abgelehnt, das Plugin sieht sie nie.

## Folgen

* Gesucht wird erst, wenn jemand die Liste öffnet, und zwar im Prozess des Plugins.
* Offen: eigene Presets speichern.
