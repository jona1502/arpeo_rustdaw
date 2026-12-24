# 0060 Regler der Tastatur

Status: Umgesetzt. Ergänzt [0045](0045-live-noten-und-midi-eingang.md) und [0057](0057-plugins-im-song.md). Der Nutzer hat die Umsetzung am 24.12.2026 beauftragt. `model` und `protocol` bleiben unverändert.

## Kontext

Der MIDI Eingang verwarf Pitch Rad, Modulationsrad, Pedale und Druck, bevor sie ein Plugin erreichten.

## Entscheidung

* **Ein Ereignis für alle.** `LiveKind::Control { number, value }`: MIDI Controller 0 bis 121, 128 für Druck auf die Tastatur, 129 für das Pitch Rad. Werte bleiben in der Einheit von MIDI (0 bis 127, Pitch 0 bis 16383), damit keine Stufe verloren geht.
* **Derselbe Ring wie die Noten**, von der Engine bis in den Host Prozess, so bleibt die Reihenfolge erhalten. Der Aufbau des geteilten Speichers trägt die Version 5.
* **Je Format.** LV2 bekommt MIDI Nachrichten. CLAP ebenso, wenn sein Eingang MIDI versteht, auch neben eigenen Noten. VST3 kennt keine Regler, dort nennt `IMidiMapping` den Parameter dahinter. Je Block gilt dabei der letzte Wert.
* **Ruhelage.** Wechselt das Ziel oder geht der Eingang weg, stellt der Eingang Pitch, Druck, Modulation und Haltepedal der alten Spur zurück, nach dem Loslassen der Noten.

* **Voller Ring.** Im Bypass bekommt ein Plugin keine Blöcke und holt nichts ab. Ist der Ring voll, merkt sich die DAW je Regler den letzten Wert und reicht ihn nach.

## Folgen

* Das eingebaute Instrument kennt die Regler noch nicht.
* CLAP Plugins, die nur eigene Noten verstehen und kein MIDI, bekommen keine Regler.
* Die Regler wirken live. Im Clip aufgenommen werden sie nicht, das Modell kennt nur Noten. Plugin Regler lassen sich über Spuren der Automation aufzeichnen.
