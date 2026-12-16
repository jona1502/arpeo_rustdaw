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

## Nachtrag Spuren und Farben

Die Song Seite wird Schritt für Schritt aufgebaut: der Entwurf zeigt nur, wie sie mit vielen Spuren aussieht. Dieser Nachtrag legt fest, womit sie startet, wie Spuren entstehen und wie Farben vergeben und geändert werden. Er ergänzt den Nachtrag Projekt Edits und ändert darin eine Aussage: `AddTrackEdit` hängt nur Bus Spuren ans Ende, normale Spuren kommen hinter die letzte normale Spur.

### Entscheidung

* **Start mit leerem Projekt.** `empty_project()` liefert "Neues Projekt" mit 120 bpm in 4/4, ohne Spuren, Clips, Abschnitte und Akkorde. `SongPage::new` startet damit. `demo_project()` bleibt erhalten und lädt über den Palettenbefehl `file.load_demo` ("Demo Projekt laden"), zum Vergleich mit dem Entwurf.
* **Demo laden ist ein Edit, die Historie bleibt.** `ReplaceProjectEdit { label, old, new }` ersetzt das ganze Projekt, Zurücknehmen stellt das alte wieder her. Das geht in der gemeinsamen Historie, weil sie ein Stapel ist: Edits vor dem Ersetzen werden erst zurückgenommen, wenn das alte Projekt wieder da ist, Edits danach schon vorher. Jeder Edit sieht also immer das Projekt, für das er aufgezeichnet wurde (die Kennungen des Demos überlappen mit denen des alten Projekts, das wäre ohne diese Ordnung ein Fehler). Verworfen wurde, die Historie der Projekt Edits beim Laden zu leeren: das ließe sich nicht rückgängig machen und würde Arbeit des Nutzers still wegwerfen. Preis: der Edit hält zwei Projekte (Klone), bei einer Nutzeraktion im UI Thread und bei der Größe der Projekte unerheblich.
* **Normale Spuren.** Die Spurliste zeigt die normalen Spuren, direkt darunter die Zeile "+ Spur", dann die Send Spuren und ganz unten "+ Send Spur". Bei leerem Projekt steht "+ Spur" ganz oben. Ein Klick legt eine Audio Spur an. Die Palettenbefehle `track.add_audio` ("Audio Spur hinzufügen") und `track.add_midi` ("MIDI Spur hinzufügen") tun dasselbe für Audio und MIDI.
* **Namen.** Audio Spuren heißen "Spur 1", "Spur 2", ..., MIDI Spuren "MIDI 1", ... Vergeben wird der erste Name, den keine Spur trägt, nach einem Undo ist er also wieder frei, die Kennung wird nie wiederverwendet. Die beiden Zählungen laufen getrennt, Send Spuren behalten "Send A", "Send B", ...
* **Reihenfolge in der Liste des Projekts.** `AddTrackEdit` fügt eine Bus Spur am Ende ein und jede andere Spur hinter der letzten normalen Spur (bei fehlender normaler Spur an Stelle 0). Die Liste des Projekts hat die normalen Spuren damit immer vor den Send Spuren, nicht erst die Ansicht. Zurücknehmen entfernt die Kennung, Wiederholen setzt sie an dieselbe Stelle, weil der Stapel den Zustand davor wiederherstellt.
* **Jede Spur hat eine eigene Farbe.** `next_free_color(project, palette)` liefert die erste Palettenfarbe, die keine Spur trägt, für normale Spuren und Send Spuren aus einem gemeinsamen Vorrat. Sind alle 16 belegt, folgen abgeleitete Varianten (ungerade Runde: Weiß beimischen, gerade: Schwarz, je Doppelrunde 12 Prozent mehr, sechs Runden), danach eine über den Farbraum gestreute Folge, die immer eine freie Farbe findet. Die Palette steht in ADR 0012.
* **Farbe ändern mit Tausch.** Ein Klick auf das Farbquadrat öffnet ein Popover mit dem Raster der Palettenfarben (Ring: aktuelle Farbe, Punkt: eine andere Spur trägt sie). Die Wahl erzeugt `SetTrackColorEdit { track, name, old, new, swapped_with }`. Trägt eine andere Spur `new`, bekommt sie `old`, die beiden tauschen also und alle Farben bleiben eindeutig. `swapped_with` hält diese Spur und ihre Farbe vor dem Tausch, Zurücknehmen stellt beide exakt wieder her. Fehlt die geänderte Spur, ändert der Edit nichts. Gleiche Farbe wie bisher erzeugt keinen Edit. `name` ist gegenüber dem ersten Entwurf des Edits dazugekommen und dient wie bei `TrackFlagEdit` nur dem Label ("Farbe von Drums ändern"). Escape oder ein Klick daneben schließt das Popover, der erste Klick daneben erreicht nichts darunter.

### Folgen

* Die Eindeutigkeit der Farben gilt, solange Farben nur über `next_free_color` und `SetTrackColorEdit` vergeben werden. Ein Test mit fester Folge aus Anlegen, Farbwechsel, Undo und Redo prüft das. Ein Projekt aus anderer Quelle (später: geladene Datei) wird dabei nicht geprüft, ebenso das Demo, dessen drei Paare fast gleicher Farben aus dem Entwurf stammen (verschieden, aber schwer zu unterscheiden).
* Eine abgeleitete Farbe lässt sich im Popover nicht wählen, es zeigt nur die Palette. Sie bleibt an ihrer Spur, wandert aber beim Tausch mit, wenn diese Spur eine Palettenfarbe wählt, die eine andere trägt.
* Wer die Seite wechselt, während das Popover offen ist, lässt dessen Fokus zurück, bis er irgendwo klickt. Die Shell hat dafür noch keinen Fallback für verlorenen Fokus.
* Weitere Befehle, die das ganze Projekt ersetzen (Neu, Öffnen), nehmen denselben Edit.
