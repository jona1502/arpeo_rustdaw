# 0002 Protokoll Version 1

## Kontext

Oberfläche und Engine laufen in getrennten Threads und sprechen nur über Befehle und Ereignisse, die später durch lock freie Ringpuffer (rtrb) in und aus dem Audio Thread laufen. Beide Spuren entwickeln parallel gegen diesen Vertrag. Die Crates `model` (IDs und Parameter Beschreibung) und `protocol` (Befehle und Ereignisse) liegen deshalb unter gemeinsamer Verantwortung.

Die Engine nutzt heute noch ihr eigenes `Command` Enum mit mpsc. Sie wird mit dieser Entscheidung nicht angepasst, die Umstellung auf rtrb und die neuen Typen folgt in einem eigenen Pull Request.

## Entscheidung

* **IDs als `u32` Newtypes.** `TrackId(u32)` und `ParamId(u32)` sind kopierbar, hashbar und sortierbar. Ein Slotmap Crate bringt Generationen, die wir hier nicht brauchen, und eine Abhängigkeit, die [TECHSTACK.md](../project/TECHSTACK.md) nicht vorsieht. Die IDs sind stabil über die Lebenszeit eines Projekts, wie sie vergeben werden, ist noch offen.
* **Parameterwerte in Einheiten, nicht normalisiert.** `Command::SetParam` trägt den Wert in den Einheiten des Parameters, zum Beispiel Dezibel oder Hertz. Die Engine klemmt ihn mit dem `ParamDescriptor`. Die Kurve (linear, exponentiell, gestuft) wird nur für die Abbildung auf Regler gebraucht und bleibt in `model` (`normalize`, `denormalize`), nicht im Protokoll.
* **`Copy` ohne Heap.** `Command` und `Event` sind `Copy`, besitzen keinen Heap (`!needs_drop`) und bleiben klein. Heute sind es 12 und 24 Bytes, Tests begrenzen sie auf 16 und 24. Der `ParamDescriptor` besitzt Strings und lebt nur außerhalb des Audio Threads.
* **Pegel linear.** `Level` enthält Peak und RMS je Kanal als lineare Amplitude, nicht in Dezibel. Die Umrechnung macht die Oberfläche.
* **Kein `#[non_exhaustive]`.** Beide Enums sind absichtlich geschlossen. Beide Crates liegen im selben Workspace, und eine neue Variante soll jeden Match ohne passenden Arm als Compilerfehler zeigen, statt dass ein Wildcard Arm sie stillschweigend schluckt. `non_exhaustive` hilft nur Crates außerhalb des Workspaces.
* **Validierung beim Aufbau.** `ParamDescriptor` hat private Felder und wird über `new` und `with_curve` gebaut, die Bereich, Standardwert und Kurve prüfen. Alle Methoden sind panikfrei.

## Versionierung

* `PROTOCOL_VERSION` ist 1.
* Neue Varianten erhöhen die Version.
* Änderungen an bestehenden Varianten, auch ein zusätzliches Feld oder eine andere Einheit, sind Breaking Changes.
* Änderungen an `model` und `protocol` brauchen die Zustimmung beider Personen, siehe 0001.

## Folgen

* Die Engine muss später `Command` und `Event` statt ihres eigenen Enums nutzen und den Wertebereich von `SetTempo` (heute 20 bis 400) weiter selbst begrenzen.
* Wer eine Variante hinzufügt, muss alle Matches im Workspace nachziehen.
* Offen: Vergabe der IDs, Quantisierung gestufter Werte beim Klemmen in der Engine (`ParamDescriptor::clamp` quantisiert nicht), weitere Befehle und Ereignisse für spätere Meilensteine.

## Nachtrag: Version 2 (16.12.2026)

Mit der Annahme von [0019](0019-clip-playback.md) durch beide Personen geht `PROTOCOL_VERSION` auf 2. Neue Varianten:

* `Command::Seek { tick: u64 }`: Sprung an eine Position im Song in Ticks. Die Engine rechnet mit der Tempo Karte ihres Wiedergabeplans in Samples um.
* `Command::SetLoop { on: bool }`: Schleife an oder aus. Der Bereich kommt aus dem Wiedergabeplan, nicht aus dem Befehl.
* `Event::Position { tick: u64, plan: u32 }`: Position der Wiedergabe in Ticks, etwa 60 mal pro Sekunde während der Wiedergabe und nach `Stop` und `Seek`. `plan` nennt den Plan, zu dessen Tempo Karte der Wert gehört, 0 heißt ohne Plan.

`Event::Playhead { step }` bleibt für den Übergang, solange die Beat Seite das Testmuster nutzt, und entfällt mit 0016 (Abweichung im Nachtrag von 0019). Bestehende Varianten ändern sich nicht. `Command` wächst durch `Seek` von 12 auf 16 Bytes und erreicht damit die Grenze, `Event` bleibt bei 24 Bytes, beide `Copy` ohne Heap, die Tests decken die neuen Varianten ab.

## Nachtrag: Version 3 (18.12.2026)

Mit der Annahme von [0040](0040-automation.md) durch beide Personen geht `PROTOCOL_VERSION` auf 3. Neue Variante:

* `Command::SetLaneOverride { lane: u32, on: bool }`: schaltet den Override einer Automation Lane (Kennung `LaneId::0`). Solange er an ist, folgt die Engine dem Live Wert, bei `on: false` gleitet sie in rund 50 ms zur Kurve zurück.

Bestehende Varianten ändern sich nicht, `Command` bleibt bei 16 Bytes, `Copy` ohne Heap.
