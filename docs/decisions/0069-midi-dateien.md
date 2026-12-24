# 0069 MIDI Dateien lesen und schreiben

Status: angenommen. Berührt weder `model` noch `protocol`. Neue Bausteine in `io` (`midifile`), `ui` (`song/midi_files`) und `app` (`midi_files`).

Noten kamen bisher nur durch Zeichnen und Aufnehmen in ein Projekt und gar nicht wieder heraus. TECHSTACK ließ offen, welche Bibliothek Standard MIDI Dateien liest.

## Entscheidung

* **Eigene Umsetzung in `io`, keine Bibliothek.** Das Format ist klein und ändert sich nicht mehr. Wir brauchen davon nur Noten, Tempo, Taktart und Namen. Fremde Dateien sind nicht vertrauenswürdig, die Grenzen dafür müssten wir um eine Bibliothek herum trotzdem selbst bauen. So kommt keine Abhängigkeit dazu, die geprüft und gepflegt werden will.
* **Lesen.** Format 0 und 1, Running Status, Note On mit Velocity 0 als Ende, Umrechnung auf 960 Ticks je Viertel. Format 0 wird nach Kanälen in Spuren getrennt. Format 2 und die SMPTE Zeitbasis lehnt der Leser mit einer Meldung ab, ebenso abgeschnittene Dateien.
* **Grenzen.** Höchstens 16 MiB, 200000 Noten, 128 Spuren mit Noten, je 100000 Wechsel von Tempo und Taktart, 200000 Viertel Länge. Jede Längenangabe wird gegen den Rest der Datei geprüft, nach ihr wird nie Speicher angelegt.
* **Schreiben.** Format 1, eine Spur für Name, Tempo und Taktart, dann eine je Instrumentenspur, auch stumme und leere. Rampen im Tempo werden dieselben Stufen, die auch die Engine spielt. Noten enden wie beim Abspielen am Ende ihres Clips. Kanal 10 bleibt frei, weil andere Programme dort ein Schlagzeug erwarten.
* **Import.** Über "MIDI importieren …" im Menü File (ab Takt 1), durch Ablegen in der Song Ansicht oder aus dem Browser. Liegt die Datei auf einer Instrumentenspur, bekommt diese den ersten Clip, jede weitere Spur der Datei wird eine neue Instrumentenspur darunter. Sonst werden alle neue Spuren. Pausen am Anfang der Datei bleiben, der Clip endet am nächsten Taktanfang. Spuren und Tempo sind ein Undo Schritt.
* **Tempo.** Tempo und Taktart der Datei gelten nur, wenn das Projekt leer ist, also ohne Clips, Marker, Akkorde, Abschnitte, Scratch Pads, Automation und eigene Tempo Wechsel. Sonst nennt die Meldung sie. Ein stiller Wechsel würde alles verschieben, was schon liegt. Mit der Taktart der Datei ändert sich das Raster, der Clip beginnt dann auf demselben Takt, auf den er abgelegt wurde.
* **Was fehlt, wird gezählt.** Controller, Pitchbend, Aftertouch, Programmwechsel und SysEx kennt das Modell nicht. Die Meldung nennt ihre Zahl.
* **Schichten.** `io` kennt das Modell nicht und `ui` nicht das Format. `app` übersetzt hinter dem Trait `MidiFiles`. Gelesen und geschrieben wird im Hintergrund.

## Folgen

* Export und Import erhalten Noten, Namen, Tempo und Taktart. Farben, Clip Grenzen, Regler und Effekte stehen nicht in der Datei, je Spur kommt ein Clip zurück.
* Das Format speichert ganze Mikrosekunden je Viertel. Ein Tempo weicht deshalb nach dem Rundlauf um höchstens etwa 0,002 BPM ab.
* Eine Taktart, die mitten im Takt wechselt, kann das Projekt nicht ausdrücken. Sie fehlt und wird gezählt. Tempo außerhalb von 20 bis 400 BPM wird an die Grenze gesetzt.
* Liegen in derselben Ablage Audio und MIDI Dateien, sind es zwei Undo Schritte: zuerst MIDI, mit dem Tempo im leeren Projekt, danach Audio mit diesem Tempo.
* Ein Schlagzeug bleibt nach dem Rundlauf keins: Das Projekt speichert zu einer Spur keinen MIDI Kanal und nicht, ob ihr Instrument ein Schlagzeug ist. Noten von Kanal 10 gehen beim Export auf einen Melodiekanal, die Tonhöhen stimmen. Andere Programme spielen sie mit einem Melodieinstrument, bis man dort Kanal 10 wählt. Am Namen der Spur zu raten wäre unzuverlässig, eine richtige Lösung braucht ein Feld in `model`.
* Während ein Scratch Pad spielt, ist der Song gesperrt, dann geht auch der Import nicht.
* Offen: Export einzelner Spuren oder Clips, Controller und Pitchbend, sobald das Modell sie kennt.
