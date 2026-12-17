# 0036 Arpeggiator (Vorschlag)

Status: Vorschlag, Baustein aus M4 "Arpeggiator". Nur Spur A (`dsp`), `model` und `protocol` bleiben unberührt. Noch nicht an Engine Routing oder Oberfläche angeschlossen.

## Entscheidung

* **API:** `rustdaw_dsp::arp::Arpeggiator` mit `process(input, block_len, bpm, pos_beats, out) -> usize`. Ein- und Ausgang sind `ArpEvent { offset, kind }` mit `ArpKind::NoteOn { note, velocity }` oder `NoteOff { note }`, Versatz in Samples ab Blockanfang, wie bei `EventQueue` und den Instrumenten. Der Aufrufer reicht BPM und Songposition (Schläge am Blockanfang) je Block herein. `stop(out)` beendet alles, `set_params`, `set_seed`, `dropped`, `held_count`, `sounding_count` ergänzen.
* **Echtzeit:** Nach `new` keine Allokation, keine Sperren, kein IO, keine Panics (Indizes begrenzt, NaN und Unendlich werden bereinigt, BPM auf 1 bis 999, Position auf ±1e9 Schläge). Gehaltene Tasten liegen in einem Array mit `MAX_HELD = 16`, weitere Tasten werden ignoriert. Das Muster entsteht je Schritt in einem Stack Puffer für höchstens 16 Tasten in 4 Oktaven. Ist der Ausgangspuffer zu klein, werden Ereignisse verworfen und gezählt (`dropped`), statt zu wachsen.
* **Raster:** Schritt `n` beginnt bei `n * Schrittlänge` Schlägen, absolut ab Schlag 0, nicht ab dem Tastendruck. Eine neue Taste beginnt auf dem nächsten Rasterpunkt, mehrere Arpeggiatoren und Spuren bleiben so zueinander synchron. Versatz im Block ist `round((Schritt - pos) * Samples pro Schlag)`, Samples pro Schlag aus Abtastrate und BPM. Das ist unabhängig von der Blockgröße exakt (Test mit Blöcken von 1 bis 20000 Samples) und doppelt oder verliert keinen Schritt an Blockgrenzen.
* **Raten:** 1/4, 1/8, 1/16, 1/32, jeweils normal, als Triole (2/3) und punktiert (3/2).
* **Modi:** Up, Down, UpDown, DownUp (Endnoten nicht doppelt), Random, AsPlayed (Anschlagsreihenfolge) und Chord (alle Tasten je Schritt). Oktaven 1 bis 4: das Muster läuft erst durch alle Tasten, dann eine Oktave höher. Im Chord Modus wechselt die Oktave je Schritt. Noten über 127 entfallen.
* **Random:** xorshift32 mit festem Seed, `set_seed` ändert ihn, `stop` setzt zurück. Gleicher Seed, gleiche Folge.
* **Gate und Swing:** Gate 1 bis 100 % der Schrittlänge, Note Aus nie nach dem nächsten Schritt (bei 100 % gleiches Sample, Note Aus vor Note An). Swing 0 bis 100 % verzögert jeden zweiten Schritt um `Swing * 0,5 * Schrittlänge`, 100 % rückt ihn auf die Mitte zwischen zwei Rasterpunkte.
* **Latch:** Losgelassene Tasten bleiben im Muster. Die erste Taste nach dem Loslassen aller Tasten ersetzt den Griff, weitere ergänzen ihn. Latch aus verwirft losgelassene Tasten und beendet bei leerem Griff die Note.
* **Keine hängenden Noten:** Jede ausgegebene Note An bekommt ein Note Aus: am Gate Ende, sofort beim Loslassen der Taste, die sie spielt (letzte Taste: alles), bei Wechsel von Modus, Rate oder Oktaven (Versatz 0 im nächsten Block), bei `stop` und bei einem Sprung der Songposition (mehr als 2 Samples neben der erwarteten Position, ein Tempowechsel allein ist keiner). Gleichzeitig gilt: Reihenfolge bei gleichem Sample ist Note Aus, Eingang, Schritt, damit eine Taste im selben Sample schon zählt. Ein Fuzz Test mit zufälligen Tasten und Moduswechseln prüft die Bilanz je Note.

## Offen

* Anschluss: Eingang aus `NoteBank` oder MIDI, Ausgang in `Synth` und `Sampler`, Host BPM und Position aus dem Transport. Dafür fehlt der Weg im Engine Graph, kommt mit dem Routing.
* Parameter erreichen den Baustein erst über `protocol` und `model` (Zustimmung beider Personen), Spur Zuordnung, Automation und Oberfläche fehlen.
* Ohne laufenden Transport braucht der Aufrufer eine eigene Position (frei laufende Uhr), der Baustein selbst kennt kein Play oder Stop.
* Nicht enthalten: Velocity Modi (fest, Ausgang, Zufall), Pattern Längen und Pausen, Humanize, Schrittweise Transposition, Swing nach MPC Vorbild mit Werten über 100 %.
