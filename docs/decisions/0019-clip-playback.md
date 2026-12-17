# 0019 Wiedergabe von Clips über den ganzen Song

Status: Angenommen am 16.12.2026, beide Personen haben zugestimmt. Die Antworten auf die offenen Fragen und die Abweichungen vom Vorschlag stehen im Nachtrag am Ende. Baut auf dem Vorschlag 0016 auf, ist aber auch ohne ihn umsetzbar.

## Kontext

Die Oberfläche hat ein vollständiges Modell eines Songs, die Engine spielt davon nichts. Gebraucht wird die Wiedergabe der Clips auf der Zeitleiste (Audio und MIDI) über den ganzen Song, mit Position, Schleife und Springen. Das ist die offene Entscheidung aus `docs/status/2026-12-16.md` ("Abspielen der Clips") und deckt sich mit Spur A in M2 (Sample genaue Note Ereignisse, Resampling beim Laden) und M3 (Disk Streaming, Dekodierung), siehe [ROADMAP.md](../project/ROADMAP.md).

Was heute da ist, geprüft im Code:

* **Engine** (`crates/engine/src/engine.rs`) spielt nur ein Testmuster. `STEPS = 16`, der Step Zähler läuft mit `% STEPS` im Kreis (`fire_step`), jede Spur hat ein eingebautes Sample, Steps, Gain, Pan und Mute. Es gibt keine Songposition, keine Tempo Karte und kein Laden von Dateien. Die Engine hat ihr eigenes `Command` Enum mit mpsc (`ToggleStep { track: usize, .. }`, `SetBpm`, `SetGain` und weitere) und meldet die Position über ein `AtomicUsize` mit dem Step Index. Sie nutzt die Typen aus `protocol` noch nicht (ADR 0002, "Folgen").
* **Protokoll** (`crates/protocol/src/lib.rs`): `Command` hat `Play`, `Stop`, `SetTempo`, `SetParam`, `ToggleStep`. `Event` hat `Transport`, `Playhead { step: u16 }`, `Level`. Alle Typen sind `Copy` ohne Heap, ein Test erzwingt das, weitere Tests begrenzen die Größe auf 16 und 24 Bytes. `PROTOCOL_VERSION` ist 1.
* **Modell** (`crates/model`): `Project` mit `Track`s, `Clip { start, length, offset, content }` in `Tick` (960 pro Viertelnote), `ClipContent::Audio { asset, gain_db }` und `Midi { notes }`, `TempoMap` mit Umrechnung Tick und Sekunden, `loop_range`. `AssetId` ist nur eine Kennung. Die Zuordnung zu Dateien (`AssetTable` mit Pfad und Dauer) liegt bewusst in der Oberfläche (`crates/ui/src/song/import.rs`).
* **Dekodieren** gibt es nur für die Anzeige: `crates/app/src/decode_probe.rs` liest mit `symphonia` Dauer und Spitzenwerte, nie Audio für die Wiedergabe. Nichts davon erreicht die Engine.
* **Oberfläche, Übergang.** Weil die Engine nur Steps meldet, rechnet die `PlayheadClock` (`crates/ui/src/song/playhead.rs`) aus `Playhead { step }` und dem Tempo einen Abspielkopf und wickelt die 16 Steps (einen Takt) auf. Das ist ein Behelf und bleibt als Glättung, sobald die Engine eine echte Position liefert (ADR 0011, Nachtrag).
* In den Abhängigkeiten des Workspace stehen `rtrb`, `arc-swap`, `basedrop` und `rubato` noch nicht, obwohl [TECHSTACK.md](../project/TECHSTACK.md) sie wählt. `symphonia` und `hound` sind da. Der `io` Crate ist laut TECHSTACK der Ort für Dateien, Streaming und Resampling.

Regeln, die jede Lösung einhalten muss (CLAUDE.md, TECHSTACK.md): im Audio Thread keine Allokation, keine Sperren, keine Dateizugriffe, keine Ausgabe, keine Panics. Freigeben von Speicher passiert nicht im Audio Thread. Audio aus Dateien kommt nie direkt von der Platte. Große Strukturen werden außerhalb gebaut und als fertiger Schnappschuss getauscht. `Command` und `Event` bleiben `Copy`.

## Alternativen

### A. Schnappschuss des Arrangements (empfohlen)

Die app baut aus `Project` und den geladenen Audio Daten außerhalb des Audio Threads einen unveränderlichen Wiedergabeplan (Name hier `Plan`) und veröffentlicht ihn. Die Engine liest ihn und spielt. Der Plan enthält schon Samples statt Ticks, die Engine rechnet im Audio Thread keine Tempo Karte.

* Pro: Entspricht dem Datenfluss in TECHSTACK.md und dem Schnappschuss aus 0016. Ein Mechanismus für Clips, Patterns, Tempo Karte und Schleife. Der Audio Thread sieht nie einen halb geänderten Zustand. `Command` und `Event` bleiben unberührt, die Spur B Mock Engine braucht keinen Plan.
* Contra: Jede Änderung baut den ganzen Plan neu (Kopie). Für Ziehen von Clips ist das zu teuer, deshalb ein Tausch pro Loslassen oder gedrosselt. Das Hören einer Änderung beim Ziehen gibt es nicht, das ist für M2 und M3 in Ordnung.

### B. Feine Befehle (`AddClip`, `MoveClip`, `RemoveClip`, `SetClipGain` ...)

* Pro: Änderungen sind sofort hörbar, kein Neubau.
* Contra: Die Engine hält ein zweites Abbild des Projekts, das mit `Project` und Undo auseinanderlaufen kann (jeder Undo Schritt wäre eine Folge von Befehlen). Jeder neue Clip Typ, jede Operation (Schneiden, Löschen, Pattern Wiederholung) braucht Befehle in `protocol`, also Zustimmung beider. Ein Clip trägt Länge, Offset, Quelle und Verstärkung, das passt nicht in 16 Bytes, also mehrere Befehle pro Clip mit Zwischenzuständen. Der Ring Puffer läuft bei großen Projekten voll. Wird abgelehnt als Hauptweg. Für Vorhören und Bedienelemente mit direkter Rückmeldung bleiben kleine Befehle sinnvoll (`SetParam`, `NoteOn`, `SetStep` aus 0016).

### C. Beides: Schnappschuss als Grundlage, kleine Befehle als Überholspur

Das ist A, ergänzt um die schon geplanten kleinen Befehle. Beim nächsten Plan Tausch gewinnt das Modell. Das ist die Richtung dieses Vorschlags und die gleiche wie in 0016.

### Wie der Plan zur Engine kommt

Der Plan enthält Zeiger (geteilte Audio Puffer) und ist nicht `Copy`. Drei Wege:

1. **`arc_swap` Zelle, in der ein `basedrop::Shared` Plan liegt (empfohlen).** Die app tauscht, die Engine liest am Anfang jedes Blocks. Hat der Plan eine neue `id`, klont die Engine den `Shared` (atomarer Zähler, keine Allokation) und legt ihn in ihr Feld. Der alte Plan und alle Puffer, die nur er hielt, werden durch `basedrop` an den Aufräum Thread gegeben und nie im Audio Thread freigegeben. Gleicher Mechanismus wie 0016.
2. **Eigener `rtrb` Ring mit `Shared<Plan>` als Nachricht.** Gleiche Wirkung, die Engine holt den neuesten Eintrag am Blockanfang. Vorteil: Der Tausch ist ein Ereignis und lässt sich quittieren. Nachteil: Ein zweiter Ring neben dem Protokoll Ring, und bei vollem Ring muss die app warten oder verwerfen. Rückfall, falls `arc_swap` im Audio Thread nicht sauber messbar bleibt (`rtsan`).
3. **Zeiger im `Command`.** Abgelehnt. Bricht `Copy`, `!needs_drop` und die Größenregel aus ADR 0002, der Besitz des Zeigers wäre unklar.

**Protokoll bleibt `Copy`.** Der Plan geht nicht durch `protocol`. Ins Protokoll kommen nur kleine Befehle und Ereignisse (siehe unten). Die Engine nennt dem Rest der Welt die Plan Kennung (`u32`, zählt hoch), damit Oberfläche und Engine wissen, welcher Stand gerade spielt.

## Entscheidung

### Wiedergabeplan

Der Plan lebt in `engine` als reine Daten (kein `model`, kein gpui), gebaut von einer Funktion in der app, die `Project`, `AssetTable` und den Lader kennt. Ein Plan besteht aus:

* `id: u32`, `sample_rate: u32` (Rate, für die er gebaut ist).
* **Tempo Tabelle:** Abschnitte `(tick, sample, samples_pro_tick)`, abgeleitet aus der `TempoMap`. Sie erlaubt der Engine, ohne Allokation zwischen Tick und Sample zu rechnen (Binärsuche). Eine Tempoänderung ist ein neuer Plan.
* **Spuren:** Index, Lautstärke, Pan, Mute, Solo als Startwerte. Live Änderungen laufen später über `SetParam`. Bis zum Eintreffen der `ParamId` Vergabe (offen seit ADR 0002) wirken sie über den nächsten Plan.
* **Audio Bereiche**, sortiert nach Beginn: `start_sample`, `len_samples`, `source_offset_samples`, `gain` (linear, aus `gain_db`), Spurindex und ein `Shared<AudioBuffer>` der Quelle.
* **Noten Ereignisse**, sortiert nach Sample: `sample`, Ein oder Aus, Tonhöhe, Anschlagstärke, Zielspur oder Channel. Die Wiederholung von Pattern Clips (0016) und das Abschneiden an der Clip Länge sind beim Bauen schon aufgelöst, die Engine sieht nur eine sortierte Liste und einen Zeiger.
* **Schleife:** `Option<(start_sample, end_sample)>` aus `Project::loop_range`.

Umrechnung beim Bauen, damit Gehörtes und Gesehenes übereinstimmen. Beginn und Länge eines Audio Clips laufen über die Tempo Karte (Zeitleisten Dauer). Der `offset` ins Material wird wie bei der Wellenform (`AssetInfo::nominal_ticks`, ADR 0008 Nachtrag) in Sekunden ab Tick 0 gerechnet. Audio wird nicht gedehnt, bei Tempoänderung bleibt der Beginn auf der Zeitleiste, das Material läuft in Originalgeschwindigkeit (Frage 2).

**Grenzen.** Größe des Plans und Anzahl der Ereignisse sind beim Bauen begrenzt und bekannt, die Engine legt nichts an. Wer den Plan baut, prüft Längen und Überläufe (Sättigung statt Panic). Die Engine begrenzt jeden Index selbst und spielt bei einem unstimmigen Plan Stille.

### Audio Daten

* **Laden außerhalb des Audio Threads**, in einem Lader Thread der app (Aufgabe auf `io`). Er dekodiert mit `symphonia` (WAV, FLAC, MP3, OGG, gleiche Features wie heute) und wandelt mit `rubato` auf die Sample Rate der Engine. Ergebnis ist ein `AudioBuffer`: Stereo, 32 Bit Gleitkomma, Rate der Engine, unveränderlich, in einem `basedrop::Shared`. Mono wird zu Stereo gedoppelt, mehr als zwei Kanäle werden vorerst auf Stereo gemischt. Eine Quelle (`AssetId`) wird einmal geladen und von allen Bereichen geteilt.
* **Schritt 1: ganz im RAM.** Einfach, deterministisch, genug für M2 mit Drum Samples und kurzen Loops. Rechenbeispiel: 10 Minuten Stereo bei 48 kHz sind rund 230 MB als `f32`, das sind die Obergrenze der Annahme. Der Lader meldet Größe und Fortschritt, die Oberfläche zeigt "wird geladen". Bis eine Quelle bereit ist, spielt ihr Bereich Stille, der Plan wird nach dem Laden neu veröffentlicht.
* **Schritt 2 (M3): Streaming.** Der Disk Thread füllt pro aktivem Bereich einen `rtrb` Ring vor, die Engine liest nur daraus. Der Plan trägt dafür statt `Shared<AudioBuffer>` eine Quelle `Preloaded | Streamed`, die Engine liest Bereiche über eine Funktion `fill(bereich, position, aus)`. Dann ändert sich für die Engine nur der Lesepfad, nicht der Plan, der Tausch oder das Protokoll. Springen (Seek) braucht beim Streaming einen Vorlauf, das ist Aufgabe von M3 (siehe Frage 5).
* **Sample Rate Wechsel** (ADR 0013): Puffer gelten nur für eine Rate. Bei Wechsel lädt der Lader neu und veröffentlicht einen neuen Plan, die Wiedergabe pausiert so lange (Frage 4).
* Das Dekodieren aus `decode_probe.rs` (Peaks) bleibt wie es ist. Ein späterer Schritt kann beide aus einem Durchlauf speisen.

### Songposition, Schleife, Springen

* **Die Engine zählt Samples.** Ihr Zähler ist `u64` Samples ab Songanfang und die einzige Wahrheit für die Zeit. Pro Block spielt sie die Bereiche und Ereignisse, die in `[pos, pos + frames)` fallen, Ereignisse mit Versatz im Block (sample genau).
* **Das Protokoll spricht Ticks**, die Oberfläche kennt die Tempo Karte, nicht die Sample Rate. Neue Varianten, alle `Copy` und klein:
  * `Command::Seek { tick: u64 }`: Engine rechnet mit der Tempo Tabelle des aktuellen Plans in Samples um.
  * `Command::SetLoop { on: bool }`: Schleife an oder aus. Der Bereich kommt aus dem Plan (`Project::loop_range`).
  * `Event::Position { tick: u64, plan: u32 }`: löst `Playhead { step }` ab. Die Engine rechnet Sample in Tick zurück. Gemeldet wird etwa 60 mal pro Sekunde, nicht in jedem Block, damit der Ring nicht belastet wird. `plan` sagt, zu welcher Tempo Karte der Wert gehört.
  * Optional `Event::PlanApplied { plan: u32 }`, wenn die Oberfläche den Tausch bestätigt haben will (Frage 6).
* `Play` setzt fort, `Stop` hält an und lässt die Position stehen (Stop und erneutes Play ändert die Position nicht). Ein Sprung an den Anfang ist ein `Seek { tick: 0 }`. Die Wiedergabe beim Seek und am Schleifenende ist klickfrei: alle Stimmen und Bereiche bekommen eine kurze Ein und Ausblendung (Größenordnung 64 Samples, Wert klärt Spur A nach Hörtest). Sample genaue Fades pro Clip sind M3.
* **`PROTOCOL_VERSION` wird 2**, gemeinsam mit den Änderungen aus 0016 (`Position`, `SetStep`, `NoteOn`, `NoteOff`, `SetPlayMode`). Es gibt einen Versionssprung, nicht zwei. `Playhead { step }` entfällt dabei, das ist ein Breaking Change nach ADR 0002. Der Test, dass alle Typen `Copy` sind und keinen Heap besitzen, bleibt und gilt auch für die neuen Varianten.
* **`SetTempo`.** Mit Plan bestimmt die Tempo Karte des Plans das Tempo. `SetTempo` bleibt, bis die Oberfläche die Karte statt des Befehls pflegt, und wirkt nur ohne Plan (Frage 7).
* **Oberfläche.** `PlayheadClock` bleibt als Glättung zwischen zwei `Position` Ereignissen. Der Aufwickel Code für die 16 Steps entfällt, wenn `Position` da ist. Die Zeitanzeige liest Takt, Zählzeit und Tick direkt aus der Position (`TempoMap::tick_to_barbeat`).

### Was aus dem 16 Step Muster wird

* Schritt 1 (diese Entscheidung): Das Testmuster bleibt unverändert, solange der Plan keine Bereiche und Noten Ereignisse enthält ("leerer Plan", das ist der Zustand heute und im Beat Modus). Sobald Clips im Plan stehen, ist das Muster stumm. So bricht die Beat Seite nicht, und es spielt nie beides zugleich. `ToggleStep` und `Playhead { step }` laufen bis zur Umstellung wie bisher (Frage 8).
* Mit 0016 wird das Muster zum Pattern: Die Steps sind Noten in `PatternLane`, Channels ersetzen die eingebauten Spuren, Pattern Clips auf der Zeitleiste liegen im Plan als sortierte Noten Ereignisse. Das feste `STEPS = 16` und der Kreis `% STEPS` verschwinden dann aus der Engine, die Position kommt aus dem Plan. Bis dahin ist 0019 von 0016 unabhängig.

### MIDI Clips (Skizze)

* `ClipContent::Midi { notes }` und Pattern Noten erscheinen im Plan als Ereignisse (Ein und Aus) in Samples, mit Versatz im Block. `Tick` zu Sample läuft über die Tempo Tabelle beim Bauen. Überlappende Noten gleicher Tonhöhe und Noten, die über das Clip Ende laufen, werden beim Bauen abgeschnitten, damit es keine hängenden Noten gibt. Beim Seek und beim Schleifenende schickt die Engine allen Stimmen ein Aus.
* Ziel der Ereignisse ist ein Instrument (Sampler und Synth aus M2, "Stimmen Verwaltung ohne Allokation"). Bis es sie gibt, taugt ein einfacher eingebauter Sampler für Tests. Die Zuordnung Spur oder Channel zu Instrument kommt mit 0016 (`ChannelSource`). Ohne Instrument sind MIDI Clips stumm, das ist beabsichtigt.
* Live Eingabe (`NoteOn` und `NoteOff` aus 0016) geht am Plan vorbei, direkt in dieselben Stimmen.

## Schritte und Aufteilung

Jeder Schritt ist ein eigener Pull Request mit Test Commit vor Code Commit. Die Angaben zu Aufwand sind grobe Schätzungen.

0. **Beide stimmen zu**, die Fragen unten sind beantwortet.
1. **Gemeinsamer PR (klein), `protocol`:** `Seek`, `SetLoop`, `Event::Position`, `PROTOCOL_VERSION` 2, Tests. Zusammen mit den Punkten aus 0016, falls 0016 angenommen ist, sonst allein. Von beiden geprüft.
2. **Spur A, Engine ohne Datei:** Abhängigkeiten `rtrb`, `arc-swap`, `basedrop` mit `cargo info` prüfen (Version, Lizenz, Pflege), Engine auf `protocol` Typen und `rtrb` umstellen (TECHSTACK "Aufgaben aus dem Grundgerüst"). Danach Plan Typ, Tausch, Songposition in Samples, Seek, Schleife, `Position` Ereignis. Ereignisse nur mit synthetischen Puffern. Offline Render Test: Beginn, Länge, Offset und Pegel eines Bereichs sample genau, Seek, Schleifennaht, kein Allokieren (`assert_no_alloc`, `rtsan`).
3. **Spur B, parallel zu 2:** Plan Bauer als reine Funktion (`Project` plus `AssetTable` plus `AudioBuffer` zu `Plan`) ohne gpui, mit Tests der Umrechnung (Tick zu Sample, Offset, Schleife, Abschneiden). Die Mock Engine beantwortet `Seek` mit `Position`. `PlayheadClock` an `Position` anschließen, Zeitanzeige über Takt 1 hinaus. Veröffentlichen des Plans bei Änderungen, gedrosselt. Lade Anzeige.
4. **Spur A, Lader (Crate `io`):** Dekodieren mit `symphonia`, Resampling mit `rubato`, `AudioBuffer`, Lader Thread, Test mit WAV, FLAC, MP3 und OGG und Raten 44,1 und 48 kHz.
5. **Integration (beide):** Plan mit echten Quellen, Clips hörbar, Mock Engine nur noch für Tests der Oberfläche. Von Hand: Drag einer WAV, Play, Seek, Schleife.
6. **MIDI Ereignisse (Spur A, M2):** Noten im Plan, Instrument (erst einfacher Sampler), Aus Ereignisse bei Seek. Mit 0016 Pattern Clips.
7. **Streaming (Spur A, M3):** Disk Thread, Ringe pro Bereich, `Preloaded | Streamed`. Plan und Protokoll bleiben.

Aufteilung nach Crate: `engine` und `io` gehören Spur A, `ui` Spur B, `app` (Plan Bauer, Lader Verdrahtung) ist Grenzgebiet und wird im Pull Request benannt. Der Plan Bauer wird bewusst in Spur B gelegt, weil er das Modell kennt. Der Plan Typ gehört Spur A, und seine Felder sind die Schnittstelle: Änderungen daran stimmen beide ab, auch wenn `protocol` nicht betroffen ist.

## Worauf beide sich einigen müssen

1. Der Weg: Schnappschuss mit `arc_swap` und `basedrop` (A/C) statt feiner Befehle (B), mit Rückfall auf den Ring.
2. Der neue Protokoll Umfang: `Seek { tick }`, `SetLoop { on }`, `Position { tick, plan }`, ob `PlanApplied` dazukommt, Wegfall von `Playhead`, `PROTOCOL_VERSION` 2 (gemeinsam mit 0016).
3. Ticks im Protokoll, Samples nur in Plan und Engine.
4. Der Plan als Schnittstelle: Felder, Besitz (`Shared`), wer ihn baut (Spur B) und wer ihn liest (Spur A).
5. Umrechnung von Audio Clips in Samples (Offset, Länge, kein Dehnen).
6. Verhalten des Testmusters bei leerem oder gefülltem Plan.
7. Neue Abhängigkeiten (`rtrb`, `arc-swap`, `basedrop`, `rubato`), jede mit `cargo info` geprüft.
8. Keine Änderung an `model` in diesem Vorschlag. Wird sie nötig (zum Beispiel ein Schleifen Schalter im Projekt oder Asset Pfade im Modell), braucht sie eine eigene Zustimmung.

## Offene Fragen

1. Plan Tausch per `arc_swap` (empfohlen) oder per Ring mit quittiertem Tausch? Eine Messung mit `rtsan` entscheidet.
2. Tempoänderung und Audio Clips: bleibt der Clip Beginn auf der Zeitleiste stehen und das Material läuft unverändert (Vorschlag, ohne Zeitdehnung), oder soll das Material mit dem Tempo mitgehen (braucht Zeit Dehnung, TECHSTACK "offen")?
3. `Position` in Ticks (Vorschlag, passt zur Oberfläche) oder zusätzlich in Samples (für Aufnahme und Latenz Kompensation in M3)? Tick Genauigkeit sind bei 120 BPM etwa 25 Samples bei 48 kHz.
4. Rate Wechsel zur Laufzeit (ADR 0013): Puffer neu laden und Pause (Vorschlag) oder Originalrate behalten und im Audio Thread resamplen?
5. Seek beim Streaming: Stille bis der Vorlauf da ist, oder kurzer Halt? Betrifft nur Schritt 7.
6. Braucht die Oberfläche `PlanApplied`, oder reicht `plan` in `Position`?
7. Wann entfällt `SetTempo`? Mit dem ersten Plan oder erst, wenn die Oberfläche die Tempo Karte vollständig steuert?
8. Wann wird das Testmuster abgelöst: mit 0016, oder schon vorher durch einen Schalter?
9. Obergrenze für vorgeladene Quellen (Speicher), und was passiert bei Überschreitung: Warnung, oder Stille für den Rest, bis M3?
10. Mehr als zwei Kanäle und Mono: Mischung wie oben vorgeschlagen, oder getrennte Behandlung?
11. Solo und Mute: im Plan als Startwert (Vorschlag) oder gleich über `SetParam`?

## Folgen

* Die Oberfläche kann den ganzen Song hören, ohne dass `model` sich ändert und ohne neue Befehle pro Clip Operation. Undo und Wiedergabe bleiben konsistent, weil immer das Modell die Quelle ist.
* Änderungen werden nach dem Loslassen oder gedrosselt hörbar, nicht während des Ziehens. Beim Pegel Regler und bei Vorhören gilt weiter die direkte Überholspur (`SetParam`, `NoteOn`).
* `protocol` geht auf Version 2, `Playhead { step }` fällt weg. Jeder Match auf `Event` im Workspace braucht einen neuen Arm (der Compiler zeigt sie, ADR 0002).
* Die Engine wird in Schritt 2 auf `protocol` und `rtrb` umgestellt, das war ohnehin offen. Das ist der größte Posten und gehört Spur A.
* Die Zeitanzeige über Takt 1 hinaus und der Abspielkopf über die ganze Zeitleiste kommen mit der `Position` Meldung, die Übergangslösung in der Oberfläche schrumpft zur Glättung.
* RAM Verbrauch wächst mit der Menge geladenen Audios, bis Streaming kommt. Das ist eine bewusste Grenze für M2.
* Jede neue Abhängigkeit ist ein eigener, geprüfter Schritt. `rubato` und `symphonia` bringen die Lizenzen MIT/Apache und MPL 2.0 aus TECHSTACK.md, keine GPL.

## Nachtrag: Annahme und Antworten (16.12.2026)

Beide Personen haben zugestimmt. Seit dem Vorschlag hat sich der Code bewegt: `rtrb` ersetzt `mpsc` in der Engine (PR 100), `io::load_audio` dekodiert mit `symphonia` und wandelt mit `rubato` (PR 87), die Insert Ketten tauschen fertig gebaute Effekte über einen zweiten `rtrb` Ring und geben alte über einen dritten zurück (PR 107). Daraus folgen diese Antworten.

1. **Tausch über Ringe statt `arc_swap` und `basedrop`.** Der Plan kommt als `Box` über einen eigenen `rtrb` Ring in die Engine, der alte Plan geht über einen Rückgabe Ring hinaus und wird außerhalb des Audio Threads freigegeben, genau wie bei den Insert Effekten. Geteilte Audio Puffer liegen in `Arc`, ein Plan hält sie, freigegeben werden sie nur mit dem zurückgegebenen Plan außerhalb. Damit kommt keine neue Abhängigkeit dazu.
2. **Kein Dehnen.** Der Clip Beginn bleibt auf der Zeitleiste, das Material läuft in Originalgeschwindigkeit.
3. **Position nur in Ticks.** Samples bleiben in Plan und Engine.
4. **Rate Wechsel:** Quellen neu laden, bis dahin Stille in den Bereichen.
5. **Streaming:** später mit M3.
6. **Kein `PlanApplied`.** `plan` in `Position` reicht.
7. **`SetTempo` bleibt**, bis die Oberfläche die Tempo Karte vollständig pflegt. Der Plan trägt die Tempo Tabelle aus der `TempoMap`.
8. **Testmuster** wie vorgeschlagen: es spielt nur bei leerem Plan, sobald der Plan Bereiche oder Noten hat, ist es stumm.
9. **Speicher:** keine Obergrenze in diesem Schritt, die Oberfläche zeigt Laden und Fehler.
10. **Kanäle** wie vorgeschlagen: Mono gedoppelt, mehr als zwei auf Stereo gemischt (so macht es `io::load_audio` schon).
11. **Solo und Mute** als Startwerte im Plan, live über die vorhandenen Befehle der Engine.

**Abweichung beim Protokoll.** `PROTOCOL_VERSION` wird 2 mit `Command::Seek { tick }`, `Command::SetLoop { on }` und `Event::Position { tick, plan }`. `Event::Playhead { step }` bleibt für den Übergang stehen, solange die Beat Seite das Testmuster nutzt, und entfällt mit 0016.

**Mischung in Schritt 1.** Die Bereiche des Plans laufen je Plan Spur über Lautstärke, Pan und Mute aus dem Plan in den Master, vor dessen Inserts und Begrenzer. Inserts und Meter je Plan Spur folgen in einem eigenen Schritt.

## Nachtrag: Lader der app (16.12.2026)

Schritt 4 auf Seite der app steht in `crates/app/src/clip_loader.rs` (`ClipLoader`), unabhängig vom Plan Typ der Engine. Dekodieren und Resampling kommen weiter aus `io::load_audio`.

* **Threads.** Ein kleiner Pool von Lader Threads (Standard 2) holt Aufträge aus einem Kanal und meldet Ergebnisse über einen zweiten. `request` und `poll` kehren sofort zurück, dekodiert wird nie im UI Thread und nie im Audio Thread. Die Zuordnung `AssetId` zu Zustand liegt nur beim Besitzer, ohne Sperre. Die einzige Sperre schützt die Auftragswarteschlange der Lader Threads untereinander, der Audio Thread sieht davon nichts, er bekommt nur `Arc<AudioBuffer>` im Plan.
* **Zustände.** `Loading`, `Ready(Arc<AudioBuffer>)`, `Failed(Grund)`. Jede Quelle wird einmal geladen, eine zweite Anfrage mit demselben Pfad ändert nichts. Ein gescheiterter Eintrag wird nicht von selbst wiederholt, erst ein neuer Pfad, eine neue Rate oder das Entfernen setzen ihn zurück.
* **Veraltete Ergebnisse.** Jeder Auftrag trägt eine Nummer. Ein Ergebnis zählt nur, wenn der Eintrag noch auf diese Nummer wartet, sonst verfällt es (neuer Pfad, neue Rate, entfernter Eintrag).
* **Rate Wechsel.** `set_sample_rate` lädt alle Einträge neu, bereite Puffer fallen sofort weg, ihre Bereiche spielen bis dahin Stille (Antwort 4). Aufträge für die alte Rate überspringen die Lader Threads.
* **Neu veröffentlichen.** `generation()` steigt, wenn sich die Menge der bereiten Puffer ändert oder ein Fehler dazukommt. Weicht der Wert vom Stand des letzten Plans ab, baut die app den Plan neu. Ein neuer wartender Eintrag zählt nicht.
* **Speicher.** `bytes(asset)` und `total_bytes()` melden die Größe, ohne Obergrenze (Antwort 9). Unbenutzte Quellen entfernt `retain`. Freigegeben wird ein Puffer erst, wenn auch der letzte Plan, der ihn hält, zurückgegeben ist, also nie im Audio Thread.
* **Noch nicht verdrahtet.** Die Oberfläche vergibt die `AssetId` beim Import selbst (`AssetTable` in `ui`), die app sieht dort nur den Pfad. Die Anfragen beim Import und das Neuveröffentlichen des Plans kommen mit dem Integrationsschritt 5.

## Nachtrag: Engine Seite von Schritt 2 (16.12.2026)

Umgesetzt im Crate `engine`, ohne neue Abhängigkeit und ohne Änderung an `protocol`, `model`, `io` und `ui`. Die Umstellung der Engine auf die Typen aus `protocol` ist nicht Teil dieses Schritts: die Engine bekommt `Seek` und `SetLoop` als eigene Varianten ihres `Command`, die app übersetzt sie aus `protocol`.

**Plan** (`engine::plan`). Reine Daten wie oben beschrieben: `Plan { id, sample_rate, tempo, tracks, regions, notes, loop_range }`. Quellen sind `Arc<ClipAudio>`, ein unveränderlicher Stereo Puffer mit getrennten Kanälen in der Rate der Engine (`ClipAudio::new(left, right)` passt direkt zu `io::AudioBuffer`, die Engine hängt nicht von `io` ab). `TempoTable` hält Abschnitte `(tick, sample, samples_per_tick)`, sortiert, nie leer, erster Abschnitt bei Tick 0 und Sample 0, Samples monoton. `TempoTable::from_bpm(rate, ppq, &[(tick, bpm)])` rechnet Tempo Wechsel über die exakte Summe in Abschnitte um. Tick zu Sample rundet auf, Sample zu Tick rundet ab, beides per Binärsuche ohne Allokation und mit Sättigung. `NoteEvent` steht schon im Plan, wird aber noch nicht gespielt, ein Plan mit Noten schaltet das Testmuster trotzdem stumm. `Plan::normalize` läuft in `set_plan` auf der Seite der Oberfläche: Pegel und Pan nicht endlich werden 0, sonst begrenzt (Spur bis 4.0, Bereich bis 16.0 linear), Bereiche ohne Länge oder mit unbekannter Spur fallen weg, ein Ende über `u64::MAX` wird gekürzt, Bereiche und Noten werden stabil sortiert, eine Schleife ohne Länge fällt weg.

**Tausch.** `CommandSender::set_plan(Box<Plan>)` schickt über einen eigenen `rtrb` Ring mit `PLAN_CAPACITY` (4) Plätzen, bei vollem Ring kommt der Plan als `Err` zurück. Die Engine nimmt am Anfang jedes Blocks den neuesten Plan, ältere gehen ungespielt zurück. Alte Pläne gehen über einen Rückgabe Ring (`PLAN_CAPACITY + 3` Plätze, mehr können zwischen zwei Leerungen nicht leben) an den Sender und werden dort in `send`, `set_plan` oder `reclaim` freigegeben. Die app ruft `reclaim` regelmäßig, etwa im Poll der Position, sonst bleibt ein ersetzter Plan samt Audio bis zum nächsten Senden im Speicher. Im Audio Thread wird weder ein Plan noch ein `Arc<ClipAudio>` freigegeben, ein Test zählt dafür auch die Freigaben in `render`. Ändert sich mit dem Tausch die Tempo Tabelle, bleibt der Tick stehen und die Sample Position folgt, sonst bleibt die Sample Position.

**Songposition.** Ein `u64` Zähler in Samples ab Songanfang, sobald ein Plan da ist. `Seek { tick }` rechnet mit der Tempo Tabelle des aktuellen Plans um und ist ohne Plan wirkungslos. `SetLoop { on }` schaltet die Schleife aus `Plan::loop_range`. Die Schleife springt nur, wenn die Position ihr Ende von vorne erreicht, sample genau auf den Anfang. Hinter dem Ende läuft die Wiedergabe weiter. `Play` setzt an der stehenden Position fort, `Stop` hält sie fest.

**Überblendung.** Seek, Schleifenende, Plan Tausch, Play und Stop blenden linear über `PLAN_FADE_FRAMES` = 64 Frames über (1,3 ms bei 48 kHz). Der bisherige Strom läuft dabei als Schweif an seiner Position weiter und blendet aus, der neue blendet ein. Am Schleifenende klingt also kurz das Material hinter dem Ende aus, während der Anfang einblendet. Kommt während einer Überblendung das nächste Ereignis, bleibt nur der lautere der beiden auslaufenden Ströme. Der Wert bleibt nach Hörtest offen.

**Mischung.** Je Stück spielt die Engine alle Bereiche, die `[pos, pos + frames)` überlappen, mit Versatz im Block, Offset in die Quelle und Kürzung am Ende des Bereichs und der Quelle. Je Plan Spur wirken Pegel, Pan (gleiche Leistung wie beim Testmuster), Mute und Solo als feste Werte aus dem Plan, Änderungen kommen mit dem nächsten Plan und damit über die Überblendung. Die Summe geht in den Master Bus vor Master Lautstärke, Master Inserts und Begrenzer. Ein Plan für eine andere Rate spielt Stille, die Position läuft weiter. Eine Binärsuche schneidet die Bereiche ab, die erst nach dem Stück beginnen, die davor werden einzeln geprüft. Für Hunderte Bereiche reicht das, ein Index nach Ende folgt bei Bedarf.

**Testmuster.** Ohne Plan oder mit leerem Plan läuft es unverändert, der Golden Hash bleibt gleich. Sobald der Plan Bereiche oder Noten hat, feuert es nicht mehr, klingende Stimmen blenden aus.

**Position für die Oberfläche.** `Engine::position()` liefert einen `PositionReader`, `read()` gibt `SongPosition { tick, plan }` zurück. Die Engine schreibt am Ende jedes Blocks die Position des nächsten Frames, Tick und Plan über einen Seqlock aus Atomics, ein Leser sieht nie ein gemischtes Paar. Ohne Plan ist beides 0, die app vergibt Plan Kennungen also ab 1. Die app liest etwa 60 mal pro Sekunde und schickt daraus `Event::Position`. Der Ausgang ist um `Engine::latency_samples` verspätet, das zieht die app bei Bedarf ab.

## Nachtrag: Übergabe des Songs an die app (16.12.2026)

Schritt 3, Teil "Veröffentlichen des Plans bei Änderungen, gedrosselt", steht ohne Plan Typ der Engine.

* **Schnittstelle.** `ui` meldet über das Trait `SongSink` (`crates/ui/src/song/publish.rs`) einen unveränderlichen `SongSnapshot`: das Projekt als `Arc<Project>`, die benutzten Audio Dateien aus der `AssetTable` (`AssetId`, Pfad, Dauer, `nominal_ticks`, nach Kennung sortiert) und eine Revision, die mit jeder Meldung steigt. Ohne app gilt `NoSink`. Die app speist den Empfänger über `Ports` und `run_with_ports` ein.
* **Tempo und Schleife im Stand.** Tempo und Schleifenbereich liegen heute nicht im Projekt, sondern in Transportleiste und Zeitleiste. Der Stand trägt deshalb bei Tick 0 das Tempo der Transportleiste in der Tempo Karte und den Schleifenbereich der Zeitleiste in `loop_range`, auch bei ausgeschalteter Schleife (ein und aus schaltet `SetLoop`). `model` bleibt unberührt.
* **Ein Haken.** Jede übernommene Änderung läuft über `SongPage::project_edited` und zählt dort die Revision der Seite hoch (Edits, Undo, Redo, Import, neues Projekt, Demo). Die Shell prüft in jedem Timer Takt den Schlüssel aus dieser Revision, Tempo und Schleifenbereich.
* **Drosselung.** Höchstens eine Meldung je 50 ms, Änderungen dazwischen fallen zusammen, der letzte Stand kommt immer an. Solange ein Zug in der Zeitleiste oder an einem Spurkopf läuft, gibt es keine Meldung, der Endstand folgt beim Loslassen.
* **app.** `ChannelSink` schickt den Stand über einen Kanal an einen eigenen Thread (`crates/app/src/song_port.rs`), der UI Thread wartet nie. Dort verlangt `ClipSync` jede benutzte Datei beim `ClipLoader` und entfernt unbenutzte mit `retain`, ein Fehler steht je Quelle und Pfad einmal auf stderr. Die Mock Engine und eine Brücke ohne Gerät laden nichts.
* **Offen für Schritt 5.** `SongOwner::plan_due` meldet, wann der Plan neu zu bauen ist (neue Revision oder neue Generation des Laders). Dort kommen Plan Bau und Versand an die Engine hinzu. Ein Wechsel der Rate in den Audio Einstellungen erreicht den Lader noch nicht (`ClipLoader::set_sample_rate` ist da, die Verdrahtung fehlt).

## Nachtrag: Schritt 1 und Oberfläche aus Schritt 3 (16.12.2026)

Umgesetzt im Branch `feat/protocolv2`, ohne Engine und ohne Plan.

* **Protokoll.** `PROTOCOL_VERSION` ist 2 mit `Command::Seek { tick: u64 }`, `Command::SetLoop { on: bool }` und `Event::Position { tick: u64, plan: u32 }`, `Event::Playhead { step }` bleibt (siehe Nachtrag in [0002](0002-protocol-v1.md)). `plan` ist 0, solange es keinen Plan gibt.
* **Schleifenbereich für die Mock Engine.** Die echte Engine bekommt den Bereich mit dem Plan, gebaut aus dem `SongSnapshot` (Nachtrag "Übergabe des Songs an die app"). Die Mock Engine sieht keinen Stand und keinen Plan. Sie bekommt den Bereich der Zeitleiste über `EngineLink::set_loop_range`, eine Methode der Verbindung neben dem Protokoll mit leerer Voreinstellung. Die Shell gleicht ihn bei jedem Timer Takt ab und gibt ihn nur bei einer Änderung weiter, vor jedem `SetLoop`. Die Brücke der app braucht die Methode nicht und behält die leere Voreinstellung.
* **Mock Engine.** Sie zählt die Position in Ticks je Abschnitt (Play, Seek, Tempowechsel, Schleifensprung) aus der vergangenen Zeit, meldet `Position` höchstens alle 16 ms während der Wiedergabe sowie nach `Stop` und `Seek`, lässt die Position bei `Stop` stehen und setzt bei `Play` dort fort. Mit eingeschalteter Schleife und gültigem Bereich springt sie am Ende von innen auf den Beginn, der Überhang bleibt, und ein `Play` außerhalb des Bereichs beginnt an seinem Anfang, wie die Uhr der Oberfläche es schon tat. Ein Songende kennt sie nicht, ohne Schleife läuft die Position weiter. Den Step des Testmusters leitet sie aus der Position ab.
* **Oberfläche.** Die `PlayheadClock` folgt ab dem ersten `Position` Ereignis nur noch diesem, Steps bewegen den Kopf dann nicht mehr, und `Stop` lässt ihn stehen. Ohne `Position` bleibt das Aufwickeln der Steps samt Rücksprung bei `Stop`, so verhält sich die echte Engine bis Schritt 5 wie vorher. Die Glättung zwischen den Meldungen ist unverändert. Die Zeitanzeige zeigt weiter Takt, Zählzeit und Sechzehntel (`003.2.01`) und liest dieselbe Uhr, mit `Position` also über den ganzen Song.
* **Befehle.** Klick ins Lineal, Marker und Sektionen schicken `Seek` (über `SongEvent::Seek`), "Zum Anfang" schickt `Seek { tick: 0 }` statt `Stop`, der Schleifen Schalter schickt `SetLoop`. Nichts davon kommt in die Historie.
* **Noch offen für Schritt 5** (erledigt, siehe Nachtrag "Integration, Schritt 5"). Die Brücke in `crates/app/src/bridge.rs` übersetzt `Seek` und `SetLoop` nicht (`translate` gibt `None`, `BridgeCore::send` ändert nichts, beide mit TODO), und `BridgeCore::poll` meldet weiter nur `Playhead`, nicht die `SongPosition` aus `Engine::position()`. Bis dahin wirken Springen und Schleife mit der echten Engine nur in der Anzeige, wie bisher.

## Nachtrag: Integration, Schritt 5 (16.12.2026)

Umgesetzt im Branch `feat/planwire`, ohne Änderung an `model`, `protocol`, `ui` und ohne neue Abhängigkeit. Mit der echten Engine klingen Audio Clips der Zeitleiste jetzt.

* **Plan Bauer** (`crates/app/src/plan_build.rs`). Reine Funktion `build_plan` ohne gpui und ohne `ui`: Projekt, Angaben der Quellen (`AssetTiming`: Dauer und `nominal_ticks`) und die bereiten Puffer des Laders ergeben den `Plan`. Tempo Tabelle aus allen Tempo Punkten der `TempoMap` (`TempoTable::from_bpm`, PPQ 960). Beginn und Ende eines Clips laufen über diese Tabelle und runden wie `Seek` in der Engine. Der Offset ist der Anteil von `offset` an `nominal_ticks`, mal der Dauer der Datei, also wie bei der Wellenform. Fehlt `nominal_ticks`, gilt die Tempo Karte ab Tick 0. Kein Dehnen, die Länge endet spätestens am Ende des Materials, ein Bereich ohne Länge fällt weg. Pegel linear aus `gain_db`. Plan Spuren sind die Spuren des Projekts in derselben Reihenfolge mit Lautstärke, Pan, Mute und Solo, der Spurindex eines Bereichs ist der Index in `Project::tracks`. Die Schleife wird in Samples umgerechnet. Quellen, die laden oder gescheitert sind, fehlen. Plan Kennungen vergibt `PlanIds` ab 1, auch nach einem Überlauf nie 0.
* **Puffer ohne Kopie.** Der Lader wandelt jede Datei einmal im Lader Thread in `ClipAudio` und hält sie als `Arc<ClipAudio>` (statt `Arc<AudioBuffer>`). Jeder Plan teilt diesen `Arc`, ein neuer Plan kopiert kein Audio, und eine Quelle liegt nur einmal im Speicher.
* **Besitz und Weg.** Der Thread des Songs besitzt den Lader und baut den Plan, sobald `SongOwner::plan_due` meldet (neue Revision, neue Generation des Laders oder neue Engine). Der `CommandSender` der Engine hat einen einzigen Besitzer, die Brücke im UI Thread. Dazwischen liegt ein Kanal (`crates/app/src/plan_link.rs`, `PlanOutbox` und `PlanInbox`). `BridgeCore::poll` reicht den neuesten Plan mit `set_plan` weiter, ältere fallen im UI Thread weg, ein Plan bei vollem Ring wartet auf den nächsten Poll. Im selben Poll läuft `reclaim`, ersetzte Pläne und ihr Audio werden dort freigegeben, nie im Audio Thread.
* **Rate Wechsel.** Hängt die Brücke eine neue Engine ein (Audio Einstellungen), meldet sie deren Rate über `PlanInbox::engine_changed` an den Thread des Songs. Der ruft `ClipLoader::set_sample_rate` (bei gleicher Rate ohne neues Laden) und baut den Plan neu, denn die neue Engine hat keinen. Bis die Quellen in der neuen Rate da sind, spielt ein Plan ohne Bereiche (Antwort 4).
* **Protokoll in der Brücke.** `translate` übersetzt `Seek` und `SetLoop` in die Befehle der Engine. Die Brücke merkt sich den Schleifen Schalter und gibt ihn einer neuen Engine mit. `BridgeCore::poll` liest den `PositionReader` der Engine (vor dem Umzug in den Callback genommen, in `adopt` getauscht) und meldet `Event::Position { tick, plan }` bei jeder Änderung, höchstens alle 16 ms (`POSITION_INTERVAL`) und nach `Stop` und `Seek` einmal sofort. Ohne Plan (Kennung 0) gibt es keine Meldung, dann bewegt weiter der Step des Testmusters die Anzeige. Die Latenz des Begrenzers wird nicht abgezogen.
* **Tests.** Umrechnung bei 120 und 90 BPM und über einen Tempowechsel, Offset, Pegel, Kürzung, Schleife, fehlende Quellen, Spuren und Kennungen. Zwei Ende zu Ende Tests rendern offline: eine WAV über den Lader und den Plan Bauer in einer Demo Engine, und ein Stand über den Thread des Songs. Beide prüfen, dass das Material sample genau an seiner Stelle erklingt. Der Test ohne Allokation (`crates/engine/tests/no_alloc.rs`) tauscht jetzt auch Pläne und springt mitten in einer Überblendung und schickt zwei Pläne in einem Block.
* **Offen.** Von Hand zu prüfen: Drag einer WAV oder MP3, Play, Seek, Schleife, Wechsel der Rate. Nach einem Wechsel von Gerät oder Rate beginnt die neue Engine bei Position 0. MIDI Clips bleiben stumm (Schritt 6), Streaming kommt mit Schritt 7.

* **Noch offen für Schritt 5.** Die Brücke in `crates/app/src/bridge.rs` übersetzt `Seek` und `SetLoop` nicht (`translate` gibt `None`, `BridgeCore::send` ändert nichts, beide mit TODO), und `BridgeCore::poll` meldet weiter nur `Playhead`, nicht die `SongPosition` aus `Engine::position()`. Bis dahin wirken Springen und Schleife mit der echten Engine nur in der Anzeige, wie bisher.

## Nachtrag: Engine Seite von Schritt 6, Noten des Plans (16.12.2026)

Umgesetzt im Crate `engine` mit einer kleinen Ergänzung in `dsp`, ohne neue Abhängigkeit und ohne Änderung an `protocol`, `model`, `app` und `ui`.

* **Schnittstelle für den Plan Bauer.** Unverändert `Plan::notes: Vec<NoteEvent>` mit `NoteEvent { sample: u64, on: bool, pitch: u8, velocity: f32, track: usize }`. `sample` in Samples der Engine Rate auf der Zeitleiste, `pitch` MIDI 0 bis 127, `velocity` 0 bis 1 (beim Aus ohne Wirkung), `track` Index in `Plan::tracks`. Die Wiederholung von Pattern Clips und das Abschneiden am Clip Ende löst der Bauer auf, wie oben beschrieben. Die Reihenfolge ist egal.
* **Normalisieren.** `Plan::normalize` (läuft in `set_plan`) entfernt Noten mit unbekannter Spur, Tonhöhe über 127 und ein Ein bei `u64::MAX`, sortiert nach Sample mit Aus vor Ein am selben Sample, beendet eine überlappende Note gleicher Spur und Tonhöhe dort, wo die nächste beginnt, entfernt ein Aus ohne Ein und beendet ein Ein ohne Aus mit dem Inhalt des Plans (letztes Ende eines Bereichs oder letzte Note, mindestens ein Sample nach dem Beginn). Danach hat jedes Ein ein späteres Aus. Der Bauer soll das trotzdem selbst richtig machen, die Regeln sind ein Netz, keine Schnittstelle.
* **Instrumente gehören der Engine, nicht dem Plan.** Abweichend von der Idee, Instrumente im Plan mitzuschicken: Die Engine legt beim Bau (außerhalb des Audio Threads) für die Plan Spuren 0 bis `PLAN_NOTE_TRACKS` − 1 (64) je einen eingebauten Synth aus `dsp` mit `NOTE_VOICES` (16) festen Stimmen an, rund 8 KB je Spur. Sie überleben jeden Plan Tausch, Stimmen klingen über einen Tausch hinweg sauber aus, ohne dass ein alter Plan länger leben muss, und Live Noten (`NoteOn` und `NoteOff` aus 0016) können später in dieselben Stimmen gehen. Noten auf Spuren ab 64 bleiben still. Die Wahl des Instruments je Spur oder Channel kommt mit 0016 (`ChannelSource`), bis dahin klingt jede Spur gleich: Dreieck und Sinus eine Oktave höher, Tiefpass 6 kHz, Attack 3 ms, Release `NOTE_RELEASE_SECONDS` (0,15 s), mittig.
* **Zeit.** Je Stück (höchstens 256 Frames) reicht die Engine die Ereignisse in `[pos, pos + frames)` mit ihrem Versatz an den Synth der Spur, sample genau und unabhängig von der Blockgröße. Ein Plan für eine andere Rate lässt seine Noten schweigen.
* **Mischung.** Jedes Instrument läuft über Pegel, Pan (gleiche Leistung), Mute und Solo seiner Plan Spur in dieselbe Summe wie die Audio Bereiche, vor Master Lautstärke, Master Inserts und Begrenzer. Die Werte fahren als Rampe über `PARAM_RAMP_MS`, damit ein neuer Plan mit anderem Pegel nicht knackt, während Stimmen ausklingen. Noten stummer Spuren werden gar nicht erst gespielt. Die Überblendung der Bereiche (Schweif) gilt für Noten nicht, sie blenden über ihre Hüllkurven.
* **Alle Noten aus.** Seek, Schleifenende, Stop und Plan Tausch lassen alle Stimmen in `PLAN_FADE_FRAMES` Frames ausklingen, auch schon losgelassene (`Synth::release_all_in`, neu in `dsp` mit `Adsr::release_in`). Eine Note, die vor der neuen Position begann, startet nicht neu, auch nicht nach Play. Weil die app den Plan bei jeder Änderung neu schickt, endet damit auch eine gehaltene Note bei jeder Bearbeitung während der Wiedergabe, bis zu ihrem nächsten Ein. Das ist für Schritt 6 so gewollt, ein Abgleich, welche Noten im neuen Plan weiterlaufen, folgt bei Bedarf.
* **Speicher.** `render` legt nichts an und gibt nichts frei, ein Test zählt beides mit Noten, Tausch, Seek und Schleife. Ohne Noten rechnet kein Instrument, der Golden Hash bleibt gleich.
* **Offen nach Hörtest.** Klang des eingebauten Instruments, Länge des Ausklingens bei Sprüngen (heute wie die Überblendung 64 Frames), Zahl der Spuren und Stimmen.

## Nachtrag: MIDI Clips im Plan Bauer, Schritt 6 (16.12.2026)

Umgesetzt im Branch `feat/midiplan`, ohne Änderung an `model`, `protocol`, `ui` und ohne neue Abhängigkeit. Mit der echten Engine klingen MIDI Clips jetzt über das eingebaute Instrument ihrer Spur.

* **Plan Bauer** (`crates/app/src/plan_build.rs`). Jede Note eines `ClipContent::Midi` wird zu einem Ein und einem Aus: Beginn des Clips plus Tick der Note, über dieselbe Tempo Tabelle wie die Audio Bereiche, also mit Tempowechseln und gleicher Rundung. Abgeschnitten wird am Clip Ende: eine Note, die über das Ende läuft, endet dort, eine Note ab dem Ende und eine Note ohne Länge fallen weg. Der Anschlag wird `velocity / 127`, das Aus trägt 0. `track` ist der Index in `Project::tracks`, wie bei den Bereichen. MIDI Clips zählen unabhängig von der Art der Spur.
* **`offset` wirkt bei MIDI nicht.** Piano Roll und Ghost Notes ignorieren `Clip::offset` (siehe `ghosts.rs` und `slip.rs`), Noten beginnen dort am Clipanfang. Der Plan Bauer macht es genauso, gehört wird, was gezeigt wird. Soll `offset` für MIDI einmal wirken, ändern sich Anzeige und Bauer gemeinsam.
* **Noten ohne Länge im Plan.** `Plan::normalize` sortierte das Aus einer Note, deren Ein und Aus auf dasselbe Sample fallen, vor ihr Ein, verwarf es als Aus ohne Ein und ließ das Ein bis zum Ende des Plans hängen. Jetzt gehört vor dem Sortieren jedes Aus in Eingangsreihenfolge zum letzten offenen Ein derselben Spur und Tonhöhe, liegt es auf demselben Sample, rückt es ein Sample nach hinten. Die Note dauert also ein Sample. Ein Aus vor einem Ein am selben Sample beendet weiter die vorige Note.
* **Volle Warteschlange im Synth.** Je Stück reiht der Synth einer Spur höchstens 256 Ereignisse ein. Bisher wurde ein Ein bei voller Warteschlange still verworfen, ein Aus griff dagegen sofort, also möglicherweise vor einem noch wartenden Ein derselben Tonhöhe, und diese Note hing. Jetzt gilt:
  * `Synth::note_on` meldet, ob die Note eingereiht wurde. Ein Aus, das nicht mehr passt, merkt sich der Synth in einer Maske (ein Bit je Tonhöhe) und führt es am Ende des Blocks aus, in dem die Warteschlange leer wird, also nach allem, was vor ihm eingereiht war. Alle Noten aus leert auch die Maske.
  * `NoteBank::schedule` merkt sich je Spur die Tonhöhen, deren Ein verworfen wurde, und verwirft auch deren Aus, im selben oder einem späteren Stück. Das stimmt, weil `normalize` Ein und Aus je Spur und Tonhöhe abwechseln lässt. Jeder Sprung (`release_all`) vergisst die Marken. Ein und Aus einer Note fallen also gemeinsam weg.
  * Feste Größen, beim Bau der Engine angelegt, im Audio Thread keine Allokation, keine Sperre, keine Ausgabe.
* **Tests.** Umrechnung mit Tempowechsel, Abschneiden, Offset, Anschlag und Spurindex im Bauer. Zwei Ende zu Ende Tests rendern offline: ein MIDI Clip über `build_plan` in einer Demo Engine und ein `SongSnapshot` über den Thread des Songs (`--all-features`). Beide prüfen, dass die Note sample genau beginnt und mit ihrer Release endet. Dazu Regressionstests für die Note ohne Länge (`normalize`), das zurückgestellte Aus (`dsp`) und ein überfülltes Stück im `NoteBank`.
* **Offen.** Von Hand zu prüfen: MIDI Clip zeichnen, Play, Seek, Schleife, Bearbeiten während der Wiedergabe. Pattern Clips kommen mit 0016.

## Nachtrag: Live Mixer der Plan Spuren (16.12.2026)

Umgesetzt im Branch `feat/planlive`, ohne Änderung an `model`, `protocol`, `ui` und ohne neue Abhängigkeit. Bisher wirkten Lautstärke, Pan, Mute und Solo einer Clip Spur erst mit dem nächsten Plan, und jeder Tausch beendet gehaltene Noten. Die Meter im Mixer zeigten nur die drei Spuren des Testmusters.

* **Kein Weg über das Protokoll.** Der Mixer schickt für Spuren keinen Befehl, er ändert das Projekt (`MixerEdit`), und die Oberfläche meldet den neuen Stand. `SetParam` könnte die Werte tragen, die Vergabe der `ParamId` ist aber weiter offen (ADR 0002) und braucht beide Personen. Deshalb erkennt der Thread des Songs selbst, dass sich nur Mixer Werte geändert haben. Sobald `ParamId`s vergeben sind, kann `SetParam` dieselben Engine Befehle auslösen.
* **Engine.** Neuer Befehl `Command::SetPlanTrack { track, value }` mit `PlanTrackValue::{Gain, Pan, Mute, Solo}`. Die Engine schreibt den Wert in die Spur des aktuellen Plans (begrenzt wie `Plan::normalize`, nicht endliche Werte und unbekannte Spuren ändern nichts). Jede Plan Spur bis `PLAN_MIX_TRACKS` (64) hat im neuen `PlanMixer` (`crates/engine/src/plan_mix.rs`) einen Bus mit eigenem Fader: Audio Bereiche (mit Pegel des Bereichs und Überblendung) und das Instrument der Spur mischen in den Bus, der Fader fährt Pegel, Pan (gleiche Leistung), Mute und Solo als Rampe über `PARAM_RAMP_MS` und führt in die Summe vor Master Lautstärke, Master Inserts und Begrenzer. Ein Fader, dessen Spur im letzten Stück keinen Inhalt hatte, springt auf sein Ziel, ein Bereich oder eine Note beginnt also sofort mit vollem Pegel. Ein Bereich auf einer stummen Spur wird bei Fader auf 0 nicht gemischt, zählt aber als Inhalt, Einschalten oder das Ende eines Solos anderswo fahren also die Rampe und knacken nicht. Live Mute und Solo verwerfen nur das Ein neuer Noten, ein Aus geht immer durch, sonst hinge eine gehaltene Note und klänge nach dem Einschalten wieder. Spuren ab 64 mischen wie vorher mit den festen Werten ihres Plans, ohne Live Werte und ohne Meter. Ein live gesetztes Solo auf einer Spur unter 64 schaltet Spuren ab 64 trotzdem stumm, dort ohne Rampe, also hart. Das bleibt so, solange es selten mehr als 64 Spuren gibt. Busse, Fader und Messwerte entstehen mit der Engine, `render` legt nichts an und gibt nichts frei, `no_alloc` prüft das mit Live Werten, Tausch, Seek und mehr Spuren als der Mixer fasst.
* **Regel beim Tausch.** Ein neuer Plan bringt seine Startwerte mit und ersetzt alle Live Werte, die Fader fahren per Rampe dorthin. Das Modell bleibt die einzige Wahrheit, denn die app baut jeden Plan aus dem aktuellen Modell und trägt Live Werte auch in einen Plan ein, der noch auf die Engine wartet (siehe unten). Abweichend von der Idee im Auftrag gibt es also kein Gedächtnis je Spurindex über einen Tausch hinweg, es würde nach einem neuen Projekt alte Werte behalten. Neu ist auch: der auslaufende Strom einer Überblendung läuft über die Fader des neuen Plans, nicht mehr mit den Werten seines alten.
* **Meter.** Die Pegelbank hat zwischen den Spuren des Testmusters und dem Master einen Platz je Plan Spur bis `PLAN_MIX_TRACKS`, gemessen nach dem Fader, je Stück wie die Spuren. `MeterReader::plan_track` und `take_plan_track` lesen sie.
* **Thread des Songs** (`crates/app/src/song_port.rs`, `crates/app/src/plan_live.rs`). `SongOwner::next_update` vergleicht den neuen Stand mit dem des letzten Plans oder der letzten Live Werte. Unterscheiden sich die Projekte nur in `volume_db`, `pan`, `mute` und `solo` von Spuren (gleich viele Spuren, alles andere gleich, auch Felder, die später dazukommen), bei denselben Quellen, derselben Generation des Laders und derselben Engine, gehen Live Werte statt eines Plans an die Brücke (`mix_changes`, Pegel linear wie im Plan Bauer). Sonst kommt ein Plan wie bisher, er trägt auch die neuen Mixer Werte. Eine neue Revision ohne Änderung schickt nichts. Plan Spuren sind die Projekt Spuren in der Reihenfolge des Plan Bauers, `plan_track_ids` liefert die `TrackId` je Index und geht mit jedem Plan an die Brücke.
* **Weg zur Engine** (`crates/app/src/plan_link.rs`). Pläne und Live Werte laufen über denselben Kanal in der Reihenfolge des Sendens. `PlanInbox::deliver` reicht erst den neuesten Plan, dann die Live Werte als `SetPlanTrack` an die Engine. Ein neuer Plan verwirft ältere Live Werte, denn er ist später aus dem Modell gebaut. Live Werte nach einem Plan, der wegen vollem Ring noch wartet, gehen an den laufenden Plan und zugleich in den wartenden.
* **Pegel der Clip Spuren** (`crates/app/src/bridge.rs`). `meter_events_with_plan` meldet nach den Spuren des Testmusters den Pegel jeder Plan Spur als `Event::Level` mit ihrer `TrackId`. Projekt Spuren zählen ab 0 wie die Spuren des Testmusters, bei gleicher Id gilt nur die Clip Spur, je Id kommt höchstens ein Pegel.
* **Tests.** Offline Render Tests in `crates/engine/tests/plan_mix.rs`: ein Fader klingt innerhalb der Rampe ohne Tausch und ohne Sprung, bei allen Blockgrößen, Pan, Mute und Solo live, eine vom Plan stumme Spur lässt sich live einschalten, ein neuer Plan bringt seine Werte, Live Werte erreichen gehaltene Noten, unbrauchbare Werte und Spuren ändern nichts, Spuren hinter dem Mixer spielen mit ihren Planwerten, Meter je Plan Spur nach dem Fader und unabhängig von der Blockgröße. In der app: Vergleich der Stände, Reihenfolge der Ids wie im Plan Bauer, Live Werte im Kanal und im wartenden Plan, Pegel mit `TrackId`, und ein Ende zu Ende Test über den Thread des Songs (`--all-features`).
* **Offen.** Von Hand zu prüfen: Fader, Pan, Mute und Solo im Mixer während der Wiedergabe mit Audio und MIDI Clips, Meter der Clip Spuren. Ein Fader Zug im Mixer erreicht die Engine so oft, wie die Oberfläche Stände meldet (höchstens alle 50 ms), dazwischen glättet die Rampe.

## Nachtrag: Songende, Wiedergabe beginnt von vorn (17.12.2026)

Wunsch: Kommt nach dem letzten Clip nichts mehr, spielt der Song ohne Halt und ohne Lücke wieder vom Anfang.

* **Plan** (`crates/engine/src/plan.rs`). Neues Feld `Plan::song_end: Option<u64>`, das Songende in Samples. `Plan::normalize` verwirft ein Songende bei 0. `None` heißt: kein Songende, die Position läuft weiter wie bisher. Der Plan gehört dem Crate `engine`, `protocol` und `model` bleiben unverändert.
* **Plan Bauer** (`crates/app/src/plan_build.rs`). Das Songende ist das Ende des letzten Clips über alle Spuren, Audio und MIDI, über dieselbe Tempo Tabelle wie die Clips (`tick_to_sample(clip.end())`), Tempo Wechsel wirken also. Ein Audio Clip zählt mit seinem Ende auf der Zeitleiste, auch wenn sein Material vorher endet oder seine Quelle noch lädt, damit Gehörtes und Gezeigtes übereinstimmen. Ohne Clips gibt es kein Songende. Anders als `song_length` der Oberfläche wird nicht auf einen Takt aufgerundet: der Song beginnt direkt nach dem letzten Clip von vorn.
* **Engine** (`crates/engine/src/playback.rs`). Der Sprung geschieht im Audio Thread, sample genau, ohne Umweg über die Oberfläche: das Stück endet genau am Songende, die Position springt auf Sample 0 (Tick 0, Songanfang, nicht der Beginn des ersten Clips), mit derselben Überblendung über `PLAN_FADE_FRAMES` (64 Frames) wie am Schleifenende, klingende Noten klingen aus. Schleife und Songende teilen sich die Naht (`wrap_to`).
* **Schleife hat Vorrang.** Ist die Schleife eingeschaltet und hat der Plan einen Bereich, gilt nur die Schleife, das Songende wirkt nicht, auch nicht hinter dem Schleifenende. Das Songende gilt nur bei ausgeschalteter Schleife (oder ohne Bereich).
* **Seek hinter das Songende.** Läuft die Wiedergabe und steht die Position am oder hinter dem Songende (Seek dorthin, ein kürzerer Plan, Schleife hinter dem Songende ausgeschaltet), springt sie sofort an den Anfang, mit Überblendung. Im Stillstand bleibt sie, wo der Seek sie hinsetzt, Play beginnt dann am Anfang.
* **Leerer Song.** Ohne Songende ändert sich nichts: die Position läuft weiter, das Testmuster spielt nur ohne Inhalt, der Golden Hash bleibt.
* **Sehr kurzes Songende.** Ein Songende unter `PLAN_FADE_FRAMES` (64 Samples) wirkt nicht, die Position läuft weiter. Sonst spränge der Strom, bevor er eingeblendet ist, und bliebe in winzigen Stücken fast still. In der Praxis kommt das nur bei einem Clip von unter 64 Samples vor.
* **Oberfläche.** Der Abspielkopf folgt `Event::Position`. Ein Rücksprung ist für die `PlayheadClock` immer ein harter Sprung, wie am Schleifenende. Zwischen zwei Meldungen läuft der Kopf höchstens bis kurz vor das nächste Sechzehntel über das Songende hinaus, dann steht er auf der gemeldeten Stelle. Keine Änderung in `ui`, nur ein Test.
* **Tests.** Offline Render Tests in `crates/engine/tests/plan_playback.rs`: Sprung genau am Songende bei allen Blockgrößen mit sample genauer Überblendung, Stille vor dem ersten Clip in jeder Runde, Naht ohne Knacken, Vorrang der Schleife, Seek hinter das Ende im Lauf und im Stillstand, Plan ohne Songende läuft weiter, Tausch auf einen kürzeren Plan hinter der Position (sofortiger Sprung, alter Plan als Schweif, ohne Knacken), Songende unter der Überblendung wirkt nicht. `crates/engine/tests/no_alloc.rs`: Sprünge am Songende mit Seek, Schleife, Plan Tausch auf verschieden lange Songs, Stop und Play allokieren nicht, mit Schleife bleibt die Position vor deren Ende. Plan Bauer: Songende mit MIDI Clip und Tempo Wechsel, ladende Quellen zählen, leerer Song ohne Songende. Oberfläche: Rücksprung des Kopfes ohne Schleife.
* **Offen.** Von Hand zu prüfen: Wiedergabe über das Songende mit Audio und MIDI Clips, mit und ohne Schleife.
