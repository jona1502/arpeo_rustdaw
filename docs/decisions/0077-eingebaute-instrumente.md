# 0077 Eingebaute Instrumente einstellen

Status: angenommen. Ändert `model` um ein Feld, `protocol` bleibt unberührt. Der Nutzer hat die Änderung am Modell am 24.12.2026 für genau diesen Zweck freigegeben.

Eine MIDI Spur ohne Plugin spielte immer denselben Synth mit festem Klang. Wer Bass, Pad und Lead bauen wollte, brauchte dafür Plugins.

## Entscheidung

* **Feld im Modell.** `Track::instrument` ist `None` oder nennt Art und Reglerwerte. Es liegt an der Spur und nicht neben dem Projekt wie die Werte der Inserts (ADR 0017), weil Undo, Kopieren, Löschen, Einfrieren und Speichern der Spur es damit ohne eigenen Weg mitnehmen. `None` heißt Vorgabe, dann fehlt das Feld in der Datei. Die Version der Projektdatei bleibt.
* **Werte nach Index.** Sie stehen in der Reihenfolge der Reglertabelle `dsp::synth_table`. Fehlt hinten etwas, gilt die Vorgabe. Reihenfolge, Namen und Bereiche ändern sich nie, neue Regler kommen hinten an, ein Test schreibt das fest. Lauter Vorgaben klingen bitgleich wie der Synth zuvor.
* **Neuere Fassungen.** Eine unbekannte Art macht das Projekt nicht unlesbar. Die Spur spielt die Vorgabe, das Öffnen meldet es wie jede andere Reparatur. Wer dann speichert, verliert den unbekannten Klang.
* **Weg zur Engine.** Der Plan trägt den fertigen Klang je Spur, eine Änderung geht wie Lautstärke und Pan als Live Wert. Es entsteht kein neuer Plan, gehaltene Noten klingen weiter. Export und Einfrieren bauen denselben Plan.
* **Kein Knacksen.** Stetige Werte laufen in 20 ms zum Ziel. Wellenform, Filtertyp, Form des LFO und Stimmen Modus blenden den Synth 4 ms aus und wieder ein, ein neuer Stimmen Modus beendet die Noten. Zeiten der Hüllkurven gelten ab ihrem nächsten Abschnitt.
* **Neu im Synth.** Breite (ein verstimmter dritter Oszillator, der sich in Mono aufhebt), Gleiten zwischen überlappenden Noten, Punch (Fall der Tonhöhe am Anfang) und Drive je Stimme.
* **Sampler.** Er ist die zweite Art und nennt seine Datei in `Instrument::sample` über die Datei Tabelle des Projekts. Damit gelten Verschieben, Einsammeln, Aufräumen und die Meldung fehlender Dateien ohne eigenen Weg. Alle Stellen, die Dateien zählen, fragen jetzt `Track::assets`. Ohne Datei schweigt die Spur, der Synth springt nicht ein.
* **Tonhöhe.** Die Stimme liest mit einem gefensterten Sinc aus 32 Werten. Beim Hochspielen wird sein Durchlass enger, ab dem doppelten Tempo liest sie aus einer vorgerechneten Fassung mit halber Rate. Spiegelungen liegen in den Tests unter -60 dB. Eine Stimme kostet rund 0,5 % eines Kerns.
* **Stellen in der Datei** (Anfang, Ende, Schleife) sind Anteile ihrer Länge. Die Schleife reicht bis zum Ende und blendet in Material vor ihrem Anfang über.
* **Samples in der Engine.** Der Plan bringt sie mit. Beim Tausch nimmt die Engine sie heraus und legt die abgelösten hinein, das alte bleibt, bis seine Stimmen in 4 ms ausgeblendet sind. Freigegeben wird mit dem Plan, nie im Audio Thread. Eine andere Datei braucht einen neuen Plan, ein gedrehter Regler nicht.
* **Grundton.** Beim Laden stellt ihn die Tonhöhen Erkennung aus `Tune` ein, der Rest geht in die Feinstimmung. Für 808 unter 62 Hz liest sie die Datei ein zweites Mal doppelt so schnell. Ohne klaren Ton bleibt er auf C4.
* **Ablegen.** Eine Audio Datei auf dem Kopf einer MIDI Spur oder im Fenster wird zum Sampler. Auf der Zeitleiste bleibt alles wie bisher, dort entsteht eine Audio Spur.
* **Presets des Samplers** lassen Grundton, Feinstimmung und die Stellen in der Datei stehen und nennen keine Datei.
* **Fenster.** Es ist ein Effektfenster ([0070](0070-tune-fenster.md)) mit einem Platz hinter den zehn Inserts, mit Einfach und Erweitert, Werkspresets und eigenen Presets ([0068](0068-eigene-presets-der-effekte.md)). Bypass und Entfernen fehlen. Die einfache Ansicht darf dafür sechs Regler in zwei Zeilen zeigen. Es öffnet sich über die Taste im Spurkopf und über die Spur Einstellungen.
* **Plugins gehen vor.** Liegt ein Plugin Instrument auf der Spur, öffnet dieselbe Taste dessen Fenster. Der eingestellte Klang bleibt im Projekt und gilt wieder, wenn das Plugin weg ist.
* **Verlauf.** Eine Drehung ist ein Undo Schritt, ebenso Preset und Zurücksetzen.

## Folgen

* Eine eingefrorene Spur taut auf, sobald ihr Klang sich ändert. Spuren ohne eigenen Klang behalten ihren Hash.
* Die Regler sind noch nicht automatisierbar und nehmen keine MIDI Zuweisung an, beides braucht ein neues Ziel im Modell.
* Der Sampler hält die erste Minute einer Datei im Speicher, neben dem Puffer für Clips. Von längeren spielt er nur den Anfang.
* Beginnt die Schleife am Anfang der Datei, fehlt Material zum Überblenden. Statt zu knacken, wird es um die Naht 2 ms leise.
* Wer zwischen Synth und Sampler wechselt, beginnt mit der Vorgabe. Den alten Klang bringt nur Undo zurück.
* Eine Datei je Spur, keine Zonen und keine Scheiben auf Tasten.
* Der LFO läuft frei in Hz, nicht im Takt.
* Die Werkspresets sind nach Messung und Erfahrung eingestellt, ein Hörtest steht aus.
