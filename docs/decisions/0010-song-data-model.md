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
