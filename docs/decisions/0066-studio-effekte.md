# 0066 Studio Effekte mit gemeinsamer Reglertabelle

Status: angenommen. Berührt weder `model` noch `protocol`. Neue Bausteine in `dsp` (`rack`), eine neue Art in `engine` (`InsertKind::Rack`), Einträge in `ui` und `app`.

Zu den 13 eingebauten Effekten kommen 35 weitere, damit ein Song ohne gekaufte Plugins fertig wird: Vorverstärker, Kanalzug, Kompressoren alter Bauart, Bandmaschine, Tonhöhen Korrektur, Maximizer, Soft Clipper und mehr. Bisher hatte jede Art ihren eigenen Zweig an acht Stellen der Engine.

## Entscheidung

* **Vertrag.** Jeder Effekt ist eine Datei in `crates/dsp/src/rack` und erfüllt `RackEffect`: Reglertabelle, `set_param` nach Index, Latenz (nur ein eigens gekennzeichneter Wahlwert darf sie ändern, ADR 0074) und die längste Pause vor einer Fahne. Die Engine kennt nur `InsertKind::Rack(RackKind)` und baut die Instanz als `Box<dyn RackEffect>` außerhalb des Audio Threads. Ein weiterer Effekt braucht seine Datei, eine Zeile in `kinds!` und die Einträge der Oberfläche.
* **Reglertabelle.** Sie steht in `dsp`. `app` leitet daraus die Automation ab. Die Oberfläche darf `dsp` nicht kennen (TECHSTACK) und hält eine Kopie in `rack_fx.rs`, ein Test in `app` vergleicht Name, Bereich, Vorgabe, Kennlinie und Einheit jedes Reglers.
* **Kurzname und Index.** Das Projekt speichert den Kurznamen und den Index des Reglers. Beide ändern sich nie, neue Regler kommen hinten an.
* **Namen und Klang.** Alles ist eine eigene Umsetzung aus allgemein bekannter Signalverarbeitung. Die Namen erinnern an eine Gattung von Geräten, Marken stehen weder im Programm noch im Code.
* **Latenz.** Kein Effekt verzögert mehr als 4 ms, ein Test prüft jede Art bei 18 Abtastraten von 8 bis 384 kHz. Ausgenommen ist nur `Tune` im normalen Betrieb, dort zählt der Live Modus. Bei 48 kHz: `Atem` und `Pitch` 3,5 ms, `X Klick` 3,9 ms, `Lin EQ` 3,7 ms, `Maxi` 0,8 ms, `Soft Clip` 0,4 ms, `Band` 0,3 ms, `Pre 73`, `P1 EQ`, `Vintage`, `Konsole`, `Amp` und `Pedal` je 0,2 ms, alle anderen 0.
* **Kein Knacksen.** `crates/engine/tests/clicks.rs` dreht jeden Regler jeder Art, schaltet den Bypass und setzt Effekte mitten im Ton ein, auch mit jedem Regler an beiden Enden. Wahlwerte, die springen müssten, blenden den Effekt dafür kurz aus. Gewollt bleiben die Stufen des Bitcrushers und das schnelle Zugreifen von Gate, Kompressor und De Esser bei Zeiten unter etwa 1 ms.
* **Prüfungen.** Jeder Effekt besteht `rack::checks`: Regler an allen Grenzen, wilde Eingaben, vier Abtastraten, Stille nach `reset`, jeder Regler mitten im Ton in beide Richtungen ohne Knacken und ohne Pegelspitze. Die Engine prüft alle Arten auf Allokation, Latenz und Bypass.

## Folgen

* Ein Projekt mit einem dieser Effekte zeigt in einem älteren Arpeo den Platz mit Namen, er klingt dort aber nicht.
* Die Latenz gleicht die Engine aus (ADR 0055).
* Zum Mitsingen über den Monitor taugt `Tune` im normalen Betrieb (20 ms) nur bedingt.
* `Pitch` hält die Formanten nur bei einer erkannten Einzelstimme, alles andere wandert ohne diese Korrektur. `Pitch` rechnete früher mit 78 ms Verzögerung, jetzt mit 3,5 ms. Der Preis: Dichte Akkorde klingen deutlich rauer. Ein Vierklang aus Sägezähnen weicht im Spektrum bis 6,5 dB vom Ideal ab (früher höchstens 1 dB), ein Klavierakkord bis 2,5 dB (früher 0,9), Trommeln mit Akkord bis 5 dB (früher 1,7), und einzelne Akkordtöne liegen bis 7 Cent daneben. Einzelne Bässe sind sauberer, Stimmen weichen bis 2,0 statt 1,2 dB ab, Anschläge bleiben hart.
* `Tune` korrigiert nur eine einzelne Stimme und lässt Abweichungen bis 3 Cent stehen, damit `Mix` kein Kammfilter wird.
* `Amp` braucht rund 2,3 % eines Kerns je Instanz, die anderen höchstens etwa 2 %.
* `Band` liest mit viel `Wow` und `Flutter` bis 0,94 ms hinter der gemeldeten Latenz. Bei `Mix` 100 % ist das nicht zu hören, dazwischen kämmt es wie ein leichter Flanger, bei 50 % zuerst um 530 Hz.
* `X Klick` ersetzt höchstens 2,8 ms am Stück, der Regler `Länge` wirkt darüber nicht weiter. Er rechnet eine Reparatur auf einmal. Bei 192 kHz braucht der teuerste Block von 64 Samples rund 215 von 333 µs, mehrere Instanzen können dort zu knapp werden. Bei 48 kHz sind es 81 von 1333 µs.
* `Maxi` hält jedes Sample unter der Obergrenze. Spitzen zwischen den Samples liegen bei weißem Rauschen bis 0,2 dB darüber.
* `Soft Clip` hat Eingang, Schwelle und Ausgang. Der Eingang (0 bis 18 dB) fährt in die feste Decke bei 0 dBFS und macht so lauter. Nur wer den Ausgang aufdreht, kann darüber kommen, die Werkspresets lassen ihn auf 0 dB. Mit vierfacher Rate und 19 Samples Latenz (0,4 ms bei 48 kHz) liegen Spiegelungen eines Tons bei 5 kHz und 0 dBFS bei -82 statt -40 dB. Gefiltert wird nur, was die Kennlinie wegnimmt, leiseres Material bleibt bitgleich.
* Die Werkspresets von `Soft Clip` am künstlichen Beat mit Spitze 0 dBFS, Klirr bei einem Sinus mit 100 Hz und 0 dBFS: Beat Master +2,2 LU und 14 %, Drums +2,7 LU und 17 %, 808 +1,9 LU und 11 %, Sehr laut +4,6 LU und 23 %.
* Am künstlichen Beat bringt `Soft Clip` bei gleicher Spitze 0,3 bis 1,7 LU mehr als `Maxi`, verzerrt dafür hörbar: 7,6 % Klirr bei einem Sinus mit 0 dBFS und der Vorgabe. Sehr laute Töne ab etwa 10 kHz treffen nach dem Filter die Klemme, bei +6 dB steigen die Spiegelungen dort auf -40 dB.
* `Lin EQ` hält die Phase nur in Mitten und Höhen (unter 5 Grad Abweichung ab 600 Hz), in den Tiefen dreht er sie wie ein gewöhnlicher EQ. Durchgehend gerade Phase bräuchte 45 ms.
* `Maxi` und der Limiter halten eine Absenkung mindestens 9 und 10 ms. Das hält Bässe trotz kurzer Vorausschau sauber und kostet bei dichtem Material 0,2 bis 0,3 dB Lautheit.
* `Atem` erkennt einen Atem erst, während er läuft: Die ersten 100 bis 160 ms bleiben hörbar, danach sinkt er um etwa 14 dB. Er lässt Atem vor dem ersten Ton, Schnappen unter 160 ms und Atem ohne Lücke zum Vokal stehen, damit Laute wie „h“ und „ch“ heil bleiben.
* `Raum` rechnet seine Räume selbst, eigene Raumaufnahmen lassen sich nicht laden. Lange FFT rechnet er in zwölf Stücken über viele Blöcke verteilt. Der teuerste Block von 64 Samples braucht so bei 192 kHz rund 115 von 333 µs statt 440, bei 48 kHz weiter rund 100 von 1333.
* Eine Hallminderung ist erprobt und verworfen: Fünf Verfahren blieben bei einer Stimme mit 0,8 s Hall unter 2 dB Gewinn, und einige schadeten trockenem Ausklingen.
* Geprüft ist der Klang mit Messungen an künstlichen Signalen. Ein Hörtest mit echten Aufnahmen steht aus, die Vorgaben können sich danach noch ändern.
* Offen: Hall aus Raumaufnahmen, Zeiten im Takt. Die Anzeige der Absenkung kam mit ADR 0067, eigene Presets mit ADR 0068.

## Nachtrag: Ordner in der Auswahl

Mit 48 eingebauten Effekten und den Plugins des Systems war die Auswahl eine lange Liste ohne Ordnung.

* **Eine Quelle.** `song::effect_folders` rechnet ohne gpui aus Suchtext und offenem Ordner die sichtbaren Zeilen. Spurliste, Master, Mixer, Vollbild Mixer und Fenster der Spur zeichnen sie mit demselben `EffectMenu`, der Browser mit seinen eigenen, ziehbaren Zeilen.
* **Ordner.** Jeder Effekt in `EFFECTS` nennt seinen `Folder`, ohne ihn baut das Programm nicht. Leere Ordner fehlen, "Messen" wartet auf seinen ersten Effekt. Gefundene Plugins stehen in "Eigene Plugins", ab 13 Stück aus mindestens zwei Firmen nach Hersteller.
* **Reihenfolge.** Ordner und Inhalt nach dem gezeigten Kurznamen, ohne Groß und Klein, Umlaute wie ihr Grundbuchstabe. Index und Projektdatei bleiben, sortiert wird nur die Anzeige.
* **Bedienung.** Ein Klick klappt einen Ordner auf und den anderen zu. Tippen sucht sofort in Kurzname, Beschreibung, Hersteller und Ordner, Eingabe nimmt den ersten Treffer. Zuerst steht der genaue Name, dann Namen und Worte, die so anfangen, zuletzt, was nur über den Ordner passt. Pfeile gehen durch die Zeilen, Escape leert erst die Suche und schließt dann.
* **Fenster nach dem Einsetzen.** Wer einen Effekt wählt, zieht oder im Browser doppelklickt, sieht gleich sein Fenster in der zuletzt gewählten Ansicht. Ein Plugin öffnet sein eigenes Fenster, sobald es geladen ist, ohne eigenes das von Arpeo. Undo, Redo, Laden, Kopieren, Verschieben und Ketten öffnen nichts.
* **Doppelklick im Browser.** Er setzt den Effekt in den ersten freien Platz der gewählten Spur.
