# 0020 Einstellungsfenster

## Kontext

Die Oberfläche merkt sich einzelne Werte (ADR 0018: gemerkte BPM Antwort, Favoriten), aber nur die Antwort ließ sich über das Auto BPM Popup zurücksetzen, und Theme, Auto BPM und Raster galten nur bis zum Ende der Sitzung. Es fehlt ein Ort, an dem man die Vorgaben sieht und ändert.

## Entscheidung

* **Fenster.** `settings_view::SettingsWindow` ist modal wie das BPM Fenster und die Audio Einstellungen (abgedunkelter Hintergrund, `deferred` mit Priorität 5, Fokus im Fenster, Escape und Klick daneben schließen). Abschnitte: Allgemein (Theme Hell oder Dunkel, Auto BPM standardmäßig, gemerkte Antwort auf "BPM automatisch erkennen?" als "Immer erkennen", "Nie erkennen" oder "Jedes Mal fragen"), Bearbeiten (Standard Raster aus den Werten von `Snap`, Einrasten standardmäßig), Browser (Favoriten mit "Entfernen") und Audio (Knopf, der die Audio Einstellungen öffnet und das Fenster schließt).
* **Aufruf.** Befehl `settings.open` ("Einstellungen", Kategorie "Einstellungen") in der Befehlspalette, Eintrag im Menü Tools nach den Audio Einstellungen, Kürzel Strg+, (frei, gpui `ctrl-,`). Die Übersicht der Kürzel (F1) bekommt die Zeile aus dem Befehlsregister, nichts von Hand. Wie bei den anderen Fenstern setzt der Befehl nur eine Anforderung, geöffnet wird beim nächsten Zeichnen.
* **Modell ohne gpui.** `settings::Settings` hält die Werte, `settings::Change` ist eine Änderung. `Settings::apply` übernimmt sie, schreibt sie über `Preferences` und meldet, ob sich etwas geändert hat. Ungültiges (Raster `Off`, Favorit außerhalb der Liste) ändert nichts. Die Ansicht zeichnet nur, speichert jede Änderung sofort und meldet sie als `SettingsEvent::Changed`.
* **Speicher.** `Preferences` bekommt typisierte Methoden `theme_mode`, `auto_bpm`, `default_grid`, `default_snap_on` samt Setzern. `MemoryPreferences` hält sie im Arbeitsspeicher, `FilePreferences` schreibt sie nach `ui.conf` als `theme=dark|light`, `auto_bpm=on|off`, `default_grid=bar|beat|1/N|1/NT` und `snap_on=on|off`. Ein fehlender oder leerer Schlüssel heißt Standard (dunkel, an, 1/16, an) und wird nicht geschrieben, ein schlechter Wert ergibt eine Warnung und den Standard. Das Raster ist nie `Off`, das Ausschalten ist `snap_on=off`.
* **Unbekannte Zeilen bleiben.** Anders als in ADR 0018 festgehalten, behält `ui.conf` jetzt Zeilen mit unbekannten Schlüsseln (in `UiConf::extra`, in ihrer Reihenfolge nach den bekannten) und schreibt sie zurück. Eine ältere Version löscht so keine Werte einer neueren. Kommentare und Leerzeilen entfallen weiter.
* **Anwenden.** Beim Start liest `Shell::set_preferences` die Werte und setzt Theme, Auto BPM, das gemerkte Raster (`ChromeState::apply_settings`) und das Raster der Zeitleiste (`Settings::startup_snap`, `Off` bei ausgeschaltetem Einrasten). Im laufenden Betrieb wirkt jede Änderung sofort: das Theme auf alle Ansichten, Auto BPM auf die Leiste, ein anderes Standard Raster auf die Zeitleiste (ist Einrasten aus, nur als gemerktes Raster), Einrasten an oder aus auf die Zeitleiste, ein entfernter Favorit auf den Browser. Das Umschalten per Befehl (Strg+Umschalt+T) merkt das Theme ebenfalls. Der Schalter im Auto BPM Popup und das Raster Popup der Leiste gelten weiter nur für die Sitzung.

## Folgen

* `model` und `protocol` sind unverändert.
* Weitere Einstellungen kommen als Methode in `Preferences`, Schlüssel in `ui.conf`, Feld in `Settings` und `Change` und Zeile in der Ansicht.
* Die Ansicht ist nicht automatisch getestet (gpui), die Logik dahinter schon.
