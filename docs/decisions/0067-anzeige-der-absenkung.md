# 0067 Anzeige der Absenkung je Insert Platz

Status: angenommen. Berührt weder `model` noch `protocol`. Neues Modul `engine::reduction`, Vorgabe `RackEffect::reduction_db` in `dsp`, Vorgabe `EngineLink::insert_reduction` und `popup::gr_meter` in `ui`.

Kompressor, Limiter, Gate und die Studio Effekte mit Dynamik (ADR 0066) zeigten nicht, wie viel sie wegnehmen. Das Fenster des Kompressors trug einen Platzhalter. Der Wert entsteht im Audio Thread und muss von dort ohne Allokation, Sperre oder Warten in die Oberfläche.

## Entscheidung

* **Wer meldet.** `InsertFx::reduction_db` liefert `Some(dB)` bei Kompressor, Limiter, Gate, DeEsser, Denoise und den Studio Effekten Kanal E, Dyn EQ, Vintage, V Comp, Rider, Multi 4, MV Lift, Maxi, Soft Clip und NS Eins. Alle anderen liefern `None` und haben keine Anzeige. Die Oberfläche führt mit `FxKind::reduction_range` dieselbe Liste samt vollem Ausschlag, ein Test in `app` vergleicht beide.
* **Bank aus Atomics.** `Engine::new` legt für alle Ketten (Test Pattern, Plan, Master) und Plätze je ein `AtomicU64` an. Oben steht die Nummer des Render Aufrufs, unten der Wert als `f32`. Beides steht in einem Wort, ein halber Stand ist unmöglich.
* **Schreiben.** Die Kette meldet nach jedem Teilblock die Absenkung ihrer aktiven Plätze, je Platz ein Laden und ein Speichern. Innerhalb eines Aufrufs bleibt der größte Wert. Am Ende von `render` zählt die Engine die Nummer weiter. Das kostet so wenig, dass es immer läuft, auch ohne offenes Fenster. Eine Anforderung wie beim Spektrum (ADR 0050) entfällt.
* **Null von selbst.** Der Leser nimmt einen Wert nur, wenn er aus einem der letzten Aufrufe stammt und die Wiedergabe läuft. Bypass, entfernter oder getauschter Effekt, schlafende Kette und Stopp melden nichts mehr und zeigen deshalb 0. Der Audio Thread räumt nichts auf.
* **Anzeige.** Die Shell liest im Takt der Oberfläche nur die Plätze offener Fenster. Der Balken springt sofort auf eine größere Absenkung und fällt mit 120 ms Zeitkonstante zurück. Steht er, zeichnet nichts neu.

## Folgen

* Bei gestoppter Wiedergabe steht die Anzeige auf 0, auch wenn das Monitoring live durch den Effekt läuft.
* Stirbt der Audio Stream während der Wiedergabe, bleibt der letzte Wert stehen, bis eine neue Engine übernimmt.
* Bei mehreren Bändern (Multi 4, Dyn EQ, NS Eins) zeigt sie das Band mit der größten Absenkung.
* Kanal E und V Comp zeigen nur ihren Kompressor. Ihr Gate stünde in jeder Pause auf vollem Ausschlag und verdeckte ihn.
* Soft Clip zeigt, was die Kennlinie der lautesten Stelle beider Kanäle wegnimmt.
* Rider und MV Lift zeigen nur, was sie leiser machen. Mix, Aufholverstärkung und Ausgang zählen nicht mit.
* `Trans` formt Anschläge in beide Richtungen und hat keine Anzeige.
