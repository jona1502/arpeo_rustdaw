# 0047 Kleine Puffer (16 und 32 Frames)

Ergänzt [0013-audio-settings.md](0013-audio-settings.md). Ändert weder `model` noch `protocol`. Der Wunsch: Puffer unter 64 Frames.

## Kontext

Perioden unter 64 Frames öffnen über das ALSA Plugin von PipeWire ohne Fehler, rufen den Callback aber nur einmal auf (Stille, Commit 715a59f). Deshalb stand ein fester Boden von 64 Frames im Code, und das Fenster bot nichts Kleineres an.

## Entscheidung

### Angebot

Das Fenster bietet auf jedem Ausgabegerät immer 16, 32 und 64 Frames an, dazu die größeren Größen, soweit der Bereich des Geräts sie enthält. 16 und 32 tragen den Hinweis "experimentell". Der Boden der app (`MIN_BUFFER`) ist 16. Bis 64 Frames wird der Bereich des Geräts nicht geprüft, denn er sagt nichts darüber, was PipeWire oder der Treiber wirklich bedient.

### Weg zur kleinen Periode, nach Art des Geräts

`kind_of` ordnet die Auswahl nach dem ALSA Namen ein:

* Hardware (`hw:`, `plughw:`, `sysdefault:`, `front:`, `surround…`, `iec958:`, `hdmi:`): die Periode geht über `BufferSize::Fixed` direkt an den Treiber.
* PipeWire (Systemstandard, `pw-node:`, `default`, `pipewire`): zusätzlich setzt die app vor dem Öffnen `PIPEWIRE_LATENCY=<Frames>/<Rate>` (etwa `32/48000`). libpipewire liest sie als `node.latency` des Streams und verlangt damit dieses Quantum vom Graphen. Der Graph läuft mit dem kleinsten verlangten Quantum, aber nie unter `clock.min-quantum` (Standard 32). 16 Frames laufen deshalb nur, wenn PipeWire entsprechend konfiguriert ist. `PIPEWIRE_QUANTUM` erzwingt dagegen Rate und Puffer für den ganzen Stream und wäre schärfer, wirkt aber wie `PIPEWIRE_LATENCY` nur als Wunsch an den Graphen, deshalb reicht die sanftere Variable.
* Sonstige (`pulse`, `dmix` …): Periode direkt, ohne Umgebungsvariable.

### Umgebung und Threads

`std::env::set_var` ist unsicher, solange ein anderer Thread `getenv` ruft. Wie `PIPEWIRE_NODE` (ADR 0013) legt `prepare_target` die Variable am Anfang von `main` leer an, bevor es Threads gibt. Danach ersetzt `set_latency` im Thread des Stream Hosts nur den Zeiger des vorhandenen Eintrags, glibc gibt alte Texte nicht frei. Der Wert ist leer für alle Streams ohne festen Puffer oder ohne PipeWire, libpipewire ignoriert einen leeren Wert.

### Rückfall

Ein kleiner Puffer muss sich bewähren: nach dem Öffnen (Start und Anwenden) beobachtet `BufferWatch` den Blockzähler. Kommen binnen 500 ms nicht mindestens 4 Blöcke an, öffnet die Steuerung eine Stufe größer (16 zu 32 zu 64), speichert diese Auswahl und meldet "Puffer 32 läuft hier nicht, zurück auf 64" (mit den echten Größen). Lehnt das Gerät den kleinen Puffer schon beim Öffnen ab, gilt dieselbe Stufenfolge. Der Rückfall schützt Hardware und PipeWire gleich und lässt niemanden in Stille zurück.

## Folgen

* Die Latenz sinkt bei 48 kHz auf 0,3 ms (16) oder 0,7 ms (32), wo Gerät und Rechner es tragen. Wer Aussetzer hört, wählt größer.
* Ein Wechsel auf 16 oder 32 braucht bis zu 500 ms, bis feststeht, ob er trägt.
* Unter PipeWire hängt das Ergebnis von `clock.min-quantum` und den anderen Clients ab, die Wirkung von `PIPEWIRE_LATENCY` ist nur auf echter Hardware prüfbar.
