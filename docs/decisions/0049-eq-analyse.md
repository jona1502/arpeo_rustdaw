# 0049 EQ Analyse: Live Spektrum und greifbare Kurve (Vorschlag)

Status: Vorschlag. Ändert `engine` (Spur A: neuer Abgriff, kleiner Eingriff in `InsertChain`), `analysis`, `app` und `ui`, aber weder `model` noch `protocol`. Der Abgriff in der Engine geht am Protokoll vorbei und braucht wie der Master Abgriff (ADR 0004, Nachtrag Abgriff), das Monitoring (ADR 0027) und die Live Noten (ADR 0045) die Zustimmung von Spur A. Baut auf [0019-clip-playback.md](0019-clip-playback.md) (Inserts der Plan Spuren, Nachträge Inserts und Master Inserts) auf.

## Problem

Das EQ Fenster zeigte eine flache Linie und nannte "Werte gelten nur in dieser Sitzung und wirken noch nicht auf den Klang". Beides war überholt oder zu wenig:

* Die Regler wirken. Ein Regler eines Insert Effekts geht über `EngineLink::set_insert_param` (Spur) oder `set_master_insert_param` (Master) als `SetInsertParam` an die Engine, ohne neuen Plan. Der Weg der Spuren (`insert_sync`, `PlanInbox::set_insert_param`) gab es schon vor den Master Inserts und hat einen Test mit dem Limiter. Neu ist ein Test mit dem EQ auf einer Spur, der den Klang vergleicht. Der Hinweis erschien trotzdem bei jedem eingebauten Effekt.
* Profi EQs zeigen oben live, welche Frequenzen anliegen, und lassen die Kurve direkt greifen. Unser Fenster hatte weder Spektrum noch Knoten.

## Entscheidung

### Hinweis

Der Hinweis gilt nur noch für Fenster ohne eingebauten Effekt (Plugins, die es noch nicht gibt). Fenster mit Reglern zeigen keinen.

### Abgriff in der Engine

Die Engine besitzt genau eine Sonde (`engine::analysis::Probe`), im Konstruktor angelegt mit einem `rtrb` Ring fester Größe (`ANALYSIS_FRAMES`, 32768 Paare, rund 0,7 s bei 48 kHz).

* **Anforderung.** `AnalysisTap::set_request(Some((InsertTarget, slot)))` legt Ziel und Platz in ein `AtomicU32`. Die Engine liest es einmal je `render`. Das ist der "Flag": steht dort nichts, sitzt die Sonde geparkt und kostet nichts.
* **Sitz.** Bei einer Änderung zieht die Engine die Sonde aus der alten `InsertChain` und setzt sie in die neue (`Box<Probe>`, nur Zeigertausch, keine Allokation, keine Freigabe). Eine Kette ohne Sonde zahlt ein `Option::is_some` je Platz und Stück.
* **Schreiben.** `InsertChain::process_keyed` lässt die Sonde vor dem angeforderten Platz den Mittelwert beider Kanäle merken (`capture_pre`, in einen festen Puffer von `PROBE_BLOCK` = 256 Frames) und danach zusammen mit dem Ausgang als Paar (Eingang, Ausgang) in den Ring schreiben. Ein Platz im Bypass liefert Eingang gleich Ausgang. Stücke über 256 Frames (die Engine rechnet in 256er Stücken) würden nur im Anfang erfasst.
* **Rückstau.** Ist der Ring voll, schreibt die Sonde so viele ganze Paare wie Platz haben und zählt den Rest (`AnalysisTap::dropped_frames`). Der Audio Thread wartet nie. Ohne Abnehmer (`AnalysisTap` verworfen) schreibt sie nichts mehr.
* **Echtzeit.** Keine Allokation, keine Sperre, kein Datei Zugriff, keine Ausgabe, kein Panic Pfad. `no_alloc` prüft Verschieben des Ziels, Überlauf und Verwerfen des Abnehmers.
* **Abholen.** `Engine::take_analysis_tap`, einmal, vor dem Verschieben der Engine in den Callback.

Das Protokoll trägt nichts davon: wie bei den Insert Parametern (ADR 0017) und beim Mitschnitt geht der Weg über `EngineLink` (Trait der `ui`, Implementierung in `app`).

### Rechnung in `app` und `analysis`

`analysis::spectrum::SpectrumAnalyzer` rechnet 4096 Punkte mit Hann Fenster (`realfft`) in dBFS je Bin, Vollaussteuerung eines Sinus ist 0 dB, alle Puffer entstehen beim Anlegen. Nach je 1024 neuen Samples (75 Prozent Überlappung) ist ein Spektrum bereit.

`app::spectrum_port::SpectrumPort` besitzt den `AnalysisTap`, leert den Ring bei jedem Takt der Oberfläche in zwei Analysatoren (Vorher, Nachher) und liefert höchstens ein Bild je Abruf. Die FFT läuft also im Thread der Oberfläche, nie im Audio Thread. Ist die Oberfläche langsam, gehen Frames verloren, gezählt, ohne dass etwas blockiert. Die Bridge löst die Kette der Spur bei jedem Abruf neu auf (`insert_chain`, sie ändert sich mit Plänen) und fordert sie bei der Engine an. Eine neue Engine (andere Sample Rate) bekommt einen neuen Port, der Wunsch bleibt.

`ui` kennt weiter nur `link`: `EngineLink::set_analyzer(Option<(InsertOwner, usize)>)` und `poll_spectrum() -> Option<SpectrumFrame>` (Bins in dBFS, Rate). Die FFT liegt damit in `app`, nicht in `ui` (TECHSTACK: "ui kennt nur protocol und model"). Die Abbildung der Bins auf eine logarithmische Achse und die Glättung sind reine Rechnung der Anzeige und liegen in `ui::eq_view`.

### Anzeige (`ui::eq_view`, `ui::popup::eq_plot`)

* **Nur bei offenem Fenster.** Die Shell fordert den Platz des obersten offenen EQ Fensters an (`EffectLayer::spectrum_key`) und ruft `set_analyzer(None)`, wenn keines offen ist. Ohne EQ Fenster rechnet und zeichnet nichts. Bei mehreren EQ Fenstern zeigt nur das oberste ein Spektrum.
* **Achsen.** Frequenz logarithmisch 20 Hz bis 20 kHz, Beschriftung 50, 100, 200, 500, 1k, 2k, 5k, 10k. Links der EQ Gain (plus minus 24 dB, Linien alle 6 dB), rechts der Spektrumpegel (-100 bis -10 dBFS).
* **Spektrum.** 300 Spalten, je Spalte das Maximum der Bins, die sie deckt, unten mit Interpolation. Glättung in dB: Anstieg mit Zeitkonstante 40 ms, Abfall mit 500 ms (nach etwa 1,2 s sind 90 Prozent gefallen), unabhängig von der Bildrate. Die Fläche ist Nachher, auf Wunsch zeigt eine Linie Vorher (Schalter "Vorher"). Eine Spitzenlinie hält 1,5 s und fällt dann mit 20 dB je Sekunde (Schalter "Spitzen"). Kommt länger als 0,25 s kein Bild, fällt alles auf den Boden. Gezeichnet wird nur, wenn sich etwas bewegt.
* **Kurve.** Summe der Bänder und schwach jedes Band einzeln, aus den Biquad Formeln wie in `dsp::biquad` (RBJ Cookbook), bei der Abtastrate der Engine (aus dem Spektrum Bild, bis dahin 48 kHz).
* **Knoten.** Ein Knoten je Band in der Farbe aus der Spurpalette, bei Position (Frequenz, Gain). Ziehen ändert beide, Mausrad oder Alt und Ziehen die Güte, Doppelklick setzt den Gain auf 0 dB, Rechtsklick schaltet das Band an oder aus (ein abgeschaltetes bleibt als hohler Knoten greifbar). Der Hinweis am Knoten nennt Frequenz, Gain und Q. Alle Werte werden auf den Bereich der Regler geklemmt.
* **Eine Wahrheit.** Der Knoten schreibt nichts selbst: er meldet `EqPlotEvent::Param` an die Shell, die denselben Weg geht wie der Regler (`set_inspector_param`: Werte, Regler des Fensters, Engine). Jede Änderung eines Reglers oder Schalters kommt über `EffectLayer::set_param` bei der Kurve an. Die Werte sind Zustand der Oberfläche und nicht im Verlauf (ADR 0017), ein Zug am Knoten ist deshalb kein Undo Schritt, wie ein Zug am Regler.
* **Fenstergröße.** Das EQ Fenster ist 704 mal etwa 690 Pixel groß. `EffectWindows` kennt jetzt eine Größe je Fenster und hält Fenster, die hineinpassen, ganz im Hauptfenster.

## Folgen

* Ein Platz kann bei einem sehr kurzen Stück oder vor dem ersten Bild noch leer aussehen: das Spektrum braucht ein Fenster (4096 Samples, 85 ms bei 48 kHz) und füllt sich dann.
* Eine schlafende Plan Kette (ohne Eingang, Fahne verklungen) rechnet nicht und liefert deshalb keine Frames, die Anzeige fällt auf den Boden. Das ist gewollt.
* Die Sonde sieht den Mittelwert der Kanäle, kein Stereobild. Mehr Platz oder zwei Sonden (Vorher/Nachher getrennt nach Seite) wären später möglich.
* Die Plugin Hosting Plätze (CLAP, VST3) haben noch keinen Abgriff, ihr Fenster zeigt weiter den Hinweis.
* Der Port ist nicht Teil der Pläne: neue Engine, neuer Port, der Wunsch wird beim nächsten Abruf erneuert.
* Offen für später: Neigung des Spektrums (3 oder 4,5 dB je Oktave wie bei Profi Analysatoren), Wahl der FFT Größe, Stereo.
