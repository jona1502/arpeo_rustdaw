# 0075 Tune folgt einer Melodie

Status: angenommen. Berührt weder `model` noch `protocol`. Erweitert den Vertrag der Studio Effekte ([0066](0066-studio-effekte.md)) in `dsp` und den Plan in `engine`.

`Tune` zieht jeden Ton auf die nächste erlaubte Note der Tonart. Wer zwei Halbtöne daneben singt, landet damit sauber auf der falschen Note. Für Leute, die nicht singen können, gibt deshalb eine MIDI Spur die Noten vor.

## Entscheidung

* **Nummern der Regler.** Projekte und Lanes speichern Nummern. Was Tune zuerst hatte, behält deshalb seine: 0 Grundton, 1 Tonleiter, 2 Tempo, 3 Natürlich, 4 Feinstimmung in Cent, 5 Stimmlage, 6 Mix. Neues kommt nur ans Ende, auch bei den Einträgen einer Wahl. Tief, Mittel und Hoch der Stimmlage heißen Bass, Auto und Sopran. Ein Test hält die Nummern fest.
* **Drei Regler am Ende der Tabelle.** "Ziel" (Tonart, Melodie), "Oktave" (Nächste, Genau) und "Quelle". "Quelle" ist die Kennung der Spur plus 1, 0 ist keine. Kennungen werden nie neu vergeben und sind als `f32` bis 2^24 genau. Speichern, Laden und Umsortieren gehen damit ohne neues Feld im Projekt. Die Quelle kommt weder auf eine Lane noch in ein Preset.
* **Noten im Plan.** Jede MIDI Spur liefert ihre Noten als `Guide`, auch stumm, ohne Instrument oder eingefroren. Gebunden gespielte Noten (Überlappung bis 100 ms) enden am Beginn der nächsten.
* **Zeit.** Die Engine merkt sich, welche Stelle des Songs in welchem Frame lief, und kennt den nächsten Rücksprung. Jeder Effekt bekommt die Noten um alles verschoben, was das Signal vor ihm verzögert hat. Schleife, Sprung, Tempo, Bus und Master sind auf das Sample geprüft.
* **Mithören.** Wer mitsingt, hört den Song um die Latenz des Ausgangs später. Um so viel später gelten die Noten auch, solange auf der Spur kein Clip klingt.
* **Welche Note.** Die laufende. Mehrere zugleich: die nächste zur Stimme. Ein Ton, der über seine Note hinaus klingt, bleibt auf ihr. Ein neuer Ton in einer Pause folgt der Tonart, ebenso alles bei fehlender oder leerer Quelle.
* **Zu früh und zu spät.** Beginnt ein Ton höchstens 150 ms vor der nächsten Note, gilt schon sie, aber höchstens für 35 % der laufenden Note. Beginnt er höchstens 150 ms nach dem Ende der letzten, gilt noch sie. Klingt ein Ton über eine Pause der Melodie ab 50 ms hinweg, bleibt er auch in der nächsten Note noch bis 150 ms auf seiner, höchstens für 35 % der neuen. Das gilt nur für die Note direkt vor der Pause: Ein durchgehaltener Ton macht auch kurze Noten mit Pausen alle mit.
* **Oktave.** Die nächste zur Stimme beim ersten Ton, danach bleibt sie, solange die Note höchstens 9 Halbtöne entfernt ist. Mit der immer nächsten Oktave kippte ein weiter Sprung nach oben für eintönige Stimmen nach unten. Mehr als 28 Halbtöne hebt Tune die Stimme nicht. Liegt die Note darüber, etwa bei "Genau" oder mit Transponieren, gilt sie eine Oktave tiefer.
* **Natürlich** gleitet auf einem Weg, der nur an der Melodie hängt. Der Ausgang darf 0,45 Halbtöne davon abweichen, zu Beginn einer Note 0,1. Enger wird es über 20 ms, sonst spränge die Korrektur bei Vibrato um bis zu 30 Cent. Vibrato bleibt, ein Sprung neben der Melodie nicht. "Flex" gilt hier nicht.
* **Fenster.** "Ziel" steht in beiden Ansichten unter der Hauptwahl, bei Melodie mit der Liste der MIDI Spuren und der Oktave. Die einfache Ansicht hat dadurch zwei Zeilen.

## Messung

Künstliche Stimmen, vier Lagen, je 14 Noten von 250 bis 700 ms. Verglichen mit der richtig eingestellten Tonart samt gemerktem Versatz der Stimme. Hier liegt sie abwechselnd darüber und darunter, der Versatz hilft also kaum. "Richtig" ist der Anteil der gesungenen Zeit auf der richtigen Note.

| Gesungen | Hart 20 ms | Hart Live | Natürlich 20 ms | Natürlich Live |
| --- | --- | --- | --- | --- |
| sauber | 97 statt 86 % | 95 statt 83 % | 96 statt 86 % | 94 statt 83 % |
| 80 Cent daneben | 97 statt 56 % | 95 statt 54 % | 96 statt 48 % | 94 statt 46 % |
| 150 Cent daneben | 97 statt 14 % | 94 statt 14 % | 96 statt 9 % | 94 statt 10 % |
| 300 Cent daneben | 97 statt 1 % | 93 statt 2 % | 96 statt 0 % | 93 statt 1 % |
| fast eintönig | 97 statt 20 % | 94 statt 20 % | 96 statt 19 % | 94 statt 19 % |
| 150 Cent, 100 ms zu früh | 97 statt 18 % | 95 statt 17 % | 95 statt 11 % | 94 statt 12 % |
| 150 Cent, 100 ms zu spät | 97 statt 18 % | 95 statt 18 % | 96 statt 13 % | 94 statt 14 % |

* Alle Tonschritte zwischen den Noten stimmen, kein Knackser. Gehaltene Töne liegen hart 1 Cent neben der Note, natürlich 2 bis 8.
* Zeit bis zur richtigen Note, Mitte und 90 %: hart 5 und 32 ms, Live 23 und 52 ms, natürlich 5 und 42 ms, Live 22 und 60 ms (jeweils der langsamste Fall ohne Versatz).
* Eine zweite Messung mit anderer Melodie, anderen Lagen und neun Arten von Stimmen, nach denen nichts eingestellt ist, ergibt für eine gewöhnliche Stimme: hart 97 bis 98 %, hart mit Live 95 bis 97 %, natürlich 95 bis 97 %, natürlich mit Live 93 bis 95 %. Knarren, Raum und Musik aus dem Kopfhörer kosten bis zu 6 Punkte mehr.
* Der Rest liegt an der Messung und am Einsatz: Live hört einen Ton erst, wenn er klingt, das kostet rund 2,6 %. Beim Wechsel erkennt auch der Prüfer kurz keine Tonhöhe, 1 bis 2 %. Eine Stimme, die von sich aus richtig singt, bekommt 91 %.
* "Natürlich" wechselt mit Melodie in der halben Zeit von "Übergang", und die Mitte des Wechsels liegt bis zu einem "Übergang" von 120 ms auf der Note. Länger beginnt er höchstens 30 ms vor ihr, die Mitte liegt dann dahinter. Vibrato bleibt gleich groß.
* Klang bei bis zu 9 Halbtönen Korrektur: Teiltöne im Mittel höchstens 2,6 dB neben einer Stimme, die gleich richtig sänge, einzelne bis 8,5 dB.
* Das Fenster: Bei 100 ms zu früh bleiben ohne Fenster 84 %, mit 80 ms 85 %, ab 120 ms 96 %. Erst 150 ms fangen auch 150 ms zu früh ab. Der Preis: Bei 150 ms zu spät stimmen auf Noten von 250 ms nicht mehr alle Tonschritte.

## Folgen

* Ein Projekt speichert die Regler eines Effekts nur, wenn einer verstellt ist. Ein nie verstelltes Tune aus einem alten Projekt bekommt die neuen Vorgaben: Tempo 25 statt 20 ms, Natürlich 30 statt 20 %.
* Eine Lane speichert einen Anteil von 0 bis 1. Bei Tonleiter und Stimmlage sind die Listen länger geworden, alte Lanes darauf treffen andere Einträge. Alle anderen der alten sieben Regler stimmen.
* Der Rhythmus bleibt, wie er gesungen wurde. Tune ändert nur die Tonhöhe.
* Ändern sich die Noten der Quelle, gilt eine eingefrorene Stimme nicht mehr und läuft wieder live. Andere MIDI Spuren zählen nicht. Geänderte Regler merkt sie wie bisher nicht, außer Ziel und Quelle.
* Mithören rechnet die Latenz der Engine ein, nicht die von Eingang und Ausgang der Soundkarte. Die Fenster fangen sie auf.
* Steht Tune auf einem Bus oder dem Master, gelten die Noten beim Mithören um die Latenz der Engine zu früh, mit einem Tune ohne Live also mindestens 20 ms. Wiedergabe und Export stimmen.
* Live gespielte Noten vom Keyboard zählen nicht.
* Gemessen sind künstliche Stimmen, keine echten Aufnahmen.
