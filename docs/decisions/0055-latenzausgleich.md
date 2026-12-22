# 0055 Latenzausgleich der Inserts

Status: angenommen. Ändert `engine` (Spur A) und `app`, weder `model` noch `protocol`. Die Engine Änderung braucht die Zustimmung von Spur A. Baut auf [0021-audio-graph.md](0021-audio-graph.md) (Reihenfolge der Busse), [0046-sends-in-der-engine.md](0046-sends-in-der-engine.md) (Sends) und [0049-rauschunterdrueckung.md](0049-rauschunterdrueckung.md) (Latenz von `Denoise`) auf.

## Problem

Die Rauschunterdrückung verzögert um 1024 Frames (rund 21 ms bei 48 kHz), der Limiter um 1 ms. Nichts glich das auf den Spur Inserts aus: eine Spur mit Denoise lief hörbar hinter den anderen, und parallele Wege über Sends ergaben Kammfilter.

## Entscheidung

### Latenz melden

Jede Instanz meldet `InsertFx::latency_samples`, jede Kette die Summe (`InsertChain::latency`). Plätze im Bypass zählen mit.

### Ausgleich im Mixer

`A(i)` ist die Ankunft an Spur `i` (größte Latenz aller Wege in ihren Bus, 0 ohne Eingang), `O(i) = A(i) + Kette(i)`, `M` der längste Weg in die Summe. Verzögert werden:

* der eigene Inhalt einer Spur mit Eingängen um `A(i)` (Bereiche, Noten, Monitoring auf einem Bus),
* jeder Ausgang und Send nach `b` um `A(b) - O(i)`,
* jeder Ausgang in die Summe um `M - O(i)`,
* was ohne Bus in die Summe geht (Spuren ab `PLAN_MIX_TRACKS`) um `M`.

So kommen an jedem Bus, jedem Send Ziel und in der Summe alle Signale gleich alt an, auch parallele Wege derselben Quelle. Die Rechnung läuft nur, wenn sich Plan oder Ketten geändert haben, in `mix_order`, ohne Allokation.

### Leitungen

Je Platz (128) eine Stereo Leitung für den eigenen Inhalt, eine hinter dem Fader (Ausgang und Post Sends) und eine davor (Pre Sends), mit je einem Abgriff pro Weg. Der Platz ist die Nummer der Insert Kette, nicht der Index im Plan: ein neuer Plan mit anderer Reihenfolge behält die Signale. Alles entsteht beim Anlegen der Engine, mit Nullen, die das System erst beim ersten Beschreiben mit Speicher hinterlegt (höchstens rund 25 MB, ohne latente Effekte nur Adressraum).

Legt ein neuer Plan die Spuren in eine andere Reihenfolge, folgen während des Ausgleichs auch die Fader und Send Rampen der Insert Kette. Sonst käme die Rampe einer anderen Spur um die Verzögerung später als Knack aus der Leitung.

**Grenze:** `MAX_COMPENSATION_FRAMES` = 8192 Frames je Leitung (rund 170 ms bei 48 kHz, acht Rauschunterdrückungen in Reihe). Braucht ein Weg mehr, gleicht er bis dorthin aus, der Rest bleibt versetzt. `LatencyReader::saturated` meldet das, die app schreibt eine Zeile ins Protokoll. Kein Panic, keine Allokation.

### Ohne Knack

* Ändert sich die Verzögerung eines Abgriffs, blendet er über `PARAM_RAMP_MS` vom alten zum neuen. Wird sie größer, wartet er vorher so viele Frames, wie dazukommen.
* Ein latenter Effekt, der in eine laufende Kette kommt: das Signal bleibt so lange unverändert, wie der Effekt verzögert, dann Überblendung auf den verzögerten Weg. Keine Lücke.
* Wird ein latenter Effekt entfernt, springt die Spur selbst um seine Latenz nach vorn. Die Kette gleicht den Sprung des Pegels über `PARAM_RAMP_MS` aus.
* Vor dem ersten Stück springt alles sofort auf die Zielwerte (Offline Render).

### Bypass

Ein latenter Platz behält seine Verzögerung im Bypass: das Trockensignal läuft durch eine eigene Leitung in der Instanz. Die Spur springt nicht. Kommt er aus dem Bypass, rechnet der Effekt erst so lange mit, wie er verzögert, dann Überblendung.

### Gesamtlatenz

`Engine::latency_samples` ist Begrenzer + `M` + Master Inserts und ändert sich mit den Effekten, andere Threads lesen sie über `LatencyReader`. Damit stimmen:

* Abspielkopf und Aufnahme (`app::latency`),
* Metronom Klicks (gleich lang verzögert wie die Musik),
* Start der Master Aufnahme: der Frame in `PositionReader::anchor` ([0030](0030-audio-logger-und-resampling.md)) rechnet die Gesamtlatenz ein statt nur den Begrenzer,
* Ende des Mitschnitts (`latency::output_tick`, der Abgriff liegt um die Latenz hinter der Position),
* Offline Render, Einfrieren und Export ([0054-export.md](0054-export.md)): erst `Engine::prepare`, dann die Latenz abschneiden. Keine Lücke am Anfang.

### Ohne latente Effekte

Alle Verzögerungen sind 0, der Mixer geht den bisherigen Weg ohne Leitungen: bitgleich, alle Goldens unverändert.

## Messung

Release, 48 kHz, 128 Frames (Budget 2667 µs), Rechner mit anderen Builds ausgelastet (Load 9 bis 19, 24 Kerne), Bench `crates/engine/tests/track_limit_bench.rs`, vorher und nachher abwechselnd. Die Zahlen schwanken mit der Last.

**Ohne latente Effekte** (auf einen Kern festgelegt, 10 Läufe je Stand, Mittel des Callbacks, Minimum / Median):

| Spuren nur Clips | vorher | jetzt |
|---|---|---|
| 8 | 7,8 / 8,8 µs | 8,0 / 8,7 µs |
| 64 | 38,4 / 43,2 µs | 38,9 / 42,9 µs |
| 128 | 75,9 / 83,1 µs | 76,8 / 85,2 µs |

Der Unterschied liegt in der Streuung, höchstens rund 1 µs bei 128 Spuren. Mit EQ und Kompressor ist er nicht zu sehen.

**Mit einem latenten Insert** (Begrenzer auf einer Spur, alle anderen laufen durch ihre Leitungen, zwei Läufe): 8 Spuren nur Clips 9 → 13 bis 14 µs, 64 Spuren 37 → 68 µs, 128 Spuren 70 → 131 µs. Das sind rund 0,5 µs je ausgeglichener Spur, bei 128 Spuren 2,3 % des Budgets. Mit EQ und Kompressor auf 128 Spuren geht es in der Streuung unter.

**Speicher:** Die Leitungen reservieren rund 25 MiB (der Bench meldet 28,6 statt 3,2 MiB, weil sein Allokator die Nullen selbst schreibt).

## Offen

* Automation wirkt an ihrer Stelle im Weg und wird nicht mit verschoben: auf einer ausgeglichenen Spur greifen Pegel, Pan und Mute Lanes bis zu `M` Frames früher im Material.
* Monitoring und Live Noten laufen über denselben Ausgleich, wer mit Denoise im Projekt einspielt, hört sich um die Latenz verspätet. Ein Modus mit niedriger Latenz fehlt.
* Die Spuren des Testmusters werden nicht ausgeglichen.
* Die Meter messen vor dem Ausgleich.
* Die 2x Überabtastung der Sättigung meldet keine Latenz.
* Die Oberfläche zeigt weder die Gesamtlatenz noch die Sättigung an (bräuchte `protocol`).
* Zustimmung von Spur A für die Engine Änderung.
