# 0021 Audio Graph Grundgerüst

Status: Vorschlag. Der Baustein liegt nur in `engine` und ist noch nicht im Callback verdrahtet. Die Verdrahtung und alles, was `protocol` oder `model` berührt, braucht die Zustimmung beider Personen.

## Kontext

M1 Spur A verlangt ein "Audio Graph Grundgerüst mit Knoten, Kanten und Reihenfolge Berechnung" ([ROADMAP.md](../project/ROADMAP.md)). Die Engine hat heute eine feste Struktur: je Spur ein Sampler, vier Insert Plätze, Gain, Pan, Mute, dann Summe, vier Master Inserts und der Begrenzer (ADR 0004). Sidechains greifen fest vor allen Inserts ab, damit keine Kreise entstehen. Für Busse, Sends, freies Sidechain Routing (M2) und den Mixer der Oberfläche braucht es einen Graphen, dessen Reihenfolge berechnet und dessen Ablauf im Audio Thread ohne Allokation läuft. TECHSTACK verlangt, dass große Strukturen wie der Graph außerhalb gebaut und im Audio Thread nur als fertiger Schnappschuss getauscht werden.

## Entscheidung

* **Ort.** `crates/engine/src/graph.rs`, öffentlich als `rustdaw_engine::graph`. Keine neue Abhängigkeit, nur `std`.
* **Zwei Seiten.** `Graph` hält nur die Topologie und lebt außerhalb des Audio Threads. `Graph::compile(max_block)` liefert einen unveränderlichen `Schedule`. `GraphProcessor` besitzt `Schedule`, die Knoten Instanzen (`Box<dyn Node>`) und alle Puffer, angelegt in `GraphProcessor::new`. Nur `GraphProcessor::process` läuft im Audio Thread.
* **Knoten und Ports.** `NodeId` wird fortlaufend vergeben und nie wiederverwendet. Jeder Knoten hat genau einen Stereo Ausgang. Eingänge (`Ports`) gibt es zwei Arten, `InputPort::Main` und `InputPort::Sidechain`, beide stereo und optional (`Ports::SOURCE`, `EFFECT`, `KEYED`). Mehrere Kanten in denselben Eingang werden summiert.
* **Kanten und Fehler.** `Edge { from, to, port }`. `add_edge` lehnt unbekannte Knoten, einen fehlenden Eingang, doppelte Kanten und jede Kante ab, die einen Kreis schließen würde, auch über den Sidechain Eingang und auf sich selbst. Der Fehler ist `GraphError` (`UnknownNode`, `NoSuchPort`, `DuplicateEdge`, `UnknownEdge`, `Cycle { from, to }`, `NoOutput`, `InvalidBlockSize`, `TooManyNodes`), der Graph bleibt dabei unverändert. Ein Graph ist damit immer kreisfrei, `compile` prüft das zur Sicherheit noch einmal. `remove_node` nimmt alle berührenden Kanten mit und löst den Ausgang, wenn er es war.
* **Reihenfolge.** Kahn mit einer Vorrangschlange: sind mehrere Knoten bereit, kommt die kleinste `NodeId` zuerst. Die Reihenfolge hängt nur von Topologie und Anlegereihenfolge ab, nicht davon, in welcher Folge Kanten hinzukamen. Alle Knoten laufen, auch solche, die den Ausgang nicht erreichen (kein Beschneiden, siehe Folgen).
* **Puffer.** Jeder Schritt bekommt seinen Ausgangspuffer zugewiesen, bevor die Puffer seiner Eingänge frei werden, der Ausgang ist also nie ein Eingang. Ein Puffer wird nach seinem letzten Leser frei, der des Ausgangsknotens nie. Freie Puffer werden wiederverwendet, kleinster Index zuerst. Eine Kette aus beliebig vielen Effekten braucht zwei Puffer.
* **Ablauf im Audio Thread.** Je Schritt: Ausgangspuffer leeren, Haupteingänge hineinsummieren, Sidechain Eingänge in einen eigenen Puffer summieren, dann `Node::process(left, right, sidechain)`. Der Knoten bearbeitet den Haupteingang an Ort und Stelle wie `Effect::process`, eine Quelle überschreibt ihn. `sidechain` ist `None`, wenn keine Kante in den Eingang führt. Blöcke länger als `max_block` laufen in Stücken, ungleich lange Slices bekommen einen stillen Überhang. Zugriffe gehen über `get`, `get_mut` und `get_disjoint_mut`, ohne `unsafe` und ohne Panik. `tests/no_alloc.rs` misst `process` mit Sidechains, kleinen, großen und ungleichen Blöcken unter dem zählenden Allokator, Bauen und Übersetzen bleiben ungemessen.
* **Summieren statt Durchreichen.** Auch eine einzelne Eingangskante wird in den Ausgangspuffer kopiert. Das kostet eine Kopie je Kante und Block, hält den Knoten Vertrag aber einfach (ein veränderlicher Puffer, Sidechain nur lesend) und kommt ohne Aliasing Tricks aus. Optimieren erst nach Messung.

## Folgen

* **Noch nicht verdrahtet.** `Engine::render` nutzt den Graphen nicht, Golden Hash und Verhalten bleiben gleich. Später: Sampler, Insert Ketten, Gain/Pan und Master als Knoten, ein fertiger `GraphProcessor` wird über einen Ring (wie die Insert Instanzen in ADR 0004) oder `arc-swap` eingeschoben und der alte über einen Rückgabe Ring außerhalb des Audio Threads freigegeben. Das kommt mit beiden Personen, zusammen mit den Befehlen in `protocol`.
* **Zustand beim Neuübersetzen.** `GraphProcessor::new` holt alle Knoten neu von der Fabrik. Damit Hall und Delay Fahnen einen Umbau überleben, muss die Verdrahtung Instanzen nach `NodeId` aus dem alten Prozessor übernehmen. Das ist offen.
* **Sidechain im Graphen.** Mit dem Sidechain Eingang wird die heutige Regel "Schlüssel vor allen Inserts" zu einer echten Kante, Kreise lehnt `add_edge` ab statt sie per Konstruktion auszuschließen. Das ist die Grundlage für "Sidechain Routing im Graph" in M2.
* **Offen.** Latenzausgleich zwischen Pfaden, Beschneiden von Knoten ohne Weg zum Ausgang, Mono oder Mehrkanal Ports, parallele Ausführung, Knoten mit mehreren Ausgängen (etwa Sends vor und nach dem Fader).
* `model` und `protocol` sind unverändert.

## Nachtrag: Graph im Plan (Reihenfolge der Busse)

Erster Schritt der Verdrahtung. `Plan::normalize` baut auf der Sendeseite (nie im Audio Thread) einen `Graph` mit einem Knoten je Spur bis `PLAN_MIX_TRACKS` und einer Kante von jeder Spur in den Bus ihres Ausgangs (ADR 0019, Nachtrag "Ausgang je Spur"). `Graph::topological_order` liefert `Plan::mix_order`. Die frühere Tiefensortierung entfällt, es gibt nur noch eine Reihenfolge Berechnung. Bei Gleichstand gilt die kleinere Kennung, also der kleinere Spurindex, das Ergebnis ist bitgleich zu vorher (`tests/graph_run.rs` mit fester Prüfsumme einer Szene aus Kette von Bussen, Insert Ketten und Master Insert).

Der Audio Thread geht nur die fertige Liste durch (`PlanMixer::begin` kopiert sie in feste Puffer), keine Allokation, keine Sperre, kein Zugriff, der paniert. `model` und `protocol` bleiben unverändert.

Offen: Sampler, Insert Ketten, Fader und Meter laufen weiter im `PlanMixer` und nicht als `Node` im `GraphProcessor`. Sie als Knoten abzubilden (mit Puffern aus `Schedule` und Austausch des fertigen `GraphProcessor` als Schnappschuss) ist der nächste Schritt.
