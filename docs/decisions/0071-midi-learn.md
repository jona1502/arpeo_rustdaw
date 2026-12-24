# 0071 MIDI Learn

Status: Umgesetzt. Ergänzt [0045](0045-live-noten-und-midi-eingang.md) und [0060](0060-regler-der-tastatur.md). `model` und `protocol` bleiben unverändert.

## Kontext

Regler am Keyboard oder Pult sollen Regler der Oberfläche führen: Fader und Pan der Spuren, den Master, eingebaute Effekte und Plugins. Offen waren drei Fragen: wie die Werte vom MIDI Thread zur Oberfläche kommen, wann ein Controller führen darf, und wo die Zuweisung steht, ohne das Modell zu ändern.

## Entscheidung

* **Bedienung.** Rechtsklick auf einen Regler bietet "MIDI zuweisen". Ein Hinweis oben nennt den Regler, der Controller (Nummer und Kanal), der sich zuerst deutlich bewegt, wird verbunden. Deutlich sind drei von 127 Stufen seit dem Beginn, so drängt sich ein zitternder Regler nicht vor. Eine Taste gilt mit dem ersten Druck, auch wenn sie immer nur 127 sendet. Escape oder "Abbrechen" beendet das Lernen, ohne dass Escape ein Fenster erreicht. "Zuweisung lösen" steht im selben Menü. Ein Controller führt einen Regler, ein Regler hat einen Controller. Neu gelernt zieht er um, und die Statuszeile sagt es.
* **Weg der Werte.** `ControlSurface` in `app` hat je Kanal und Controller einen festen Platz aus Atomics: letzter Wert, ein Bit "neu" und die Reihenfolge der Bewegung. Der MIDI Thread schreibt, die Oberfläche liest einmal je Bild. Kein Speicher wächst, niemand wartet, und bei Überlauf fehlen nur Zwischenwerte, nie der letzte. Der Audio Thread kommt nicht vor.
* **Instrumente behalten ihre Regler.** Nur zugewiesene Controller (beim Lernen alle) gehen an die Oberfläche statt an das Instrument. Haltepedal, Modulation und Pitch spielen also weiter, solange sie niemand zuweist. War so ein Regler beim Instrument noch verstellt, geht er dort zuerst in Ruhe, sonst hielte das Pedal ewig. Druck und Betriebsarten (120 bis 127) lassen sich nicht lernen.
* **Weiche Übernahme.** Der Regler folgt erst, wenn der Controller seinen Wert trifft oder kreuzt. Bewegt ihn danach etwas anderes (Maus, Undo, Preset), muss der Controller ihn neu abholen. Dasselbe gilt, sobald der Oberfläche Werte entgangen sein können: der Controller gehörte zwischendurch dem Instrument (Spur gelöscht, Undo), er bewegte sich beim Lernen eines anderen, sein Plugin war nicht erreichbar, oder der MIDI Eingang wurde neu verbunden.
* **Wie die Maus.** Pegel und Pan sind je Bewegung ein Undo Schritt, sie endet nach 500 ms Ruhe oder sobald etwas anderes in die Historie geht oder sie liest (Undo, Redo, Sprung im Verlauf). `ShellState` führt die laufenden Bewegungen und hat dafür einen einzigen Weg in die Historie. Der Schritt steht also auch dann vor dem Löschen der Spur, wenn beides sofort aufeinander folgt. Bewegungen an zwei Reglern zugleich sind zwei Schritte. Master, Effekte und Plugins haben auch mit der Maus kein Undo. Die Aufnahme von Automation läuft über dieselbe Stelle wie bei der Maus.
* **Bezug.** Spuren über ihre `TrackId`, Plugins über die Kennung ihrer Instanz, sie wandern beim Verschieben mit. Eingebaute Effekte haben keine eigene Kennung, sie gelten für Platz und Art, wie ihre Automation. Liegt dort etwas anderes, ruht die Zuweisung.
* **Eine Datei je Projekt.** `<Name>.controller.json` liegt neben `<Name>.rustdaw`. Die Ziele sind Kennungen aus dem Projekt, in den Einstellungen des Nutzers träfen sie im nächsten Projekt eine fremde Spur, und beim Kopieren des Ordners auf einen anderen Rechner fehlten sie. Geschrieben wird nur beim Speichern des Projekts, denn die Kennung einer ungespeicherten Spur kann wieder vergeben werden. Eine geänderte Zuweisung macht das Projekt ungespeichert.
* **Kaputte Dateien.** Unlesbar, zu groß oder aus einer neueren Version: keine Zuweisungen und eine Meldung in der Statuszeile. Einzelne unbekannte Einträge fallen weg, der Rest gilt. Die unlesbare Datei bleibt liegen, bis es neue Zuweisungen gibt, und wird auch dann nur umbenannt. Das Projekt öffnet und speichert in jedem Fall.
* **Fremde Dateien.** Speichern ersetzt oder löscht nur eine Datei, die genau das enthält, was dieses Projekt zuletzt las oder schrieb. Liegt beim ersten Speichern oder bei "Speichern unter" schon eine andere da, heißt sie danach `<Name>.controller.alt.json` (mit Nummer, wenn es den Namen gibt), und die Statuszeile sagt es. Liegen lassen ginge nicht: beim nächsten Öffnen träfen ihre Kennungen fremde Spuren.

## Folgen

* Eine feste Zuordnung für alle Projekte (etwa Fader 1 immer auf Spur 1) gibt es nicht, sie wäre eine eigene Funktion mit einem Bezug auf die Position.
* Stimmen beide Personen einer Änderung am Modell zu, kann die Liste in die Projektdatei wandern.
* Die automatische Sicherung enthält die Zuweisungen nicht. Nach einem Absturz gelten die zuletzt gespeicherten.
* Verschiebt jemand einen eingebauten Effekt in einen anderen Platz, folgt die Zuweisung nicht.
* Es gibt einen MIDI Eingang zur Zeit, das Gerät steht deshalb nicht in der Zuweisung.
* Controller mit relativen Werten und die 14 Bit Paare (Controller 32 bis 63 als feine Stufe) werden als einfache Controller mit 128 Stufen gelesen. Relative Regler senden meist nur kleine, gleiche Werte und lassen sich dann gar nicht lernen. Sie brauchen den absoluten Betrieb am Gerät.
* Sends, Schalter der Spur und die Regler im Inspektor des Vollbild Mixers bieten das Menü nicht. Zugewiesene Regler tragen keine Marke, das Menü zeigt den Controller.
