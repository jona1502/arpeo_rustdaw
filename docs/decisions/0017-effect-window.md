# 0017 Effektfenster

Ein belegter Insert Platz ließ sich nur über ein Menü bedienen (Bypass, Verschieben, Entfernen), ein Fenster für den Effekt selbst gab es nicht. Beim Ausprobieren fiel das auf: Ein Klick auf den Effekt soll ein kleines, verschiebbares Fenster öffnen.

## Entscheidung

* **Ein Fenster im Hauptfenster, kein OS Fenster.** Wie das Send Fenster ist das Effektfenster ein schwebendes gpui Overlay (`popup::effect`). Es gibt keinen zweiten Fensterhandle und keinen eigenen Fokus des Betriebssystems.
* **Besitzer ist die Shell.** Anders als das Send Fenster hängt es nicht an der Song Seite, weil auch der Mixer es öffnet und der Mixer im unteren Dock auf beiden Seiten sichtbar ist. Die Shell hält eine `EffectLayer`, die Song Seite meldet `SongEvent::OpenEffect { track, slot }`, der Mixer `MixerEvent::OpenEffect { track, slot }`. Das Öffnen passiert beim nächsten Zeichnen, dort gibt es das gpui Fenster für den Fokus. `MixerEdit::from_event` liefert dafür keinen Edit.
* **Öffnen.** Linksklick auf einen belegten Insert Chip der Spurliste und auf einen belegten Platz im Mixer. Rechtsklick öffnet wie bisher das Menü (Spurliste: Bypass, nach links, nach rechts, Entfernen; Mixer: Entfernen). Freie Plätze behalten ihr Menü zur Effektwahl, im Mixer auch mit Rechtsklick. Das ändert die Nachträge zu ADR 0010 und 0014, in denen der Linksklick das Menü öffnete.
* **Inhalt.** Titelleiste "Bass · Insert C · EQ" (Spur, Platzbuchstabe, Effekt) mit Kreuz, im Rumpf Bypass und "Entfernen" und darunter Reglerattrappen je Effekttyp (EQ: Low, Mid, High) mit dem Hinweis "Regler folgen, sobald die Engine den Effekt liefert (Spur A)." Bypass und Entfernen sind dieselben `SetSlotEdit` wie in der Spurliste (`inserts::bypass_edit`, `inserts::remove_edit`), also ein Undo Schritt.
* **Mehrere Fenster.** Pro Spur und Platz höchstens eines, beliebig viele zugleich. Ein Klick in ein Fenster oder auf seine Titelleiste holt es nach vorn, Öffnen eines schon offenen Fensters ebenfalls. Escape schließt das Fenster mit Fokus, das Kreuz das jeweilige. Danach bekommt das oberste übrige Fenster den Fokus, sonst die Shell. Solange ein Effektfenster den Fokus hat, gelten die Kürzel der Shell (Leertaste, Undo) nicht, wie beim Send Fenster.
* **Verschieben.** Ziehen an der Titelleiste. Während des Ziehens liegt eine unsichtbare Fläche über dem Fenster, die Bewegung und Loslassen auffängt. Die Position wird so geklemmt, dass die ganze Titelleiste im Hauptfenster bleibt (der Rumpf darf unten herausragen), auch wenn das Hauptfenster später kleiner wird. Die Position wird je Platz für die Sitzung gemerkt, auch nach dem Schließen, aber nicht gespeichert. Neue Fenster erscheinen versetzt zueinander.
* **Schließen von außen.** Vor jedem Zeichnen schließt `EffectWindows::sync` jedes Fenster, dessen Platz leer ist oder dessen Spur fehlt: Entfernen, Undo des Einsetzens und Spur löschen. (Überholt, siehe Nachtrag Umsortieren.) Ein Fenster gehört zum Platz und nicht zum Effekt: Verschiebt die Spurliste den Effekt auf einen freien Platz, schließt das Fenster, tauscht sie zwei belegte Plätze, zeigt es den Effekt, der nun dort liegt. Bypass aus der Spurliste oder dem Undo aktualisiert den Schalter, weil die Ansicht den Zustand jedes Mal aus dem Projekt liest.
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

## Nachtrag Regler und Parametertabelle

* **Drehregler.** `widgets::knob` ist ein wiederverwendbarer Regler: senkrecht ziehen (nach oben größer, 160 px für den ganzen Bereich), Umschalt fein (ein Zehntel), Doppelklick auf den Standard, Mausrad in Stufen von 2 % des Bereichs (mit Umschalt fein), Wert mit Einheit darunter (Hz, kHz, dB, ms, s, %), Farben aus dem Theme. Kennlinie linear oder logarithmisch (Hz, ms; bei Minimum 0 wie beim Delay um 1 verschoben). Die Umrechnung (`KnobSpec`, `KnobState`) ist reine Logik mit Tests, `Knob` die gpui Ansicht.
* **Parametertabelle.** `fx_params` beschreibt EQ, Delay, Reverb und Limiter eins zu eins nach der Parametertabelle der Engine (`crates/engine/src/insert.rs`, Moduldoku): gleicher Index `param`, gleiche Reihenfolge, Bereiche, Standardwerte und Einheiten. **Sie muss mit `insert.rs` und `dsp` übereinstimmen**, bis das Protokoll die Werte trägt (ADR 0019); ändert Spur A die Tabelle, ändert sich `fx_params` mit. Die Oberfläche kennt `dsp` nicht, deshalb steht sie doppelt. Die Modellnamen "EQ", "Delay", "Reverb" und "Limiter" gehören zu den Arten, alle anderen Namen (Comp, Sat, DeEss, Gate) behalten das alte Fenster mit Attrappen. Die EQ Frequenz ist in der Oberfläche 20 bis 20000 Hz (die Engine klemmt ab 10 Hz).
* **Werte.** `Slot::Plugin` hat nur Name und Bypass, das Modell kennt keine Slot Parameter, und `model` bleibt unangetastet. Die Werte liegen deshalb als Zustand der Oberfläche je Spur und Platz (`fx_values`, in der `EffectLayer`): nur für die Sitzung, nicht im Projekt, nicht gespeichert, **nicht rückgängig zu machen** (anders als Bypass und Entfernen, die weiter `SetSlotEdit` sind). Ein Platz mit anderem Effekt oder ein leerer Platz verliert seine Werte, auch ein Undo des Einsetzens bringt sie nicht zurück.
* **Fenster.** Die Titelleiste trägt Bypass und "Zurücksetzen" (alle Regler auf Standard), der Rumpf die Regler, unten "Entfernen". Das Fenster ist 380 px breit und so hoch wie sein Inhalt. Der EQ zeigt fünf Spalten (Low Shelf, drei Peaks, High Shelf) mit Schalter, Freq, Q und Gain.
* **EQ Kurve.** `eq_curve` rechnet den Betrag der RBJ Biquads (wie `dsp::biquad`, gleiche Grenzen für Frequenz, Q und Gain) bei 48 kHz und addiert die Bänder in dB. Die Kurve zeigt 20 Hz bis 20 kHz logarithmisch und plus/minus 24 dB. Abgeschaltete Bänder fehlen in der Kurve.
* **Noch ohne Wirkung.** Die Regler ändern den Klang nicht. Sobald das Protokoll Insert Befehle trägt (ADR 0019), sendet `EffectLayer::set_param` Index und Wert, das ist die einzige Stelle.
* **Nicht von Hand geprüft.** Fenster, Regler und Mausrad Richtung sind gebaut und getestet (Logik), aber nicht per Screenshot oder Bedienung geprüft.

## Nachtrag Regler für sechs weitere Effekte

* **Neue Arten.** `fx_params` beschreibt jetzt auch Kompressor (12 Parameter), Gate (9), De Esser (9), Chorus (7), Flanger (6), Phaser (7), Sättigung (6) und Bitcrusher (3), eins zu eins nach der Moduldoku von `crates/engine/src/insert.rs` (Index, Reihenfolge, Bereich, Standard, Einheit). **Die Tabelle muss weiter mit der Engine übereinstimmen**, siehe ADR 0004 (Nachtrag Effekte 2). Die Tests in `fx_params` halten die Engine Werte fest, ändert Spur A eine Tabelle, schlägt dort ein Test fehl und `fx_params` zieht nach.
* **Namen.** Die Modellnamen "Comp", "Sat", "Chorus", "Flanger", "Phaser" und "Bitcrusher" gehören zu den Arten. Die Auswahl der Plätze (`EFFECTS`) bietet Chorus, Flanger, Phaser und Bitcrusher neu an (jetzt zwölf Einträge). "Gate" und "DeEss" gehören inzwischen auch zu Arten (je 9 Parameter, ADR 0004 Nachtrag Gate und De Esser), kein Name behält mehr das Attrappenfenster, `param_labels` bleibt nur für unbekannte Namen. Gate Hochpass und Tiefpass laufen von 0 (aus) bis 2000 bzw. 20000 Hz. Beim De Esser sind Detektorfilter (Band, Hoch) und Modus (Wide, Split) Segmentfelder, der Hörmodus ein Schalter.
* **Wahlen.** Neues Bedienelement `Control::Choice` für kleine Wahlen aus festen Werten, als Segmentfeld (`segmented_sized`): Detektor (Spitze 0, RMS 1), Kennlinie der Sättigung (Weich 0, Hart 1, Röhre 2, Faltung 3), Chorus Stimmen (2, 3) und Phaser Stufen (4, 6, 8, 12). Die Oberfläche sendet genau den Wert, den die Engine erwartet, ein anderer Wert rastet auf den nächsten ein.
* **Kompressor Hochpass.** Der Regler läuft von 0 bis 2000 Hz, 0 heißt aus. Die Engine klemmt Werte zwischen 0 und 20 Hz auf 20 Hz, die Oberfläche zeigt sie bis dahin als gewählt. Rückkopplung und Ratio laufen als Prozent mit Vorzeichen und als Zahl ohne Einheit. Hertz Werte unter 10 zeigen zwei Nachkommastellen (Rate 0,80 Hz).
* **Kennlinie des Kompressors.** `comp_curve` rechnet die statische Kennlinie der Engine (`static_gr_db`): Schwelle, Verhältnis (ab 100 unendlich) und Knie, ohne Ausgleich, Eingang und Ausgang von -60 bis 0 dB. Das Fenster zeichnet sie mit Diagonale und Schwelle. Daneben steht ein leerer Platzhalter für die Absenkung mit dem Text "GR folgt mit dem Protokoll": die Engine meldet noch keine Pegel an die Oberfläche (ADR 0019).
* **Kennlinie der Sättigung.** `sat_curve` rechnet die Kennlinie der gewählten Form (`dsp::saturation::shape`) für den Eingang -1 bis 1 mal Drive, vor Klangfilter und Ausgangspegel.
* **Nicht gezeigt.** Die Schlüsselquelle des Kompressors (`SetInsertSidechain`) hat noch keinen Regler, sie braucht das Protokoll und eine Spurwahl.
* **Weiterhin ohne Wirkung und nicht von Hand geprüft.** Die Werte sind Sitzungszustand und ändern den Klang nicht. Die neuen Fenster sind gebaut und die Rechnung ist getestet, Aussehen und Bedienung sind nicht per Screenshot geprüft.

## Nachtrag Umsortieren

Wer Effekte umsortierte, verlor ihre Reglerwerte, und zwei gleiche Effekte tauschten sie: Werte, Fenster und Automation hingen am Platz. Das ersetzt "Ein Fenster gehört zum Platz" oben und "auch ein Undo des Einsetzens bringt sie nicht zurück" aus dem Nachtrag Regler.

* **Alles zieht mit dem Effekt um.** Ein Edit, der Plätze umsortiert, nennt den Umzug mit `Edit::slot_order` (`SlotOrder`: je neuem Platz der alte). Im Projekt ordnet derselbe Umzug Plätze und Ziele der Automation um, die Shell zieht Reglerwerte, Fenster samt Fokus und die Liste "Presets" nach, auch bei Undo und Redo. `model` bleibt unverändert.
* **Undo bringt Werte zurück.** Verschwindet ein Effekt mit einem Schritt (entfernt, ersetzt, Spur gelöscht, Einsetzen zurückgenommen), merkt sich der Schritt die Werte und setzt sie beim Überqueren in der Gegenrichtung.
* **Kopieren und Verschieben auf eine andere Spur** nimmt die Werte und den Bypass mit.
* **Eine duplizierte Spur** beginnt mit den Reglerwerten des Originals.
* **Engine.** Die Werte gehen sofort für die neuen Plätze hinaus und noch einmal, wenn der Song angekommen ist. Die app verwirft Werte, deren Art nicht zum Platz passt, ein älterer Stand unterwegs könnte sie sonst löschen.
* **Verschieben auf eine andere Spur oder den Master** ist ein Schritt im Verlauf (`MoveEffectEdit`), vorher waren es zwei. Die Automation des Effekts zieht zum neuen Besitzer mit. Hat dort ein früherer Effekt eine Lane mit demselben Ziel hinterlassen, weicht sie, Undo bringt sie wieder. Eine Kopie lässt die Automation beim Original.
* **Master.** Ziehen mit Strg ordnet seine Effekte um wie die einer Spur, in Spurliste, Mixer und Vollbild Mixer, ein Undo Schritt samt Werten, Bypass, Fenster und Automation. Die Engine blendet den alten Effekt je Platz aus und den neuen ein, ein Test tauscht zwei Plätze mitten im Ton.
