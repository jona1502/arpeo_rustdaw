# 0027 Aufnahme vom Eingang (Vorschlag)

Status: Vorschlag, erster Schritt von M3 "Aufnahme mit Eingangswahl". Nur Spur A (`app`) und die Oberfläche, `model` und `protocol` bleiben unberührt. Baut auf [0013-audio-settings.md](0013-audio-settings.md) (Eingabegerät) und [0019-clip-playback.md](0019-clip-playback.md) (Clips) auf.

## Entscheidung

* **Eingang:** Beim Start der Aufnahme öffnet der Stream Host ([`stream_host::open_input`](../../crates/app/src/stream_host.rs)) einen cpal Eingabestream auf dem Gerät aus `audio.conf` (`input`). Gewählt wird wie beim Ausgang über `route_of`, also Systemstandard, PipeWire Knoten oder ALSA Name. Die Rate ist die der Engine, wenn das Gerät sie kann, sonst die des Geräts. Der Stream gehört dem Thread des Hosts (`Slot::set_input`), beim Stopp wird er dort fallen gelassen.
* **Audio Thread:** Der Eingabe Callback ruft nur `InputSink::push`. Das schreibt in einen vorab angelegten `rtrb` Ring (`f32`, interleaved), ohne Allokation, Sperre, Datei, Ausgabe oder Panic. Passt ein Block nicht mehr hinein, wird der Rest verworfen und in einem `AtomicU64` gezählt. Der Callback wartet nie.
* **Schreiber:** Ein eigener Thread (`rustdaw-record`) leert den Ring und schreibt eine WAV mit 32 Bit Float (`hound`). Bei leerem Ring schläft er 5 ms. Nach einem Schreibfehler leert er weiter und verwirft, der Fehler kommt beim Beenden. `Recording::finish` setzt das Stopp Flag, der Schreiber leert den Rest und schließt die Datei.
* **Ort:** `$XDG_DATA_HOME/rustdaw/recordings/`, sonst `~/.local/share/rustdaw/recordings/`, Name `rec-<unix sekunden>.wav` (bei Kollision `-2`, `-3`). Ein Projekt Ordner ist noch nicht gewählt, es gibt keine Projektdatei, an die sich die Aufnahme binden ließe. Das ist beim Speichern von Projekten neu zu entscheiden.
* **Ablauf:** Die Aufnahme Taste der Transportleiste schaltet über `EngineLink::start_recording` und `stop_recording`. Sie nimmt nur auf, wenn mindestens eine Audio Spur scharf ist (`rec_arm`, Knopf "r" im Mixer), und startet die Wiedergabe, wenn sie steht. Die Engine Brücke (`record_port`) führt Öffnen, Stoppen und Schließen im Thread des Stream Hosts aus, die Oberfläche holt fertige Aufnahmen mit `take_recordings` ab. Transport Stop beendet auch die Aufnahme.
* **Startposition:** Der Tick aus dem `PositionReader`, gelesen vom ersten Eingabe Callback (`PositionReader::try_read`, ein Versuch ohne Warten, nur Atomics, Ergebnis in `StartMark`). Gelingt das Lesen nicht, gilt der Tick beim Start Auftrag. Nach dem Stopp legt die Oberfläche auf jeder Spur mit `rec_arm` über dieselbe Bearbeitung wie beim Ablegen einer WAV (ein Undo Schritt) einen Clip an diesem Tick an. `rec_arm` wird nur gelesen.

## Warum der Audio Thread sicher bleibt

Der Callback ruft `write_chunk_uninit` und `fill_from_iter` auf einem Ring fester Größe und `fetch_add` auf einem Atomic. Es gibt keine Allokation (der Ring entsteht vor dem Start), keine Sperre (wartefrei, ein Erzeuger, ein Verbraucher), keine Datei und keine Ausgabe. Ein langsamer Schreiber oder volle Platte kostet Samples, nie Zeit im Callback.

## Offen

* **Monitoring** ist da, mit Grenzen: "I" im Mixer (nur an scharfen Spuren, reiner Oberflächen Zustand, kein Modell, kein Undo, nicht gespeichert) legt den Eingang in den Bus der Plan Spur, also durch Inserts und Fader. Er läuft über einen zweiten `rtrb` Ring (`engine::monitor`), Drift verwirft die ältesten Frames, ein leerer Ring hält das letzte Frame, alles gezählt (`MonitorControl::stats`, noch nicht angezeigt). Ein Eingabestream läuft solange, wie eine Spur mitgehört wird (auch ohne Aufnahme), er geht beim Start der Aufnahme in deren Stream über. Offen: Eingang nur in Stereo (Kanal 1 und 2, Mono auf beide Seiten), keine Kanalwahl je Spur, kein Mithören, wenn die Rate des Eingabegeräts von der der Engine abweicht, Anzeige der Zähler, und die Latenz ist die der beiden Puffer, nicht kleiner.
* **Latenzausgleich** ist da, aber ohne Messung am Gerät: Eingabe Latenz ist die Zeit zwischen Erfassen und Callback laut cpal Zeitstempel (`None` zählt 0), Ausgabe Latenz ist der Puffer des Ausgabestreams plus Begrenzer der Engine. Der Clip beginnt um die Summe früher (nicht vor Tick 0). Offen bleibt eine echte Schleifenmessung (Loopback) für Treiber, die falsche Zeitstempel melden.
* **Punch In und Out**, Takes, Mehrspur Aufnahme mit Kanalzuordnung (heute dieselbe Datei für alle scharfen Spuren, alle Kanäle des Geräts).
* **Fehler des Eingabestreams** setzen im Fehler Callback nur ein Flag. Die Aufnahme meldet es in der Statuszeile, sobald sie fertig ist (zusammen mit verlorenen Samples). Eine Meldung noch während der Aufnahme fehlt.
* **Aufnahme in ein Projekt Verzeichnis** und Aufräumen alter Dateien.
* **24 Bit Ausgabe** und Dateiformat Wahl, **Neustart nach Geräte Wechsel** während der Aufnahme.
