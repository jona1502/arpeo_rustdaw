# 0030 Audio Logger und Resampling (Vorschlag)

Status: Vorschlag, M5 "Resampling" (Abschnitt unten) und M4 "Audio Logger, der dauernd die letzten Minuten mitschneidet". Nur Spur A (`app`, `engine` Abgriff) und die Oberfläche, `model` und `protocol` bleiben unberührt. Baut auf dem Master Abgriff aus [0024-graph-in-callback.md](0024-graph-in-callback.md) und der Lautheitsmessung sowie auf [0027-recording.md](0027-recording.md) (Ordner, Clip Anlage) auf.

## Entscheidung

* **Zweiter Abgriff:** Der `TapWriter` der Engine ([`tap.rs`](../../crates/engine/src/tap.rs)) schreibt dieselben Frames in zwei unabhängige, vorab angelegte `rtrb` Ringe. Der erste gehört weiter der Lautheit (`take_master_tap`), der zweite dem Mitschnitt (`take_capture_tap`). Jeder Ring hat seinen eigenen Überlauf Zähler, ein langsamer Mitschnitt kann die Messung nicht stören. Wer den zweiten Abgriff nicht holt, kostet nichts: der Ring läuft voll und es wird nur noch gezählt.
* **Thread und Speicher:** Der Thread `rustdaw-capture` ([`capture.rs`](../../crates/app/src/capture.rs)) leert den Abgriff alle 50 ms in einen Ringpuffer (`History`) aus `f32`, der beim Einschalten einmal in voller Größe angelegt wird. Neue Frames verdrängen die ältesten. Speicher: Minuten mal 60 mal Rate mal 2 mal 4 Byte, bei 5 Minuten, 48 kHz, stereo also rund 115 MB (rund 23 MB je Minute).
* **Opt in:** Der Logger ist aus, solange `audio_log` in `ui.conf` fehlt oder 0 ist, es wird dann kein Ring angelegt. Einschalten im Fenster Einstellungen unter Audio (Aus, 1, 5, 10, 15 Minuten), gemerkt in den UI Einstellungen (`Preferences::audio_log_minutes`), nicht im Modell. Beim Ausschalten gibt der Thread den Speicher frei und verwirft den Abgriff weiter. Eine neue Engine (andere Rate) legt den Ring neu an, der Mitschnitt beginnt von vorn.
* **Sichern:** Der Befehl "Letzte Minuten sichern" (`tools.save_audio_log`, Befehlspalette und Menü Tools) bittet den Thread, den Ring als 32 Bit Float WAV `log-<sekunden>.wav` in den Ordner der Aufnahmen zu schreiben (derselbe wie in 0027). Während des Schreibens leert der Thread den Abgriff weiter in einen Zwischenspeicher und hängt ihn danach an, der Ring der Engine läuft nicht über.
* **Ablage:** Lief die Wiedergabe beim Sichern, legt die Oberfläche die Datei über dieselbe Bearbeitung wie beim Ablegen einer WAV (ein Undo Schritt) als Clip auf eine neue Audio Spur "Audio Log". Der Clip endet an der Songposition beim Sichern, sein Beginn folgt aus der Länge der Datei und der Tempo Karte, nie vor Tick 0. Stand die Wiedergabe, wird nur gesichert und der Pfad in der Statuszeile gezeigt.

## Warum der Audio Thread sicher bleibt

Gegenüber der Lautheit kommt auf dem Audio Thread nur ein zweiter `push_partial_slice` auf einen zweiten Ring fester Größe und ein `fetch_add` auf einem Atomic dazu. Keine Allokation (beide Ringe entstehen im Konstruktor, der Test `render_into_the_master_tap_neither_allocates_nor_frees` deckt beide ab), keine Sperre (wartefrei, ein Erzeuger, ein Verbraucher je Ring), keine Datei, keine Ausgabe, kein Panic. Ring, WAV und Zwischenspeicher gehören dem Thread des Loggers.

## Offen

* **Ausrichtung:** Der Mitschnitt endet am Tick beim Sichern. Latenz der Ausgabe und der Weg durch den Abgriff (bis zu 50 ms) sind nicht ausgeglichen.
* **Mitschnitt über Sprünge:** Der Mitschnitt zeichnet den Ausgang, nicht die Zeitleiste. Hat die Wiedergabe zwischendurch gesprungen, steht der Clip trotzdem als ein durchgehender Block.
* **Dateiformat, 24 Bit und Aufräumen** alter `log-*.wav` Dateien, ein Tastenkürzel, Mitschnitt einzelner Spuren (es gibt keinen Abgriff je Spur).

## Resampling: "Master aufnehmen"

M5 "Resampling, also Aufnahme von Spuren oder Master in neue Spuren". Dieser Schritt deckt den Master ab.

* **Quelle:** Der Befehl "Master aufnehmen (Resampling) ein oder aus" (`record.master_toggle`, Befehlspalette und Menü Tools) schaltet, was die Aufnahme Taste aufnimmt: den Master statt des Eingangs. Der Schalter gilt für die Sitzung und wirkt ab der nächsten Aufnahme. Mit ihm braucht es keine scharfe Spur.
* **Weg:** Der Thread des Loggers nimmt denselben zweiten Abgriff (`take_capture_tap`) wie der Audio Logger. `CaptureCore::start_take` legt über `record::start` denselben Schreiber an wie die Aufnahme vom Eingang (Datei `resample-<sekunden>.wav`, `rustdaw-record` Thread, Ring mit zwei Sekunden), und `step` reicht die Frames des Abgriffs zusätzlich an dessen `InputSink`. Logger und Aufnahme laufen unabhängig, der Logger darf aus sein. Der Thread startet dafür bei Bedarf.
* **Clip:** Nach dem Stopp (Transport Stopp beendet auch diese Aufnahme, wie bei 0027) legt die Oberfläche die Datei über `plan_new_track_clip` (ein Undo Schritt) auf eine neue Audio Spur "Resample", der Clip beginnt an der Startposition der Aufnahme.
* **Latenz:** Der Abgriff liegt am Ausgang der Engine (nach Begrenzer), auf der Zeitleiste der Engine. Eine Ein oder Ausgabe Latenz gibt es auf diesem Weg nicht (`lead_micros` ist 0).
* **Start (Nachtrag, #347):** Die Engine veröffentlicht zum Tick auch die Nummer des Frames im Abgriff, in dem er klingt (`PositionReader::anchor`, die Latenz von Begrenzer und Inserts eingerechnet, [0055](0055-latenzausgleich.md)). Die Oberfläche liest beides bei der Bitte, die Datei beginnt an genau diesem Frame. Was der Capture Thread bis dahin schon abgeholt hat, kommt aus einem Vorlauf von `TAP_FRAMES` ([`take_feed.rs`](../../crates/app/src/take_feed.rs)). Reicht er nicht zurück, wird die Lücke Stille.
* **Audio Thread:** unverändert zum Logger. Der Audio Thread schreibt nur in den zweiten Ring, die WAV schreibt `rustdaw-record`.
* **Spuren als Quelle:** Es gibt keinen Abgriff je Spur, nur Pegel (`MeterWriter`). Ein Abgriff je Spur bräuchte je Spur einen Ring in der Engine und eine Wahl der Quelle, das bleibt für später. Bis dahin: Spur solo schalten und den Master aufnehmen.
* **Offen:** Wechselt die Engine während der Aufnahme (andere Rate), läuft die Datei mit der alten Rate weiter. Der Schalter ist nicht in der Transportleiste sichtbar, nur die Statuszeile meldet ihn.
