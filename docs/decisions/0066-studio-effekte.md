# 0066 Studio Effekte mit gemeinsamer Reglertabelle

Status: angenommen. Berührt weder `model` noch `protocol`. Neue Bausteine in `dsp` (`rack`), eine neue Art in `engine` (`InsertKind::Rack`), Einträge in `ui` und `app`.

Zu den 13 eingebauten Effekten kommen 34 weitere, damit ein Song ohne gekaufte Plugins fertig wird: Vorverstärker, Kanalzug, Kompressoren alter Bauart, Bandmaschine, Tonhöhen Korrektur, Maximizer und mehr. Bisher hatte jede Art ihren eigenen Zweig an acht Stellen der Engine.

## Entscheidung

* **Vertrag.** Jeder Effekt ist eine Datei in `crates/dsp/src/rack` und erfüllt `RackEffect`: Reglertabelle, `set_param` nach Index, feste Latenz und die längste Pause vor einer Fahne. Die Engine kennt nur `InsertKind::Rack(RackKind)` und baut die Instanz als `Box<dyn RackEffect>` außerhalb des Audio Threads. Ein weiterer Effekt braucht seine Datei, eine Zeile in `kinds!` und die Einträge der Oberfläche.
* **Reglertabelle.** Sie steht in `dsp`. `app` leitet daraus die Automation ab. Die Oberfläche darf `dsp` nicht kennen (TECHSTACK) und hält eine Kopie in `rack_fx.rs`, ein Test in `app` vergleicht Name, Bereich, Vorgabe, Kennlinie und Einheit jedes Reglers.
* **Kurzname und Index.** Das Projekt speichert den Kurznamen und den Index des Reglers. Beide ändern sich nie, neue Regler kommen hinten an.
* **Namen und Klang.** Alles ist eine eigene Umsetzung aus allgemein bekannter Signalverarbeitung. Die Namen erinnern an eine Gattung von Geräten, Marken stehen weder im Programm noch im Code.
* **Prüfungen.** Jeder Effekt besteht `rack::checks`: Regler an allen Grenzen, wilde Eingaben, vier Abtastraten, Stille nach `reset`, jeder Regler mitten im Ton in beide Richtungen ohne Knacken und ohne Pegelspitze. Die Engine prüft alle Arten auf Allokation, Latenz und Bypass.

## Folgen

* Ein Projekt mit einem dieser Effekte zeigt in einem älteren Arpeo den Platz mit Namen, er klingt dort aber nicht.
* Die Latenz gleicht die Engine aus (ADR 0055). Tonhöhe und Formanten (`Pitch`) braucht 78 ms. Bei 192 kHz ist das mehr als `MAX_COMPENSATION_FRAMES`, die Spur liegt dort um den Rest zu spät.
* Zum Mitsingen über den Monitor taugen `Pitch` (78 ms) und `Tune` (20 ms) nicht oder nur bedingt.
* `Pitch` hält die Formanten nur bei einer erkannten Einzelstimme, alles andere wandert ohne diese Korrektur. Akkorde unterhalb von etwa H2 verlieren einzelne Töne, Anschläge werden weicher.
* `Tune` korrigiert nur eine einzelne Stimme und lässt Abweichungen bis 3 Cent stehen, damit `Mix` kein Kammfilter wird.
* `Amp` braucht rund 2,3 % eines Kerns je Instanz, die anderen höchstens etwa 2 %.
* `X Klick` rechnet eine Reparatur auf einmal. Bei 192 kHz braucht der teuerste Block von 64 Samples rund 215 von 333 µs, mehrere Instanzen können dort zu knapp werden. Bei 48 kHz sind es 81 von 1333 µs.
* `Maxi` hält jedes Sample unter der Obergrenze. Spitzen zwischen den Samples liegen bei weißem Rauschen bis 0,2 dB darüber.
* `Lin EQ` verzögert um 45 ms und klingt vor einem Anschlag leise an, das liegt am Verfahren. `Atem` braucht 150 ms Vorausschau. Beide taugen nicht zum Mithören bei der Aufnahme.
* `Atem` lässt Atem vor dem ersten Ton, Schnappen unter 160 ms und Atem ohne Lücke zum Vokal stehen, damit Laute wie „h“ und „ch“ heil bleiben.
* `Raum` rechnet seine Räume selbst, eigene Raumaufnahmen lassen sich nicht laden.
* Eine Hallminderung ist erprobt und verworfen: Fünf Verfahren blieben bei einer Stimme mit 0,8 s Hall unter 2 dB Gewinn, und einige schadeten trockenem Ausklingen.
* Geprüft ist der Klang mit Messungen an künstlichen Signalen. Ein Hörtest mit echten Aufnahmen steht aus, die Vorgaben können sich danach noch ändern.
* Offen: Hall aus Raumaufnahmen, Zeiten im Takt. Die Anzeige der Absenkung kam mit ADR 0067, eigene Presets mit ADR 0068.
