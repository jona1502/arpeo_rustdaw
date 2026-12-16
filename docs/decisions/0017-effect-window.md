# 0017 Effektfenster

Ein belegter Insert Platz ließ sich nur über ein Menü bedienen (Bypass, Verschieben, Entfernen), ein Fenster für den Effekt selbst gab es nicht. Beim Ausprobieren fiel das auf: Ein Klick auf den Effekt soll ein kleines, verschiebbares Fenster öffnen.

## Entscheidung

* **Ein Fenster im Hauptfenster, kein OS Fenster.** Wie das Send Fenster ist das Effektfenster ein schwebendes gpui Overlay (`popup::effect`). Es gibt keinen zweiten Fensterhandle und keinen eigenen Fokus des Betriebssystems.
* **Besitzer ist die Shell.** Anders als das Send Fenster hängt es nicht an der Song Seite, weil auch der Mixer es öffnet und der Mixer im unteren Dock auf beiden Seiten sichtbar ist. Die Shell hält eine `EffectLayer`, die Song Seite meldet `SongEvent::OpenEffect { track, slot }`, der Mixer `MixerEvent::OpenEffect { track, slot }`. Das Öffnen passiert beim nächsten Zeichnen, dort gibt es das gpui Fenster für den Fokus. `MixerEdit::from_event` liefert dafür keinen Edit.
* **Öffnen.** Linksklick auf einen belegten Insert Chip der Spurliste und auf einen belegten Platz im Mixer. Rechtsklick öffnet wie bisher das Menü (Spurliste: Bypass, nach links, nach rechts, Entfernen; Mixer: Entfernen). Freie Plätze behalten ihr Menü zur Effektwahl, im Mixer auch mit Rechtsklick. Das ändert die Nachträge zu ADR 0010 und 0014, in denen der Linksklick das Menü öffnete.
* **Inhalt.** Titelleiste "Bass · Insert C · EQ" (Spur, Platzbuchstabe, Effekt) mit Kreuz, im Rumpf Bypass und "Entfernen" und darunter Reglerattrappen je Effekttyp (EQ: Low, Mid, High) mit dem Hinweis "Regler folgen, sobald die Engine den Effekt liefert (Spur A)." Bypass und Entfernen sind dieselben `SetSlotEdit` wie in der Spurliste (`inserts::bypass_edit`, `inserts::remove_edit`), also ein Undo Schritt.
* **Mehrere Fenster.** Pro Spur und Platz höchstens eines, beliebig viele zugleich. Ein Klick in ein Fenster oder auf seine Titelleiste holt es nach vorn, Öffnen eines schon offenen Fensters ebenfalls. Escape schließt das Fenster mit Fokus, das Kreuz das jeweilige. Danach bekommt das oberste übrige Fenster den Fokus, sonst die Shell. Solange ein Effektfenster den Fokus hat, gelten die Kürzel der Shell (Leertaste, Undo) nicht, wie beim Send Fenster.
* **Verschieben.** Ziehen an der Titelleiste. Während des Ziehens liegt eine unsichtbare Fläche über dem Fenster, die Bewegung und Loslassen auffängt. Die Position wird so geklemmt, dass die ganze Titelleiste im Hauptfenster bleibt (der Rumpf darf unten herausragen), auch wenn das Hauptfenster später kleiner wird. Die Position wird je Platz für die Sitzung gemerkt, auch nach dem Schließen, aber nicht gespeichert. Neue Fenster erscheinen versetzt zueinander.
* **Schließen von außen.** Vor jedem Zeichnen schließt `EffectWindows::sync` jedes Fenster, dessen Platz leer ist oder dessen Spur fehlt: Entfernen, Undo des Einsetzens und Spur löschen. Ein Fenster gehört zum Platz und nicht zum Effekt: Verschiebt die Spurliste den Effekt auf einen freien Platz, schließt das Fenster, tauscht sie zwei belegte Plätze, zeigt es den Effekt, der nun dort liegt. Bypass aus der Spurliste oder dem Undo aktualisiert den Schalter, weil die Ansicht den Zustand jedes Mal aus dem Projekt liest.
* **Logik ohne gpui.** Fensterliste, Reihenfolge, Klemmen, Titel, Reglernamen und das Schließen stehen in `popup::effect_logic` mit Tests.
* **Keine Änderung an `model` und `protocol`.** Reglerwerte werden nirgends gehalten.

## Abgrenzung zu Spur A

* Parameter und Klang gehören der Engine. `model` kennt nur `Slot::Plugin { name, bypass }`, und das bleibt so, bis beide Personen über Parameter im Modell und im Protokoll entschieden haben.
* Die Regler sind Attrappen ohne Zustand und ohne Wirkung. Sie zeigen nur, wie ein Effekt später aussehen könnte, und reagieren nicht auf die Maus.
* Der Bypass ändert nur den Projektzustand, verarbeitet wird noch nichts.

## Folgen

* Das Effektfenster ist nicht per Screenshot und nicht von Hand geprüft, nur gebaut und kurz gestartet.
* Der Chip Rechtsklick im Mixer und der Linksklick auf belegte Plätze verhalten sich anders als in den Nachträgen zu 0010 und 0014 beschrieben, diese bleiben als Verlauf stehen.
* Kommen echte Parameter, ersetzt der Rumpf die Attrappen. Titelleiste, Verschieben und Reihenfolge bleiben.
