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

* Der Lese Thread rechnet zusätzlich den Resampler (FFT je Einheit) und bei einer Suche eine Vorlauf Einheit mehr (294 Eingabe Frames bei 44,1 auf 48 kHz), im Audio Thread nichts.
* Eine Suche hat bei MP3 und OGG weiter die Kosten aus dem vorigen Nachtrag, jetzt zusätzlich eine Einheit Eingabe Vorlauf.
* Nach einer Suche über das Ende der Datei verhält sich der Strom wie im Format Nachtrag (Ende, keine Daten). Liefert der Dekoder weniger Frames als der Kopf behauptet, rechnet der Resampler Stille nach, die Länge bleibt die des Kopfes.
* Der `StreamReader` ist unverändert, die `no_alloc` Tests des Audio Thread Pfads gelten damit weiter.

## Nachtrag: Pool der Lese Threads und aufgeschobenes Öffnen (Issues 299, 300, 302)

Gebaut ohne Änderung an `model` und `protocol`, ohne neue Abhängigkeit. Betrifft `crates/io` (`streampool.rs`, `diskstream.rs`), in der Engine `playback.rs`, `stream.rs`, `plan.rs` und in der app `stream_source.rs`. Der `StreamReader` und damit der Pfad im Audio Thread sind unverändert (nur Atomics und Ring, kein Wecken, keine Allokation).

**Befund.** Jeder gestreamte Bereich öffnete beim Plan Bau einen eigenen `DiskStream` mit Lese Thread, Datei und Ring von 2 s, und jeder neue Plan öffnete alle neu. Die Engine übergibt beim Tausch zwar die laufenden Ströme an den neuen Plan (gleicher `StreamKey`), aber die frischen waren dann schon geöffnet, gefüllt und kamen mit dem alten Plan zum Verwerfen in den UI Thread zurück, wo jedes `Drop` seinen Thread joinen musste. Gemessen (release, 48 kHz, Last ~14 auf 24 Kernen, 300 Bereiche): 301 Threads und 233 MB je Plan, 62 bis 99 ms Plan Bau, 13 ms Freigabe im UI Thread, 25 % eines Kerns im Leerlauf.

**Pool.** Alle Ströme teilen einen Pool von drei Lese Threads (`arpeo-diskstream-N`, Prozess weit, beim ersten Strom gestartet). Ein Strom ist ein Auftrag (`Job`) im Pool. Jeder Pool Thread geht die Liste reihum durch und liest je Auftrag und Runde höchstens einen Block (2 048 Frames, gleiche Füllschwelle wie vorher). Ein Auftrag, den gerade ein anderer Thread bedient (`try_lock`), wird übersprungen: eine langsame Suche in einer MP3 Datei hält so nur sich selbst auf, nicht alle Ströme eines Threads. Gab eine Runde keine Arbeit, verlängert sich die Wartezeit von 5 auf höchstens 20 ms, ohne Aufträge schläft der Thread, bis ein neuer kommt. Die Wartezeit ist Polling, aber einmal je Pool Thread und nicht je Strom. Weckt die Steuerseite (`DiskStream::seek`, `set_paused`, neuer Auftrag), geht es sofort. Der Audio Thread weckt weiter nie (Syscall verboten), eine Suche des Lesers bemerkt der Pool darum nach höchstens 20 statt 5 ms. Das liegt weit unter dem Vorsprung der Engine (`SEEK_MARGIN` 100 ms) und dem Ring von 2 s. Ein Test (`diskstream_no_alloc`) und die `no_alloc` Tests der Engine gelten unverändert.

**Drop ohne Warten (Issue 300).** `Drop for DiskStream` setzt nur ein Flag, ohne Join und ohne Wecken (bei hunderten Strömen wären das hunderte Syscalls). Der Pool bemerkt es im nächsten Durchgang (höchstens 20 ms), schließt die Datei und gibt Dekoder und Producer Seite des Rings in einem Pool Thread frei. Damit ist auch die Freigabe von Plänen im UI Thread (`reclaim`, `PlanInbox::take`) billig geworden, ein eigener Aufräum Thread für Pläne war nicht nötig (siehe Messung). Der Strom überlebt nie sein `Drop`: wer den Leser noch hält, liest einen Ring, den niemand mehr füllt (Unterläufe, keine Daten).

**Aufgeschobenes Öffnen.** `DiskStream::open_deferred(pfad, prefetch, zielrate, frames)` legt Ring und Auftrag an, öffnet aber die Datei nicht und liest nichts. Der Leser meldet `poll() == false` (eine Suche steht offen, nie quittiert), bis die erste Suche kommt (Steuerseite oder Leser). Erst dann öffnet der Pool die Datei, im Pool Thread. Misslingt das, endet der Strom wie hinter dem Dateiende (Stille), die app prüft beim Anlegen nur, dass die Datei da ist. Ein Strom, den niemand sucht, kostet einen Eintrag im Pool, die Zelle und einen Ring, dessen Seiten das Betriebssystem erst beim Füllen belegt (`rtrb` nutzt `Vec::with_capacity`).

**Wiederverwenden statt neu öffnen.** `open_region` legt jetzt aufgeschobene Ströme an und sucht nicht mehr voraus. Wer zu lesen anfängt, entscheidet die Engine beim Tausch (`hand_over_streams`): die Zellen des neuen Plans werden denen des alten über den `StreamKey` (Datei und Offset) zugeordnet, eine Zelle mit Gegenstück übernimmt den laufenden Strom (Zeigertausch wie bisher), eine ohne Gegenstück (neuer Bereich, anderer Offset, erster Plan) wird auf den Offset ihres Schlüssels gestellt (`StreamCell::start`, `preseek` dorthin, nur Atomics). Die frischen Zellen, die mit dem alten Plan zurückgehen, haben nie gelesen. Damit hängen Threads und gelesener Speicher nur noch an den Strömen des laufenden Plans, nicht an der Zahl der lebenden Pläne (laufend, Schweif, wartend, zurückkommend).

**Zuordnung ohne Grenze (Issue 302).** Die Zuordnung hatte eine Bitmaske in einem `u64` und `.take(64)`: ab 65 gestreamten Bereichen fingen alle weiteren nach jedem Tausch neu an und schwiegen bis zur Quittung, auch Bereiche, die gerade liefen. Jetzt sortiert `Plan::normalize` (Steuerseite, vor dem Senden) `Plan::streams` stabil nach `StreamKey` (Ordnung: Datei, dann Offset), und die Übergabe ist ein Durchgang über zwei sortierte Listen wie das Mischen zweier Listen: linear in der Zahl der Zellen, ohne Grenze, ohne Speicher. Doppelte Schlüssel (dasselbe Material mehrfach) paaren sich der Reihe nach. Ist eine Liste nicht sortiert (ein Plan, der `normalize` umgeht), bleibt eine Zelle frisch und wird gestartet: falsch wird es nie, höchstens ohne Übergabe.

**Messung.** Bench im Scratchpad (nicht im Repo): 50 und 300 Bereiche aus einer Datei mit je eigenem Offset, `build_plan` mit `Source::Stream`, `demo_engine` ohne Audio Gerät, release, Last ~14. Vorher / nachher:

| 300 Bereiche | vorher | nachher |
| --- | --- | --- |
| Threads, ein Plan / drei lebende Pläne | +300 / +900 | +3 / +3 |
| RSS, drei lebende Pläne ohne Engine | +687 MB | +10 MB |
| Plan Bau | 45 bis 99 ms | 2 bis 4 ms |
| Drop dreier Pläne im aufrufenden Thread | 41 ms | 1,2 ms |
| `reclaim` nach einem Wechsel | 12,4 ms | 0,2 ms |
| Spitze bei sechs Wechseln (Threads / RSS) | +600 / +691 MB | +3 / +234 MB |
| Leerlauf, Engine steht | 24,7 % eines Kerns | 0,7 % |

Bei 50 Bereichen: Plan Bau 5,6 auf 0,4 ms, `reclaim` 2,0 auf 0,04 ms, Leerlauf 4,0 auf 0,3 %. Die rund 230 MB bei 300 Bereichen im Lauf sind die Ringe der gespielten Ströme (je 2 s Stereo, 0,77 MB), kein Plan Aufschlag.

**Grenzen.**

* Je gespieltem Strom bleibt der Ring von 2 s. Ein kleinerer Vorrat für Bereiche, die erst in Minuten beginnen, wäre die nächste Stufe (braucht die Position im Strom Bau), ist hier nicht gebaut.
* Drei Pool Threads teilen die Dekodierarbeit: bei hunderten gleichzeitigen Suchen (Sprung im Song mit 300 Bereichen) füllen sie die Ringe reihum, jeder bekommt zuerst einen Block. Auf einem Debug Build mit 70 Strömen dauert das sichtbar länger als mit je einem Thread (die Tests takten das Rendern deshalb im Echtzeit Raster).
* Beim ersten Plan (und für jeden neuen Bereich) startet die Engine alle Zellen ohne Gegenstück beim Tausch, egal wie weit der Bereich von der Position entfernt ist. Bei 300 Bereichen öffnet und füllt der Pool dann alle Dateien und Ringe auf einmal (rund 230 MB). Offen: nur Bereiche nahe der Abspielposition (im Vorlauf) starten und die übrigen erst kurz vor ihrem Beginn. Das braucht eine Prüfung je Block im Audio Thread oder einen Vorlauf von der Steuerseite und ist hier nicht gebaut.
* Ein Panic in einem Auftrag (Dekoder, Resampler, Öffnen einer kaputten Datei) beendet nur diesen Strom (Stille): der Pool Thread fängt ihn ab, gibt den Auftrag frei und liest die anderen weiter.
* Die Freigabe im Pool Thread kann bis zu 20 ms nach dem `Drop` geschehen: Datei und Speicher eines verworfenen Stroms leben so lange weiter.

## Nachtrag: Zelle ohne Suche (Issue 301)

Gebaut ohne Änderung an `model` und `protocol`, ohne neue Abhängigkeit. Betrifft nur `crates/engine` (`plan.rs`, `playback.rs`). Die Struktur `AudioRegion` ist Teil der Engine, nicht von `model` oder `protocol`.

**Befund.** `preseek_streams` (Seek, Sprung am Schleifenende, `SetLoop`) und `mix` suchten die Zelle jedes gestreamten Bereichs linear in `Plan::streams` (`iter_mut().find` über die Kennung). Das kostet im Audio Thread O(Bereiche × Zellen). Der Audit maß einen Block nach Seek bei 2000 Bereichen mit 50 %, bei 4000 mit 198 % des Blockbudgets (Aussetzer). Ohne Seek blieb es bei etwa 2 %, weil `mix` nur die Bereiche unter der Position prüft.

**Index im Bereich.** `AudioRegion::stream_slot: Option<u32>` ist der Index der Zelle in `Plan::streams`. `Plan::normalize` (Steuerseite, vor dem Senden) setzt ihn, nachdem es die Zellen nach `StreamKey` und die Bereiche nach Beginn sortiert hat, über eine sortierte Hilfsliste aus Kennung und Index (Binärsuche je Bereich, Allokation nur auf der Steuerseite). Haben mehrere Zellen dieselbe Kennung, gilt die erste. Im Audio Thread ist der Zugriff `streams.get_mut(slot)`, `stream_cell` prüft zusätzlich, dass die Zelle dort die Kennung des Bereichs hat. `None`, ein Index außer Reichweite und eine fremde Kennung (ein Plan, der `normalize` umgeht) heißen alle: keine Zelle, der Bereich schweigt. Nie ein Panic, nie eine fremde Zelle. Wer einen `AudioRegion` baut, setzt `stream_slot: None`.

**Messung.** Bench im Scratchpad (nicht im Repo): `demo_engine`, 64 Spuren, 128 Frames, 48 kHz, release, gestreamte Bereiche mit Quelle aus dem Speicher, größter Block nach einem Seek (Mittel zweier Läufe, vorher und nachher abwechselnd bei gleicher Last):

| Bereiche | vorher | nachher |
| --- | --- | --- |
| 300 | 7 % | 4 % |
| 1000 | 20 % | 6 % |
| 2000 | 48 % | 8 % |
| 4000 | 173 % | 8 % |

Der Rest ist die feste Arbeit des Blocks (Überblendung, `preseek` je Zelle).

**Grenzen.** `preseek_streams` ist weiter linear in der Zahl der Bereiche, nur nicht mehr quadratisch. Bereiche unter der Position werden in `mix` wie bisher einzeln geprüft.
