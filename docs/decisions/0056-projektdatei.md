# 0056 Projektdatei Format (Vorschlag)

Status: Vorschlag, braucht beide Personen.

Ein Song lässt sich bisher nicht speichern. ADR 0051 legt den Projekt Ordner fest, hier geht es um den Inhalt der Projektdatei `*.rustdaw`.

## Entscheidung

### Aufbau

JSON (serde), eingerückt und damit vergleichbar:

```
{
  "format": "arpeo-project",
  "version": 1,
  "project": { ... },            das Project aus model, samt Kennungs Zählern
  "assets": [ {"id", "path"} ],  Datei Tabelle zu den AssetId der Clips
  "inserts": [ {"track", "slot", "effect", "values"} ],  Reglerwerte, track null = Master
  "master_volume_db": 0.0
}
```

`model` bekommt `serde` und den Typ `ProjectDocument` (Projekt, Datei Tabelle, Reglerwerte, Master Lautstärke), dazu das Prüfen und Aufräumen. Das Lesen und Schreiben samt JSON, Version und Pfaden liegt in `app` (`project_file.rs`). Die Oberfläche füllt und liest nur das `ProjectDocument`.

`-inf` dB (stumm) steht als Text `"-inf"`, JSON kennt keine unendlichen Zahlen. Pfade im Projekt Ordner stehen relativ, andere absolut.

### Versionen

* Neue Felder bekommen einen Standardwert, unbekannte Felder werden überlesen. Dafür steigt die Version nicht.
* Die Version steigt nur, wenn sich die Bedeutung vorhandener Felder ändert. Dann kommt ein Schritt in `MIGRATIONS`, der das JSON der alten Version umschreibt.
* Eine neuere Version wird mit eigener Meldung abgelehnt.

Weil unbekannte Felder überlesen werden, verliert ein älteres Programm beim Speichern, was ein neueres in derselben Version ergänzt hat. Vor der ersten Veröffentlichung ist das hingenommen.

### Prüfen beim Laden

* Fehler: doppelte Kennungen, Kreise über Ausgänge und Sends, nicht endliche Zahlen, Positionen über 2^48 Ticks, Kennungen über `u32::MAX / 2`, relative Pfade mit `..`, mehr als 10 Plätze, Dateien über 512 MiB.
* Aufgeräumt und gemeldet: Sends ohne Zielspur (die Oberfläche lässt sie nach dem Löschen einer Spur stehen, damit Undo sie wiederfindet), Ausgänge ohne Bus, Automation ohne Ziel, Reglerwerte ohne Platz, leere Schleife, Noten über 127.
* Ein Clip ohne Eintrag in der Datei Tabelle ist erlaubt, er bleibt stumm.
* Die Kennungs Zähler liegen nach dem Laden über der höchsten benutzten Kennung. Aufnahme Modi der Automation werden zu `Read` (ADR 0040).

Gespeichert wird nur, was sich wieder laden lässt: nicht endliche Zahlen werden vorher neutral, Widersprüche verhindern das Schreiben. Geschrieben wird atomar, die Datei gehört nur dem Nutzer (0600).

## Nachträge zum Inhalt

Alle neuen Felder haben Standardwerte, die Version bleibt, außer bei den Akkorden.

* `project.markers`: Marker (Name, Tick), je Tick höchstens einer. Sie lagen bisher nur in der Zeitleiste, jetzt im Modell und mit Undo.
* `tracks[].input`: Eingangskanäle der Spur, `null` heißt die globale Wahl aus `audio.conf`. Die Aufnahme wertet das Feld noch nicht aus.
* `tracks[].frozen`: eingefrorener Stand (Datei, Hash, Tempo, Länge, Rate), die Datei relativ zum Projekt Ordner. Ein Stand ohne Audio fällt beim Laden weg. Die Oberfläche trägt ihren Sitzungsstand beim Speichern ein (ADR 0043).
* **Version 2:** `project.chords` sind `{id, start, length, chord: {root, kind, bass}}` statt `{at, name}`, dazu `project.keys` (ADR 0042). Der Schritt 1 zu 2 liest die Namen (`project_file/chords_v1.rs`); ein Akkord gilt bis zum nächsten, der letzte einen 4/4 Takt, ein unlesbarer Name wird verworfen und gemeldet.
* `tracks[].take_groups` und `clips[].comp_of` (ADR 0038), `takes[].lead` mit Vorgabe 0.
* `project.pads` und `active_pad` (ADR 0039). Pad Einträge ohne Abschnitt fallen beim Laden weg.
* Audio Clips: `warp` (`source_bpm`, `follow`, `quality`, ADR 0041), Vorgabe `null`. `source_bpm` wird auf 20 bis 400 begrenzt.

* `beat` neben `project`: die Steps der Beat Seite je Zeile, nur Zeilen mit einem Step. Das ist die eine Schleife der Engine und kein Pattern aus ADR 0016. Kommt `Project::patterns`, wird aus `beat` beim Lesen das erste Pattern.

## Folgen

* Jedes neue Feld im Modell braucht einen Standardwert und einen Test, dass Version 1 Dateien weiter laden (`crates/app/tests/fixtures/project_v1.rustdaw`).
* Feld und Varianten Namen im Modell sind jetzt Teil des Dateiformats. Umbenennen braucht `#[serde(alias)]` oder eine Migration.
* Speichern, Speichern unter und Öffnen (ADR 0051) bauen auf `save` und `load` auf. Die Oberfläche kennt dafür nur das Trait `ProjectStore`, die app setzt es um. Backup, Autosave und Wiederherstellung fehlen noch.
