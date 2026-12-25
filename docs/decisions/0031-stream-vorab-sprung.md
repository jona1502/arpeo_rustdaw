# 0031 Vorab Sprung und Schleifen Kopf für Ströme

Status: umgesetzt. Betrifft nur Spur A (`engine`, `io`, `app`), `model` und `protocol` bleiben unberührt, es gibt keine neuen Abhängigkeiten. Schließt die Lücke aus dem Abschnitt "Folgen, bewusst offen" im Nachtrag zu [0026-disk-streaming.md](0026-disk-streaming.md).

## Kontext

Ein gestreamter Bereich (0026) liest nur vorwärts. Nach jedem Seek, jedem Schleifendurchlauf und jedem Songende stand der Strom an der falschen Stelle, die Engine forderte die Suche erst an, wenn der Block sie brauchte, und zielte mit 4 800 Frames (rund 100 ms) Vorsprung. Folge: rund 100 ms Stille am Anfang des Bereichs nach jedem Sprung.

## Entscheidung

**1 Vorab Sprung.** `Seek`, `SetLoop` (eingeschaltet) und jeder Sprung der Wiedergabe selbst (Schleifenende, Songende) setzen in `Playback` ein Merkzeichen `preseek_due`. Sobald keine Überblendung mehr läuft, stellt die Engine die Ströme aller gestreamten Bereiche vorab auf die dann gültige Position (`StreamCell::preseek`, ohne Vorsprung):

* Bereich unter der Position: auf den Frame der Quelle dort (Offset plus Abstand zum Beginn);
* Bereich, der erst später beginnt: auf seinen Offset;
* Bereich hinter der Position: unberührt.

Warum erst nach der Überblendung: der Schweif (64 Frames) liest noch vom alten Platz, eine frühere Suche ließe ihn verstummen und klickte. Ein Strom, der schon dort steht oder dessen Suche dorthin aussteht (`pending`), wird nicht noch einmal gesucht. Die Suche ist `StreamReader::seek`, also nur Atomics ohne Wecken (der Lese Thread schaut spätestens nach 5 ms nach, seit dem Pool nach höchstens 20 ms, siehe ADR 0026 Nachtrag "Pool der Lese Threads"). Da der Strom auf die Position selbst zielt und nicht 100 ms voraus, holt `fetch` die kleine Lücke bis zur Quittung durch Lesen und Verwerfen auf (bis 9 600 Frames, 1 024 je Block). Auch im Stillstand wird vorab gesucht: Seek, dann Play, spielt ohne Warten.

**2 Schleifen Kopf.** Für jeden gestreamten Bereich, der die Schleife trifft, legt `build_plan` (Steuerseite, nicht der Audio Thread) die ersten 250 ms ab dem Punkt, an dem der Bereich nach dem Wechsel zuerst klingt, als Puffer in dessen `StreamCell` (`set_head`, getrennte Kanäle, bitgleich zum Strom, gelesen mit `rustdaw_io::read_span`, derselben Umrechnung wie der Strom). Der Kopf beginnt am Schleifenanfang oder am Beginn eines Bereichs dahinter, und endet spätestens am Ende des Bereichs oder der Schleife. Die Puffer reisen mit dem Plan über den vorhandenen lock freien Ring in den Audio Thread, dort wird nichts angelegt. Der Kopf gehört zur Zelle und wandert beim Plan Tausch nicht mit dem Strom, denn er hängt an der Schleife des jeweiligen Plans (der Strom wird weiter übergeben).

`StreamCell::fetch` nimmt den Kopf, wenn er die verlangte Position abdeckt und der Strom nicht bereit genau dort steht. Dann sucht der Strom hinter den Kopf (Ende des Kopfes), und am Ende des Kopfes geht der Rest desselben Blocks nahtlos an den Strom, der bei der Ankunft dort steht. Steht der Strom bereit auf der Position (normales Durchspielen), bleibt der Kopf ungenutzt, so bleibt der Strom synchron. Ein Schweif, der im Kopf liest, bekommt die richtigen Daten, sucht aber nie (`may_seek` aus).

## Folgen

* Schleifenwechsel in gestreamten Bereichen klingen sofort, bis zum Ende des Kopfes unabhängig vom Lese Thread (auch bei Unterlauf). Der Strom hat 250 ms Zeit zum Suchen und Füllen.
* Seek in einen gestreamten Bereich: Stille nur noch bis zur Quittung des Lese Threads (wenige ms) statt rund 100 ms. Ohne Schleife gibt es keinen Kopf, der Seek ist nicht ganz verlustfrei, aber die Lücke hängt nur noch an Quittung und erstem Block. Ein Kopf für beliebige Seek Ziele wäre ein Cache über die Datei und bleibt offen.
* Speicher: höchstens 250 ms stereo `f32` je Bereich in der Schleife (48 kHz: rund 96 KB). Jeder Planbau liest sie neu von der Platte (Steuerseite, Seitencache des Systems), nur für gestreamte Bereiche mit `loop_range`.
* Ändern sich Schleife oder Clips, entsteht mit dem nächsten Plan ein neuer Kopf, solange läuft der alte Plan mit seinem.
* Tests: Offline Renderings von Speicher und Strom sind nach der Überblendung bitgleich (`stream_playback`, `stream_source`), die Audio Thread Pfade (Vorab Sprung, Kopf, Wechsel, Plan Tausch) belegt `no_alloc` ohne Allokation und Freigabe.

## Nachtrag: Clips verschieben während der Wiedergabe

Wer einen langen (gestreamten) Clip während der Wiedergabe verschob, hörte nach dem Tausch rund 100 ms Stille, bis der Strom an der neuen Stelle war. Dazu brach der ausklingende alte Plan hart ab, weil sein Strom schon dem neuen gehörte.

* **Köpfe an der Spielposition.** Der Song Stand nennt die ungefähre Spielposition (`SongSnapshot::playing`). Der Thread des Songs liest für jeden Strom, der neu oder verschoben ist und gleich klingt, bis zu 530 ms der Datei ab dort und legt sie als zweiten Kopf in die Zelle (`rustdaw_app::play_heads`). Der Audio Thread liest nichts Neues, der Übergang zum Strom ist derselbe wie beim Schleifen Kopf und Sample für Sample gleich.
* **Grenzen.** Höchstens 16 Köpfe je Plan (rund 3 MB bei 48 kHz) und rund 40 ms Lesezeit (ein angefangener Kopf wird fertig gelesen), danach geht der Plan ohne weitere hinaus. Bis 700 ms nach seinem letzten Kopf bekommt ein Bereich in jedem neuen Plan wieder einen: sein Strom wartet noch am Ende des alten, und Köpfe wandern nicht mit.
* **Alle Ströme an ihren Platz.** Jeder Tausch löst den Vorab Sprung aus. Ein Clip, der vor den Abspielkopf geschoben wird, beginnt damit pünktlich.
* **Überblendung.** Beim Tausch liest der Strom die 64 Frames der Überblendung in feste Puffer, der alte und der neue Plan spielen sie beide. Speicher und Strom klingen damit auch während der Überblendung gleich.
* **Loslassen.** Die Oberfläche meldet den neuen Stand sofort nach dem Edit, nicht erst im nächsten Takt.
