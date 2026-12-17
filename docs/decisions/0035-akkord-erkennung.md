# 0035 Akkord Erkennung (Vorschlag)

Status: Vorschlag, Baustein für den Meilenstein Punkt "Akkord Erkennung Panel". Nur Spur A (`analysis`), `model` und `protocol` bleiben unberührt. Noch nicht an die Oberfläche angebunden.

## Entscheidung

* **API:** `rustdaw_analysis::analyze_chords(samples, channels, sample_rate) -> ChordAnalysis` mit `segments: Vec<ChordSegment>` und `key: Option<Key>`. `ChordSegment { start_sec, end_sec, chord: Option<Chord>, confidence }`, `Chord { root: u8 (0 = C bis 11 = H), quality: Quality }`. `None` im Akkord heißt "kein Akkord". Die Abschnitte schließen lückenlos von 0 bis zum Ende der Eingabe aneinander.
* **Eigene Typen:** `Quality` (Dur, Moll, Dominant 7, Maj7, Moll 7, vermindert, übermäßig, sus2, sus4), `Mode`, `Key`. Sie sind bewusst lokal und hängen nicht vom parallel entstehenden Theorie Modul ab. Die Abbildung auf dessen Typen macht später der Aufrufer.
* **Offline:** Läuft nie im Audio Thread und allokiert frei. Aufrufer rechnen auf einem Hintergrund Thread.
* **FFT:** `realfft`, schon Abhängigkeit von `analysis` und in [TECHSTACK.md](../project/TECHSTACK.md) erlaubt. Keine neue Abhängigkeit.
* **Chromagramm:** Mono Mischung, Hann Fenster von etwa 0,19 s (Zweierpotenz an Samples, 8192 bei 44,1 kHz), Schritt ein Viertel. Spitzen im Spektrum zwischen 65 Hz und 4,2 kHz (mindestens 5 % der größten Spitze) mit parabolischer Verfeinerung. Die Frequenz wird logarithmisch auf Halbtöne abgebildet, jede Spitze zählt voll für ihre nächste Tonklasse, Betrag mit Exponent 0,7 gestaucht (Obertöne dominieren so weniger, Rauschen weniger stark).
* **Stimmung:** Gewichtetes Kreismittel der Abweichungen aller Spitzen vom nächsten Halbton über die ganze Eingabe, daraus eine feste Verschiebung. Nur eine Stimmung je Eingabe, kein Verlauf.
* **Glättung:** Mittel über ±2 Fenster (nicht stille), danach Länge 1. Fenster mit Effektivwert unter 1e-3 oder unter 1 % des lautesten gelten als still.
* **Schablonen:** 9 Arten mal 12 Grundtöne, binär, Grundton mit Gewicht 1,2, Kosinus Ähnlichkeit. Seltene Arten (7, Maj7, Moll 7, vermindert, übermäßig, sus) tragen einen Faktor 0,96 bis 0,98, damit bei Gleichstand die Dreiklänge gewinnen. Die Klasse "kein Akkord" hat eine feste Ähnlichkeit von 0,6, in stillen Fenstern gewinnt sie sicher.
* **Segmentierung:** Viterbi über 109 Zustände mit gleicher Wechselstrafe (1,5 in Einheiten der Ähnlichkeit) statt voller Übergangsmatrix. Das ist O(Zustände) je Fenster und unterdrückt Flattern, ohne Musiktheorie vorauszusetzen. Grenzen liegen zwischen den Fenstermitten, Zeitauflösung also etwa 0,05 s.
* **Zuverlässigkeit:** Mittlere Ähnlichkeit (inklusive Vorzugsfaktor) des gewählten Zustands über den Abschnitt, in `[0, 1]`.
* **Tonart:** Summe der Chromas, Pearson Korrelation mit den Krumhansl Kessler Profilen in allen 24 Drehungen, bestes Ergebnis. `None` bei Stille.

## Späterer Einsatz

* **Akkord Erkennung Panel:** Abschnitte als Spur über der Wellenform, mit Rückgriff auf `confidence` zum Ausgrauen unsicherer Stellen.
* **Akkord Spur aus Audio:** Erzeugt Akkord Marker oder MIDI aus den Abschnitten.
* **Tonart beim Import** neben dem Tempo.

## Offen

* Schwellen (Wechselstrafe, 0,6 für "kein Akkord", Stauchung, Vorzugsfaktoren) sind an synthetischen Akkorden mit vier Obertönen abgestimmt. Echtes Material (Gitarre, Klavier, Gesang, Schlagzeug, Mischungen) fehlt noch.
* Kein Schlag Raster: Wechsel werden nicht auf Takte gezogen, kurze Durchgänge unter etwa 0,2 s gehen verloren.
* Keine Umkehrungen und kein Bass Ton als eigener Zustand, keine Erweiterungen (9, 11, 13), 6er Akkorde erscheinen als Moll 7 mit anderem Grundton.
* Eine Stimmung je Eingabe, Tonartwechsel und Modulation werden nicht erkannt (eine Tonart je Eingabe).
* Das Chromagramm nutzt kein Harmonic Percussive Splitting, Schlagzeug verschlechtert das Ergebnis.
