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
* **Fenster.** Es ist ein Effektfenster ([0070](0070-tune-fenster.md)) mit einem Platz hinter den zehn Inserts, mit Einfach und Erweitert, Werkspresets und eigenen Presets ([0068](0068-eigene-presets-der-effekte.md)). Bypass und Entfernen fehlen. Die einfache Ansicht darf dafür sechs Regler in zwei Zeilen zeigen. Es öffnet sich über die Taste im Spurkopf und über die Spur Einstellungen.
* **Plugins gehen vor.** Liegt ein Plugin Instrument auf der Spur, öffnet dieselbe Taste dessen Fenster. Der eingestellte Klang bleibt im Projekt und gilt wieder, wenn das Plugin weg ist.
* **Verlauf.** Eine Drehung ist ein Undo Schritt, ebenso Preset und Zurücksetzen.

## Folgen

* Eine eingefrorene Spur taut auf, sobald ihr Klang sich ändert. Spuren ohne eigenen Klang behalten ihren Hash.
* Die Regler sind noch nicht automatisierbar und nehmen keine MIDI Zuweisung an, beides braucht ein neues Ziel im Modell.
* Der LFO läuft frei in Hz, nicht im Takt.
* Die Werkspresets sind nach Messung und Erfahrung eingestellt, ein Hörtest steht aus.
