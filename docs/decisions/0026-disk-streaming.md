# 0026 Disk Streaming

Status: Baustein fertig (`crates/io/src/diskstream.rs`), Einbindung in den Plan siehe Nachtrag. Betrifft nur Spur A.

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

## Nachtrag: Einbindung in den Plan

Gebaut ohne Änderung an `model` und `protocol`.

**Wann gestreamt wird.** Der Clip Lader (`clip_loader`) prüft den Kopf der Datei (`DiskStream::probe`). Eine WAV Datei in der Engine Rate und länger als `DEFAULT_STREAM_SECONDS` (60 s, mit `ClipLoader::set_stream_threshold` änderbar) wird nicht dekodiert, ihr Zustand ist `LoadState::Streamed(StreamInfo)`. Alles andere bleibt wie bisher im Speicher: kurze Dateien, andere Formate (MP3, FLAC, OGG) und WAV mit anderer Rate, denn der Strom kann weder andere Formate suchen noch resamplen. Das ist eine Grenze des Bausteins, keine Dauerlösung. Eine Auswahl "streamen" je Clip fehlt, sie brauchte ein Feld in `model`.

**Quelle im Plan.** `AudioRegion::audio` bleibt `Arc<ClipAudio>`. `ClipAudio::streamed(frames)` ist die zweite Art von `ClipAudio` neben dem Puffer (so ändert sich kein Aufrufer), es trägt nur Länge und Kennung. Der veränderliche Strom ist eine `StreamCell` (Quelle, Puffer, Lese Thread) und liegt in `Plan::streams`; der Bereich findet sie über `ClipAudio::stream_id`. Der Plan ist eine `Box`, die in den Audio Thread wandert, dort hat die Engine `&mut` darauf: keine Sperre, kein `Sync`. `FrameSource` ist ein Trait der Engine (`position`, `ready`, `seek`, `read`); die Engine hängt nicht von `io` ab, die app packt den `StreamReader` in einen Adapter (`stream_source.rs`). Der Strom läuft nur vorwärts, deshalb bekommt **jeder Bereich seinen eigenen Strom**: `build_plan` ruft `Source::open(offset)`, das für einen Puffer den geteilten `Arc` liefert und für eine Datei einen neuen `DiskStream` öffnet, der gleich auf den Offset des Bereichs sucht. Der `DiskStream` (Lese Thread) reist als `keep_alive` in der `StreamCell` und fällt mit dem Plan auf der Steuerseite, nie im Audio Thread.

**Übergabe beim Plan Tausch.** Jede Zelle trägt einen `StreamKey` (Hash des Pfads, Offset der Quelle). Übernimmt die Engine einen neuen Plan, tauscht sie für jede Zelle des neuen Plans mit der ersten freien Zelle des alten Plans mit gleichem Schlüssel den Inhalt (`StreamCell::swap_inner`, ein Zeigertausch, keine Allokation). So läuft der Strom bei einer Bearbeitung ohne Lücke weiter; die frischen Zellen gehen mit dem alten Plan zurück zur Steuerseite. Nur die 64-Frame Überblendung bleibt: der Schweif des alten Plans hat keinen Strom mehr und schweigt, der neue blendet allein ein.

**Mischen.** Der Mixer holt je Block und Bereich genau die Frames dieses Blocks (`StreamCell::fetch`, höchstens `NOTE_BLOCK`) in feste Puffer und lässt dann dieselbe Schleife laufen wie für Speicher Quellen. Offset, Bereichspegel und `RegionFade` wirken damit bitgleich (Test: gleicher Offline Render aus Speicher und Strom, mit Offset und Blenden). Fehlende Frames (Unterlauf, Dateiende) sind Stille an dieser Stelle, der Unterlauf wird im Strom gezählt.

**Position und Suche.** Die Engine kann nicht warten, also fordert sie Suchen selbst an, ohne den Lese Thread zu wecken (`StreamReader::seek` rührt nur Atomics an, der Lese Thread schaut spätestens nach 5 ms nach). Steht der Strom nicht auf der Position, die der Block braucht:

* knapp dahinter (bis 9 600 Frames): lesen und verwerfen, höchstens 1 024 Frames je Block, bis er aufgeholt hat;
* knapp davor (bis 4 800 Frames): Stille, bis die Zeit aufgeholt hat;
* sonst: Suche auf Ziel plus 4 800 Frames (rund 100 ms). Der Vorsprung deckt die Zeit bis zur Quittung ab, der Strom liegt bei ihr voraus statt dahinter. Bis dahin ist der Bereich still, danach klingt er sample genau wie aus dem Speicher.

Während einer Überblendung (Seek, Schleife, Plan Tausch) sucht kein Strom: der Schweif liest weiter vom alten Platz und blendet normal aus, der neue Strom wartet die 64 Frames ab. Eine Suche wartet also höchstens um die Überblendung länger.

**Folgen, bewusst offen.**

* Jeder Seek, jeder Schleifendurchlauf und jedes Songende in einem gestreamten Bereich kostet rund 100 ms Stille am Anfang des Bereichs. Abhilfen: die Steuerseite sucht bei `Seek` und `SetLoop` voraus (sie kennt das Ziel), oder der Schleifenanfang liegt als Kopf im Speicher. Beides folgt, wenn sich die Lücke in der Praxis stört.
* Der Zähler der Unterläufe ist noch nicht in der Anzeige der Engine Last.
