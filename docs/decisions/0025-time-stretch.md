# 0025 Zeit Dehnung

Status: Vorschlag. Baustein in `crates/dsp`, noch nicht in Plan, Engine oder Oberfläche eingebunden.

## Kontext

ROADMAP M3 verlangt Zeit Dehnung Version 1: Clips mit anderem Tempo als das Projekt sollen ohne Tonhöhen Änderung passen. TECHSTACK nennt signalsmith stretch (MIT, bindet C++ ein) als ersten Kandidaten, der Punkt steht aber auf "offen", und der Build bräuchte einen C++ Compiler.

## Entscheidung

Version 1 ist ein eigener WSOLA Dehner in reinem Rust (`rustdaw_dsp::timestretch::stretch`), offline und ohne neue Abhängigkeit.

* Fenster 40 ms (periodisches Hann), Ausgangs Schritt 20 ms (50 % Überlappung, Summe exakt 1), Eingangs Schritt `Ausgangs Schritt / Verhältnis`.
* Suche je Fenster ±10 ms um die nominelle Position nach der größten normierten Kreuzkorrelation mit der natürlichen Fortsetzung des vorigen Fensters.
* Die Suche läuft auf der Mono Summe, alle Kanäle teilen die Schnittpunkte, die Stereo Lage bleibt erhalten.
* Verhältnis 0.25 bis 4.0 wird akzeptiert, sinnvoll sind etwa 0.5 bis 2.0. Bei 1.0 entsteht die Eingabe zurück.
* Die Funktion allokiert und gehört in einen Hintergrund Thread, nie in den Audio Thread.

## Folgen

* Gut für Loops, Gesang und Instrumente bei moderater Dehnung. Perkussives Material verschmiert (Vor und Nachechos), starke Dehnung klingt hohl. Dafür ist später der Beats Modus mit Transienten Erkennung vorgesehen (siehe TECHSTACK).
* Austausch gegen signalsmith stretch bleibt möglich, die Signatur ist klein. Das hängt an der Lizenz Entscheidung.
* Einbindung später: beim Laden eines Clips mit Tempo ungleich Projekt Tempo im Hintergrund dehnen und das Ergebnis wie die Peaks (ADR 0022) zwischenspeichern, Schlüssel aus Datei, Verhältnis und Algorithmus Version. Die Engine spielt dann nur den fertigen Puffer, `model` und `protocol` brauchen dafür eine eigene Änderung mit Zustimmung beider.
* Ein Streaming Variante mit festen Puffern ist nicht Teil von Version 1.
