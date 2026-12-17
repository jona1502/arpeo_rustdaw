# 0024 Audio Graph im Callback

Status: Vorschlag. Nur Text, kein Code. Entscheiden müssen Spur A (Engine) und Spur B (Oberfläche, `model`, `protocol`) gemeinsam, weil die Wahl bestimmt, wie Plugins (ADR 0023, Stufe 3), Sends und freies Sidechain Routing (M2) in die Engine kommen. Baut auf [0021-audio-graph.md](0021-audio-graph.md) (Nachtrag "Graph im Plan"), [0019-clip-playback.md](0019-clip-playback.md) und [0023-plugin-process-model.md](0023-plugin-process-model.md) auf.

## Kontext

Der Graph aus ADR 0021 ist heute nur zur Hälfte verdrahtet. `Plan::normalize` baut ihn auf der Sendeseite und liefert `Plan::mix_order`, die Reihenfolge der Busse. Gerendert wird aber vollständig im `PlanMixer` (`crates/engine/src/plan_mix.rs`): Sampler und Bereiche, MIDI Instrumente, 64 Insert Ketten mit Schlaf und Wecken, Fader mit Rampen, Meter, Busse, Master. Der `GraphProcessor` mit seinen Puffern, `Node` und Sidechain Eingang läuft nur in Tests (`tests/graph_run.rs`, `tests/no_alloc.rs`).

Das trägt, solange jede Spur genau diese feste Strecke hat. Es trägt nicht mehr für:

* **Sends** vor und nach dem Fader (heute gibt es nur den einen Ausgang je Spur).
* **Freies Sidechain Routing** (M2). Heute greift der Schlüssel fest "nach dem Sampler, vor den Inserts" ab (`InsertChain::set_sidechain`), eine Quelle pro Platz, ohne Kante.
* **Plugin Inserts** (ADR 0023, Stufe 3): ein Knoten mit eigener Latenz, der ausfallen kann und dann trocken durchreicht.
* **Alles, was jemand neu einhängen will**, ohne dass `PlanMixer` dafür eine weitere Sonderstrecke bekommt.

Die harte Regel gilt unverändert: der Audio Thread allokiert nicht, sperrt nicht, greift nicht auf Dateien zu, gibt nichts aus und paniert nicht.

## Alternativen

### A. PlanMixer bleibt, der Graph liefert nur die Reihenfolge

Heutiger Stand, nur weiter gepflegt. Sends und Sidechain kommen als weitere Felder und Schleifen in `PlanMixer`.

* Pro: nichts bricht, keine Migration, die Schlaf Logik und die Rampen sind erprobt.
* Contra: jede neue Verbindung ist Sonderfall Code. Der Graph bleibt Dekoration, `Graph::add_edge` mit Kreisprüfung hilft dem Audio nicht. Plugins brauchen trotzdem einen Einhängepunkt, der dann ein weiterer Sonderfall ist. Der Aufwand wächst mit jeder Funktion, nicht mit der Zahl der Knoten Arten.

### B. Voller Graph: alles ist ein Knoten

Jeder Baustein wird ein `Node`, auch Fader und Meter. Der `GraphProcessor` rechnet alles, `PlanMixer` entfällt.

* Pro: ein Mechanismus für alles, freie Topologie, Sends und Sidechain sind nur Kanten, Plugins fügen sich ohne Sonderfall ein.
* Contra: größter Umbau. Viele kleine Knoten kosten Kopien (ADR 0021: eine Kopie je Kante und Block) und Verwaltung. Rampen, Schlaf, Meter und Solo Logik (Solo folgt dem Weg in beide Richtungen) müssen aus `PlanMixer` in Knoten oder in eine Vorberechnung wandern, das ist das riskanteste Stück für die Bitgleichheit.

### C. Hybrid: eine Spur Strecke je Spur ist ein Knoten (empfohlen)

Eine Spur wird zu wenigen groben Knoten, die die erprobte Rechnung innen behalten. Die Kanten dazwischen sind der Graph.

* Pro: die bitgleiche Rechnung bleibt (gleiche Ketten, gleiche Rampen), nur der Rahmen wechselt. Sends, Sidechain und Plugins sind Kanten und Knoten ohne Sonderfall. Wenige Knoten, also wenige Kopien. Jeder Schritt ist klein und einzeln prüfbar.
* Contra: die groben Knoten (Spur Strecke mit Fader und Meter) sind nicht frei zerlegbar. Wer einen Send zwischen Insert 3 und 4 will, braucht später einen feineren Schnitt. Das ist möglich, weil die Kette ohnehin aus einzelnen Plätzen besteht, aber nicht Teil dieser Entscheidung.

## Empfehlung

C, in kleinen Schritten, mit B als Fernziel nur dort, wo ein Bedarf entsteht. Begründung: A skaliert nicht auf Plugins und Sends, B riskiert die Bitgleichheit der Mischung ohne Gewinn, den C nicht auch hätte.

## Entscheidung (Vorschlag)

### Knoten

| Knoten | Inhalt | Eingänge |
| --- | --- | --- |
| `TrackSource` (je Plan Spur) | Bereiche (Sampler, Pegel, Überblendung) und MIDI Instrument, mischt in den eigenen Ausgang | keine |
| `TrackStrip` (je Plan Spur) | Insert Kette (Pre Fader, mit Schlaf und Fahne), Fader mit Rampen aus Pegel, Pan, Mute, Solo, danach Meter Abgriff | Haupt: Quelle und Spuren, die in diese Spur ausgeben. Sidechain: Schlüssel |
| `Bus` | wie `TrackStrip`, nur ohne eigene Quelle, summiert über den Haupteingang | Haupt |
| `Send` (später) | Pegel, Pre oder Post Fader, speist einen Bus | Haupt |
| `MasterStrip` | Master Pegel, zehn Master Inserts, Begrenzer, Master Meter | Haupt: Summe |
| `LoudnessTap` | schreibt in den Ring des `MasterTap`, reicht durch | Haupt |
| `PluginInsert` (später, ADR 0023) | Host Prozess Instanz, meldet Latenz, bei verpasster Frist trocken oder Stille | Haupt, Sidechain |

Die Strecke einer Spur ist ein `TrackStrip` und kein Knoten je Insert, weil die Kette ihren Schlaf (`quiet`, `asleep`, `stale`), die Haltezeit und die Ansteuerung durch `SetInsertKind` schon als Einheit besitzt. Erst Plugin Inserts (ADR 0023) werden einzelne Knoten, weil sie Latenz haben und ausfallen können.

* **Kanten.** Spur in Bus (`PlanTrack::output`) ist eine Haupt Kante, wie im Nachtrag von ADR 0021. Ohne Ausgang geht die Kante in `MasterStrip`. Sidechain Kante: Quelle ist der Ausgang von `TrackSource` der Schlüsselspur, wie heute "nach dem Sampler, vor den Inserts". Kreise lehnt `Graph::add_edge` ab, ein ungültiger Schlüssel fällt in `Plan::normalize` weg, wie ein ungültiger Ausgang.
* **Meter.** Je `TrackStrip` ein `MeterWriter` aus dem Konstruktor der Engine. Der Abgriff bleibt nach dem Fader, die Messwerte sind bitgleich. Der Master Meter und der `MasterTap` bleiben am selben Punkt (nach dem Begrenzer, nach der letzten Absicherung).
* **Sends.** Ein Knoten mit mehreren Ausgängen ist laut ADR 0021 offen. Vorschlag: Pre und Post Fader Abgriff sind eigene Ausgänge des `TrackStrip` (ein zusätzlicher Ausgangspuffer je Strip, nur belegt, wenn eine Send Kante existiert). Das erweitert `Node` und `Schedule` um benannte Ausgänge, rein in `engine`.
* **Solo.** Solo folgt dem Weg in beide Richtungen und braucht deshalb den ganzen Graphen. Es wird einmal je Plan (nicht je Block) aus der Topologie vorberechnet und als Pegelfaktor in die Fader Ziele gegeben, auf der Sendeseite. Der Audio Thread liest nur Zahlen.

### Schnappschuss, Austausch, Puffer

* **Bau außerhalb.** Aus dem normalisierten `Plan` baut die Sendeseite (in `set_plan`, wie heute) Topologie, `Schedule` und einen fertigen `GraphProcessor` mit allen Puffern und allen Knoten Instanzen. Alles Allokieren passiert dort. Der Audio Thread bekommt nur `Box<GraphProcessor>`.
* **Transport.** Wie der Plan heute: ein `rtrb` Ring mit Kapazität 2 hin, ein Rückgabe Ring zurück. Der Audio Thread nimmt am Anfang des nächsten Blocks den neuesten Schnappschuss und schickt den alten, ohne ihn anzufassen, zurück. Die Freigabe geschieht in `reclaim` auf der Sendeseite. `arc_swap` brauchte `basedrop`, um den letzten Arc nicht im Audio Thread freizugeben. Ring und Rückgabe Ring sind die kleinere Lösung, sie sind erprobt (`PLAN_CAPACITY`, `PLAN_BACK_CAPACITY`) und ohne neue Abhängigkeit. Ein voller Rückgabe Ring verliert (`mem::forget`) statt im Audio Thread freizugeben, wie heute.
* **Blendung.** Der Planwechsel blendet heute in `PLAN_FADE_FRAMES` vom alten zum neuen Plan über. Beim Austausch laufen für diese Zeit beide `GraphProcessor` und der Ausgang wird überblendet. Das kostet kurz das Doppelte an Rechenzeit, ist aber das Verhalten von heute.
* **Pufferzahl.** `Schedule::buffer_count` ergibt sich aus der Topologie (eine Kette braucht zwei). Die Obergrenze ist durch `PLAN_MIX_TRACKS` (64 Spuren plus Master) und die Sends Kanten beschränkt. Eine feste Obergrenze der Puffer verhindert, dass ein großer Plan den Blockspeicher sprengt, `Plan::normalize` verwirft Kanten darüber (wie Ausgänge ab `PLAN_MIX_TRACKS`).
* **Kein Allokieren im Lauf.** `process` läuft wie in ADR 0021, `tests/no_alloc.rs` misst es mit dem Spur Strip Knoten, Sends und Austausch (Annahme des Schnappschusses und Überblendung).

### Zustand über den Umbau (Hall, Stimmen, Glätter)

Das ist der heikle Teil. Vorschlag: **Instanzen gehören nicht dem Graphen, sondern bleiben unter ihrem Schlüssel.**

* **Schlüssel.** Insert Ketten haben ihn schon: `PlanTrack::inserts` ist eine stabile Nummer je Spur, nicht je Index (ADR 0019, "Inserts der Plan Spuren"). Quellen und Fader schlüsselt die Spur Identität, die die app im Plan vergibt (heute der Index, besser eine stabile Nummer wie bei den Ketten, siehe offene Fragen).
* **Übergabe.** Der Bauer legt neue Instanzen nur für Schlüssel an, die der laufende Prozessor noch nicht hat. Für die übrigen schickt der Audio Thread beim Austausch die alte Instanz per Zeiger in den neuen Schnappschuss: `GraphProcessor::adopt(&mut old)` nimmt je Schlüssel `Box<dyn Node>` aus dem alten in den neuen Prozessor (Zeiger tauschen, keine Allokation, keine Kopie des Zustands). Reihenfolge im Austausch: alter Prozessor wird gelesen, neuer übernimmt, danach geht der leere alte zurück.
* **Entfernte Knoten.** Ein Schlüssel, der im neuen Plan fehlt, bleibt im alten Prozessor. Der geht zurück zur Sendeseite und wird dort freigegeben, mitsamt Hall Puffern und Delay Leitungen. Ein Hall, der nach dem Entfernen noch ausklingen soll, ist nicht vorgesehen (heute auch nicht).
* **Neue Knoten.** Beginnen mit Startwerten, Fader Rampen fahren von 0 (oder vom Ziel, siehe Frage), Schlaf Zähler stehen auf "schläft".
* **Instrument Stimmen.** Spielende Stimmen eines MIDI Instruments hängen am Knoten und wandern mit ihm. Wird die Spur entfernt, enden sie mit dem Knoten. Notenzustand (`notes.rs`) bleibt ohnehin im Plan und der Engine, nicht im Graphen.
* **Wechselnde Topologie.** Ändert sich nur die Verdrahtung (neuer Ausgang), bleiben alle Instanzen, nur Kanten und Puffer sind neu. Das ist der übliche Fall und der, für den die Übergabe da ist.

### Latenzausgleich (PDC), Haken für später

* `Node` bekommt `fn latency(&self) -> u32 { 0 }` (Frames), nur gelesen beim Bau, nie im Audio Thread aufgerufen.
* `Graph::compile` rechnet je Kante die Latenz des längsten Pfads bis zum Ziel aus und legt für kürzere Zweige Verzögerungsleitungen (`Delay` Schritte mit Puffer aus dem Bau) in den `Schedule`. Eine eingebaute Knoten Art hat Latenz 0, damit bleibt alles bitgleich.
* Plugin Knoten melden ihre Latenz über die CLAP Erweiterung `latency` (ADR 0023, Stufe 3). Ändert sie sich, baut die Sendeseite einen neuen Schnappschuss.
* Nicht Teil dieser Entscheidung: Ausgleich der Aufnahme, Anzeige der Latenz in der Oberfläche.

### model und protocol

Nach diesem Vorschlag **keine Änderung**.

* Der Plan (`Plan`, `PlanTrack`, `AudioRegion`, `NoteEvent`) ist Typ der Crate `engine`, nicht von `protocol`. Der Graph entsteht aus dem Plan auf der Sendeseite. Die app (`plan_build.rs`) liefert dafür nichts Neues.
* `Track::output` (ADR 0010, Nachtrag) und die Insert Plätze sind schon im Modell.
* Erst spätere Funktionen brauchen Neues und kommen mit eigener Entscheidung beider Personen: Sends (Modell: Ziel, Pegel, Pre oder Post je Spur), freies Sidechain Routing (Modell: Schlüsselquelle je Platz, `protocol`: `SetInsertSidechain` gibt es schon), Plugin Inserts (ADR 0023, Stufe 3). Diese ADR stellt nur sicher, dass die Engine sie ohne weiteren Umbau aufnimmt.

## Schritte

Jeder Schritt ist ein eigener Pull Request unter 400 Zeilen, Test Commit vor Code Commit. Die Klangprüfung ist in jedem Schritt dieselbe: `tests/graph_run.rs` (feste Prüfsumme der Szene aus Bussen, Insert Ketten, Master Insert), die Golden WAV Tests der Engine und `tests/no_alloc.rs`. Die Ausgabe muss bitgleich bleiben.

1. **Namen und Schlüssel.** Stabile Spur Nummer im Plan (siehe offene Frage 2), `Node::latency` mit Vorgabe 0. Keine Verhaltensänderung.
2. **Austausch von Prozessoren.** `GraphProcessor` über Ring, Rückgabe, Überblendung, `GraphProcessor::adopt`. Noch mit einem Graphen, der nur den `PlanMixer` als einen Knoten umschließt. Test: Zustand überlebt den Austausch, Allokation null.
3. **`MasterStrip` und `LoudnessTap` als Knoten.** Master Inserts, Begrenzer, Meter, Tap. Wenig Zustand, kleiner Radius.
4. **`TrackStrip` und `Bus`.** Insert Kette, Fader, Meter, Schlaf. Kanten aus `Plan::mix_order` und `output`. Das ist der größte Schritt, notfalls in "Fader und Meter" und "Ketten" zu teilen.
5. **`TrackSource`.** Bereiche und Instrumente. Danach ist `PlanMixer` leer und fällt weg.
6. **Sidechain Kante.** Schlüssel als Kante statt fest verdrahtet. Verhalten gleich, Test mit zwei Spuren.
7. **Sends und mehrere Ausgänge** (braucht Modell, eigene Entscheidung).
8. **PDC und Plugin Knoten** (mit ADR 0023, Stufe 3).

Die Schritte 1 bis 6 ändern weder `model` noch `protocol`.

## Folgen

* Nach Schritt 5 gibt es nur noch einen Rechenweg. Sends, Sidechain und Plugins sind Kanten und Knoten.
* Der Planwechsel kostet kurz doppelte Rechenzeit (Überblendung) und einen Austausch pro Plan. Der Bau eines `GraphProcessor` mit 64 Strips und Puffern passiert auf der Sendeseite, die Rechenzeit dort ist unkritisch, der Speicher kurz doppelt.
* Die Spur Strecke als Ganzes ist ein Knoten. Ein Send mitten in der Kette braucht später einen feineren Schnitt der Kette.
* Der Test `tests/graph_run.rs` bekommt die Rolle der Absicherung für alle Schritte. Er sollte vor Schritt 2 um eine Szene mit Sidechain, Mute, Solo auf einem Bus und einem Planwechsel unter Last ergänzt werden, damit die Bitgleichheit diese Fälle deckt.

## Offene Fragen an Spur A

1. Passt die Granularität "ein `TrackStrip` je Spur", oder will Spur A Fader und Kette als getrennte Knoten (mehr Kopien, aber später einfacher für Sends vor der Kette)?
2. Soll die app im Plan eine stabile Spur Nummer vergeben (wie für `PlanTrack::inserts`), damit Quelle, Fader und Stimmen beim Verschieben von Spuren ihren Zustand behalten? Heute ist es der Index.
3. Überblendung beim Austausch: beide Prozessoren zwei Blöcke lang parallel (heutiges Verhalten von `PLAN_FADE_FRAMES`) oder Zustand übernehmen und ohne Überblendung wechseln, wenn nur die Verdrahtung gleich blieb?
4. Soll ein entfernter Hall oder Delay ausklingen dürfen (Instanz bleibt bis zum Ende der Fahne im Graphen) oder wie heute sofort enden?
5. Ring mit Rückgabe (hier vorgeschlagen) oder `arc_swap` plus `basedrop` wie im TECHSTACK genannt? Ersteres braucht nichts Neues, letzteres wäre nötig, wenn mehrere Leser den Schnappschuss halten sollen (etwa ein Meter Thread).
6. Obergrenzen für Puffer und Knoten (feste Zahl im Bau) und was bei Überschreitung geschieht: Kante verwerfen wie bei `PLAN_MIX_TRACKS`, oder Plan ablehnen?
7. Wo sitzt der Sidechain Abgriff bei einem Schlüssel von einer Spur mit Bus Ausgang: vor ihren Inserts (wie heute) oder wählbar?
8. Reihenfolge: reichen die Schritte 1 bis 6 vor dem Einstieg in ADR 0023, Stufe 3, oder soll Schritt 8 früher kommen, damit ein erster Plugin Knoten den Graph in der Praxis prüft?
