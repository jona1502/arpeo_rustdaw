# 0029 Transienten Erkennung (Vorschlag)

Status: Vorschlag, erster Teil von M4 "Transienten Erkennung". Nur Spur A (`analysis`), `model` und `protocol` bleiben unberührt.

## Entscheidung

* **API:** `rustdaw_analysis::detect_transients(samples, channels, sample_rate, sensitivity) -> Vec<Transient>` mit `Transient { frame, strength }` (Frame ab Beginn des Anstiegs, Stärke in `(0, 1]` relativ zum stärksten Einsatz). `estimate_tempo(&[Transient], sample_rate) -> Option<f32>` schätzt BPM aus den Abständen.
* **Offline:** Beides läuft nie im Audio Thread und allokiert frei. Aufrufer rechnen auf einem Hintergrund Thread und legen das Ergebnis ab.
* **Verfahren:** Mono Mischung, Spektralfluss (realfft, Fenster 1024, Schritt 256, log gestauchte Beträge, gemeinsam mit `detect_onsets`). Adaptive Schwelle `Median + k * Mittelwert` über ±100 ms, `k = 1 + 6 * (1 - Empfindlichkeit)`, dazu eine Mindestschwelle von `(0,02 + 0,2 * (1 - Empfindlichkeit))` des größten Flusses. Spitzenwahl im Mindestabstand von 30 ms, unabhängig von der Schwelle, damit höhere Empfindlichkeit nie weniger Einsätze findet. Zurückverfolgen zum Beginn des Anstiegs auf Sample Ebene (`backtrack`, 10 % des Pegels im Fenster). Unter einem größten Fluss von 0,05 gilt das Material als ohne Einsätze, so bleibt ein gleichmäßiger Ton leer.
* **Tempo:** Histogramm der Abstände zu den nächsten drei Einsätzen im Bereich 60 bis 200 BPM, Gewicht Stärkenprodukt durch Abstand in Einsätzen, Maximum über ±2 BPM, Ergebnis der gewichtete Mittelwert dort, auf 0,1 gerundet. Unabhängig von `detect_tempo` (Autokorrelation für Mischungen), gedacht für kurze, perkussive Schleifen.
* **Bestehendes:** `detect_onsets` (nur Positionen, Mono) bleibt unverändert.

## Späterer Einsatz

* **Audio Quantisierung** wie Beat Detective: Einsätze auf das Raster ziehen, dazwischen Zeit dehnen ([0025-time-stretch.md](0025-time-stretch.md)).
* **Zerlegen in Slices** für das Drum Rack: je Einsatz ein Bereich bis zum nächsten.
* **Tempo beim Import:** Schleifen bekommen BPM und Taktlänge aus `estimate_tempo`, lange Stücke aus `detect_tempo`.

## Offen

* Parameter (Fenster, Faktoren, Mindestabstand) sind an synthetischen Klicks abgestimmt, echtes Material (Drums, Gitarre, Gesang) fehlt noch.
* Kein Mehrband Fluss, weiche Einsätze (Streicher) werden schlecht gefunden.
* Das Tempo behandelt keine Tempowechsel und wählt bei Mehrdeutigkeit das stärkere Vielfache.
