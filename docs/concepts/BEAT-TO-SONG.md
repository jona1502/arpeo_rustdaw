# rustdaw – Beat to Song

Stand: 16.12.2026  
Status: Design- und Funktionskonzept

> Stand der Umsetzung: Song und Beat zeigen vorerst dieselbe Zeitleiste. Änderungen auf Beat gelten auch im Song, "Add to Song" ist deshalb ausgeblendet. Das eigene Beat Arrangement aus den Abschnitten 2, 4 und 7 ist damit zurückgestellt, siehe den letzten Nachtrag in [ADR 0016](../decisions/0016-patterns-channel-rack-playlist.md).

## 1. Leitidee

rustdaw verbindet Beatmaking und professionelle Songproduktion in einem Projekt. Der Nutzer baut einen Beat, fügt ihn direkt in das Song-Arrangement ein und nimmt unmittelbar Gesang oder Instrumente darauf auf.

Es gibt keinen notwendigen Export, Import oder Wechsel in eine andere DAW. Beat und Song greifen auf dieselbe Engine und dasselbe Projektmodell zu.

## 2. Zwei Workspaces

| | Song | Beat |
|---|---|---|
| Zweck | Aufnehmen, arrangieren, schneiden, mischen | Beats bauen, Melodien entwickeln, experimentieren |
| Vorbild für den Workflow | Pro Tools und Logic Pro | FL Studio und Ableton Live |
| Arrangement | Hauptarrangement des Songs | Eigenständige kreative Werkbank |
| Schwerpunkt | Audioeditor, Takes, Comping, Inserts und Sends | Channel Rack, Step Sequencer, Piano Roll, Patterns, Clip Launcher |
| Bedienung | Gemeinsame Transportleiste und Komponenten | Gemeinsame Transportleiste und Komponenten |

Beide Workspaces besitzen ein Arrangement. Der Beat-Workspace ist ein eigener Experimentierbereich: Änderungen an der Anordnung dort verändern nicht ungefragt das Song-Arrangement.

Der SONG/BEAT-Umschalter ermöglicht den unmittelbaren Wechsel. Beide Workspaces bleiben Teil desselben Projekts.

Die visuelle Gestaltung ist eigenständig und orientiert sich an einem minimalistischen, nativen GPUI-Layout.

## 3. Kernworkflow

1. Im Beat-Workspace Drum-Patterns, Bass, Melodien und Akkorde erstellen.
2. Einen Pattern-Clip, mehrere Clips, eine Spur, eine Gruppe oder einen ganzen Beat-Abschnitt auswählen.
3. **Add to Song** ausführen oder die Inhalte aus dem Beat Pool in das Song-Arrangement ziehen.
4. Eine Zielposition festlegen; standardmäßig am Song-Abspielcursor, passend zum aktiven Snap-Raster.
5. In den Song-Workspace wechseln. Der Beat ist dort direkt abspielbar.
6. Eine Vocal- oder Instrumentenspur anlegen, den Eingang und das Monitoring einstellen und aufnehmen.
7. Bei Bedarf zum Beat-Workspace zurückkehren, neue Ideen entwickeln und weitere Inhalte ergänzen.

Der Nutzer soll vom gebauten Beat zur ersten Vocal-Aufnahme gelangen, ohne eine Datei exportieren, neu importieren oder manuell Effekte nachbauen zu müssen.

## 4. Add to Song

Die Übertragung ist eine bewusste Projektoperation, kein Datei-Export.

| Aktion | Verhalten |
|---|---|
| Add as Linked Pattern | Verknüpften MIDI-/Pattern-Clip in das Song-Arrangement einsetzen. Änderungen am gemeinsamen Pattern sind in beiden Workspaces sichtbar. |
| Add as Independent Pattern | Eigenständige Kopie erzeugen; Änderungen an der Kopie betreffen das Original nicht. |
| Make Unique | Einen vorhandenen verknüpften Clip in eine unabhängige Kopie umwandeln. |
| Add as Audio | Inhalt nicht destruktiv als Audio rendern und in den Song einfügen. Die ursprüngliche Beat-Idee bleibt erhalten. |
| Add Track / Group | Ausgewählte Spuren samt Instrumenten, Inserts, Sends, Automation und relevanten Routing-Beziehungen übernehmen. |
| Add Section | Einen zusammenhängenden Abschnitt mit relativen Clip-Positionen in das Song-Arrangement einfügen. |
| Record Session to Song | Gespielte Clip- und Szenenwechsel als Arrangement aufzeichnen. |

Empfohlener Standard: Add as Linked Pattern, weil die musikalische Idee weiterentwickelt werden kann. Make Unique ist unmittelbar verfügbar.

Wichtig: Verknüpft wird der Pattern-Inhalt, nicht die Clip-Position im anderen Arrangement. Verschieben, Kürzen oder Entfernen eines Song-Clips verändert nicht automatisch dessen Platzierung im Beat-Arrangement.

Bei einer Gruppenübernahme müssen gemeinsame Busse und Send-Ziele korrekt zugeordnet werden. Fehlende Ziele werden nach Bestätigung angelegt. Bestehende Spuren sollen nicht unbemerkt dupliziert oder überschrieben werden.

## 5. Beat Pool

Im Song-Workspace gibt es einen einklappbaren Beat Pool.

Er enthält:

- Patterns und MIDI-Clips
- Audio-Clips und gerenderte Beats
- Beat-Abschnitte
- gespeicherte Spurgruppen

Funktionen:

- Suche und Filter
- Vorhören
- Drag & Drop an die gewünschte Songposition
- Add to Song über Kontextmenü
- Kennzeichnung verknüpfter und unabhängiger Inhalte

Der Pool ist eine Ansicht auf vorhandene Projektressourcen und keine zweite Kopie der Audiodateien.

## 6. Gemeinsame Funktionen und UI

In beiden Workspaces verfügbar:

- gemeinsamer Transport mit Tempo, Taktart, Metronom und Aufnahme
- automatische BPM-Erkennung, Warp, Quantisierung und Groove
- Piano Roll, Audioeditor, Automation und Browser
- Audio- und MIDI-Aufnahme einschließlich Capture MIDI
- Instrumente, Inserts, Sends, Sidechain, Mixer und Routing
- Undo und Redo

Die Audio-Statusanzeige (Backend, Sample-Rate, Puffergröße und CPU) befindet sich oben rechts in der Titelleiste. Eine zusätzliche untere Statusleiste ist nicht notwendig.

Tab öffnet und schließt den Mixer in beiden Workspaces. Der Nutzer kann zwischen angedocktem Mixer und bildschirmfüllendem Mixer wählen.

In Song stehen Inserts und Sends in separaten, einblendbaren Spalten unmittelbar neben den Spuren. In Beat stehen dieselben Funktionen bereit, können aber standardmäßig ausgeblendet sein, um Platz für Pattern-Editoren zu schaffen.

## 7. Projektmodell und technische Umsetzung

Anschluss an [TECHSTACK.md](../project/TECHSTACK.md) und [ROADMAP.md](../project/ROADMAP.md):

- Ein Projekt, eine Audio-Engine, ein gemeinsamer Audio-Graph.
- Zwei Arrangement-Dokumente im Projekt: Song und Beat.
- Gemeinsame Ressourcen mit stabilen IDs für Patterns, Clips, Audioquellen, Instrumente, Parameter, Plugins, Tracks und Busse.
- Arrangement-Platzierungen besitzen eigene IDs, Zeitpositionen und Längen.
- Verknüpfte Pattern-Clips referenzieren denselben Pattern-Inhalt. Unabhängige Kopien erhalten neue IDs.
- Das Song-Arrangement und das Beat-Arrangement speichern ihre eigenen Platzierungen und Ansichtspositionen.
- Workspace-Layout, Auswahl, Zoom und Scrollposition werden separat gespeichert.
- Die UI baut Befehle gegen model und protocol; engine bleibt unabhängig von GPUI.
- Änderungen an Graph, Plugin-Zustand und Routing werden außerhalb des Audio-Threads vorbereitet und sicher übernommen.
- Audio-Bounce läuft im Worker-Pool, nicht im Echtzeit-Thread.
- Add to Song wird als eine nachvollziehbare Undo/Redo-Transaktion umgesetzt; eine fehlgeschlagene Übernahme hinterlässt kein halbfertiges Arrangement.

### Tempo und Wiedergabe

Vorgeschlagener Standard für die erste Version:

- Ein gemeinsames Projekttempo und eine gemeinsame Tempo-Map.
- Importierte Loops können automatisch analysiert und bei aktivem Warp an das Projekttempo angepasst werden.
- Ein Tempo-Vorschlag verändert bestehende Song-Aufnahmen nicht ungefragt.
- Der Transport spielt das aktive Arrangement ab. Der Wechsel während laufender Aufnahme darf die Aufnahme nicht unbeabsichtigt unterbrechen.
- Unabhängige Beat-Tempi oder gleichzeitige Wiedergabe beider Arrangements bleiben mögliche spätere Erweiterungen.

## 8. Akzeptanzkriterien

- [ ] Ein vollständiger Drum- und Bass-Beat lässt sich in Beat erstellen.
- [ ] Add to Song fügt ihn an der vorgesehenen Songposition ein.
- [ ] Die eingefügten Clips klingen mit korrektem Timing, Instrumenten und Effekten.
- [ ] Eine Vocal-Spur kann direkt darauf aufnehmen, ohne Export oder Projektwechsel.
- [ ] Änderungen an der Beat-Anordnung verschieben keine Song-Clips.
- [ ] Verknüpfte Pattern-Inhalte aktualisieren sich wie vorgesehen.
- [ ] Make Unique trennt die Kopie korrekt.
- [ ] Bounce erzeugt einen korrekt ausgerichteten Audio-Clip und erhält die Quelle.
- [ ] Bei Gruppenübernahme bleiben benötigte Routing-Beziehungen funktionsfähig.
- [ ] Undo entfernt die komplette Einfügeoperation; Redo stellt sie wieder her.
- [ ] Projekt speichern, schließen und erneut öffnen erhält beide Arrangements und alle Verknüpfungen.
- [ ] Offline-Rendering-Test prüft Klang, Pegel und Timing der übernommenen Clips.
- [ ] Integrationstests prüfen, dass Workspace-Wechsel und Übernahme keine Audioaussetzer oder ungewollte Änderungen erzeugen.

## 9. Einordnung in die Roadmap

| Meilenstein | Relevanter Umfang |
|---|---|
| M1 – Fundament | Workspace-Shell, gemeinsames Datenmodell, IDs, Undo/Redo und Mock Engine |
| M2 – Beat Maker | Beat-Arrangement, Patterns, Channel Rack, Piano Roll und erste Add-to-Song-Übernahme |
| M3 – Audio Recorder | Song-Arrangement, direkte Aufnahme, Monitoring, Takes und Latenzkompensation |
| M4 – Song Builder | Beat Pool, Abschnitte, Make Unique, Automation und Tempo-Map |
| M5 – Live und Racks | Szenen, Clip Launcher und Session-Aufnahme ins Song-Arrangement |
| M6 – Mixer | Vollständige Gruppenübernahme mit Sends, Bussen, Plugins und Latenzausgleich |
| M7 – Beta | Speichern/Laden, Rückwärtskompatibilität, End-to-End-Tests und Workflow-Polish |

Die genaue Priorisierung der erweiterten Übernahmearten ist ein Vorschlag. Der Kernworkflow **Beat bauen → Add to Song → direkt darauf aufnehmen** ist das zentrale Ziel.
