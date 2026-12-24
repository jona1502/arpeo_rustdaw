# 0070 Tune Fenster und gemeinsames Schema der Effektfenster

Status: angenommen. Berührt weder `model` noch `protocol` noch die Projektdatei. Neu sind `tune`, `fx_look`, `popup::fx_layout` und `popup::tune_view` in `ui`, der Vertrag `RackEffect::pitch_reading` in `dsp` und ein Messwert je Insert Platz in `engine`.

Die Tonhöhen Korrektur lässt sich nach Zahlen kaum einstellen. Man muss sehen, was man singt, wohin gezogen wird und welche Tonart gilt. Zugleich sah jedes Effektfenster anders aus, weil nur die Reihenfolge der Reglertabelle den Aufbau bestimmte.

## Entscheidung

### Schema für alle Fenster

* **Aufbau.** Oben die Hauptwahl als große Umschalter und die Anzeige, darunter Karten mit den wichtigsten Reglern zuerst, "Ausgang" immer unten rechts. Alles liegt auf einem Raster aus gleich breiten Spalten, ein Fenster hat zwei, drei oder vier.
* **Beschreibung statt Code.** Ein `Look` in `fx_look` nennt je Effekt nur Namen: Hauptwahl, Anzeige, Hauptregler, Karten. `Plan` rechnet daraus ohne gpui Größe, Umbruch und Höhe, `fx_layout` zeichnet. Ohne Beschreibung gibt es eine Karte mit allen Reglern und eine mit dem Ausgang. Ein Regler, den die Beschreibung nicht nennt, steht unter "Weitere", ein Name ohne Regler fällt weg.
* **Lange Wahlen.** Passen die Einträge nicht nebeneinander in eine Spalte, ist die Wahl eine aufklappende Liste.
* **Einfach und Erweitert.** Ein `Look` kann eine einfache Ansicht nennen: Regler samt Beschriftung und die hörbaren Regler, die dort fehlen. Dann trägt die Titelleiste einen Umschalter. Vorgabe ist Einfach, die Wahl gilt für alle Effektfenster und steht in `ui.conf` (`advanced_effects`). Sie ändert keinen Wert. Steht ein fehlender hörbarer Regler nicht auf seiner Vorgabe, trägt der Umschalter eine Marke, ihr Hinweis nennt ihn. Bisher nutzt das nur Tune.
* **Wer eine einfache Ansicht hat.** Alle Effekte mit mehr als sechs Reglern außer dem EQ, mit höchstens vier Reglern. Ein Test prüft beides. Ohne eigene Liste zählt die Marke am Umschalter jeden Regler, der dort fehlt.
* **Bänder.** Große Effekte haben eine Karte je Band. Dort heißen die Regler kurz, in "Band 3" also "Freq" statt "3 Freq". Der Name aus der Tabelle bleibt, er steht in den Presets.
* **Kennlinien.** Kompressor, Sättigung und Soft Clip zeigen oben ihre Kennlinie, Kompressor und Soft Clip daneben die Absenkung.
* **Titel.** Der Effektname steht zuerst und fett. Gekürzt werden nur Spur und Platz dahinter.
* **Beträge.** Regler in dB, deren Bereich bei 0 beginnt, zeigen kein Plus.
* **Ausnahme EQ.** Er behält Kurve und Bedienung (ADR 0050), seine Bänder stehen auf Karten im selben Raster.

### Tune

* **Einfache Ansicht.** Eine Zeile mit Natürlich oder Hart, Grundton und Tonleiter, darunter Tempo, Flex, Humanize (Regler "Natürlich") und Vibrato gleich groß, am Rand klein gesungene Note und Zielnote. Die Tonart stellt man hier selbst ein. Steht sie auf Auto, zeigt die Liste "Auto (Erweitert)", jede Wahl in einer der Listen stellt sie fest ein. Erkannte Tonart, Klaviatur und Verlauf gibt es nur in Erweitert.
* **Weg der Messwerte.** `RackEffect::pitch_reading` liefert Tonhöhe, Ziel, Korrektur, Tonart, Sicherheit und erlaubte Noten, die Vorgabe ist `None`. `None` heißt, dass der Effekt keine Tonhöhe misst. In einer Gesangspause fehlt nur der Ton, die erkannte Tonart bleibt stehen, bis der Effekt eine andere oder keine mehr meldet. Die Engine legt beides je Platz gepackt in zwei Atomics ab, neben der Absenkung (ADR 0067), ohne Sperre und ohne Allokation. Beide tragen eine Nummer je Meldung, der Leser nimmt sie nur zusammen. So stammen Ton und Tonart immer aus demselben Stand. `EngineLink::insert_pitch` reicht sie an die Oberfläche. Anders als die Absenkung gelten sie auch ohne Wiedergabe, damit man beim Mithören stimmen kann.
* **Zeichnen.** Gelesen wird nur für offene Fenster. Ohne neue Werte zeichnet nichts neu, vier Sekunden nach dem letzten Ton ist der Verlauf leer.
* **Regler nach Namen.** Die Ansicht sucht Tonart, Grundton, Tonleiter und die zwölf Noten in der Tabelle. Was fehlt, bleibt weg. Damit hängt `ui` weiter nicht von `dsp` ab.
* **Tonart.** "Übernehmen" stellt die erkannte Tonart fest ein, "Aus Projekt" die des Projekts an der Abspielstelle. Beides ist ein Undo Schritt, der nur die geänderten Regler zurücknimmt. Eine Wahl in Grundton oder Tonleiter schaltet die Automatik ab.
* **Klaviatur.** Sie zeigt die erlaubten Noten. Ein Klick macht aus einer Tonleiter oder der Automatik die Tonleiter "Eigene" mit denselben Noten bis auf die geklickte, auch das ist ein Undo Schritt. Danach schaltet jeder Klick nur noch seine Note.
* **Wirkungslose Regler.** Im Modus "Hart" sind Tempo, Flex, Übergang, Toleranz, Natürlich und Vibrato blass, aber bedienbar.
* **Live.** Der Schalter neben der Hauptwahl stellt den Regler "Live" (Aus, An). Er steht in beiden Ansichten und fehlt, solange die Tabelle den Regler nicht kennt. Die Zahl daneben ist die Verzögerung, die der Effekt nach jedem Stück über die Bank aus ADR 0067 meldet. Nach dem Umschalten bleibt sie leer, bis der Effekt wieder rechnet. Werkspresets lassen Live stehen.
* **MIDI.** Der Rechtsklick auf jeden Regler, Schalter und jede Wahl öffnet "MIDI zuweisen" (ADR 0071), auch in der Ansicht von Tune, bei den Bändern des EQ und bei Live.
* **Regler um die Mitte.** Vibrato, Formant und Transponieren zeichnen ihren Bogen von der Null aus und zeigen ein Vorzeichen.

* **Werkspresets.** Sie lassen Tonart, Grundton, Tonleiter, Stimmung und Stimmlage stehen.

## Folgen

* Ein neuer Effekt braucht für sein Fenster höchstens eine Beschreibung. Ein umbenannter Regler verliert seinen Platz und landet unter "Weitere", Tests prüfen die Namen.
* Einheiten, die die Tabelle der Engine nicht kennt (Cent, Halbtöne), ergänzt `fx_look` nach dem Reglernamen.
* Bis ein Effekt `pitch_reading` überschreibt, bleibt die Anzeige von Tune leer.
* Bricht der Audio Stream ab, bleibt der letzte Messwert stehen, bis die Engine wieder läuft.
* Das Tune Fenster braucht fast die ganze Höhe von 800 Pixeln.
