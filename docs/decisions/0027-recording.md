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

* **Monitoring** ist da, mit Grenzen: "I" im Mixer (nur an scharfen Spuren, reiner Oberflächen Zustand, kein Modell, kein Undo, nicht gespeichert) legt den Eingang in den Bus der Plan Spur, also durch Inserts und Fader. Er läuft über einen zweiten `rtrb` Ring (`engine::monitor`), Drift verwirft die ältesten Frames, ein leerer Ring hält das letzte Frame, alles gezählt (`MonitorControl::stats`, noch nicht angezeigt). Ein Eingabestream läuft solange, wie eine Spur mitgehört wird (auch ohne Aufnahme), er geht beim Start der Aufnahme in deren Stream über. Offen: keine Kanalwahl je Spur (die globale Wahl steht im Nachtrag unten), kein Mithören, wenn die Rate des Eingabegeräts von der der Engine abweicht, Anzeige der Zähler, und die Latenz ist die der beiden Puffer, nicht kleiner.
* **Latenzausgleich** ist da, aber ohne Messung am Gerät: Eingabe Latenz ist die Zeit zwischen Erfassen und Callback laut cpal Zeitstempel (`None` zählt 0), Ausgabe Latenz ist der Puffer des Ausgabestreams plus Begrenzer der Engine. Der Clip beginnt um die Summe früher (nicht vor Tick 0). Offen bleibt eine echte Schleifenmessung (Loopback) für Treiber, die falsche Zeitstempel melden.
* **Takes**, Mehrspur Aufnahme mit Kanalzuordnung (heute dieselbe Datei für alle scharfen Spuren, alle Kanäle des Geräts).
* **Fehler des Eingabestreams** setzen im Fehler Callback nur ein Flag. Die Aufnahme meldet es in der Statuszeile, sobald sie fertig ist (zusammen mit verlorenen Samples). Eine Meldung noch während der Aufnahme fehlt.
* **Aufnahme in ein Projekt Verzeichnis** und Aufräumen alter Dateien.
* **24 Bit Ausgabe** und Dateiformat Wahl, **Neustart nach Geräte Wechsel** während der Aufnahme.

## Nachtrag: Kanalwahl des Eingangs

**Problem.** Die Aufnahme schrieb alle Kanäle des Geräts. Ein USB Interface mit Mikro nur auf Eingang 1 ergab einen Stereo Clip mit stummer Seite, das Mithören kam nur auf einer Seite an.

**Entscheidung.**

* **Wahl:** global, nicht im Modell, in `audio.conf` unter `input_channels` (`mono1`, `mono2`, …, `stereo1`, `stereo3`, …, eins basiert, leer heißt Voreinstellung). Das Fenster Audio Einstellungen bietet "Mono Eingang n" für jeden Kanal und Stereo Paare (1+2, 3+4, …) und zeigt, wie viele Eingänge das Gerät hat. Voreinstellung: Mono 1 bei genau einem Kanal, sonst Stereo 1+2. Eine Wahl, die das Gerät nicht hat, fällt auf die Voreinstellung. Wechselt das Eingabegerät, wird die Wahl zurückgesetzt.
* **Datei:** Mono wird als 1 Kanal WAV geschrieben und läuft mittig (der Lader verdoppelt Mono auf beide Seiten), Stereo als 2 Kanal WAV. Ring und Datei haben die Kanäle der Wahl, nicht die des Geräts.
* **Mithören:** derselbe Auszug geht an den Monitor Eingang, mit 1 oder 2 Kanälen. `MonitorInput::push` legt einen Kanal schon auf beide Seiten, die Engine ist unverändert.
* **Gerät:** `open_input` öffnet das Gerät mit genug Kanälen für die Wahl (kleinste ausreichende Kanalzahl, `widen_format`), auch wenn die Voreinstellung des Treibers weniger hat.

**Warum im Eingabe Callback und nicht im Schreiber.** Der Auszug läuft im Callback, in einem vorab angelegten Puffer (`Extractor`, 4096 Frames, größere Blöcke gehen in Stücken, passt die Wahl ohne Umordnen auf das Gerät, geht der Block unverändert durch). Das kostet je Block eine Kopie von höchstens zwei Kanälen, ohne Allokation, Sperre oder Panic (alle Zugriffe geprüft). Gründe:

1. Der Ring hat zwei Verbraucher, den Schreiber und den Monitor. Der Monitor läuft im Callback und braucht die Auswahl dort ohnehin, ein Auszug im Schreiber ließe ihn doppelt arbeiten oder an alle Kanäle binden.
2. Der Ring ist kleiner: bei einem 8 Kanal Interface und Mono Wahl landet ein Achtel der Samples im Ring. Ein Rückstau im Schreiber kostet so später Samples, und der Speicher des Rings (2 Sekunden) bleibt klein.
3. Der Schreiber bleibt ein einfacher Dateischreiber mit fester Kanalzahl, ohne Wissen über das Gerät.

Der Nachteil ist etwas mehr Arbeit im Callback, bei zwei Kanälen aus einem Stereo Gerät (der Normalfall) entfällt sie ganz.

**Offen.** Ein bereits laufender Stream nur zum Mithören übernimmt eine neue Wahl erst beim nächsten Ein und Ausschalten des Mithörens oder der nächsten Aufnahme.

## Nachtrag: Punch In und Out

**Entscheidung.** Der Schalter "Punch" (Befehl `transport.toggle_punch`, Knopf neben der Aufnahme Taste) ist reiner Zustand der Oberfläche (`ChromeState::punch`), nicht im Projekt und nicht gespeichert. Der Punch Bereich ist der Schleifenbereich der Zeitleiste, beim Einschalten ohne Bereich entsteht der Standardbereich. Das Lineal zeigt ihn als Band in der Farbe der Aufnahme unter dem Streifen der Schleife.

Die Aufnahme läuft unverändert von Anfang an durch (Vorlauf hörbar, Mithören geht), die Datei behält alles. Beim Start hält die Shell den Bereich fest. Nach dem Stopp kürzt `plan_recording` den Clip jeder scharfen Spur zerstörungsfrei: Beginn, Länge und `offset` kommen über die Tempo Karte aus dem schon um die Latenz verschobenen Dateibeginn (`punch_trim`), es bleibt ein Undo Schritt. Beginnt die Datei im Bereich, bleibt ihr Beginn, endet sie darin, bleibt ihr Ende. Erreicht sie den Punch In nicht (oder beginnt sie nach dem Punch Out), entsteht kein Clip, die Datei bleibt auf der Platte.

**Offen.** Kein automatisches Ein und Ausblenden am Rand, kein Punch mit mehreren Takes.

## Nachtrag: Mithören unabhängig von der Aufnahme Taste

**Entscheidung.** Eine Spur wird mitgehört, sobald ihr "I" an ist, ob sie scharf ist oder nicht (`MonitorState::changes` prüft `rec_arm` nicht mehr). Vorher verstummte das Mithören mit der Aufnahme Taste, und der Knopf erschien nur an scharfen Spuren. Das passt nicht zu dem, wie andere DAWs arbeiten, und man konnte sich nicht vor dem Scharfschalten einpegeln.

Der Knopf "I" sitzt jetzt an jeder Audio Spur (nicht an MIDI und Bussen): im Spurkopf der Song Seite rechts neben der Aufnahme Taste (Tooltip "Eingang mithören"), im Dock Mixer neben M und S und im Voll Mixer neben der Aufnahme Taste. Alle drei lesen und schalten denselben `MonitorState` in der Shell, die ihn nach jedem Klick an die Ansichten zurückgibt, so bleiben sie gleich.

Der Schalter bleibt reiner Zustand der Oberfläche (nicht im Projekt, nicht gespeichert, kein Undo). `model` und `protocol` bleiben unverändert.

**Folge.** Ohne scharfe Spur gibt es keinen Eingangsstrom nur wegen "I": der Eingang läuft wie bisher nur, wenn mitgehört oder aufgenommen wird, ein Mithören ohne Aufnahme öffnet also das Eingabegerät. Rückkopplung bei Lautsprechern liegt wie vorher beim Nutzer.

## Nachtrag: Live Clip während der Aufnahme

**Problem.** Der Clip der Aufnahme erschien erst nach dem Stopp. Wer aufnimmt, will sofort sehen, dass etwas ankommt und wie weit es ist.

**Entscheidung.** Während der Aufnahme zeigt die Zeitleiste auf jeder scharfen Audio Spur einen wachsenden Clip "Aufnahme…" in der Farbe der Aufnahme, mit einer Wellenform, die mit dem Ton wächst. Das ist reiner Zustand der Oberfläche (`LiveFeed` in `timeline/livetake.rs`): nichts davon steht im Projekt, im Undo Verlauf oder in der Datei, `model` und `protocol` bleiben unberührt.

* **Beginn und Ende:** der Beginn ist der um den Latenzausgleich verschobene Start (`shift_earlier`, dieselbe Rechnung wie `finish_recording`), das Ende folgt aus den bisher geschriebenen Frames über die Tempo Karte, nicht aus dem Abspielkopf. So ist der Clip genau so lang wie der echte nach dem Stopp, und beim Wechsel springt nichts (der Test `the_rect_matches_the_rect_of_a_real_clip_at_the_same_place` hält das fest).
* **Punch:** mit Punch zeigt die Anzeige die ganze wachsende Fläche blass und den Teil im Punch Bereich (er bleibt nach dem Stopp, `plan_recording` kürzt den Rest) kräftig. Der Bereich gilt vom Start der Aufnahme an.
* **Daten:** der Schreiber Thread (nicht der Audio Thread) reduziert die gewählten Kanäle auf Minimum und Maximum je 256 Frames (`live_peaks::PeakReducer`) und legt die Paare in einen vorab angelegten `rtrb` Ring (4096 Paare, rund 22 s bei 48 kHz). Der Eingabe Callback bleibt unverändert, ohne Allokation, Sperre oder Ausgabe. Die Oberfläche leert den Ring im Takt der Shell (`EngineLink::poll_live_take`). Ist sie zu langsam, fallen Paare weg und werden gezählt, die Anzeige füllt sie mit Stille, damit der Rest an seinem Platz bleibt. Nichts blockiert.
* **Speicher:** 8 Byte je Paar, bei 48 kHz 187,5 Paare je Sekunde, also etwa 1,5 kB je Sekunde und 5,4 MB je Stunde. Das Zeichnen fasst die Paare je 2 Pixel Spalte zusammen und läuft nur über den sichtbaren Ausschnitt.
* **Ende:** der wachsende Clip bleibt nach dem Stopp stehen, bis der echte Clip angelegt ist (oder die Aufnahme scheitert, oder die Datei nicht lesbar ist), dann verschwindet er im selben Schritt. Eine neue Aufnahme räumt einen Rest weg. Master Aufnahme (ADR 0030) zeigt keinen Live Clip, ihre Spur entsteht erst am Ende.

**Offen.** Spitzen, die zwischen dem letzten Abruf und dem Stopp noch im Schreiber liegen, fehlen dem Live Clip (höchstens ein Takt der Shell), der echte Clip hat sie. Kein Live Clip für Aufnahmen mit anderer Rate des Geräts als der Engine, die Anzeige nimmt die Rate der Datei.

## Nachtrag: Vorzähler und Warten auf ladende Dateien

**Problem.** Die Datei wächst ab dem ersten Eingabe Callback, die Songposition steht aber noch, solange der Vorzähler läuft oder Play auf ladende Dateien wartet ("Lädt…"). Der Clip begann am Start und spielte damit alles um die ganze Wartezeit zu spät, beim Eingang wie beim Master (ADR 0030) und im wachsenden Clip.

**Entscheidung.**

* **Wartezeit messen.** Die Engine veröffentlicht neben der Position, ob sie läuft, wie viele Frames sie insgesamt stand und an welchem Tick der Lauf begann (`Motion`). Die Wartezeit ist die Differenz der gestandenen Frames zwischen dem Anfang der Datei und dem Lauf. Der Eingabe Callback liest das, bis die Position läuft (nur Atomics), der Master Take im Takt der Oberfläche. Start ist der Tick, an dem der Lauf begann, ein Sprung während des Wartens zählt also.
* **Kürzen statt wegwerfen.** Der Clip beginnt wie bisher um den Latenzausgleich vor dem Start, die Datei davor fällt per `offset` weg (kurze Blende an der Kante). Die Datei bleibt ganz, ein Auftakt aus dem Vorzähler lässt sich durch Aufziehen der linken Kante zurückholen. Eine Startmarke vor dem Start hätte das Material über die Stellen davor gelegt, und dort war nichts davon zu hören.
* **Latenz genau einmal.** Die Wartezeit kommt zum Latenzausgleich hinzu, sie ersetzt ihn nicht. Vor Tick 0 kann kein Clip beginnen: dort geht auch der Latenzausgleich in den `offset` (vorher fiel er am Songanfang weg).
* **Punch** kürzt danach wie bisher, gerechnet ab dem Beginn des Clips.
* **Stopp vor dem Lauf** (im Vorzähler, beim Laden): kein Clip, die Datei bleibt, die Statuszeile nennt sie samt Hinweisen zu verlorenen Samples.
* **Aufnahme beim Laden gedrückt:** das wartende Play bleibt stehen, die Aufnahme wartet mit ihm.
* **Tastaturklavier** (Piano Roll): solange die Position trotz Play steht (`EngineLink::position_held`), wartet der Abspielkopf, und Anschläge werden nicht aufgenommen. Eine in den Start hinein gehaltene Taste beginnt dort. Beim Laden ist Play noch nicht geschickt, da wird ohnehin nichts aufgenommen.

**Offen.** Ein Sprung während der Aufnahme bei laufender Wiedergabe verschiebt wie bisher nichts. Wie genau der Anfang der Datei sitzt, bestimmt wie bisher der erste Callback, die Wartezeit selbst zählt die Engine in Frames. Ein Wechsel der Engine (Gerät, Rate) während des Wartens wird nicht ausgeglichen. "MIDI erfassen" (ADR 0044) gibt Noten aus dem Vorzähler weiter die Startposition.

## Nachtrag: Vor der Aufnahme zählen, "3 2 1" (26.12.2026)

**Problem.** Der Vorzähler steckte im Popup des Metronoms, zählte vor jedem Start, auch vor dem reinen Abspielen, und war nur zu hören. Gewünscht ist ein Rechtsklick auf den Aufnahme Knopf mit "3 2 1" im Takt, tik tak tik.

**Entscheidung.**

* **Ein Ort.** Rechtsklick auf den Aufnahme Knopf: "Vor der Aufnahme zählen?" mit "Aus", "3 2 1", "1 Takt", "2 Takte" und dem Haken "Auch beim Abspielen" (Vorgabe aus). Das Popup des Metronoms verweist nur noch darauf. Gemerkt in `ui.conf`: `click_count_in=` 0, 1, 2 wie bisher oder `3-2-1`, `click_count_in_play=on` oder `off`. Wer schon einen Vorzähler hatte, behält ihn für die Aufnahme.
* **"3 2 1"** (`metronome::add_three_beats`): drei Schläge der ersten Taktart im Tempo des Songanfangs, hoher, tiefer, hoher Klick, auch bei ausgeschaltetem Akzent oder Metronom, mit dessen Lautstärke. Der Song und damit die Aufnahme beginnt auf dem vierten Schlag. Die Takte klingen wie bisher.
* **Welcher Start zählt.** Der Plan bringt den Vorzähler immer mit, das Play entscheidet: `Command::Play` der Engine zählt, `Command::PlayWithoutCountIn` nicht. Die Oberfläche setzt die Wahl unmittelbar vor jedem Play (`EngineLink::set_count_in`), die Brücke übersetzt danach. Wahl und Start sind so ein einziger Befehl im Ring, die Wahl kann nicht zu spät kommen und gilt für das nächste Abspielen nicht weiter. Ein eigener Plan nur für die Aufnahme hätte vor jeder Aufnahme und danach einen Tausch gebraucht. `protocol` bleibt unberührt. Wer die Stufe umstellt und sofort aufnimmt, wartet über das vorhandene "Lädt…", bis der neue Plan da ist.
* **Aufnahme** heißt: der Aufnahme Knopf ist an, also Eingang, Master und Noten auf einer MIDI Spur (Knopf scharf, dann Play). Entschieden wird, wenn das Play wirklich hinausgeht, ein auf ladende Dateien wartendes Play zählt also mit, sobald die Aufnahme dazukommt.
* **Die Zahl** steht groß über der Seite, bei Takten laufen die Schläge rückwärts. Sie nimmt keine Maus an. Der Audio Thread zählt die begonnenen Klicks und schreibt die Zahl am Ende jedes Blocks in ein Atomic (`PositionReader::count_in_beat`), die Oberfläche liest sie in ihrem Takt. Eine eigene Uhr gibt es nicht.
* **Abbruch.** Stop, Leertaste, Escape (egal wo der Fokus liegt) und ein zweiter Klick auf den Aufnahme Knopf beenden Vorzähler und Aufnahme. Es entsteht kein Clip, die Datei bleibt wie bisher liegen.
* **Leeres Projekt.** Das Testmuster schweigt jetzt im Vorzähler und beginnt mit dem Song (offen aus ADR 0019).

Die Lage der Aufnahme rechnet unverändert mit der gemessenen Wartezeit.

**Offen.** Das Tempo an der Startposition zählt nicht, der Vorzähler richtet sich nach Takt 1, wie bisher. Die Zahl folgt dem Rendern der Engine, der Klick ist um die Ausgabe Latenz später zu hören, bei großen Puffern erscheint sie also etwas früher.
