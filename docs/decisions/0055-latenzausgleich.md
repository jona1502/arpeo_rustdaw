# 0055 Latenzausgleich der Inserts

Status: angenommen. Ändert `engine` (Spur A) und `app`, weder `model` noch `protocol`. Die Engine Änderung braucht die Zustimmung von Spur A. Baut auf [0021-audio-graph.md](0021-audio-graph.md) (Reihenfolge der Busse), [0046-sends-in-der-engine.md](0046-sends-in-der-engine.md) (Sends) und [0049-rauschunterdrueckung.md](0049-rauschunterdrueckung.md) (Latenz von `Denoise`) auf.

## Problem

Die Rauschunterdrückung verzögerte damals um 1024 Frames (rund 21 ms bei 48 kHz, heute 128), der Limiter um 1 ms (heute 0,5). Nichts glich das auf den Spur Inserts aus: eine Spur mit Denoise lief hörbar hinter den anderen, und parallele Wege über Sends ergaben Kammfilter.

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

**Grenze:** `MAX_COMPENSATION_FRAMES` = 8192 Frames je Leitung (rund 170 ms bei 48 kHz, damals acht Rauschunterdrückungen in Reihe). Braucht ein Weg mehr, gleicht er bis dorthin aus, der Rest bleibt versetzt. `LatencyReader::saturated` meldet das, die app schreibt eine Zeile ins Protokoll. Kein Panic, keine Allokation.

### Ohne Knack

* Ändert sich die Verzögerung eines Abgriffs, blendet er über `PARAM_RAMP_MS` vom alten zum neuen. Fehlt der Leitung die nötige Vorgeschichte, wartet er, bis sie da ist.
* Nach einer geänderten Kette schalten die Abgriffe erst um, wenn die Änderung an ihrer Stelle ankommt: nach der Latenz eines neuen Effekts, auf einem schon verzögerten Weg dazu nach dessen Verzögerung (beim Dazukommen dahinter noch eine Überblendung). Ein Effekt auf einem kürzeren Weg verschiebt seine Spur so gar nicht.
* Ein latenter Effekt, der in eine laufende Kette kommt: das Signal bleibt so lange unverändert, wie der Effekt verzögert, dann Überblendung auf den verzögerten Weg. Keine Lücke.
* Wird ein latenter Effekt vom längsten Weg entfernt, springt die Spur selbst um seine Latenz nach vorn. Die Kette gleicht den Sprung des Pegels über `PARAM_RAMP_MS` aus. Auf einem kürzeren Weg bleibt die Spur an ihrem Platz, was im Effekt steckte, fehlt aber: so lange wie seine Latenz klingt das Stück davor noch einmal.
* Vor dem ersten Stück springt alles sofort auf die Zielwerte (Offline Render).

### Planwechsel während der Wiedergabe

* **Neue Spur, neuer Send:** ihre Abgriffe beginnen gleich an der Zielverzögerung. Ist die Leitung eines Sends noch leer, wartet die Rampe seines Pegels auf das erste Signal.
* **Send zwischen Pre und Post:** beide Leitungen einer Spur werden für alle ihre Sends geschrieben, der Wechsel hat die Vorgeschichte sofort.
* **Gelöschte Spur:** ihre Leitungen und Abgriffe bleiben, bis das Ungehörte ausgespielt ist, mit dem letzten Ausgang und den letzten Sends (`delay_removed`). Die Ketten der Spur laufen dabei nicht weiter, wie ohne Ausgleich. Gab es das Ziel eines Sends nicht mehr, entfällt der Send. Ist das Ziel des Ausgangs mit gelöscht (Gruppe samt Mitglied), spielt es mit aus: der Ausgang blendet über `PLAN_FADE_FRAMES` in dessen Bus aus und läuft über dessen Fader, der Rest entfällt. An der Gruppe vorbei in die Summe geht nichts, das wäre lauter als vorher. Mute und Solo wirken auf die Fahne auch dann, wenn eine Lane die Spur führte. Die Wartezeit nach einer geänderten Kette ist eine Frist: sie gilt auch für ein Ziel, das ein Abgriff erst während seiner Überblendung oder durch einen weiteren Planwechsel bekommt.
* **Ausblendung des alten Plans:** während des Ausgleichs geht sie an dieselbe Spur statt an denselben Index, sie liegt so in der Leitung genau hinter dem, was schon darin ist.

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

Mit den Übergängen beim Planwechsel (siehe oben) noch einmal gemessen, 6 Läufe je Stand gleichzeitig auf zwei Kernen mit Tausch, Minimum / Median:

| Spuren nur Clips | vorher | jetzt |
|---|---|---|
| 8 | 7,8 / 7,8 µs | 7,9 / 8,1 µs |
| 64 | 37,9 / 38,2 µs | 39,4 / 40,2 µs |
| 128 | 72,4 / 74,0 µs | 75,8 / 76,7 µs |

Das sind rund 3 µs bei 128 Spuren, 0,1 % des Budgets. Mit EQ und Kompressor auf 128 Spuren liegen die Minima bei 1322 und 1324 µs.

**Mit einem latenten Insert** (Begrenzer auf einer Spur, alle anderen laufen durch ihre Leitungen, zwei Läufe): 8 Spuren nur Clips 9 → 13 bis 14 µs, 64 Spuren 37 → 68 µs, 128 Spuren 70 → 131 µs. Das sind rund 0,5 µs je ausgeglichener Spur, bei 128 Spuren 2,3 % des Budgets. Mit EQ und Kompressor auf 128 Spuren geht es in der Streuung unter.

**Speicher:** Die Engine fordert 28,6 statt 3,2 MiB an, die Leitungen machen rund 25 MiB davon aus. Belegt wird beim Anlegen nur, was beschrieben ist.

**Erster latenter Effekt während der Wiedergabe.** Die Leitungen werden dann zum ersten Mal beschrieben, die Seitenfehler fallen in den Callback. Gemessen (`first_blocks_after_inserting_a_latent_effect`, Begrenzer auf einer Spur, auf einen Kern festgelegt, Median aus 6 Aufrufen zu je 7 Engines), schlechtester der ersten 80 Blöcke: 16 Spuren 39 µs (danach 18), 64 Spuren 96 µs (danach 59), 128 Spuren 171 µs (danach 114). Mit vorab beschriebenen Leitungen kommen 40, 98 und 174 µs heraus, also dasselbe, bei rund 19 MiB mehr belegtem Speicher schon beim Anlegen. Ohne Transparent Huge Pages (`PR_SET_THP_DISABLE`) liegt der schlechteste Block bei 128 Spuren mit 221 µs gleichauf mit dem Lauf daneben mit ihnen (222 µs, andere Rechnerlast als oben). Höchstens rund 9 % des Budgets und nicht den Seitenfehlern zuzuschreiben: die Leitungen werden nicht vorab beschrieben.

## Offen

* Automation wirkt an ihrer Stelle im Weg und wird nicht mit verschoben: auf einer ausgeglichenen Spur greifen Pegel, Pan und Mute Lanes bis zu `M` Frames früher im Material.
* Monitoring und Live Noten laufen über denselben Ausgleich, wer mit Denoise im Projekt einspielt, hört sich um die Latenz verspätet. Seit [0074](0074-latenz-im-betrieb.md) wartet eine überwachte Spur mit umgeschaltetem Effekt nicht mehr auf die anderen.
* Die Spuren des Testmusters werden nicht ausgeglichen.
* Die Meter messen vor dem Ausgleich.
* Die 2x Überabtastung der Sättigung meldet keine Latenz.
* Die Oberfläche zeigt weder die Gesamtlatenz noch die Sättigung an (bräuchte `protocol`).
* Löschen einer Instrumentenspur: die ausklingenden Stimmen gehen an den alten Index und damit womöglich an eine andere Spur, die eigene Leitung endet hart. Den falschen Index gab es schon ohne Ausgleich.
* Bei Blöcken unter 64 Frames kann ein zweiter Planwechsel während der Überblendung die Ausblendung des ersten an die falsche Spur leiten.
* Der eigene latente Insert einer gelöschten Spur läuft nicht weiter: was darin steckte, fehlt in der Fahne, der Übergang ist ein Schnitt.
* Die Ausblendung in eine mit gelöschte Gruppe läuft an deren Inserts vorbei.
* Zustimmung von Spur A für die Engine Änderung.
