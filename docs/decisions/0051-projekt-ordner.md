# 0051 Projekt Ordner (Vorschlag)

Status: Vorschlag, braucht beide Personen. Der Teil mit der Projektdatei hängt an der Serialisierung des Projekts (M7, `model`). Der Teil ohne Projektdatei betrifft nur `app` und `ui`.

## Problem

Aufnahmen, gedehnte und eingefrorene Dateien landen heute in globalen Ordnern unter `~/.local/share/rustdaw/` (`recordings`, `stretched`, `frozen`). Ein Projekt hat keinen eigenen Ordner. Wer ein Lied weitergibt, sichert oder verschiebt, verliert die Dateien oder muss sie suchen. Es gibt keine Sicherungen und keinen festen Ort für herausgegebene Dateien.

## Entscheidung

Jedes Projekt ist ein Ordner mit fester Gliederung:

```
Mein Song/
  Mein Song.rustdaw      Projektdatei
  Audio Files/           alle Audiodateien des Projekts
  Backup/                ältere Stände der Projektdatei
  Bounced Files/         Exporte, Bounces und Stems
```

### Audio Files

* Aufnahmen, gedehnte Clips (ADR 0025), eingefrorene Spuren (ADR 0043) und gerenderte MIDI Erfassungen schreiben hierhin, nicht mehr in die globalen Ordner.
* Ein Import kopiert die Datei standardmäßig hierher. Eine Einstellung erlaubt stattdessen den Verweis auf den Ort der Datei, das Projekt merkt sich dann den absoluten Pfad und zeigt ihn als extern.
* Namen bleiben lesbar: `<Spurname>_<Nummer>.wav` für Aufnahmen, `<Original>_<BPM>bpm.wav` für gedehnte Dateien, `<Spurname>_frozen.wav`. Gleiche Namen bekommen eine laufende Nummer, nie wird überschrieben.
* Die Projektdatei verweist relativ zum Projekt Ordner (`Audio Files/Gitarre_3.wav`). So lässt sich der Ordner verschieben, kopieren und weitergeben.

### Backup

* Vor jedem Speichern wandert der bisherige Stand der Projektdatei als `Mein Song YYYY-MM-DD HH-MM-SS.rustdaw` nach `Backup/`.
* Autosave schreibt alle fünf Minuten, nur bei Änderungen, ebenfalls nach `Backup/` und nie über die Projektdatei.
* Es bleiben die letzten 20 Stände, ältere werden gelöscht. Audiodateien werden nicht gesichert, sie ändern sich nicht (Bearbeitungen sind zerstörungsfrei).
* Nach einem Absturz bietet der Start den neuesten Stand aus `Backup/` an, wenn er jünger als die Projektdatei ist.

### Bounced Files

* Export, Bounce in Place und Stems schreiben hierhin, mit Projektname, Datum und Format im Namen.
* Der Export Dialog schlägt diesen Ordner vor, ein anderer Ort bleibt wählbar.

### Neues, noch nicht gespeichertes Projekt

* Ein neues Projekt bekommt sofort einen Sitzungs Ordner mit derselben Gliederung unter `~/.local/share/rustdaw/unsaved/<Zeitstempel>/`. Aufnahmen haben so vom ersten Moment einen Ort.
* Beim ersten Speichern wählt man Name und Ort. Der Sitzungs Ordner wird dorthin verschoben (bei anderem Dateisystem kopiert und dann gelöscht) und die Verweise zeigen auf den neuen Ort.
* Unbenutzte Sitzungs Ordner ohne Audiodateien löscht der nächste Start. Solche mit Audiodateien bietet er zur Wiederherstellung an.

### Projekt sammeln

* „Projekt sammeln“ (M7) kopiert externe Verweise nach `Audio Files/` und schreibt die Verweise um. Danach ist der Ordner vollständig.

## Umsetzung in zwei Schritten

1. Ohne `model` Änderung (Spur B, `app` und `ui`): ein `ProjectDirs` in `app` mit den drei Unterordnern, Sitzungs Ordner für das ungespeicherte Projekt, Aufnahme, Dehnen, Einfrieren und MIDI Erfassung schreiben nach `Audio Files/` statt in die globalen Ordner. Die globalen Ordner bleiben für alte Dateien lesbar.
2. Mit der Serialisierung (M7, beide Personen): Projektdatei mit relativen Verweisen, Speichern unter, Backup und Autosave, Wiederherstellung, Export nach `Bounced Files/`.

Stand Schritt 1: umgesetzt in `crates/app/src/project_dirs.rs`. `ProjectDirs` mit den drei Unterordnern, Sitzungs Ordner `unsaved/<Zeitstempel>/` beim Start der GUI, Aufnahme, Mitschnitte der Erfassung, Dehnen und Einfrieren schreiben nach `Audio Files/` (die globalen Ordner bleiben nur als Rückfall ohne Sitzung und für alte Dateien, nichts wird verschoben oder gelöscht). Der Start löscht Sitzungen ohne Dateien in `Audio Files/`, die älter als ein Tag sind, nie die laufende und nie solche mit Audio. Die Namen bleiben vorerst `rec-<Sekunden>.wav` mit laufender Nummer, lesbare Namen folgen mit der Spurzuordnung in Schritt 2. Die Wiederherstellung angebotener Sitzungen gehört zu Schritt 2.

Stand Schritt 2: Die Projektdatei selbst (Format, Prüfen, relative Verweise, atomares Speichern) ist umgesetzt, siehe ADR 0056. Neu, Öffnen, Speichern und Speichern unter sind umgesetzt (`crates/app/src/project_store.rs`, `crates/ui/src/shell/project.rs`), mit der Marke "ungespeichert" im Titel, der Frage vor Neu, Öffnen, Demo und Schließen und den zuletzt benutzten Projekten im Menü "File".

* Beim ersten Speichern ziehen die Dateien der Sitzung in den Projekt Ordner: erst verlinken (bei anderem Dateisystem kopieren und vergleichen), dann die Projektdatei schreiben, die alten Orte erst später entfernen, wenn die Wiedergabe den neuen Stand hat. Scheitert etwas, wird das Angelegte wieder entfernt und die alte Datei bleibt.
* "Speichern unter" aus einem Projekt kopiert, das alte Projekt bleibt vollständig.
* Nichts wird überschrieben: gleiche Namen bekommen eine Nummer, über einem fremden oder vorhandenen Projekt wird nachgefragt.
* Fehlt beim Öffnen eine Audiodatei, bleibt ihr Clip stumm im Projekt und die Oberfläche nennt die Datei.
* Während einer Aufnahme lässt sich das Projekt nicht wechseln und nicht erstmals speichern.

Offen: Kopieren beim Import, lesbare Dateinamen, "Projekt sammeln", das Aufräumen verworfener Sitzungen mit Sicherungen, der Zustand eingefrorener Spuren (nach dem Laden laufen sie live; mit `Track::frozen` aus dem erweiterten Modell ist er beim Laden und Speichern noch mit `FrozenTracks` zu verbinden, auch nach verschobenen Pfaden), die Regler fremder Plugins und das Muster der Beat Seite, das nicht im Modell liegt. Der Export nach `Bounced Files/` folgt getrennt.

Stand Sicherungen: umgesetzt in `crates/app/src/backup.rs` und `running.rs`. Vor jedem Speichern geht der bisherige Stand nach `Backup/`, scheitert das, bleibt die alte Datei und das Speichern meldet es. Alle fünf Minuten sichert die Oberfläche einen geänderten Stand, nie über die Projektdatei, ein nie gespeichertes Projekt in seine Sitzung. Je Projektname bleiben 20, aufgeräumt wird nur, was genau `<Name> YYYY-MM-DD HH-MM-SS[-n].rustdaw` heißt (Zeit in UTC). Jeder Lauf führt einen Merker unter `$XDG_DATA_HOME/arpeo/running/`. Bleibt er nach einem Absturz liegen, bietet der nächste Start die neueste Sicherung an, wenn sie jünger als die Projektdatei ist. Die Wiederherstellung gilt als ungespeichert, "Verwerfen" lässt die Sicherung liegen. Sitzungen mit Sicherungen räumt der Start nicht mehr weg.

## Folgen

* Ein Projekt ist ein Ordner, den man kopieren, sichern und weitergeben kann.
* Imports kosten standardmäßig Platz, weil sie kopiert werden.
* Die Pfade der globalen Ordner aus ADR 0025 und 0043 und der Aufnahme sind danach nur noch der Rückfall für alte Dateien.
