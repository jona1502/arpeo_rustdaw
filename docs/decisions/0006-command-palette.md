# 0006 Befehlspalette

## Kontext

M1 Spur B: Alle Befehle sollen später belegbar und durchsuchbar sein. Dafür braucht es ein Register der Befehle und eine Palette, die sie findet, ohne selbst etwas auszuführen.

## Entscheidung

* **Register ohne gpui.** `commands.rs` hält `CommandId` (Newtype über `&'static str`), `CommandInfo` (Titel, Kategorie, Standardkürzel) und `CommandRegistry` in stabiler Reihenfolge. Doppelte Ids lehnt `register` mit `DuplicateCommand` ab. Ein neuer Befehl ist eine Zeile in `default_registry()`.
* **Suche.** `fuzzy_score` verlangt alle Zeichen der Anfrage in Reihenfolge, ignoriert Groß und Kleinschreibung (Unicode) und belohnt Wortanfänge und zusammenhängende Treffer. `search` prüft Titel und Id, sortiert nach Score absteigend, bei Gleichstand nach Titel. Die Zuordnung ist gierig (erster Treffer), nicht optimal. Für wenige Befehle reicht das.
* **Palette meldet, die Shell führt aus.** `Palette` sendet `PaletteEvent::Run(CommandId)` oder `Dismiss` per `EventEmitter`. Die Shell bildet Ids auf ihre Aktionen ab und ignoriert unbekannte.
* **Eigenes Eingabefeld.** gpui 0.3 liefert hier kein Textfeld, die Palette wertet `KeyDownEvent` selbst aus: Zeichen anhängen, Rücktaste, Pfeile, Enter, Escape. Kein Cursor im Text, keine Auswahl, keine IME Unterstützung.
* **Überlage neben dem Shell Kontext.** Die Palette hängt nicht unter `key_context("Shell")`, sonst würde die Leertaste `TogglePlay` auslösen statt ein Leerzeichen zu tippen. Ctrl+Shift+P schließt sie deshalb über den Tastenhandler der Palette.

## Folgen

* Weitere Befehle (Theme, Undo, Dock) tragen sich in `default_registry()` ein und brauchen eine Zeile in `Shell::run_command`.
* Die Kürzel sind noch fest in `run()` gebunden. Das Register kennt sie nur zur Anzeige, Umbelegen folgt später.
* Fehlende Eingabe Features (Einfügen, Cursor bewegen, IME) sind bewusst nicht Teil von M1.
