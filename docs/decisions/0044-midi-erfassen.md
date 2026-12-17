# 0044 MIDI erfassen (Vorschlag)

Status: Vorschlag, Meilenstein M4 "Capture MIDI mit Ringpuffer der letzten Noten". Nur `ui` ändert sich, `model` und `protocol` bleiben unberührt.

## Entscheidung

* **Ring:** Jede live gespielte Note (Ein und Aus) landet in einem Ring im UI Thread der Shell, höchstens 20000 Ereignisse und nichts, was älter als zehn Minuten (Wanduhr) gegenüber dem neuesten Ereignis ist. Der Audio Thread ist nicht beteiligt.
* **Zeitstempel:** Wanduhr in Mikrosekunden, dazu die Songposition in Ticks, solange die Wiedergabe läuft.
* **Quelle heute:** das Tastaturklavier der Piano Roll (Strg+K), es meldet jede Taste als `PianoRollEvent::LiveNote`. Ein MIDI Eingang existiert noch nicht (kein `midir`), er muss später dieselben Ereignisse in den Ring schreiben.
* **Befehl:** `edit.capture_midi` ("MIDI erfassen", Strg+Umschalt+M, Menü Edit). Er nimmt die letzte Phrase: ab der letzten Stille von mindestens zwei Takten zwischen zwei Noten, oder ab dem letzten Rücksprung der Songposition, bis jetzt. Stille zwischen letzter Note und Jetzt zählt nicht.
* **Paarung:** Ein und Aus je Tonhöhe. Ein Aus ohne Ein zählt nicht, ein zweites Ein derselben Tonhöhe beendet die alte Note. Noch gehaltene Noten enden beim Erfassen.
* **Zeit im Clip:** Läuft die Wiedergabe, behalten die Noten ihre Songposition, der Clip beginnt am Taktanfang der ersten Note. Steht der Transport, zählt die Wanduhr: der Clip beginnt am Abspielkopf, die erste Note liegt auf seinem Anfang. Das Tempo ist das des Projekts, bei mindestens acht Noten das aus den Notenbeginnen geschätzte (Achtelraster Passung, 60 bis 200 BPM). Das Projekttempo ändert sich nie. Nichts wird quantisiert.
* **Ziel:** die gewählte MIDI Spur, wenn dort Platz ist, sonst eine neue MIDI Spur. Die Clip Länge sind ganze Takte, mindestens einer.
* **Undo:** ein Schritt (`ImportAudioEdit` mit optionaler neuer Spur und dem Clip). Die Statusmeldung nennt die Notenzahl (und das geschätzte Tempo), ohne Noten "Nichts zu erfassen".

## Offen

* MIDI Eingang über `midir`, sobald ein Gerät unterstützt wird.
* Der Ring wird nicht gespeichert und leert sich beim Beenden.
* Ein Wechsel zwischen Wiedergabe und Stillstand mitten in einer Phrase wertet nur die Ereignisse des aktuellen Modus (Wiedergabe: mit Songposition, Stillstand: alle nach Wanduhr).
* Das Tempo Schätzen kennt nur gleichmäßig gespielte Phrasen, rubato führt zu einem Tempo, das nur ungefähr passt.

## Folgen

Es geht nichts verloren, was man gespielt hat, ohne vorher auf Aufnahme zu drücken. Die Ereignisse der Piano Roll laufen einmal mehr über die Shell, ein späterer MIDI Eingang nutzt denselben Weg.
