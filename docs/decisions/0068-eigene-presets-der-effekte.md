# 0068 Eigene Presets der eingebauten Effekte

Status: angenommen. Berührt weder `model` noch `protocol` noch die Projektdatei. Neu sind `fx_presets`, `popup::preset_panel` und die Schnittstelle `EffectPresets` in `ui`, `effect_presets` in `app`.

Wer einen Klang gefunden hat, musste ihn in jedem Projekt neu einstellen. Plugins haben ihre Presets schon, die eingebauten Effekte nicht.

## Entscheidung

* **Eine Datei je Preset.** `$XDG_DATA_HOME/arpeo/presets/<Kurzname>/<Name>.json`, sonst unter `~/.local/share`. Der Dateiname ist der Name. Ein zweites Namensfeld im Inhalt könnte ihm nur widersprechen. Wer Presets weitergeben will, kopiert Dateien.
* **Werte nach Reglername.** Der Inhalt ist JSON mit `format`, `version`, `effekt` (Kurzname) und `werte` (Reglername zu Zahl in der Einheit des Reglers, beim EQ mit dem Band davor). Fehlt ein Regler, gilt seine Vorgabe, unbekannte zählen nicht, jeder Wert kommt in seinen Bereich. Damit sind die Reglernamen Teil des Dateiformats, ein Test hält sie je Effekt eindeutig.
* **Namen.** Schrägstriche und Sonderzeichen werden zu `-`, Steuerzeichen, unsichtbare Zeichen, Richtungszeichen und Punkte am Anfang fallen weg, nach 60 Zeichen ist Schluss. Die Ablage prüft den Namen noch einmal und lehnt ab, was nicht sauber ist.
* **Schreiben und Lesen.** Geschrieben wird mit `private_fs::write_atomic` (0600, Ordner 0700). Dateien anderer Effekte, beschädigte, zu große, neuere und alles, was keine gewöhnliche Datei ist, überspringt die Liste und nennt Datei und Grund. Jeder Zugriff läuft in einem Hintergrund Task der Oberfläche, der Audio Thread ist nicht beteiligt.
* **Laden ist ein Undo Schritt.** Reglerwerte liegen außerhalb des Projekts (ADR 0017). Ein Edit kann deshalb jetzt mit `Edit::insert_values` alle Werte eines Platzes nennen, die Shell setzt sie nach Undo und Redo in Fenster und Engine. Liegt im Platz inzwischen ein anderer Effekt, passiert nichts.
* **Nachfragen.** Überschreiben und Löschen fragen in der Liste nach. Taucht der Name erst beim Speichern auf, etwa durch ein zweites Arpeo, fragt sie ebenfalls.
* **Werkspresets.** Kompressor, EQ, Pre 73, Vintage und Tune bringen einige Startpunkte mit, benannt nach dem Zweck. Bei Tune bleiben Grundton, Tonleiter, Feinstimmung und Stimmlage stehen, sie gehören zum Song.

## Folgen

* Einzelne Reglerbewegungen stehen weiter nicht im Verlauf. Undo nach dem Laden stellt den Stand vor dem Laden her, auch wenn danach noch jemand gedreht hat. "Zurücksetzen" bleibt ohne Undo, der Eintrag "Werkseinstellung" tut dasselbe mit Undo.
* Ein umbenannter Regler macht seinen Wert in alten Presets unwirksam.
* Eine Automation Lane führt ihren Regler auch nach dem Laden. Das Laden selbst wird nicht als Automation aufgenommen.
* Die Werkspresets sind nach Erfahrungswerten eingestellt und noch nicht mit echten Aufnahmen gehört.
* Löschen entfernt die Datei endgültig. Umbenennen geht nur im Dateisystem.
* Mit der Mock Engine liegen Presets nur im Arbeitsspeicher.
