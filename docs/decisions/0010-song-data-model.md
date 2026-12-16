# 0010 Datenmodell der Song Seite

## Kontext

Die Song Seite zeigt Spuren mit Clips, ein Lineal in Takten, Abschnitte (Strophe, Refrain, Bridge), eine Akkordleiste, Mute, Solo und Aufnahme Knopf, Inserts und Sends A bis J, Tempo und Taktart. Dafür fehlten in `model` alle Typen. Die Beat Seite bleibt das heutige Step Grid und nutzt das Projekt vorerst nicht.

Der Nutzer hat die Änderung an `model` ausdrücklich freigegeben, die Entscheidungen unten sind mit ihm abgestimmt: Zeitbasis in Ticks, Besitz des Projekts in Oberfläche und app, Umfang v1.

## Entscheidung

### Zeit

* **Ticks mit 960 pro Viertelnote.** `Tick(u64)` und `PPQ = 960`. Ganzzahlen vermeiden Rundungsfehler beim Schneiden und Quantisieren. 960 teilt sich durch 2, 3, 4, 5, 6, 8, 12, 16, 32 und 64, also gehen Triolen, Quintolen und Zweiunddreißigstel ohne Rest auf. Eine 128tel Note hat noch 30 Ticks.
* **Taktart mit Prüfung.** `TimeSig::new(num, den)` lehnt Zähler 0 und Nenner ab, die keine Zweierpotenz von 1 bis 128 sind. Die Felder sind privat, jede `TimeSig` ist gültig. Die Zählzeit ist die Note des Nenners, in 7/8 also ein Achtel mit 480 Ticks.
* **Tempo Karte.** `TempoMap` hält sortierte Tempo Punkte (Tick, bpm) und sortierte Taktart Wechsel (Takt ab 1, `TimeSig`). Bei Tick 0 liegt immer ein Tempo, ab Takt 1 immer eine Taktart. Das Tempo ist zwischen zwei Punkten konstant, Rampen gibt es in v1 nicht. Tempo wird auf 20 bis 400 bpm geklemmt (wie `SetTempo` in der Engine), nicht endliche Werte werden 120.
* **Umrechnung.** `tick_to_seconds`, `seconds_to_tick`, `tick_to_barbeat`, `barbeat_to_tick` und `bar_start_tick`. Die Position in Takt und Zählzeit ist `BarBeat { bar, beat, tick }`, Takt und Zählzeit ab 1, Tick ab 0. Alle Funktionen sind panikfrei: Eingaben werden geklemmt (Takt 0 zählt als 1, eine Zählzeit hinter dem Taktende wird die letzte), Rechnungen sättigen statt zu überlaufen, Divisionen sind geprüft. Sekunden sind `f64`, `seconds_to_tick` rundet auf den nächsten Tick und ist die Umkehrung von `tick_to_seconds` bis auf 1 Tick.
* Die Abfragen laufen linear über die Punkte. Für Songs mit wenigen Tempo und Taktart Wechseln reicht das. Ein Cache kommt erst, wenn die Engine die Karte im Audio Thread braucht (siehe unten).

### Daten

* `Project` hat Name, `TempoMap`, `tracks`, `sections`, `chords`, `loop_range` und Zähler für neue Kennungen. Die Listen sind öffentlich, damit Edit Befehle sie direkt ändern. Die Zähler sind privat, `next_track_id`, `next_clip_id` und `next_section_id` vergeben ab 0 und sättigen bei `u32::MAX`. Das Projekt prüft nicht, ob Listen sortiert sind oder sich Clips überlappen.
* `Track` hat Kennung, Name, Farbe (`Rgb`), Art (`Audio`, `Midi`, `Bus`), Mute, Solo, Aufnahme, Pegel in dB, Pan, zehn Inserts, zehn Sends und die Clips. Pegel und Pan werden im Modell nicht geklemmt, die Bereiche gehören zu den Reglern.
* `Slot` ist ein Platzhalter (`Empty` oder `Plugin { name, bypass }`), ohne Plugin Logik. `Send` hat Ziel (`Option<TrackId>`, `None` ist ein freier Platz), Pegel, Pre/Post, und zusätzlich zum Briefing Pan und Mute, weil das Send Fenster im Entwurf beides zeigt.
* `Clip` hat Beginn, Länge, Offset ins Material, Name, optionale Farbe und Inhalt: Audio (`AssetId`, Verstärkung) oder MIDI (`Vec<Note>`). Die Noten sind nur zur Anzeige.
* `Section` und `ChordMark` bilden Abschnittsleiste und Akkordleiste. Ein Akkord gilt bis zum nächsten.
* `ClipId`, `AssetId` und `SectionId` sind wie `TrackId` kopierbare `u32` Newtypes. `ClipId` ist im ganzen Projekt eindeutig, nicht nur pro Spur.
* Abfragen: `Clip::end`, `Section::end`, `Track::clips_in_range` (halboffener Bereich, Clips ohne Länge und leere Bereiche liefern nichts), `Project::track` und `track_mut`.
* Das Modell hängt nur von `std` ab. Kein `serde` in diesem Schritt, die Speicherung des Projekts ist nicht Teil des Umfangs.

### Besitz und Schnappschüsse

* **Oberfläche und app besitzen das Projekt.** Die Oberfläche liest und ändert es im UI Thread. Die Engine hält keine Kopie, die sie selbst ändert.
* **Die Engine bekommt später Schnappschüsse.** Wie in [TECHSTACK.md](../project/TECHSTACK.md) beschrieben baut die app aus dem Projekt außerhalb des Audio Threads einen fertigen, unveränderlichen Schnappschuss (Tempo Karte, Spuren, Clips), den die Engine per `arc_swap` gegen den alten tauscht. Alter Speicher wird nicht im Audio Thread freigegeben. Das ist Aufgabe von Spur A und nicht Teil dieses Schritts, `model` bekommt dafür keine neue Abhängigkeit.
* `Project` ist `Clone`, damit ein Schnappschuss eine Kopie sein kann. Welche Teile die Engine wirklich braucht, entscheidet Spur A.

### Änderungen und Undo

* **Edit Befehle auf `Project`.** Jede Änderung (Clip verschieben, Spur stumm schalten, Abschnitt umbenennen) wird ein Edit, der das Projekt ändert und sich mit den Daten zum Zurücknehmen merkt. Er beschreibt die Absicht des Nutzers, nicht den ganzen Zustand, wie in 0005.
* **Die vorhandene Historie bleibt.** `ui::history` (0005) hält zwei Stapel, fasst gleichartige Edits zusammen und kennt Labels. Heute liefern `Edit::apply` und `revert` aber `protocol::Command`s für die Engine. Für Projekt Edits muss der Trait erweitert oder um einen zweiten ergänzt werden, damit ein Edit das `Project` ändern und zusätzlich Befehle für die Engine erzeugen kann, solange diese noch keinen Schnappschuss nutzt. Die genaue Form wird mit dem ersten Projekt Edit entschieden, nicht hier.
* Die Historie liegt weiter in der Shell, nicht im Projekt, und wird nicht gespeichert.

### Abgrenzung v1

Nicht Teil dieses Modells: Scratch Pad, Automation, Comping und Takes, Piano Roll (MIDI Clips nur zur Anzeige), Tempo Rampen, Speichern und Laden, Datei Pool und Wellenform Daten, Gruppen und VCA, Plugin Parameter und Zustand.

## Folgen

* Das Modell ist neu und hat keine Aufrufer. Bestehende Typen (`TrackId`, `ParamId`, `ParamDescriptor`) sind unverändert, `TrackId` hat nur einen angepassten Doc Kommentar.
* `TrackId` des Projekts und `TrackId` der Beat Seite (Step Grid, Engine) sind vorerst zwei getrennte Zählungen. Wer beide verbindet, muss Kennungen abgleichen.
* Offen: Bedeutung der Kennung nach dem Löschen (Wiederverwendung), Validierung eines Projekts (Send Ziel muss existieren, kein Send auf sich selbst, Clips nur zur Art der Spur passend), Form der Projekt Edits in `ui::history`, Wellenform Daten der Audio Clips, Serialisierung.
* Wer `TempoMap` im Audio Thread braucht, muss sie vorher in eine Form ohne Allokation und mit schnellem Zugriff bringen, die lineare Suche und die `Vec`s sind für den UI Thread gedacht.

## Nachtrag Projekt Edits

Mit dem ersten Projekt Edit (Mute, Solo und Aufnahme einer Spur, ausgelöst in der Spurliste der Song Seite) ist die offene Form aus dem Abschnitt "Änderungen und Undo" entschieden.

### Entscheidung

* **Ein Trait, eine Historie.** `Edit` in `ui::history` bekommt zwei Methoden mit leerem Standard: `apply_project(&self, &mut Project)` und `revert_project(&self, &mut Project)`. Ein Edit kann damit Befehle für die Engine erzeugen (`apply`, `revert`), das Projekt ändern (`apply_project`, `revert_project`) oder beides. Die vorhandenen Edits (`ToggleStepEdit`, `SetTempoEdit`) sind unverändert, ihre Projekt Methoden tun nichts. Ein zweiter Trait mit eigenem Stapel wurde verworfen: Strg+Z müsste die Reihenfolge über zwei Stapel hinweg erraten.
* **`History::undo_in` und `redo_in` nehmen das Projekt.** Sie sind `undo` und `redo` plus Aufruf von `revert_project` bzw. `apply_project` und liefern weiter die Befehle für die Engine. `undo` und `redo` bleiben als Kurzform ohne Projekt (sie rufen `undo_in` mit einem leeren Wegwerf Projekt auf). Wer Projekt Edits aufzeichnet, nimmt `undo_in`, `ShellState::undo_in` und `redo_in` reichen das durch.
* **Edits sind weiter die Absicht des Nutzers.** `TrackFlagEdit { track, name, flag, value }` setzt Mute, Solo oder Aufnahme einer Spur auf `value`, Zurücknehmen setzt das Gegenteil. Fehlt die Spur (inzwischen gelöscht), tut der Edit nichts. `name` dient nur dem Label ("Drums stummschalten").
* **Wer ändert, zeichnet auf.** Die Ansicht (`SongPage`) wendet den Edit sofort mit `apply_project` auf ihr Projekt an und meldet ihn als Ereignis (`SongEvent::Edit`). Die Shell legt ihn in ihre Historie. Die Historie bleibt in `ShellState`, das Projekt in der `SongPage`, und Undo läuft über `Shell::undo`, die das Projekt der Seite an `undo_in` gibt.
* **Zusammenfassen:** Schalter Edits fassen nie zusammen, zwei Klicks sind zwei Schritte.
* **Send Spuren.** `AddTrackEdit { track }` hängt eine fertige Spur (mit Kennung, Name, Farbe) ans Ende der Spurliste, Zurücknehmen entfernt genau diese Kennung. Der Aufrufer vergibt die Kennung vor dem Aufzeichnen, sie wird nach einem Undo nicht wiederverwendet. Der Name ("Send A", "Send B", ...) ist der erste, den keine Spur trägt, nach einem Undo ist er also wieder frei. Die Spurliste zeigt erst alle normalen Spuren, darunter alle Bus Spuren. Das Demo Projekt startet bewusst ohne Effekte, ohne Sends und ohne Bus Spuren, die Effekte im Entwurf zeigen nur, wie eine Liste mit vielen Plugins aussieht.

### Folgen

* Weitere Projekt Edits (Clip verschieben, Abschnitt umbenennen) brauchen nur ein `Edit` mit `apply_project` und `revert_project` und die Stelle, die ihn aufzeichnet.
* Wer das Projekt später in die app verlegt (Engine Schnappschüsse), ändert `Shell::undo` und `redo`, nicht die Edits.
* Solange `undo` und `redo` ohne Projekt existieren, kann ein Aufrufer versehentlich Projekt Edits aufzeichnen und ohne Projekt zurücknehmen. Dann ändert sich nur der Stapel, nicht das Projekt. Die Shell nutzt ausschließlich die `_in` Formen.

## Nachtrag Sektionen und Akkorde

Das Projekt startet leer, Sektionen und Akkorde entstehen in der Zeitleiste. Die Logik steht in `ui::timeline::arrange` (ohne gpui), die Bedienung in `TimelineView`.

### Entscheidung

* **Ansicht ändert nie, sie meldet.** `TimelineEvent::Arrange(ArrangeRequest)` trägt die Absicht (anlegen, ändern, löschen). Die Song Seite macht mit `ArrangeRequest::into_edit` einen `ArrangeEdit` daraus, wendet ihn auf ihr Projekt an, meldet ihn als `SongEvent::Arrange` und die Shell zeichnet ihn auf. Die Kennung einer neuen Sektion vergibt `into_edit` aus dem Projekt, so wird sie nach Undo nicht wiederverwendet. `ArrangeEdit` bündelt die sechs Edits (`AddSectionEdit`, `SetSectionEdit` mit altem und neuem Zustand, `DeleteSectionEdit`, `AddChordEdit`, `SetChordEdit`, `DeleteChordEdit`), damit `SongEvent` klonbar bleibt. Alle halten die Listen sortiert, Anwenden ist idempotent.
* **Sektionen liegen auf ganzen Takten.** Doppelklick in einen freien Bereich legt ab dem Takt des Klicks eine Sektion an, vier Takte lang oder bis zur nächsten Sektion. Der Name folgt der Zahl vorhandener Sektionen: Intro, Verse, Chorus, Bridge, Outro, danach von vorn. Gewählt wurde die Zahl und nicht die Position im Song, weil die ersten fünf Namen so immer verschieden sind, und umbenennen ist ein Doppelklick. Ziehen der Mitte verschiebt, Ziehen der Ränder (6 px) ändert die Länge, jeweils auf Taktgrenzen (Taktart Wechsel eingerechnet), mindestens ein Takt, ohne Überlappung: die Sektion schlägt an den Nachbarn an.
* **Akkorde rasten auf das Snap Raster.** Doppelklick auf eine freie Stelle öffnet die Eingabe für einen neuen Akkord, angelegt wird er erst mit einem nicht leeren Namen. Ein Akkord ist ein Treffer an seinem Namen und am Anfang seines Feldes, der Rest seines Feldes ist frei, sonst könnte man in ein langes Feld keinen weiteren Akkord setzen. Zwei Akkorde auf demselben Tick gibt es nicht, Ziehen auf einen belegten Platz ändert nichts. Leerer Name löscht einen vorhandenen Akkord, bricht bei einem neuen ab. Eine leere Sektionsbezeichnung bricht ab, sie löscht nie.
* **Dreieck.** Das Dreieck vor dem Sektionsnamen klappt nichts auf. Ein Klick darauf springt zum Sektionsanfang (`TimelineEvent::Seek`, wie im Lineal).
* **Akkordleiste einklappen.** Der Pfeil links schaltet die Leiste. Eingeklappt ist sie nicht 0, sondern ein 12 px hoher Streifen (`CHORD_H_COLLAPSED`) mit dem Pfeil, weil sich die Leiste sonst nicht mehr öffnen ließe. Der Kopfbereich der Zeitleiste (`TimelineView::header_h`) und die Kopfzeile der Spurliste (`TimelineView::track_header_h`) folgen, die Song Seite liest die Höhe beim Zeichnen und `ChordsToggled` stößt das Neuzeichnen an.
* **Eingabe.** Die Eingabe sitzt an Ort und Stelle über dem Block oder Feld. Sie nimmt Zeichen wie die Befehlspalette (Steuerzeichen fallen weg, Rücktaste, Enter übernimmt, Escape bricht ab, ein Klick daneben übernimmt). Damit Leertaste und Tab Text bleiben, bindet `run` sie im Kontext `ArrangeInput` auf `NoAction`.
* **Rechtsklick** öffnet ein kleines Menü mit Umbenennen und Löschen.

### Folgen

* Die Ansicht hält den Zustand der Leiste (offen oder zu) selbst, er wird nicht gespeichert und nicht zurückgenommen.
* Das Ziehen zeigt eine Vorschau aus kopierten Listen (`ArrangePreview`), das Projekt ändert sich erst beim Loslassen mit einem Edit.
* Ein Ziehen, das den Zeitleisten Bereich verlässt, endet beim Loslassen außerhalb (`on_mouse_up_out`) oder bei der nächsten Bewegung ohne gedrückte Taste.

## Nachtrag Spuren verwalten

Spuren lassen sich umbenennen, löschen, duplizieren und umsortieren. Die Logik liegt ohne gpui in `ui::song::track_ops`, die Ansicht in `ui::song::track_manage_view`.

### Entscheidung

* **Vier Edits, ein Ereignis.** `RenameTrackEdit { track, from, to }`, `DeleteTrackEdit { index, track }`, `DuplicateTrackEdit { index, track }` und `MoveTrackEdit { from, to }` folgen dem Muster von `AddTrackEdit` (`apply_project`, `revert_project`, keine Befehle für die Engine). Die Seite meldet sie gebündelt als `SongEvent::Manage(TrackManageEdit)`, die Shell legt sie in die Historie. Sie fassen nie zusammen.
* **Löschen** entfernt die Spur samt Clips. Der Edit hält Index in `Project::tracks` und die ganze Spur, Zurücknehmen setzt sie an dieselbe Stelle mit allen Daten und Kennungen wieder ein (ein Index hinter dem Ende hängt an). Die Kennung wird nicht neu vergeben.
* **Sends auf gelöschte Spuren bleiben stehen.** Ein Send einer anderen Spur auf eine gelöschte Send Spur wird nicht still mitgelöscht. Sein Ziel zeigt auf eine Kennung, die es nicht gibt, die Spurliste zeigt "?" (wie schon für fehlende Ziele). Zurücknehmen des Löschens verbindet ihn wieder. Wer die Sends aufräumen will, tut das bewusst.
* **Duplizieren** legt die Kopie direkt hinter dem Original an. Name "<Name> Kopie", neue `TrackId`, neue `ClipId`s aus den Zählern des Projekts, Rest unverändert (Inserts, Sends, Pegel), nur die Aufnahme Bereitschaft ist aus. Die Farbe ist vorläufig die erste der Theme Palette, die keine Spur trägt (`first_unused_color`), die Aufgabe "track-colors" ersetzt das durch `next_free_color`. Der Edit hält die fertige Kopie, Wiederholen nach Undo bringt dieselben Kennungen zurück.
* **Verschieben** gilt nur innerhalb der Gruppe: normale Spuren nur unter normalen, Send Spuren nur unter Send Spuren. Die Spurliste zeigt erst alle normalen, dann alle Bus Spuren (siehe oben). `MoveTrackEdit` zählt in `Project::tracks`, die Ansicht arbeitet mit Lücken der angezeigten Liste, `move_edit` rechnet um und klemmt die Lücke auf die Gruppe. Auch eine gemischte Projektliste stimmt dabei.
* **Auswahl.** `SongPage` kennt eine gewählte Spur (Klick auf den Spurkopf, dezente Hinterlegung in `control`). Die Auswahl ist Ansichtszustand, kein Edit, und kommt nicht in die Historie. Eine Spur, die es nicht mehr gibt (Undo einer Kopie), gilt nicht als gewählt. Nach dem Löschen der gewählten Spur rückt die Auswahl auf die nächste Spur der Liste, sonst die davor, sonst auf keine. Eine neue Kopie wird gewählt.
* **Namenseingabe am Ort.** Doppelklick auf den Namen oder "Umbenennen" im Kontextmenü oder F2. Das Feld hat Schrift und Größe des Namens. Es nimmt Zeichen wie die Befehlspalette (`key_char`, Steuerzeichen ignoriert, Rücktaste), Enter übernimmt, Escape bricht ab, ein Klick daneben übernimmt. Ein leerer oder unveränderter Name ist kein Edit, der alte bleibt. Solange das Feld offen ist, schluckt es Leertaste (wird ein Leerzeichen), Tab, Undo, Redo und das Kürzel der Palette, damit Tippen nie die Wiedergabe startet.
* **Bedienung.** Rechtsklick auf den Spurkopf öffnet ein Menü (Umbenennen, Duplizieren, Löschen). Spurkopf am Farbquadrat oder Namen greifen und ab 4 Pixel senkrecht ziehen, eine Linie in Akzentfarbe zeigt die Lücke. Palette Befehle `track.rename`, `track.duplicate`, `track.delete` wirken auf die gewählte Spur und nur auf der Song Seite. Das einzige neue Kürzel ist F2 für Umbenennen.

### Folgen

* Die Edits sind reine UI Edits auf `Project`, `model` und `protocol` sind unverändert.
* Hängt die Engine später an Schnappschüsse des Projekts, genügt ein neuer Schnappschuss nach jedem dieser Edits, die Edits selbst bleiben.
* Offen: ob Löschen einer Send Spur die Sends anderer Spuren optional mit entfernen soll, ob eine Kopie die Sends des Originals behalten soll (heute ja), und Mehrfachauswahl.

## Nachtrag Clip Bearbeitung

Die Zeitleiste bearbeitet Clips mit dem Werkzeug Auswahl. Die Logik liegt ohne gpui in `ui::timeline::edit`, die Ansicht (`TimelineView`) übersetzt nur Mausereignisse.

### Entscheidung

* **Ziehen verschiebt.** Der Beginn des Clips rastet auf das Snap Raster (Taktart an dieser Stelle), bei Snap Aus ist er frei, nie vor Tick 0. Senkrecht wechselt der Clip auf eine andere Spur nur bei gleicher Art (Audio auf Audio, MIDI auf MIDI). Bus Spuren nehmen keine Clips. Steht der Zeiger über einer unpassenden Spur oder außerhalb der Zeilen, bleibt das Ziel auf der letzten passenden Spur. Alt beim Loslassen kopiert statt zu verschieben, das Original bleibt, die Kopie bekommt eine neue `ClipId`.
* **Ränder ändern die Länge.** Die Greifzone ist 6 px breit (bei sehr schmalen Clips höchstens ein Drittel der Breite), der Mauszeiger wird `ResizeLeftRight`. Links ändern sich Beginn und Länge, `offset` wächst um dieselbe Strecke wie der Beginn, damit der Inhalt stehen bleibt. Der Clip reicht dabei nie vor den Anfang seines Materials (`offset` bleibt mindestens 0), ein Clip ohne Offset lässt sich links also nicht verlängern. Rechts ändert sich nur die Länge. Das Ende des Materials kennt das Modell nicht, nach rechts ist die Länge nicht begrenzt.
* **Mindestlänge** ist ein Snap Schritt, bei Snap Aus ein Tick. Ist ein Clip schon kürzer als ein Schritt, wird er beim Ziehen an den Rändern nicht länger.
* **Überlappung ist erlaubt (v1).** Auf derselben Spur dürfen Clips sich überdecken, es wird nichts gekürzt oder verdrängt. Der bewegte, kopierte oder duplizierte Clip steht am Ende der Clip Liste und liegt damit oben (Zeichnen und Treffertest nehmen den späteren zuerst). Ein Rand Ziehen ändert die Reihenfolge nicht.
* **Entf und Rücktaste löschen** den gewählten Clip, **Strg+D** dupliziert ihn direkt dahinter (Beginn gleich Ende des Originals, gleiche Spur, neue Kennung, die Kopie ist danach gewählt), **Escape** bricht einen laufenden Zug ab. Die Kürzel gelten nur im Tastaturkontext `Timeline`, den die Zeitleiste auf ihr eigenes Element setzt und der nur nach einem Klick in sie (mit Fokus) aktiv ist. Ein Textfeld anderswo hat den Fokus selbst und behält Entf und Rücktaste.
* **Eine Bewegung unter 3 px ist ein Klick** und ändert nichts. Wer an den Startpunkt zurückkehrt, erzeugt keinen Edit.
* **Ein Edit pro Geste.** Während des Ziehens bleibt das Projekt unverändert, die Ansicht zeichnet eine Vorschau. Beim Loslassen entsteht genau ein `ReplaceClipEdit { kind, before, after }` (`kind` ist `Move`, `Resize`, `Delete`, `Duplicate` oder `Copy`, nur für das Label). Er nimmt `before` heraus und setzt `after` ein, mit nur `before` ist es ein Löschen, mit nur `after` ein Anlegen. `ClipPlacement` hält zusätzlich den Index in der Clip Liste, damit Zurücknehmen die Reihenfolge exakt wiederherstellt. Fehlt die Zielspur, ändert der Edit nichts, damit kein Clip verloren geht. Ein generischer Edit wurde drei oder vier Typen vorgezogen, weil Anwenden und Zurücknehmen in allen Fällen dasselbe Muster sind.
* **Neue Kennungen** kommen aus `Project::next_clip_id`. Die Ansicht hält nur ein `Arc<Project>` und vergibt die Kennung aus ihrer Kopie, spiegelt den Edit dort und meldet `TimelineEvent::Edit`. Der Besitzer ruft vor dem ersten `apply_project` einmal `ReplaceClipEdit::reserve_ids` auf, damit sein Zähler nie dieselbe Kennung noch einmal vergibt, und zeichnet den Edit auf (`SongEvent`, wie bei `TrackFlagEdit`).

### Folgen

* Die Engine bekommt noch keine Clips (Schnappschüsse kommen später), der Edit erzeugt wie `TrackFlagEdit` keine Befehle.
* Die Kennungsvergabe aus der Kopie der Ansicht ist ein Behelf, solange das Projekt in der Song Seite liegt und die Ansicht nur einen `Arc` kennt. Gehört der Zähler später einer Stelle, kann `reserve_ids` entfallen.
* Offen: Mehrfachauswahl, Rahmenauswahl und Schere (haben noch keine Logik), Kürzen oder Verdrängen überlappender Clips, Länge nach dem Ende des Materials begrenzen (braucht die Länge der Audio Datei im Modell), Alt als Snap Umgehung, Scrollen beim Ziehen an den Rand, Ziehen über die Grenzen der Zeitleiste hinaus (das Loslassen außerhalb schließt den Zug mit dem letzten Stand ab).

## Nachtrag Inserts

Die Insert Plätze der Spurliste sind bedienbar (nur Oberfläche und Projektdaten, die Effekte verarbeiten noch nichts, das DSP ist Aufgabe von Spur A).

### Entscheidung

* **Eingebaute Effekte als Konstante.** `song::inserts::EFFECTS` listet EQ, Comp, Sat, DeEss, Reverb, Delay, Gate und Limiter. Der Kurzname steht im Chip und wird als `Slot::Plugin { name, bypass: false }` gespeichert, der lange Name erscheint nur in der Auswahl. `model` bleibt unverändert, der Name ist weiter ein freier Text.
* **Eingesetzt wird im angeklickten Platz.** Jeder freie Platz zeigt sein eigenes Plus Feld, der Platz ist also eindeutig. Ein Aufrücken auf den ersten freien Platz links davon wurde verworfen: Die Reihenfolge der Plätze ist die Reihenfolge der Signalkette, und Lücken sind gewollt (etwa ein Limiter in J).
* **Chip Menü.** Linksklick oder Rechtsklick auf einen Chip öffnet ein kleines Menü: Bypass an oder aus (der Chip ist dann mit `text_dim` gedimmt), nach links, nach rechts, Entfernen. Verschieben tauscht mit dem Nachbarplatz (ein freier Nachbar ist ein Tausch mit `Slot::Empty`), an A nach links und an J nach rechts geht es nicht. Verschieben über die Fenstergrenze (E nach F) ist erlaubt, das Plugin verschwindet dann aus dem gezeigten Fenster.
* **Zwei Edits.** `SetSlotEdit { track, name, slot, old, new }` deckt Einsetzen, Entfernen und Bypass ab, Zurücknehmen schreibt `old` zurück. `MoveSlotEdit { track, name, plugin, from, to }` tauscht zwei Plätze, Zurücknehmen tauscht noch einmal. Beide leben in `song/inserts.rs` (nicht in `history.rs`), implementieren `Edit` mit `apply_project` und `revert_project` und fassen nie zusammen. Eine fehlende Spur oder ein Platz außerhalb von 0 bis 9 lässt das Projekt unberührt.
* **Aufzeichnung.** `SongPage` wendet den Edit sofort an und meldet `SongEvent::Insert(Box<InsertEdit>)`, die Shell legt ihn in die gemeinsame Historie. Undo und Redo laufen wie bei den Spurschaltern über `undo_in` und `redo_in`.
* **Alle Spuren.** Es gibt keine Unterscheidung nach Art, die Logik gilt für A-E und F-J und für normale wie Send Spuren. Der Platz ergibt sich aus Fenster und Position (`slot_of_cell`, `cell_of_slot`).

### Folgen

* Das Menü schließt bei Klick daneben, nicht mit Escape (es gibt kein neues Tastenkürzel).
* Spurschnappschüsse für die Engine (siehe oben) müssen später entscheiden, wie `name` auf einen echten Effekt abgebildet wird. Bis dahin ist der Name nur Anzeige.

## Nachtrag Sends

Sends sind in der Spurliste der Song Seite bedienbar. Das betrifft nur Oberfläche und Projektdaten, die Engine bekommt keine Sends und es gibt kein Audio Routing (Spur A).

### Entscheidung

* **Anlegen.** Ein Klick auf "+" in der Sends Spalte einer normalen Spur öffnet ein kleines Menü mit den Namen aller Send Spuren. Die Wahl legt auf dem freien Platz des "+" (das n-te "+" gehört zum n-ten freien Platz des Fensters A-E oder F-J) einen Send mit Ziel, **-12 dB** und **Post** an. -12 dB statt 0 dB, weil ein Effekt Send auf Nullpegel das Signal überdeckt, und weil der Entwurf Werte zwischen -12 und -24 dB zeigt. Post, weil der Anteil dem Spur Regler folgen soll. Gibt es keine Send Spur, bietet das Menü nur "Neue Send Spur" an. Der Eintrag legt eine Send Spur an (Logik aus `send_track.rs`) und setzt den Send sofort darauf.
* **Ein Undo Schritt für Spur und Send.** `AddSendTrackEdit { add: AddTrackEdit, send: SetSendEdit }` ist ein zusammengesetzter Edit. Die Alternative, zwei Edits mit gemeinsamem Label, scheiterte an der Historie: sie kennt keine Gruppen, und ein einzelnes Strg+Z ließe eine leere Send Spur zurück, die der Nutzer so nie angelegt hat. Zurücknehmen entfernt zuerst den Send, dann die Spur.
* **Ändern über das Send Fenster.** Ein Klick auf einen Send Chip öffnet das `SendPopup` unter dem Chip. Die Lage folgt den Maßen des Chips (die Spurliste misst jedes Send Feld beim Zeichnen), `popup_position` hält das Fenster mit 8 px Rand im Programmfenster und setzt es über den Chip, wenn unten kein Platz ist. Der gewählte Chip hat einen Akzentrahmen. Die Ziele des Fensters sind alle Send Spuren. Jede Änderung (Pegel, Pan, Pre/Post, Mute, Ziel) ist ein `SetSendEdit { track, slot, old, new }`, den die Seite sofort am Projekt anwendet und als `SongEvent::SetSend` meldet. Schließen geht mit dem Kreuz, Escape und einem Klick daneben (eine unsichtbare Fläche über dem Fenster, der Klick tut sonst nichts).
* **Ziehen ist ein Schritt.** `SetSendEdit::merge` nimmt einen Edit auf, der denselben Regler (nur Pegel oder nur Pan) desselben Sends dort weiterzieht, wo der letzte aufhört. Anlegen, Entfernen, Ziel, Pre/Post und Mute fassen nie zusammen, auch nicht ein Pegel nach einem Pan. Gewählt wurde das Zusammenfassen in der Historie (wie beim Tempo, 500 ms seit dem letzten Edit) statt eines Edits erst beim Loslassen, weil der Send Regler kein Loslassen meldet und dafür `widgets::slider` hätte wachsen müssen. Folge: wer den Regler gedrückt hält und länger als 500 ms stillhält, bekommt beim Weiterziehen einen zweiten Schritt.
* **Entfernen.** Ein Rechtsklick auf den Chip öffnet ein Menü mit "Entfernen". Es ist ein `SetSendEdit`, dessen `new` ein freier Platz (`Send::default()`) ist, `old` hält Pegel, Pan und Ziel für Undo.
* **Keine Sends auf Send Spuren.** Spuren der Art Bus haben in v1 kein "+" in der Sends Spalte, und `add_send_edit` und `change_send_edit` lehnen sie ab. So entstehen keine Schleifen. Ziele sind nur Bus Spuren.
* **Verwaiste Sends.** Verschwindet die Zielspur (Löschen einer Send Spur, falls es das gibt, oder Undo ihrer Anlage), bleibt der Send mit seiner Kennung stehen. Die Spurliste zeigt "?" als Name, und der Send lässt sich über das Chip Menü entfernen. Nichts räumt ihn von selbst auf, damit ein Undo der Spur den Send heil wiederfindet. Die Edits dieses Nachtrags erzeugen so einen Zustand nicht selbst: das Undo von `AddSendTrackEdit` nimmt Send und Spur zusammen zurück. Ein offenes Send Fenster, dessen Ziele sich durch Undo oder Redo ändern, schließt sich beim nächsten Zeichnen, ein anderer Wert desselben Sends geht ins offene Fenster.

### Folgen

* `track_list::rows` bekommt einen Parameter `SendUi` (offener Send und Ablage der Maße). Die Logik steht in `song/sends.rs`, die Ansicht in `song/send_overlay.rs`, die Edits liegen bewusst dort und nicht in `history.rs`, um Merge Konflikte mit anderen Edits klein zu halten.
* `SongEvent` hat zwei neue Varianten, die Shell zeichnet sie in ihre Historie auf.
* Offen: Löschen von Spuren (verwaiste Sends gezielt aufräumen oder verbieten), Sends auf mehr als einen Platz pro Ziel (heute erlaubt, auch doppelt auf dasselbe Ziel), Pegelanzeige im Send Fenster (bleibt leer, es gibt kein Audio).
