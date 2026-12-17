# Vorschläge zur Zustimmung durch Spur A

Stand 17.12.2026. Alles hier ändert `model` oder `protocol` und braucht deshalb beide Personen (siehe [CLAUDE.md](../../CLAUDE.md)). Die fünf neuen Vorschläge sind ADRs im Status "Vorschlag", jeweils mit Typ Skizzen, Folgen für Engine, Oberfläche und Undo, einem PR Schnitt und offenen Fragen an Spur A. Die Offenen Punkte stehen am Ende jedes ADR. Die Reihenfolge unten ist die vorgeschlagene Priorität.

Zum Zustimmen genügt je ADR: Abschnitt "Entscheidung" lesen, die Fragen unter "Offen" beantworten, im ADR den Status auf "Angenommen" setzen. Danach können beide Spuren am ersten PR Schnitt ("Schrittplan") arbeiten.

## Neue Vorschläge (ADR 0038 bis 0042)

1. **[0041 Tempo Spur und Original Tempo pro Clip](../decisions/0041-tempo-spur-und-original-tempo.md)**: Löst das offene `source_bpm` und stellt "Clip an Tempo anpassen" von neuen Dateien auf einen Cache um. Kleinster Eingriff (`warp: Option<Warp>`, `TempoCurve`), blockiert Zeit Dehnung und Tempo Automation.
2. **[0040 Automation](../decisions/0040-automation.md)**: Größter Hebel für M4, braucht `model` (Lanes), den Plan und einen `protocol` Befehl (`SetLaneOverride`, Version 3). Die Wahl "Kurve im Plan statt Datenstrom" bestimmt auch Plugin Stufe 3, deshalb früh.
3. **[0038 Takes und Comping](../decisions/0038-takes-und-comping.md)**: M3 "Fertig, wenn" hängt daran. Nur `model` (Gruppen und Comp), Wiedergabe über abgeleitete Clips ohne Änderung an Engine und `protocol`.
4. **[0042 Akkord Spur](../decisions/0042-akkord-spur.md)**: Ersetzt den ungenutzten `ChordMark`, kleine Änderung, die Rechnung (ADR 0034 und 0035) ist da. Offene Frage zur Akkord Tabelle (`kind: u8` oder Enum in `model`).
5. **[0039 Arranger Spur und Scratch Pad](../decisions/0039-arranger-spur-und-scratch-pad.md)**: Nutzt die vorhandene, ungenutzte `Section`. Sollte nach Automation und Akkorden kommen, weil Verschieben von Abschnitten beides mitnehmen muss.

## Schon offen und mit beiden zu entscheiden

Aus [docs/status/2026-12-17-nacht.md](../status/2026-12-17-nacht.md), "Weiter offen". Nach Nutzen für die Meilensteine geordnet, Punkte ohne eigenen ADR haben noch keinen Vorschlag.

6. **Umbau nach ADR 0024** (Graph im Callback): Sends, freies Sidechain Routing und Plugin Inserts hängen daran, der Vorschlag liegt seit M2 offen. Steht vor Plugin Stufe 3 und Sidechain Quelle.
7. **Plugin Stufe 3** (ADR 0023): Plugins als Knoten im Graph, Parameter Kennungen für Automation (ADR 0040) kommen von hier.
8. **Kanalwahl pro Spur**: Heute gilt die Eingangswahl global (`audio.conf`), Mehrspur Aufnahme und Takes pro Spur brauchen sie im Modell (ADR 0027, "Offen").
9. **Sidechain Quelle** als Modell Feld am Insert, Voraussetzung für Kompressor und Gate mit externem Eingang (M2).
10. **Patterns und Swing**: Modell Felder für Swing und Pattern Länge, ADR 0016 beschreibt den Rahmen.
11. **Arpeggiator Parameter**: Der Baustein (ADR 0036) hat Parameter, die als Modell Werte der Spur und für Automation gebraucht werden.
12. **MIDI Learn**: Zuordnung Controller zu `ParamId`, braucht Modell oder Protokoll Feld und die Parameter Kennungen aus Automation.
13. **Session View** (M5): Clip Raster und Szenen, erst nach Arranger und Scratch Pad sinnvoll.

## Sonstiges, keine Änderung an `model` und `protocol`

Für die gemeinsame Sitzung, falls Zeit bleibt (aus derselben Liste):

* Master Verstärkung nach dem Limiter bis 2,0: Entscheidung offen.
* CI Abrechnung auf GitHub und Collaborator für den Partner: nötig, damit PRs von beiden laufen.
* Streaming: MP3 ohne Xing oder LAME Kopf bleibt im Speicher, Last des Resamplings im Lese Thread nicht gemessen.
* Zeit Dehnung und Akkord Erkennung nur an synthetischem Material abgestimmt: ein Hörtest mit echtem Material steht aus.
* ROADMAP Häkchen erst nach dem Durchklicken.
