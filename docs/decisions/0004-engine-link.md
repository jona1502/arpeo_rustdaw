# 0004 Engine Link

## Kontext

Checkpoint 3 von M1: Ein gpui Fenster schickt Play und Stop an die echte Engine und zeigt den Pegel. Die Engine nutzt noch ihr eigenes `Command` über `std::sync::mpsc`, kennt `rustdaw-protocol` nicht und liefert keine Pegel. Spur A stellt sie später auf rtrb und die Protokolltypen um. Die Oberfläche soll bis dahin nichts davon wissen.

## Entscheidung

* **Der Trait liegt in `ui`, nicht in `protocol`.** `EngineLink` (`send(Command)` und `poll(&mut dyn FnMut(Event))`) braucht nur die Oberfläche. `protocol` ist der gemeinsame Vertrag beider Spuren und soll nur Typen enthalten, die beide Seiten teilen, nicht die Schnittstelle einer Seite. `rustdaw_ui::run` nimmt eine `Box<dyn EngineLink>`, `ui` kennt die Engine nie.
* **Die Bridge liegt in `app`.** `rustdaw_app::bridge` übersetzt `Command` in das Engine `Command` (`translate`), führt den Transport Zustand selbst und bestätigt Play, Stop und Tempo als `Event::Transport`. `SetParam` wird ignoriert, solange die Engine keine `ParamId` kennt. Der Kern ist ohne cpal testbar, `EngineBridge` öffnet den Stream. Ohne Audio Gerät läuft sie stumm weiter, statt zu paniken. Dafür bekommt `app` eine kleine Bibliothek, und das Feature `gui` zieht `audio` mit.
* **Pegel im Audio Callback der app als Übergang.** Nach `engine.render` berechnet `block_levels` Peak und RMS je Kanal, nur Arithmetik, ohne Allokation und Index. Die Werte gehen als `f32::to_bits` in `AtomicU32` (Relaxed). Peaks bleiben bis zum Lesen erhalten (`fetch_max` auf den Bits, gültig, weil sie nie negativ sind), `poll` setzt sie mit `swap(0)` zurück. Sobald Spur A Pegel in der Engine liefert, entfällt das und `Event::Level` kommt aus der Engine.
* **Polling mit 60 Hz.** Die Shell fragt `poll` alle 16 ms über einen gpui Timer ab und zeichnet nur neu, wenn sich Transport oder Pegel sichtbar geändert haben. Nach einem Befehl wird sofort gepollt, damit die Anzeige nicht auf den nächsten Takt wartet. Die Oberfläche übernimmt Transport Zustand nur aus Ereignissen der Engine.
* **mpsc bleibt bis zur Umstellung.** Die Engine wird nicht angefasst. Der Wechsel auf rtrb ersetzt nur die Bridge durch eine Implementierung von `EngineLink` über die Ringpuffer.
* **Die Anzeige rechnet selbst.** Dezibel mit Untergrenze -60 dB, Peak Hold mit Abfall von 20 dB pro Sekunde (Zeit als Parameter, testbar), Balkenhöhe linear in dB von 0 bis 1. Das Protokoll liefert weiter lineare Werte (0002).

## Folgen

* Das Tempo, mit dem die Engine startet (120 BPM), steht doppelt in der Bridge, weil die Engine es nicht meldet. Mit der Umstellung auf das Protokoll entfällt das.
* Die Pegel gelten für den Stereo Mix vor der Verteilung auf Gerätekanäle. Bei mehr als 2 Kanälen und mehr Frames als der Zwischenpuffer fasst, zählt der RMS des letzten Stücks.
* Zwischen zwei Polls ohne neuen Audio Block meldet die Bridge Peak 0, der gehaltene Wert der Anzeige fällt dann einfach weiter.
* `run()` aus 0003 hat jetzt den Parameter `link`, und `ui` nutzt `model` und `protocol`.
* Das Step Grid kann `EngineLink` über `ShellState` oder eine eigene Ansicht nutzen und `Command::ToggleStep` senden. Die Verdrahtung gehört nicht zu dieser Entscheidung.

## Nachtrag Step Grid

* Das Step Grid meldet Klicks als `Command` per gpui `EventEmitter`, die Shell abonniert es und schickt den Befehl über ihren einzigen `EngineLink`. Ereignisse aus dem Poll reicht die Shell an das Grid weiter.
* Die Startdaten der Spuren liest app aus der Engine, bevor sie in den Audio Callback wandert, und übergibt sie `rustdaw_ui::run(link, rows)`. Die Oberfläche kennt die Engine weiterhin nicht.
* Ändert die Engine ihr Muster später selbst, ist das Grid nicht synchron. Dafür fehlt noch ein Ereignis im Protokoll.

## Nachtrag Mock Engine

* `rustdaw_ui::mock::MockEngine` implementiert `EngineLink` ohne Audio Gerät und ohne Audio Thread. Sie läuft im Oberflächen Thread und schreibt ihre Zeit erst beim `poll` fort, Allokation ist dort erlaubt.
* Verhalten: Play und Stop setzen den Transport, SetTempo klemmt auf 20 bis 400 (nicht endliche Werte werden ignoriert), jede Änderung kommt als `Event::Transport`. ToggleStep merkt sich die Steps je Spur, Werte außerhalb des Rasters werden ignoriert, SetParam ebenfalls. Bei Play beginnt der Playhead bei Step 0 und läuft nach Tempo in 16teln durch 16 Steps. `Event::Playhead` kommt nur bei Wechsel, ein langer Sprung der Uhr wird auf eine Sekunde begrenzt.
* Pegel sind synthetisch und deterministisch: Ein aktiver Step hebt den Peak seiner Spur auf eine feste Spitze (kick 0,9, snare 0,65, hat 0,4), danach klingt er mit 0,1 s Zeitkonstante ab. Je Poll gibt es `Event::Level` für jede Spur und den Master, aber nur bei laufendem Transport. Nach Stop folgt genau ein Satz Stille, damit die Meter zurückfallen.
* Die Zeitquelle ist der Trait `Clock` (`SystemClock` auf Basis von `Instant`). Tests speisen eine handgestellte Uhr ein und brauchen kein `sleep`.
* Start: das gui Binary nimmt die Mock Engine bei `--mock` oder `RUSTDAW_MOCK=1` und fällt auf sie zurück, wenn das Audio Gerät oder der Stream nicht startet (`EngineBridge::try_start` meldet den Fehler, die Meldung steht auf stderr). Ein Stream Fehler nach dem Start löst keinen Wechsel aus.
* Zeilen: `mock::demo_rows()` liefert dieselben Ids, Namen und Muster wie `demo_engine` (kick, snare, hat). `ui` kennt die Engine nicht, deshalb steht die Liste dort noch einmal und muss mitziehen, wenn die Demo der Engine sich ändert.
