# 0026 Disk Streaming

Status: Baustein fertig (`crates/io/src/diskstream.rs`), Einbindung in den Plan und weitere Formate siehe Nachträge. Betrifft nur Spur A.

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

## Nachtrag: FLAC, MP3 und OGG

Gebaut ohne Änderung an `model` und `protocol`, ohne neue Abhängigkeit (`symphonia` ist schon da). Betrifft `crates/io` (`symstream.rs`, `diskstream.rs`); die app und die Engine brauchten keine Änderung, der Clip Lader streamt jetzt jede Datei, deren `DiskStream::probe` eine Rate und Länge liefert.

**Dekodieren.** `DiskStream` und `read_span` wählen nach der Endung: `.wav` über `hound` wie bisher, alles andere über `symphonia` (`SymReader`). Das Dekodieren läuft nur im Lese Thread (und in `read_span` auf der Steuerseite), der Audio Thread liest weiter nur aus dem Ring. Die Umrechnung auf Stereo ist `to_stereo` wie im Speicher Lader.

**Suchen.** `SymReader::seek(frame)` sucht mit `SeekMode::Accurate` auf `frame - 4 608` (vier MP3 Frames Vorlauf), setzt den Dekoder zurück und dekodiert und verwirft bis zum Zielframe. Der Vorlauf ist nötig: ohne ihn weichen bei MP3 die ersten rund 1 000 Frames nach einer Suche vom Lader ab (Überlappung der Filterbank, Bit Reservoir), bei OGG gilt dasselbe für den Block Überlapp. Die Position des ersten Pakets nach der Suche kommt aus `pts + trim_start` des Pakets, nicht aus dem angefragten Ziel. Landet die Suche hinter dem Ziel, endet der Strom.

**Gleiche Frames wie im Speicher.** Der Dekoder arbeitet gapless (Standard von `symphonia`), schneidet also Verzögerung und Auffüllung des Encoders ab, im Strom wie im Lader. Frame 0 ist derselbe. Die Tests (`crates/io/tests/stream_formats.rs`, Fixtures mit `ffmpeg`: FLAC 16 Bit, MP3 `libmp3lame` 96 kbit/s, OGG `libvorbis` q2, je vier Sekunden Stereo) belegen für alle drei Formate Bitgleichheit mit `load_audio`: ganzer Durchlauf, Länge, Dateiende, Suchen über Paketgrenzen und kurz vor das Ende, Suche ohne Wecken, `read_span` (auch am Ende gekürzt und dahinter leer) und eine Suche über das Ende hinaus. Zusätzlich ein Raster aus Suchen im Abstand von 997 Frames, ebenfalls bitgleich. Eine Toleranz ist nicht nötig.

**Länge.** Die Länge in Frames kommt aus dem Kopf der Datei (`Track::num_frames`). FLAC (StreamInfo) und OGG (Granule Position) sind exakt, MP3 nur mit Xing/Info Kopf samt LAME Tag (Verzögerung und Auffüllung bekannt). MP3 ohne diesen Kopf hat nur eine aus der Bitrate geschätzte Länge, die vom Lader abweicht: `probe` liefert dort `None`, die Datei bleibt im Speicher. Dasselbe gilt für Dateien ohne Länge im Kopf und für `.wav` Dateien, die `hound` nicht öffnet. Liefert der Dekoder weniger Frames als der Kopf behauptet, endet der Strom früher (Stille am Ende), mehr als behauptet werden nicht gelesen.

**Rate.** (Überholt durch den Nachtrag "Resampling im Strom".) Resampling im Strom war nicht gebaut. Eine Datei, deren Rate von der Engine Rate abweicht, bleibt im Speicher und wird dort mit `rubato` gewandelt (der Clip Lader streamt nur bei gleicher Rate, wie bei WAV). Ein Resampler im Lese Thread bräuchte Zustand über Suchen hinweg (Vorlauf des FFT Filters) und eine Längen Umrechnung, die sample genau mit dem Speicher Lader übereinstimmt (`process_all` rechnet die Filter Verzögerung heraus); das ist ein eigener Schritt.

**Schwelle.** Unverändert `DEFAULT_STREAM_SECONDS` (60 s) für alle Formate.

**Kosten und Grenzen.**

* Jede Suche dekodiert bis zu 4 608 Frames Vorlauf mehr, also vier MP3 Pakete zusätzliche Dekodierarbeit im Lese Thread (im Audio Thread nichts). Der `SeekMode::Accurate` von `symphonia` liest bei MP3 die Frame Köpfe ab dem Dateianfang; gemessen in einer Release Übersetzung dauert eine Suche an Frame 70 000 000 einer 30 Minuten Datei (64 kbit/s) rund 16 ms, bei OGG rund 2 ms. Bei Stunden langen Dateien wächst das linear, ein Seek Index bleibt offen.
* Kaputte Pakete werden wie im Lader übersprungen. Das verschiebt im Lader die Zeit der Folgepakete, im Strom nicht (nach einer Suche gilt die Zeit des Pakets); bei beschädigten Dateien können Strom und Speicher deshalb um die Länge der übersprungenen Pakete auseinanderlaufen.
* Mehrkanal Dateien werden wie im Lader gemischt, mehrere Spuren in einer Datei werden nicht unterstützt (erste Audio Spur).

## Nachtrag: Resampling im Strom

Gebaut ohne Änderung an `model` und `protocol`, ohne neue Abhängigkeit. Betrifft `crates/io` (`streamresample.rs`, `diskstream.rs`) und in der app `clip_loader.rs`, `stream_source.rs`. Der Audio Thread ist unverändert: der `StreamReader` liest weiter nur aus dem Ring, die Engine sieht Frames der Engine Rate.

**Wann gestreamt wird.** Die Rate der Datei ist kein Kriterium mehr. Der Clip Lader streamt jede Datei über der Schwelle (`DEFAULT_STREAM_SECONDS`, in Sekunden der Engine Rate, also an der gewandelten Länge gemessen), deren Kopf `DiskStream::probe_resampled(pfad, engine_rate)` liefert. `StreamInfo` trägt dazu die Engine Rate; `frames` zählt in Frames der Engine Rate. Alle Positionen im Plan (Offset, `seek`, Schleifen Kopf) sind damit schon in der richtigen Einheit, `model` und `protocol` brauchten nichts.

**Resampler.** `DiskStream::open_resampled(pfad, prefetch, zielrate)` setzt im Lese Thread eine `Resampled` Quelle um `Wav` oder `Sym`. Sie benutzt denselben Typ und dieselbe Einstellung wie der Speicher Lader: `rubato::Fft`, Chunk 1 024, Stereo, `FixedSync::Input`. Zuerst wird wie dort auf Stereo gemischt (`to_stereo`), dann gewandelt. Gleiche Rate: keine Wandlung, der Strom ist wie vorher. `DiskStream::sample_rate` und `frames` melden die Zielrate.

**Länge.** `resampled_frames(frames, von, nach)` rechnet `ceil(ratio * frames)` mit dem Verhältnis des Resamplers selbst (`fft_size_out / fft_size_in`), nicht mit `nach / von`: die Rundung in `f64` kann sonst bei glatten Längen um einen Frame abweichen. Das ist die Regel von `process_all`, das der Speicher Lader benutzt. Der Strom liefert genau diese Zahl von Frames, auch die Verzögerung des Filters (`fft_size_out / 2`) wird vorn abgeschnitten wie dort, und hinter dem Ende der Datei rechnet er Stille nach, wie `process_all` es tut. Der Test belegt Längengleichheit mit `load_audio` für 44,1 auf 48, 48 auf 44,1, 44,1 auf 96 und 22,05 auf 48 kHz bei Längen von 1 bis 100 003 Frames (auch unter einem Chunk).

**Zustand und Suchen.** Der FFT Resampler rechnet in Einheiten von `fft_size_in` Frames (bei 44,1 auf 48 kHz 294 auf 320). Eine Einheit hängt nur von ihrer Eingabe und vom Überlapp der Einheit davor ab, und dieser Überlapp wiederum nur von der Eingabe jener Einheit. Das Gedächtnis ist also genau eine Einheit lang. Daraus folgt der Neustart nach einer Suche:

* Zielframe `j` der Ausgabe liegt in der rohen Ausgabe bei `j + fft_size_out / 2`, also in Einheit `u`.
* Der Resampler wird zurückgesetzt und beginnt bei Einheit `u - 1` (Eingabe ab `(u - 1) * fft_size_in`, Quelle sucht dorthin, mit dem Vorlauf der Quelle aus dem Nachtrag "FLAC, MP3 und OGG").
* Die Ausgabe der Vorlauf Einheit (ohne ihren Vorgänger gerechnet) wird verworfen, ebenso der Rest bis `j`. Ab der nächsten Einheit ist sie dieselbe wie im durchgehenden Lauf.

Ohne Suche läuft der Resampler durch, der Zustand bleibt über Lesevorgänge erhalten. Suche auf 0 ist der normale Start (Verzögerung wird verworfen, kein Vorlauf nötig).

**Genauigkeit.** Gemessen und im Test erzwungen (`crates/io/tests/stream_resample.rs`, Toleranz `0.0`): die größte Abweichung zwischen Strom und `load_audio` ist 0, der Strom ist bitgleich, auch nach Suchen. Geprüft für WAV (Stereo und Mono, 44,1 auf 48, 48 auf 44,1, 44,1 auf 96, 96 auf 44,1, 22,05 auf 48 kHz) und für FLAC, MP3 und OGG (Fixtures, 44,1 auf 48 kHz): ganzer Durchlauf, Dateiende (kein Unterlauf), Suchen über Einheits und Blockgrenzen, kurz vor das Ende, auf das Ende und dahinter, ein Raster von Suchen im Abstand von 4 999 Frames, Suche des Lesers ohne Wecken, und sehr kurze Dateien (1 bis 1 025 Frames). Die Bitgleichheit hängt an der Rechnung je Einheit, die nicht vom Chunk Raster abhängt; ändert eine neue `rubato` Version das (z. B. andere Einheiten Größe je Chunk oder ein Zustand über eine Einheit hinaus), fallen die Tests auf, und die Toleranz müsste mit der gemessenen Abweichung eingetragen werden.

**`read_span`.** `read_span_resampled(pfad, zielrate, start, frames)` benutzt dieselbe Quelle (Öffnen, Suchen, Lesen), liefert also exakt, was der Strom ab `start` liefert und was der Speicher Lader an der Stelle hat. Der Schleifen Kopf (ADR 0031) ruft sie mit der Engine Rate auf. Test: Offline Render von Speicher und Strom für FLAC, OGG und eine 44,1 kHz WAV Datei auf 48 kHz, mit Offset und Schleife, nach der Überblendung bitgleich (`stream_source`).

**Kosten und Grenzen.**

* Der Lese Thread rechnet zusätzlich den Resampler (FFT je Einheit) und bei einer Suche eine Vorlauf Einheit mehr (297 Eingabe Frames bei 44,1 auf 48 kHz, wenige hundert), im Audio Thread nichts.
* Eine Suche hat bei MP3 und OGG weiter die Kosten aus dem vorigen Nachtrag, jetzt zusätzlich bis zu zwei Einheiten Eingabe Vorlauf.
* Nach einer Suche über das Ende der Datei verhält sich der Strom wie im Format Nachtrag (Ende, keine Daten). Liefert der Dekoder weniger Frames als der Kopf behauptet, rechnet der Resampler Stille nach, die Länge bleibt die des Kopfes.
* Der `StreamReader` ist unverändert, die `no_alloc` Tests des Audio Thread Pfads gelten damit weiter.
