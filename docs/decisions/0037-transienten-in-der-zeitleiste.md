# 0037 Transienten in der Zeitleiste (Vorschlag)

Status: Vorschlag, zweiter Teil von "Transienten Erkennung und Audio Quantisierung". Nur `ui` und `app`, `model` und `protocol` bleiben unberührt. Baut auf [0029-transients.md](0029-transients.md) auf.

## Entscheidung

* **Port:** `ui` kennt nur das Trait `TransientDetector` (`detect(path, sensitivity) -> TransientSet { sample_rate, frames }`), die app setzt es mit `decode_mono` und `analysis::detect_transients` um (`AnalysisTransients`, bis zu 600 s je Datei). Wie bei der Tempo Erkennung liest `ui` nie selbst Dateien.
* **Cache:** je Dateipfad und Empfindlichkeitsstufe (20 Stufen, ungefähr gleiche Werte teilen ein Ergebnis) einmal, die Erkennung läuft in einem Hintergrund Task der Song Seite. Gescheiterte Dateien werden nicht erneut versucht.
* **Abbildung:** Material läuft in Originalgeschwindigkeit. Ein Einsatz bei `s` Sekunden der Datei liegt bei `Beginn + (s - Offset)` Sekunden der Zeitleiste, `Offset` in Sekunden wie im Plan Bauer (Anteil von `nominal_ticks` an der Dauer der Datei), danach über die Tempo Karte in Ticks. Sichtbar ist, was zwischen Clip Beginn (einschließlich) und Ende (ausschließlich) liegt. Die Song Seite rechnet je Clip eine Karte `ClipId -> Ticks` und gibt sie der Zeitleiste.
* **Teilen:** an jedem Einsatz strikt im Inneren des Clips, mit der vorhandenen `split_edit` Logik nacheinander (rechter Rest wird der nächste Clip), als ein `GroupClipEdit` (ein Undo Schritt). Danach sind alle Teile gewählt.
* **Quantisieren:** der Beginn jedes gewählten Audio Clips wandert zur nächsten Rasterlinie, `Stärke` 0 bis 100 % (in Zehnerschritten) gewichtet die Strecke. Liegen zwei Teile vorher lückenlos aneinander oder würden sie sich nun überlappen, endet der Vorgänger am neuen Beginn des Nachfolgers, sonst behält er seine Länge. Beginne steigen strikt, Längen sind mindestens ein Tick. Kein Dehnen, `offset` bleibt, der Inhalt wandert mit dem Beginn. Ein `GroupClipEdit` je Aufruf.
* **Einrasten:** bei eingeschalteter Anzeige rasten Clip Beginn und Ende beim Ziehen und der Abspielkopf beim Klick ins Lineal an Einsätzen in 8 Pixeln Reichweite ein, sie schlagen das Raster, Alt schaltet sie ab.
* **Bedienung:** Befehle `view.toggle_transients`, `edit.split_at_transients`, `edit.quantize_audio` (ohne Kürzel) und im Clip Kontextmenü eines Audio Clips die Einträge samt Stellzeilen für Empfindlichkeit und Stärke. Der Zustand gilt je Sitzung und wird nicht gespeichert.

## Offen

* Quantisieren dehnt nicht (Beat Detective mit Zeitdehnung nach [0025-time-stretch.md](0025-time-stretch.md) folgt später).
* Tempo Wechsel zwischen Clip Beginn und Einsatz sind über die Tempo Karte richtig, der Offset einer Datei ohne Import Angaben wird aber ab Tick 0 gerechnet.
* Ein neues Raster oder neue Stärke ändert die Karte nicht, nur die Empfindlichkeit löst eine Erkennung aus.
