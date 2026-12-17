# 0047 Rauschunterdrückung als eingebauter Insert

Status: angenommen. Berührt weder `model` noch `protocol`. Neue Art `Denoise` in `engine` (`InsertKind`) und Baustein in `dsp` (Spur A), Eintrag und Parametertabelle in `ui` und `app`.

## Problem

Dialog und Gesang aus Heimaufnahmen enthalten Rauschen (Lüfter, Raumrauschen, Interface). Ein Noise Gate hilft nur in Pausen, ein EQ trifft das Rauschen nicht gezielt. Gewünscht ist ein Effekt mit einem Regler, der das Rauschen selbst lernt, ohne Lernknopf.

## Entscheidung

Eigener Effekt `Denoise` (Anzeigename "Rauschunterdrückung", Kurzname im Modell "Denoise"), ein spektraler Rauschunterdrücker in `crates/dsp/src/denoise.rs`.

* **Analyse und Synthese:** STFT mit FFT 1024, Sprung 256 (75 % Überlappung), Wurzel Hann Fenster, gewichtete Überlagerung (`realfft`, erlaubt laut TECHSTACK). Bei Gewichtung 1 ist das Ergebnis das um die Latenz verzögerte Eingangssignal.
* **Rauschboden:** je Bin Minimum Statistik über die geglättete Leistung (acht Teilfenster zu 250 ms, zusammen 2 s), mit Ausgleich für die Unterschätzung des Mittelwerts. Kein Lernknopf. Die ersten vier Rahmen zählen nicht, weil der Ring noch Nullen enthält.
* **Gewichtung:** Wiener Filter `G = xi / (xi + beta)` mit entscheidungsgelenktem a priori Verhältnis (Ephraim und Malah), Glättung über drei Bins und über die Zeit (schnell öffnen, langsamer schließen). Das vermeidet musikalisches Zwitschern.
* **Regler:** `Stärke` (0 bis 100 %) bestimmt die größte Absenkung (0 bis -30 dB) und die Übersubtraktion (`beta` 1 bis 3). `Höhen schonen` (0 bis 100 %) nimmt die Stärke oberhalb von 3 kHz zurück (voll ab 8 kHz). Die Stärke läuft je Rahmen nach (kein Zippern).
* **Stereo:** eine Gewichtung aus dem Mittel der Kanalleistungen für beide Kanäle, das Stereobild wandert nicht.
* **Echtzeit:** alle Puffer entstehen im Konstruktor, `process` allokiert, sperrt, schreibt nichts und paniert nicht. Eingänge werden bereinigt (NaN, inf, denormal) und auf ±1e4 begrenzt.

Parameter (`InsertKind::Denoise`, 2 Plätze): 0 Stärke 0..1 (Start 0,5), 1 Höhen schonen 0..1 (Start 0). Die Oberfläche (`fx_params`) spiegelt die Tabelle, der Browser listet den Effekt als 13. Eintrag in `EFFECTS`, er lässt sich auf Spuren, Master und Plätze ziehen und läuft über die Insert Kette auch im Offline Render und beim Einfrieren.

## Messwerte (Tests, 48 kHz)

* Weißes Rauschen, Stärke 100 %: rund -24 dB Gesamtpegel (Anzeige der mittleren Absenkung rund 26 dB). Stärke 50 %: rund -14 dB, 25 %: rund -7 dB.
* Sprachähnliches Signal (Obertonreihe, Silben mit Pausen) in Rauschen, Eingangs SNR 9,6 dB, Stärke 80 %: Ausgangs SNR 15,7 dB, also +6,1 dB.
* Stille bleibt Stille, Stärke 0 gibt das Eingangssignal exakt um die Latenz verzögert aus.

## Folgen

* **Latenz:** 1024 Frames (21 ms bei 48 kHz). `Denoise::latency_samples` meldet sie, die Engine gleicht Insert Latenz aber noch nicht aus (wie beim Limiter, dort 1 ms). Eine Spur mit Denoise ist deshalb 21 ms hinter den anderen. Ein späterer Latenzausgleich pro Insert (Aufgabe für Spur A, braucht Engine Umbau) behebt das für alle Effekte.
* **Grenzen:** Ein stationärer Ton (Brummen, Orgel) gilt nach etwa zwei Sekunden als Rauschen und wird abgesenkt. Der Effekt ist für Sprache und Gesang gedacht, nicht für Musikbusse. Das volle -30 dB der Absenkung wird je Bin erreicht, im Gesamtpegel bleiben rund -24 dB.
* **Oberfläche:** Eine Absenkungsanzeige im Effektfenster gibt es nicht, die Engine meldet keine Pegel an die Oberfläche (der Kompressor hat dafür einen Platzhalter). `Denoise::gain_reduction_db` ist dafür vorbereitet.
* **Eigenständig:** Verfahren, Name, Oberfläche und Code sind eigene Arbeit, nach der Literatur (Minimum Statistik nach Martin, Wiener Filter und entscheidungsgelenkte Schätzung nach Ephraim und Malah).
* Kosten: je 256 Frames vier FFT der Größe 1024 (zwei vor, zwei zurück) und eine Schleife über 513 Bins.
