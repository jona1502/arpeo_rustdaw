# 0061 Presets der Plugins

Status: Umgesetzt. Ergänzt [0058](0058-lv2.md) und [0059](0059-vst3.md). Der Nutzer hat die Umsetzung am 24.12.2026 beauftragt. `model` und `protocol` bleiben unverändert.

## Kontext

LV2 Plugins bringen Presets in Bündeln mit, VST3 Plugins in Programmlisten. Ohne sie bleibt nur das Fenster des Plugins, und das bietet sie nicht immer an.

## Entscheidung

* **Eine Liste je Instanz.** Der Host nennt die Namen, geladen wird über die Stelle in der Liste. Höchstens 4096 Presets, Namen bis 120 Zeichen.
* **LV2.** Gesucht wird im Bündel des Plugins, in dessen Nachbarn und in allen Suchordnern, aber nur in Bündeln, deren `manifest.ttl` Presets und das Plugin erwähnt. Die Suche läuft in einer eigenen Welt von `lilv`, damit ein doppelt installiertes Plugin das laufende nicht verdrängt. Eine Bank steht vor dem Namen.
* **VST3.** Ein Parameter mit `kIsProgramChange` wählt aus der Liste an seiner Einheit. Er geht den Weg jedes Reglers.
* **Oberfläche.** Im Effektfenster tauscht eine Schaltfläche die Regler gegen die Liste, ein Klick lädt. Wie Werte im Fenster eines Plugins gehört das nicht ins Undo, der neue Zustand landet im Projekt.

## Folgen

* Welches Preset geladen ist, weiß Arpeo nur bis zum nächsten Start des Plugins.
* Presets von CLAP und Dateien mit `.vstpreset` kamen mit [0065](0065-presets-aus-dateien-und-clap.md). Offen: eigene Presets speichern.
