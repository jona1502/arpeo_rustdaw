# 0033 Zeit Dehnung Version 2

Status: Vorschlag. Baustein in `crates/dsp`, nicht in Plan, Engine oder Oberfläche eingebunden.

## Kontext

ROADMAP nennt "Zeit Dehnung Version 2 mit besserer Qualität". Version 1 (ADR 0025, WSOLA) klingt bei starker Dehnung hohl und verschmiert tonales Material mit mehreren Stimmen. Die Entscheidung über signalsmith stretch und die Lizenz bleibt offen (TECHSTACK), deshalb entsteht Version 2 als eigener Baustein in reinem Rust, ohne C++ und ohne GPL.

## Entscheidung

Version 2 ist ein Phasen Vocoder in `rustdaw_dsp::timestretch_pv::stretch`, offline, mit derselben Signatur wie Version 1 (`input, channels, sample_rate, ratio`). Version 1 bleibt unverändert und wählbar.

* FFT mit `realfft` 3.5.1 (MIT), steht im TECHSTACK und im Workspace, keine neue Abhängigkeit im Projekt. Fenster 43 ms auf die nächste Zweierpotenz gerundet (2048 bei 48 kHz), Hann, Ausgangs Schritt ein Viertel der Fensterlänge, Eingangs Schritt `Ausgangs Schritt / Verhältnis`.
* Phasen nach der momentanen Frequenz je Spektrum Spitze, dazu Identity Phase Locking nach Laroche und Dolson: Jeder bin Bereich um eine Spitze (Grenze auf halbem Weg zur nächsten) dreht mit der Phase der Spitze. Das erhält die vertikale Phasen Kohärenz und vermeidet den "phasigen" Klang des einfachen Vocoders.
* Einsätze: Spektralfluss (halbwellen gleichgerichtete Betragsdifferenz) auf der Mono Summe in einem kurzen Fenster (etwa 11 ms, Schritt ein Viertel), Schwelle als Vielfaches des Mittelwerts der letzten 16 Rahmen plus Untergrenze, Mindestabstand 60 ms. Die genaue Lage wird im Zeitbereich über das Energie Verhältnis nachgeschärft.
* Erhalt der Einsätze: Der Vocoder dehnt nur die Stücke zwischen den Einsätzen, jedes Stück beginnt mit zurückgesetzten Phasen. Um jeden Einsatz (3 ms davor, 12 ms danach) wird das Original unverändert an die auf das Verhältnis umgerechnete Stelle kopiert und mit 1.5 ms überblendet. Ein reiner Phasen Reset im laufenden Vocoder reichte nicht: Benachbarte Rahmen bilden den Schlag mit anderem Versatz noch einmal ab (Geisterklicks), gemessen war die Schärfe schlechter als bei WSOLA.
* Jeder Kanal hat eigene Phasen, Erkennung und Schnitte teilen sich alle Kanäle.
* Verhältnis 0.25 bis 4.0, ungültige Werte zählen als 1.0. Die Ausgabe hat exakt `round(Eingabe * Verhältnis)` Rahmen, alle Werte sind endlich, das Ergebnis ist deterministisch.
* Die Funktion allokiert und gehört in einen Hintergrund Thread, nie in den Audio Thread.

## Folgen

* Besser als WSOLA für Akkorde, Flächen und starke Dehnung, Schläge bleiben scharf. Messung im Test: Auf einem Klick Zug ist der Anteil der Energie um die Klicks nicht kleiner als bei WSOLA.
* Mehr Rechenzeit und Speicher als WSOLA (zwei FFT je Rahmen und Kanal), für das Zwischenspeichern beim Laden eines Clips unkritisch. Im Debug Build laufen die Tests entsprechend länger.
* Grenzen: Tonale Anteile nahe am Einsatz (innerhalb der 15 ms Kopie) werden nicht gedehnt, bei sehr dichten Einsätzen (unter 60 ms) greift der Erhalt nur für den ersten. Kein Formant Erhalt, keine Tonhöhen Verschiebung.
* Eine Streaming Variante gibt es wie bei Version 1 nicht.
* Einbindung später wie in ADR 0025 beschrieben, Schlüssel des Zwischenspeichers enthält die Algorithmus Version. `model` und `protocol` brauchen dafür eine eigene Änderung mit Zustimmung beider.
* Offen: Wahl zwischen v1, v2 und einer Fremdbibliothek nach der Lizenz Entscheidung, Hörvergleich mit echtem Material.
