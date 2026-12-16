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

## Nachtrag Master Lautstärke

* **Reservierte `ParamId`.** `MASTER_VOLUME` ist `ParamId(u32::MAX - 1)` und steht in `ui::link`. Die Id liegt am oberen Ende des `u32` Bereichs, damit sie nie mit Ids kollidiert, die später für echte Parameter vergeben werden (die Vergabe ist in 0002 noch offen). `value` ist die lineare Verstärkung von 0.0 bis 2.0, also von Stille bis etwa +6 dB. `app` kennt `ui` nur hinter dem Feature `gui`, deshalb steht dieselbe Konstante noch einmal in `app::bridge`. Ein Test hinter `gui` prüft, dass beide übereinstimmen. Am Protokoll ändert sich nichts, `SetParam` bleibt, wie es ist (0002).
* **In der app statt in der Engine.** Die Engine hat noch keine Parameter nach `ParamId`, und Spur A stellt sie später auf das Protokoll und einen Graph um. Dort gehört die Master Lautstärke als Regler am Ende des Mixers hin. Bis dahin wirkt sie in der Bridge: `translate` leitet `MASTER_VOLUME` nicht an die Engine weiter, `BridgeCore::send` setzt stattdessen das geteilte `MasterGain`. Mit der Umstellung wandert die Verstärkung in den Graph, `MasterGain`, `GainSmoother` und `MasterStage` entfallen in der app, die Oberfläche merkt nichts davon.
* **Geteilte Verstärkung.** `MasterGain` ist ein `f32` als Bits in einem `AtomicU32` (Relaxed). Nur der Oberflächen Thread schreibt, der Audio Callback liest. `set` klemmt auf 0.0 bis 2.0 und ignoriert NaN, `get` liefert damit immer einen endlichen Wert im Bereich. Die Bridge sendet keine Bestätigung, die Oberfläche kennt den Wert, den sie gesetzt hat.
* **Glättung.** Ein Sprung der Verstärkung würde als Knacken hörbar (Zipper Geräusch). Der Callback liest das Ziel bei jedem Block und fährt in 15 ms linear darauf zu (`GainSmoother`, Zustand im Callback). Eine lineare Rampe statt eines einpoligen Tiefpasses, weil sie genau auf dem Ziel endet, ohne Rest und ohne Sonderfall für Werte nahe am Ziel, und weil sich ihre Dauer testen lässt. Ein neues Ziel mitten in der Rampe startet beim aktuellen Wert und springt nicht. Der Wert wird aus Start, Ziel und Frame Zähler gerechnet, nicht aufsummiert, das vermeidet Rundungsfehler. Bei Verstärkung 1.0 ohne laufende Rampe wird der Block nicht angefasst und bleibt bitgenau. Das Ziel wird nur einmal je Block gelesen, eine Änderung beginnt also mit dem nächsten Block, bei typischen Blöcken von 5 bis 20 ms ist das nicht hörbar. Im Audio Thread gibt es keine Allokation, keine Sperre, keine Ausgabe und keinen Index, die Division im Block ist ein vorab gerechneter Kehrwert.
* **Meter nach der Verstärkung.** `render_block` wendet die Verstärkung direkt nach `engine.render` an und misst danach. Die Anzeige soll zeigen, was am Ausgang ankommt, wie bei einem Post Fader Meter in jeder DAW: Wer den Regler herunterzieht, sieht den Pegel fallen, bei 0 steht der Meter auf Null, und über 1.0 zeigt er ein Übersteuern. Ein Meter vor der Verstärkung würde bei leiser Wiedergabe volle Ausschläge zeigen und den Regler scheinbar wirkungslos machen. Das gilt auch für den Mehrkanal Pfad, dort wird der Stereo Mix vor der Verteilung verstärkt und gemessen.
* **Mock Engine.** `MockEngine` merkt sich `MASTER_VOLUME` (Start 1.0, geklemmt, NaN ignoriert) und skaliert nur die Pegel des Masters damit, nach der Begrenzung der Spurensumme auf 1. Die Spuren bleiben unberührt, sie liegen vor dem Master. Eine Rampe gibt es dort nicht, die Pegel sind synthetisch und kommen ohnehin nur beim Poll.

## Nachtrag rtrb Warteschlange

* **mpsc ist weg.** `std::sync::mpsc` darf sperren und allokieren, das verbietet die Regel für den Audio Thread. Die Engine liest ihre Befehle jetzt aus einem rtrb Ring (wartefrei, ein Sender, ein Empfänger) mit 1024 Plätzen (`COMMAND_CAPACITY`). `command_queue()` legt ihn außerhalb des Audio Threads an, `Engine::new` nimmt den `CommandReceiver`, `demo_engine` liefert den `CommandSender`. Die Typen kapseln `Producer` und `Consumer`, `app` braucht rtrb nicht.
* **Voller Ring.** `CommandSender::send` blockiert nie und liefert `Err(CommandQueueFull)`. Die Bridge verwirft den Befehl dann ohne Meldung, wie schon bei einer fehlenden Engine. Die Oberfläche kennt ihren Zustand und bleibt bedienbar. Der Ring füllt sich nur, wenn der Audio Thread steht oder in einem Block über 1000 Befehle kommen, beides ist kein Normalfall. Das CLI (`main.rs`) meldet den Fehler an die Eingabe.
* **Leeren im Block.** `drain_commands` holt je Block höchstens `COMMAND_CAPACITY` Befehle, ohne Sperre und ohne Allokation. Die Reihenfolge bleibt erhalten.
* **Teilen.** `send` braucht `&mut self`. Die Bridge ist der einzige Sender und besitzt ihn. Müsste ein zweiter Thread senden, kommt der Sender auf der Oberflächenseite in einen Mutex, nie der Empfänger.
* **`Command` ist `Copy`.** Alle Varianten sind klein (höchstens zwei `usize` oder ein `usize` und ein `f32`), der Ring speichert sie ohne Heap.
* **Test.** `tests/no_alloc.rs` zählt Allokationen über einen globalen Allokator und prüft, dass `render` mit Befehlen keine macht.

## Nachtrag Sampler Stimmen und Step Versatz

* **Ein Sampler je Spur.** Die handgebaute Stimmen Liste der Engine ist weg. `Engine::new` legt je Spur einen `dsp::Sampler<8>` an (`MAX_VOICES`), One Shot, Grundnote 60 gleich der Anschlagnote der Steps, Huellkurve ohne eigene Form (Attack 0, Sustain 1), keine Anschlagdynamik. Das Sample teilt sich der Sampler per `Arc` mit der Spur und hat die Rate der Engine, die Abspielrate ist also genau 1. Gain, Pan, Mute und Master wirken wie zuvor nach dem Sampler.
* **Step Versatz.** `render` arbeitet in Stuecken von `LIMITER_BLOCK` Frames. Der Step Zaehler laeuft weiter je Frame, beim Feuern ruft die Engine `note_on(.., offset)` mit dem Frame im Stueck auf, der Sampler startet die Stimme sample genau dort. Das Timing bleibt wie vorher (bei 120 BPM und 44.1 kHz feuert Step 1 auf Frame 5513), der erste Step feuert auf Frame 0 und klingt um die Latenz des Begrenzers verspaetet. Zwischenpuffer fuer den Sampler Ausgang liegen im Konstruktor bereit, `render` allokiert nicht (`tests/no_alloc.rs` rendert Bloecke unter und ueber dem Stueck mit allen Steps aktiv).
* **Hörbare Änderung.** Schlaegt ein Step dieselbe Note an, waehrend das Sample noch klingt, blendet der Sampler die alte Stimme in 4 ms aus und startet die neue danach, statt beide zu addieren. Der Golden Hash des Offline Renders wurde deshalb bewusst neu gesetzt.
* **Choke.** Nicht aktiv. Die Demo hat nur eine Hi Hat, kein offenes und geschlossenes Paar. Kommt das Paar, setzt man `choke` in den `SamplerParams` der Hat Spur.

## Nachtrag Retrigger ohne Verspätung

* **Neue Note immer pünktlich.** Bisher blendete der Sampler bei Neustart derselben Note, Klau und Choke die alte Stimme 4 ms aus und startete die neue erst danach, wiederholte Drum Hits klangen bis zu 4 ms zu spät. Jetzt startet die neue Note exakt auf ihrem Offset auf dem Platz der verdrängten Stimme.
* **Ausblend Pool.** Die verdrängte Stimme wird in ein festes Array von `FADE_VOICES = 8` Ausblend Stimmen kopiert und blendet dort linear in 4 ms aus. Gewählt wurde ein eigener Pool statt `N + 1` Plätzen, weil ein Choke bis zu `N` Stimmen auf einmal ausblendet und die Platzvergabe der Stimmen (`VoicePool`) unverändert bleibt. Ist der Pool voll, wird die leiseste Ausblendung (kleinster Fade Pegel) abgeschnitten, die neue Note ist davon nie betroffen. Das tritt bei der Engine (8 Stimmen, 4 ms) praktisch nicht auf. Kein Heap, kein neuer Zustand im Audio Thread.
* **Hörbare Änderung.** Während der 4 ms liegen alte und neue Stimme übereinander, der Pegel ist dort kurz höher als eine Stimme, statt wie früher dazwischen eine Lücke zu haben. `active_voices` zählt nur die Stimmen, nicht die ausblendenden. Synth ist nicht betroffen. Der Golden Hash der Engine bleibt gleich, die Demo hat keine überlappenden Anschläge.

## Nachtrag Swing

* **Befehl.** `Command::SetSwing(f32)` im eigenen `Command` der Engine, nicht im Protokoll. Wert 0.0 ist gerade (50 %), 1.0 volle Triole (Paar 2:1, 66,7 %). Nicht endliche Werte werden ignoriert, der Rest auf 0.0 bis 1.0 geklemmt, `Engine::swing()` liest den Wert. Start 0.0.
* **Wirkung.** Nur ungerade 16tel (Steps 1, 3, 5, ...) werden um `swing * step_frames / 3` Frames nach hinten verschoben, gerundet, also bei 120 BPM und 48 kHz um höchstens 2000 Frames. Die Verschiebung kommt auf den Offset von `note_on`, der Sampler hält den Anschlag auch über das Stück oder den Block hinaus, bis sein Frame kommt. Dadurch bleibt alles sample genau und ohne Allokation.
* **Unverändert.** Tempo, Step Zähler und Playhead laufen im geraden Raster, der Playhead meldet den Step also auf dem geraden Frame, der Ton folgt bei Swing später. Bei Swing 0 ist das Rendering bitgleich zu vorher (Golden Hash). Ein Tempowechsel wirkt auf die Verschiebung ab dem nächsten Step. Nach Stop spielt ein schon eingereihter Anschlag noch aus.
* **Gewählte Grenze.** Volle Triole (ein Drittel 16tel) statt 75 % wie bei MPC, weil das der gebräuchliche Shuffle ist und die Skala 0 bis 1 dann ohne Sonderfall dem Bereich 50 bis 66,7 % entspricht. Mehr Swing lässt sich später über einen Faktor oberhalb 1.0 erlauben.
* **Noch keine Oberfläche.** Das Protokoll hat keine Nachricht dafür und `app` übersetzt `SetSwing` nicht. Die UI kann Swing ansteuern, sobald das Protokoll einen Parameter dafür bekommt oder ADR 0019/0016 greifen (Änderung an `protocol` braucht beide Personen).
