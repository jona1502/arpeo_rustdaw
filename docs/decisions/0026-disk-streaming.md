# 0026 Disk Streaming

Status: Baustein fertig (`crates/io/src/diskstream.rs`), Einbindung offen. Betrifft nur Spur A.

## Kontext

Clips werden heute vollständig dekodiert und als `ClipAudio` im Speicher gehalten (`clip_loader`, `load_audio`). Das ist für kurze Samples richtig und für lange Aufnahmen (Stunden, Mehrspur) zu teuer. ROADMAP M3 verlangt Disk Streaming in einem eigenen Thread.

## Entscheidung

`DiskStream::open(pfad, prefetch)` startet einen Lese Thread je Datei. Er dekodiert Blöcke voraus in einen `rtrb` Ring (verschränktes Stereo, bitgleich zu `load_audio`). Der Audio Thread hält nur den `StreamReader`, dessen `read` nichts als Atomics und Ringzugriff tut (kein Allokieren, keine Sperre, kein Syscall). Ist der Ring leer, liefert `read` weniger Frames und zählt den Unterlauf in einem Atomic.

Suchen läuft über eine Generation. Die Steuerseite ruft `seek`, der Lese Thread springt und veröffentlicht Generation, Ziel und die Zahl der bis dahin geschobenen Samples in einem Seqlock. Der Leser verwirft diese veralteten Samples und liefert bis zur Quittung nichts, es gibt also nie Daten von der alten Position nach einem Sprung.

Nicht enthalten: Resampling (Datei muss die Engine Rate haben, `sample_rate()` zeigt sie) und andere Formate als WAV. Beides kommt vor der Einbindung dazu (`rubato` im Lese Thread, `symphonia` mit Seek).

## Einbindung später

* Der Plan referenziert für lange Dateien statt `ClipAudio` einen Stream. Bereiche behalten Start und Länge in Frames, der Mixer holt pro Block `read`.
* Die Steuerseite (nicht der Audio Thread) öffnet Streams und ruft `seek` bei Transportsprung und Schleife. Ein Stream je Spur und Bereich, der gerade oder bald läuft. Streams außerhalb davon werden geschlossen.
* Ein Unterlauf klingt wie Stille an dieser Stelle. Der Zähler gehört in die Anzeige der Engine Last.
* Der Ring wird beim Öffnen reserviert, im Audio Thread wird nie geöffnet oder verworfen (Verwerfen in den Lade Thread geben, wie bei den anderen Plan Teilen).
* Änderungen an `model` oder `protocol` (z. B. ein Clip Feld "streamen") brauchen beide Spuren und sind nicht Teil dieses Bausteins.
