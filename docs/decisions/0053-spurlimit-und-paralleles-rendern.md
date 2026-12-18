# 0053 Spurlimit 128 und paralleles Rendern (Teil 1 umgesetzt, Teil 2 Vorschlag)

Status: Teil 1 (Spurlimit) ist umgesetzt, Teil 2 (paralleles Rendern) ist ein Vorschlag ohne Code. Betrifft nur Spur A (`crates/engine`, dazu ein Handgriff in `crates/app/src/rt_priority.rs`). `model` und `protocol` bleiben unberührt. Quelle ist Issue #298 (Audit vom 18.12.2026). Baut auf [0019-clip-playback.md](0019-clip-playback.md) (Mixer, Busse, Inserts), [0024-graph-in-callback.md](0024-graph-in-callback.md) und [0046-sends-in-der-engine.md](0046-sends-in-der-engine.md) auf.

## Kontext

Der Audio Callback rechnet alle Spuren, Busse, Inserts und Sends nacheinander auf einem Thread (`PlanMixer::finish`, `crates/engine/src/plan_mix.rs`). Das Audit hat bei 128 Frames (Budget 2,667 ms bei 48 kHz) gemessen:

* 64 Spuren mit EQ und Kompressor: 28 % des Budgets im Mittel, 37 % im p99.
* 64 Spuren mit EQ, Kompressor und Hall auf jeder Spur: 55 bis 66 % im Mittel, 92 bis 107 % im p99, 127 bis 153 % im Maximum. Das sind Aussetzer.

Dazu kam eine harte Grenze: `PLAN_MIX_TRACKS` war 64. Spuren ab Index 64 hatten keinen Fader, keine Inserts und keine Meter. Die ROADMAP verlangt aber "100 Spuren mit je zwei Effekten auf einem aktuellen Achtkern Rechner unter 50 Prozent CPU".

Die beiden Teile sind getrennt zu entscheiden: das Limit ist eine kleine, sichere Änderung und wird jetzt umgesetzt. Paralleles Rendern ändert die Architektur des Callbacks und braucht eine Entscheidung beider Personen, bevor jemand es baut.

## Teil 1: Entscheidung, umgesetzt

`PLAN_MIX_TRACKS` und `PLAN_NOTE_TRACKS` sind 128. Alle Tabellen der Engine hängen an diesen Konstanten.

### Was an 64 hing

* **Monitor Maske.** `monitor.rs` hielt die überwachten Spuren in einem `AtomicU64`, `1u64 << track` hätte ab Spur 64 falsch gerechnet. Die Maske ist jetzt ein Feld aus `MASK_WORDS = PLAN_MIX_TRACKS.div_ceil(64)` Atomics, `MonitorMask` (`[u64; MASK_WORDS]`) wandert vom Leser über `MonitorBlock` in `PlanMixer::add_input`. Die Maske wächst mit der Konstante mit, es gibt keine feste Breite mehr.
* **Nicht betroffen, aber geprüft:** Noten Bitmasken (`u128` je Tonhöhe, nicht je Spur), `taken: u64` in `hand_over_streams` (zählt Stream Zellen, nicht Spuren, siehe Offenes), Overrides und Lane Felder (`PLAN_MAX_LANES = 256`, eigene Grenze), `Plan::normalize` (Felder mit `PLAN_MIX_TRACKS`), `insert_sync` in der app (Ketten Zuteilung, alle Schleifen laufen bis `PLAN_MIX_TRACKS`), `bridge::meter_events_with_plan` (liest je Plan Spur aus der Bank, Spuren ohne Meter fehlen von selbst). `plan_build` kennt nur `PLAN_MAX_LANES`, `master_sync` und die Oberfläche kennen die Grenze nicht.
* **Ein Test nahm 99 als "Ziel fehlt".** Mit 128 Spuren gibt es das Ziel. `plan.rs` nimmt jetzt `PLAN_MIX_TRACKS + 40`.

### Kein Rückschritt für kleine Projekte

Mit der bloßen Konstante 128 wäre ein Projekt mit 8 Spuren langsamer geworden, weil `begin_at`, `wire`, `finish`, `commit_meters`, das Leeren der Lane Felder, `used`/`content`, die Noten Schleife und der Aufräumlauf der Ketten über alle Plätze laufen. Gemessen: 8 Spuren nur Clips stiegen von 11,2 auf 15,4 µs. Jetzt gilt:

* `PlanMixer::span` ist die Zahl der Spuren, die das laufende Stück rechnet: die des Plans (höchstens `PLAN_MIX_TRACKS`) und die des Stücks davor, die der Plan verloren hat. Die verlorenen werden **einmal** aufgeräumt (Fader und Sends auf das Ziel 0, Meter), danach kosten sie nichts. `next_span` trägt den Wert ins nächste Stück.
* Alle Schleifen über Spuren laufen bis `span`, die Tabellen dahinter sind in Ruhe und werden nicht angefasst. `order` ist nur für die ersten `span` Einträge eine Anordnung.
* `PlanMixer::bus` hebt `span` für einen Bus dahinter (Monitoring auf einer Spur, die der Plan nicht kennt). Er läuft im Stück mit und wird im nächsten aufgeräumt.
* Ziele von Ausgängen und Sends müssen unter den Spuren des Plans liegen (`b < mixed` statt `b < PLAN_MIX_TRACKS`). `Plan::normalize` verwirft andere schon. Ein Ziel dahinter gäbe es nur in einem nicht normalisierten Plan und wäre dort stumm gewesen, es ist weiter stumm.
* Die Meter liefern aus `commit_plan`, ob der Platz noch Pegel hat (der geglättete RMS klingt mit 300 ms Zeitkonstante aus, bis `flush_denormal` ihn auf 0 setzt, rund 20 s). `commit_meters` läuft bis `max(span, meter_span)`. Verlorene Spuren zeigen den Nachklang wie vorher und fallen dann aus der Schleife.
* `NoteBank` merkt sich, bis zu welchem Instrument etwas eingeplant oder klingend ist, und schaut dahinter nicht nach.
* Der Aufräumlauf der Ketten (`BUFFER_RESETS_PER_CHUNK`) läuft nur, wenn eine Kette zum Löschen ansteht (`stale_pending`).

### Messwerte

Release, 48 kHz, 128 Frames, Rechner ausgelastet (Load 10 bis 15, 24 Kerne), Bench `crates/engine/tests/track_limit_bench.rs` (`cargo test -p rustdaw-engine --release --test track_limit_bench -- --ignored --nocapture --test-threads=1`). Jeweils die beste von 5 Läufen zu je 2500 Blöcken, Budget 2667 µs. Die Zahlen schwanken um einige Prozent, die Reihenfolge nicht.

Speicher beim Anlegen der Engine (`demo_engine`, alles in `Engine::new` reserviert):

* vorher (64): 2,39 MiB
* nur Konstante 128: 3,19 MiB
* jetzt (128): 3,19 MiB, also 0,8 MiB mehr. Davon sind 128 KiB Busse (`PLAN_MIX_TRACKS * NOTE_BLOCK * 2 * 4` Byte, 64 → 128 Plätze), der Rest die 64 zusätzlichen Insert Ketten, Instrumente und die kleinen Tabellen. Ein Plan trägt nichts davon, er hängt nur an `plan.tracks.len()`.

Laufzeit des Callbacks, Mittel (p99):

* 8 Spuren nur Clips: vorher 11,2 µs (19 µs), nur Konstante 15,4 µs (28 µs), jetzt 7,2 bis 8,7 µs (11 bis 16 µs). Das sind 0,27 bis 0,33 % des Budgets. Der Wert ist niedriger als vorher, weil jetzt auch die Schleifen bei 64 Plätzen entfallen.
* 8 Spuren mit EQ und Kompressor: vorher 84,5 µs (3,2 %), jetzt 82 bis 87 µs (3,1 bis 3,3 %).
* 64 Spuren nur Clips: vorher 36 µs, jetzt 35 bis 44 µs.
* 64 Spuren mit EQ und Kompressor: vorher 685 µs (25,7 %, p99 34 %), jetzt 632 bis 680 µs (23,7 bis 25,5 %, p99 29 bis 33 %). Das Audit nennt 28 % und 37 %, die Abweichung kommt von Quelle, Parametern und Rechnerlast.
* 100 Spuren mit EQ und Kompressor: 997 bis 1042 µs (37,4 bis 39,1 %, p99 46 bis 51 %).
* 128 Spuren mit EQ und Kompressor: 1309 bis 1332 µs (49,1 bis 50 %, p99 60 bis 63 %, Maximum 1,9 bis 2,4 ms).
* 128 Spuren nur Clips: 67 bis 73 µs (2,5 bis 2,7 %).

Das ROADMAP Ziel (100 Spuren mit zwei Effekten unter 50 %) ist im Mittel erreicht, auf diesem Rechner. Es ist nicht erreicht im Worst Case: das p99 liegt bei 46 bis 51 % und das Maximum bei 50 bis 90 % des Budgets, und ein Hall auf jeder Spur (Audit: das Doppelte der EQ und Kompressor Last) bringt 100 Spuren über 100 %. Dafür ist Teil 2.

### Tests

* `crates/engine/tests/track_limit.rs`: 128 Spuren mit Fader, Inserts (Begrenzer) und Metern, Live Mute der letzten Spur, Spuren hinter dem Mixer, ein Bus auf Platz 127, Verkleinern des Plans und Zurück, die Monitor Maske über die Wortgrenze 63/64, Monitoring einer Spur, die der Plan nicht hat, Instrumente der oberen Spuren.
* `tests/no_alloc.rs`: ein voller Mixer mit allen Spuren, Ketten, Bussen, Sends, Monitor, Live Werten, Plan Tausch auf 8 und auf `PLAN_MIX_TRACKS + 3` Spuren allokiert und gibt nichts frei.
* Einheitstests in `plan_mix.rs` (`span` wächst, wird einmal aufgeräumt, `bus` hinter dem `span`) und `monitor.rs`.

## Teil 2: Vorschlag, paralleles Rendern

Das Limit löst nicht, dass ein Thread alles trägt. Auf einem Achtkern Rechner liegen sieben Kerne brach, während der Callback bei einem Hall pro Spur sein Budget reißt.

### Ziel

Spuren und Busse in Schichten auf Worker Threads verteilen, ohne dass sich der Klang ändert. Bei wenig Last (kleines Projekt) soll es genauso laufen wie heute, ohne Worker aufzuwecken.

### Schichten

`Plan::normalize` kennt die Kanten (Ausgänge und Sends) und liefert heute `Plan::mix_order`, eine topologische Reihenfolge. Neu liefert es dazu `Plan::mix_layers`: die Enden der Schichten in `mix_order`. Die Schicht einer Spur ist der längste Weg von einer Quelle, also 0 für eine Spur, in die nichts mündet, und 1 + das Maximum der Schichten ihrer Quellen für einen Bus. Ein flaches Projekt hat zwei Schichten (Spuren, Master), ein Projekt mit Gruppen Bussen drei oder vier. Alles innerhalb einer Schicht hängt nicht voneinander ab. Das wird auf der Sendeseite gerechnet (nie im Audio Thread), die Felder sind Daten im Plan.

### Was eine Aufgabe ist

Eine Aufgabe ist eine Spur in einer Schicht und tut nacheinander, was heute `finish` und die Bereichs Mischung für sie tun:

1. Die eigenen Bereiche und das Instrument der Spur in den eigenen Bus mischen. Das ist heute `mix` in `playback.rs` und `NoteBank::render` und läuft vor `finish`. Jede Spur hat eigene Bereiche und Stream Zellen (ein Ring hat einen Leser), die Arbeit ist also je Spur unabhängig.
2. Die Eingänge einsammeln (Pull statt Push, siehe unten).
3. Insert Kette, Pre Send Abgriff, Fader, Meter Werte, Post Send Abgriff.

Die Master Kette, der Master Begrenzer, die Lautheitsmessung und der Master Abgriff bleiben auf dem Callback Thread nach der letzten Schicht. Das ist der serielle Anteil nach Amdahl. Gemessen kostet der Callback ohne Spurlast wenige µs (8 Spuren nur Clips: 7 bis 9 µs mit Master Begrenzer), der serielle Rest ist also klein, solange der Nutzer keine teure Master Kette hat.

### Summieren ohne Wettlauf (Pull)

Heute addiert jede Quelle in den Bus ihres Ziels (Push). Parallel würden zwei Quellen gleichzeitig in denselben Bus schreiben. Statt Sperren oder je Worker Kopien der Busse (bei 128 Spuren und 8 Workern wären das 2 MiB Zusatz, dazu ein Zusammenführen) zieht der Bus seine Eingänge selbst:

* Jede Spur lässt ihr Signal nach dem Fader in ihrem eigenen Bus liegen. Das tut sie heute schon, der Fader arbeitet im Bus selbst.
* Der Bus (oder der Master) summiert in der nächsten Schicht die fertigen Puffer seiner Quellen in einer festen Reihenfolge, nämlich der von `mix_order`. Es gibt keine geteilten Schreiber.
* Ein Send vor dem Fader braucht einen Abgriff, der heute direkt in den Zielbus addiert. Er bekommt pro Spur mit Pre Send einen eigenen Puffer (höchstens `PLAN_MIX_TRACKS * NOTE_BLOCK * 2 * 4` Byte, 256 KiB), den das Ziel in seiner Schicht mit einsammelt.
* Die Summe der Spuren ohne Ausgang in `out_l` und `out_r` läuft am Ende seriell in `mix_order` Reihenfolge, gleichzeitig der Master Bus. Das sind 128 Additionen von 128 bis 256 Frames, einige µs.

Die Reihenfolge der Gleitkomma Additionen ist dieselbe wie im seriellen Lauf, das Ergebnis ist **bitgleich** (siehe Tests). Das ist die wichtigste Eigenschaft: die Golden Tests und jede Aufnahme klingen weiter gleich, und ein Fehler im parallelen Pfad fällt als Abweichung auf.

### Worker Threads

* Sie entstehen beim Anlegen der Engine (`Engine::with_workers(n)`), nicht im Audio Thread. Die Zahl ist `min(Kerne - 2, 6)`, einstellbar, 0 heißt seriell. Ohne Einstellung gilt: aus bei weniger als 6 Kernen oder wenn die Echtzeit Beförderung nicht geklappt hat (ein Worker mit normaler Priorität, der mitten in einer Schicht verdrängt wird, ist schlechter als kein Worker).
* Echtzeit Priorität wie beim Callback (`crates/app/src/rt_priority.rs`): der Worker liest beim Start seine Thread Kennung (`audio_thread_priority::get_current_thread_info`, das tut er außerhalb des Echtzeit Bereichs) und legt sie in einem `Slot` ab, der Kontroll Thread befördert ihn über rtkit (`promote_thread_to_real_time` mit denselben Frames und derselben Rate wie der Callback). Das D-Bus Gespräch läuft nie in einem Audio oder Worker Thread.
* **RLIMIT_RTTIME.** rtkit setzt für Echtzeit Threads eine Grenze (rtkit Standard 200 ms CPU am Stück ohne Blockieren, Wert vor dem Bau gegen die Konfiguration auf Arch prüfen). Wer sie überschreitet, bekommt SIGKILL und mit ihm der ganze Prozess. Ein Worker, der dauernd dreht, wäre also tödlich. Darum **blockiert** jeder Worker zwischen den Callbacks: er dreht im Callback und kurz danach (Spielraum 50 bis 100 µs), danach parkt er (`std::thread::park`, auf Linux ein Futex ohne Sperre und ohne Allokation). Der Callback Thread weckt höchstens so viele Worker, wie die Schätzung der Last braucht (`Thread::unpark`, ein Futex Wake, kein Warten auf den Worker).
* Aufwecken eines geparkten Threads kostet erfahrungsgemäß einige zehn µs (vor dem Bau messen), das ist bei 2,7 ms Budget nur bei hoher Last tragbar. Darum gilt: der Callback misst je Spur die Dauer der letzten Aufgabe (`Instant::now` ist ein vDSO Aufruf, kein Systemaufruf) und rechnet damit, ob sich Parallelität lohnt. Unter einer Schwelle (zum Beispiel 20 % des Budgets seriell) rechnet er allein und weckt niemanden. Das hält kleine Projekte so schnell und so ruhig wie heute.

### Synchronisation ohne Sperren und ohne Allokation

* Je Schicht eine `Layer` Struktur aus Atomics (Cache Zeilen getrennt, `#[repr(align(64))]`): `next` (Zähler der nächsten freien Aufgabe) und `done` (Zähler der fertigen). Die Aufgaben der Schicht stehen in einem vorab angelegten Feld, absteigend nach der gemessenen Dauer sortiert (längste zuerst, so gleichen sich die Lasten aus).
* Ein Thread holt sich Arbeit mit `next.fetch_add(1)`, rechnet die Aufgabe und zählt `done` hoch. Der Callback Thread rechnet **auch** mit. Er braucht also nie auf einen Worker zu warten, um voranzukommen: im schlimmsten Fall rechnet er alles allein.
* Die Barriere zwischen den Schichten ist das Warten des Callback Threads, bis `done` die Zahl der Aufgaben erreicht, gefolgt von einem Release Store auf eine `generation`. Worker drehen auf `generation` mit Backoff (erst `spin_loop`, nach einigen hundert Versuchen kurzes `yield_now`, nach dem Spielraum `park`).
* Jede Spur hat einen Zustand `Idle / Running / Done` (ein Atomic). Wer eine Aufgabe annimmt, setzt `Idle → Running` per Compare and Swap. So rechnet nie ein zweiter Thread auf dem Zustand einer Spur.
* Datenzugriff: die Puffer und Zustände (Ketten, Fader Rampen, Stats) hängen heute in `Box<[T]>` im `PlanMixer` und ändern ihre Adresse nie. Die Worker bekommen je Stück Zeiger auf disjunkte Elemente. Das braucht einen kleinen, abgegrenzten `unsafe` Teil (`UnsafeCell` Hülle `TrackCell<T>` mit `unsafe impl Sync`, Zugriff nur gegen den Zustand `Running`), den es in der Engine noch nicht gibt. Alternative ohne `unsafe`: die Spur Zustände wandern als `Box` über `rtrb` Ringe zum Worker und zurück (ein Zeigerumzug, keine Allokation). Das ist sicher, kostet aber zwei Ring Zugriffe je Aufgabe und eine feste Zuordnung. Empfehlung: `unsafe` in einem Modul, das Miri und Loom prüfen (siehe Tests), und die sichere Variante als Rückfall, wenn die Prüfung nicht trägt.

### Verhalten bei Deadline und bei einem zu späten Worker

* Der Callback Thread kennt seine Deadline (Beginn des Callbacks + `frames / rate` abzüglich eines Puffers von 20 %). Die Ausnahme ist die Zeit nach der letzten Schicht, die Master Kette braucht.
* Ist die Schicht bis dahin nicht fertig (ein Worker wurde verdrängt, hängt in einer Aufgabe), **wartet der Callback Thread nicht weiter.** Er überspringt die Spuren, die noch `Running` sind. Ihr Bus liefert in diesem Stück Stille (ein Aussetzer dieser Spur, kein Aussetzer des ganzen Callbacks), `late` zählt hoch, die Oberfläche zeigt es wie die anderen Zähler (Overflow, Underrun). Die Spur bleibt gesperrt, bis ihre Aufgabe `Done` meldet, ein späteres Stück rechnet sie dann wieder. So greift nie ein zweiter Thread in einen halb fertigen Zustand.
* Ein Worker, der über mehrere Stücke keine Quittung gibt, gilt als tot: der Callback nimmt ihm keine Aufgaben mehr zu und rechnet sie selbst. Ein Worker darf nicht paniken (`catch_unwind` am Rand ist kein Ersatz für Code ohne `unwrap`, es gelten dieselben Regeln wie im Callback).
* Wird ein Worker Thread beendet (Engine wird abgebaut), setzt der Kontroll Thread ein Atomic und weckt ihn. `join` läuft nur außerhalb des Callbacks.

### Abhängigkeiten

Es wird keine neue Abhängigkeit für die Umsetzung gebraucht. Geprüft mit `cargo info`:

* rayon 1.12.0, MIT oder Apache 2.0, gepflegt: **ungeeignet.** Der Pool nutzt Sperren und Bedingungsvariablen zum Schlafen, `join` und `scope` allokieren Aufträge auf dem Heap, die Threads laufen mit normaler Priorität, es gibt keine Deadline.
* crossbeam utils 0.8.23, MIT oder Apache 2.0: bringt `CachePadded` und `Backoff`. Beides sind wenige Zeilen (`#[repr(align(64))]`, ein Zähler mit `spin_loop`). Brauchbar als Bequemlichkeit, nicht nötig.
* atomic wait 1.1.0, BSD 2 Clause (kein Copyleft): Futex Wait und Wake. `std::thread::park/unpark` leisten für Worker mit einem Schlafplatz je Thread dasselbe. Nur nötig, wenn mehrere Threads auf ein Atomic warten sollen.
* parking lot 0.12.5 (0.13.0 ist erschienen), MIT oder Apache 2.0: Sperren, für diesen Pfad ungeeignet.
* spin 0.10.1, MIT: Spinlocks, also Sperren, ungeeignet.
* core affinity 0.8.3, MIT oder Apache 2.0: Threads an Kerne binden. Nicht im ersten Schritt, weil das Binden auf einen Kern, den PipeWire oder der Treiber nutzt, schadet. Später messen.
* thread priority 3.1.1, MIT: doppelt zu `audio_thread_priority` (0.38.0, MPL 2.0, schon in TECHSTACK).
* Für die Tests: loom (MIT) als Entwicklungs Abhängigkeit für das Modell der Barriere. Vor dem Bau mit `cargo info` prüfen und in TECHSTACK eintragen. rtsan 0.3.0 steht dort schon.

Keine GPL. Wer `core_affinity` oder `loom` will, trägt es mit Version, Lizenz und Pflege in [TECHSTACK.md](../project/TECHSTACK.md) ein, vorher keine Zeile Code.

### Erwarteter Gewinn

Geschätzt, nicht gemessen. Rechnung: `T = T_seriell + T_spuren / (k * e) + Schichten * t_sync` mit `k` Threads (Callback plus Worker), `e` Wirkungsgrad (0,7 bis 0,8 wegen Speicher und Cache), `t_sync` rund 5 µs je Barriere und `T_seriell` für Master und Summe. Als `T_seriell` nehmen wir 60 µs, das ist großzügig.

* 128 Spuren mit EQ und Kompressor (jetzt 1,33 ms, 50 %): mit `k = 4` rund 0,5 ms (19 %), mit `k = 8` rund 0,3 ms (11 %).
* 100 Spuren mit EQ und Kompressor (jetzt 1,02 ms, 38 %): mit `k = 4` rund 0,4 ms (15 %).
* 64 Spuren mit EQ, Kompressor und Hall (Audit: 55 bis 66 % im Mittel, p99 107 %): mit `k = 4` rund 0,5 ms im Mittel (19 %) und etwa 0,8 ms im p99 (30 %). Das ist die Zahl, an der es hängt: ohne Parallelität geht das nicht unter 100 %, mit vier Threads bleibt reichlich Spielraum.
* 100 Spuren mit EQ, Kompressor und Hall (geschätzt das Doppelte von EQ und Kompressor, also 2 ms seriell, Audit): mit `k = 4` rund 0,7 ms (26 %), mit `k = 8` rund 0,4 ms (15 %).
* Kleine Projekte bleiben bei 0,3 % bis 3 %, die Schwelle schaltet die Worker nicht ein.

Das ROADMAP Ziel (100 Spuren mit zwei Effekten unter 50 % auf einem Achtkerner) hätte mit dem p99 und dem Maximum dann klaren Abstand, nicht nur im Mittel.

### Risiken

* **Priorität und Verdrängung.** Ein verdrängter Worker hält die Schicht auf. Das Überspringen (oben) fängt es ab, ein Aussetzer einer Spur ist besser als ein Aussetzer des Ganzen. Ohne Echtzeit Priorität sind Worker aus.
* **rtkit Kontingent.** rtkit begrenzt die Zahl und die Rate der Anfragen und die Echtzeit Threads je Nutzer (genaue Werte vor dem Bau nachlesen). PipeWire, Browser und andere teilen sich das. Schlägt eine Beförderung fehl, bleibt der Rest seriell, einmalige Meldung wie beim Callback.
* **RLIMIT_RTTIME und SIGKILL** (siehe oben). Der Entwurf blockiert deshalb zwischen den Callbacks. Ein Test muss das belegen.
* **Strom und Takt.** Drehende Worker halten Kerne wach und können den Takt anderer Kerne drücken (SMT Geschwister, Boost). Spielraum kurz halten, Worker nur bei Last wecken, Messung auf einem Laptop.
* **PipeWire Quantum und Jitter.** Der Callback kommt in Takten von 64 bis 2048 Frames. Die Worker Strategie soll für 64 Frames (1,3 ms) nicht schlechter sein als seriell: die Schwelle rechnet in Bruchteilen des Budgets und nicht in µs.
* **Stücke von 256 Frames.** Der Mixer rechnet in Stücken von `NOTE_BLOCK = 256` und teilt an Lane Stufen, Schleifen und Songende. Jedes Stück hat eigene Barrieren. Bei kleinen Callbacks (64 Frames) ist es ein Stück, bei 2048 Frames acht. Die Schwelle gilt je Stück.
* **Teilen mit der Analyse.** Lautheit, Spektrum und Tap laufen auf Analyse Threads und konkurrieren um dieselben Kerne. Sie haben niedrige Priorität und weichen aus.
* **Komplexität und `unsafe`.** Neuer, nebenläufiger Code im kritischsten Pfad. Deshalb die Bitgleichheit, ein kleines `unsafe` Modul und die Tests unten. Ein Schalter `workers = 0` bleibt immer als Notausgang.
* **Globale Budgets.** `BUFFER_RESETS_PER_CHUNK` (höchstens zwei Ketten löschen je Stück) und `wake` ändern geteilten Zustand. Sie bleiben beim Callback Thread, der sie nach der Schicht abarbeitet.
* **Lanes und Overrides.** Sie werden in `begin_at` seriell ausgewertet, vor der ersten Schicht, und schreiben Parameter in Ketten. Das bleibt so (kein Wettlauf mit den Aufgaben).

### Teststrategie

1. **Bitgleichheit.** Dieselben Pläne mit 0 und mit 1, 2, 4 Workern rendern und Bit für Bit vergleichen: die Golden Szenen aus `tests/golden.rs`, ein Plan mit Bussen, Sends vor und nach dem Fader, Solo, Mute, Lanes und Overrides, dazu zufällige Graphen (wie `mix_order_respects_every_edge_for_random_routings`).
2. **`no_alloc`.** Der zählende Allokator zählt auch in den Workern (globaler Zähler statt `thread_local`, solange Worker laufen). 128 Spuren mit Inserts, Plan Tausch, Seek, Schleife.
3. **Verdrängung.** Ein Test hält einen Worker künstlich 10 ms in einer Aufgabe fest (Hook nur in Tests): der Callback wird termingerecht fertig, die Spur schweigt in diesem Stück, `late` zählt, ein späteres Stück rechnet sie wieder, nichts hängt.
4. **Modell der Barriere.** Loom prüft Claim, Fertigmeldung und Überspringen (alle Verschränkungen kleiner Größe). Miri prüft das `unsafe` Modul.
5. **rtsan** (schon im TECHSTACK) auf den Aufgaben in den Workern.
6. **Ohne Echtzeit.** Verweigert der Promoter die Beförderung, läuft die Engine seriell und meldet es. Ein Fake Promoter wie in `rt_priority.rs` prüft es ohne D-Bus.
7. **Messung.** Der Bench `track_limit_bench.rs` bekommt eine Achse Worker (0, 2, 4, 6) und die Fälle "EQ + Kompressor" und "EQ + Kompressor + Hall" bei 64, 100 und 128 Spuren. Abnahme: 100 Spuren mit zwei Effekten unter 50 % im p99, und kleine Projekte (8 Spuren) nicht langsamer als der serielle Lauf.
8. **Dauerlauf.** Der 30 Minuten Test mit 64 Spuren (TECHSTACK, nächtliche CI) läuft mit 128 Spuren und mit Workern, dazu unter künstlicher Last (`stress-ng`), und zählt Aussetzer.

### Schritte (je ein PR, je hinter `workers = 0` unverändert)

1. `Plan::mix_layers` (Sendeseite) und Pull Summen im seriellen `finish`: gleicher Klang, bitgleich zu vorher. Dieser Schritt ist allein schon prüfbar.
2. Aufgaben und Zustandsautomat im seriellen Lauf (der Callback Thread arbeitet die Schichten über denselben Zähler ab).
3. Worker, Barriere, Beförderung, Schwelle und Messung.
4. Einstellung in der app (Anzahl, Aus) und Anzeige der `late` Zähler.

## Folgen

* Teil 1: bis zu 128 Spuren mit allem. Kleine Projekte kosten nicht mehr als vorher. 0,8 MiB mehr Speicher beim Start.
* Teil 2 ist offen, bis beide Personen zugestimmt und die Fragen unten geklärt haben.

## Offenes

* Hat der Nutzer `rtkit` in der Konfiguration, die das Kontingent für 4 bis 6 Echtzeit Threads zulässt? Werte aus `rtkit-daemon` und `RLIMIT_RTTIME` auf CachyOS nachsehen.
* `hand_over_streams` in `playback.rs` übergibt höchstens 64 Stream Zellen vom alten an den neuen Plan (`taken: u64`, "der Rest bleibt frisch"). Mit 128 Spuren sind mehr gestreamte Bereiche möglich. Das ist keine Spurgrenze und kein Fehler, nur ein Neustart der Ströme über 64 hinaus beim Plan Tausch. Gehört zur Arbeit an den Streams (`diskstream`, `stream_source`), nicht in diesen Schritt.
* Zustimmung zum `unsafe` Modul (oder zur sicheren Variante mit Ringen).
* Standardwert für die Zahl der Worker und ob die Einstellung in den Audio Einstellungen (ADR 0013) steht.
* Ob die Master Kette später selbst parallel gerechnet werden soll (Mehrband, Sidechain): nicht Teil dieses Vorschlags.
