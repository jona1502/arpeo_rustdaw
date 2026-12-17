# rustdaw Stand am 17.12.2026, Nachmittag

Fortsetzung von [2026-12-17.md](2026-12-17.md). Claude arbeitet als Orchestrator mit Subagenten in Worktrees, der Hauptordner bleibt auf `main`. Subagenten starten nie die GUI.

## Wo der Code steht

* Alles liegt auf `main`, letzter Merge ist PR 176. Keine offenen PRs.
* `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (mit und ohne `--all-features`), `cargo test` (2734 Tests grün) und `cargo test -p rustdaw-app --no-default-features` laufen sauber.
* Nichts aus PR 166 bis 176 ist von Hand geprüft.

## Was gebaut wurde (PR 166 bis 176)

### Mixer und Master
* PR 166: Reglerwerte der Master Effekte gehen live an die Engine, wie bei den Spuren
* PR 172: Effektfenster öffnet Master Plätze, Linksklick auf einen belegten Master Platz im kompakten und im vollen Mixer, Rechtsklick öffnet weiter das Menü
* PR 169: LUFS (I) und True Peak am Master im Reiter Inserts des Vollbild Mixers, kompakt im leeren Pan Block
* PR 168: Ein Meter Takt zeichnet im Vollbild Mixer nur noch die Meter neu, nicht die ganze Ansicht. Der untere Mixer zeichnet weiter ganz neu.
* PR 170: Kanalzug im Vollbild Mixer mit Umbenennen per Doppelklick und Rechtsklick Menü (Umbenennen, Farbe, Duplizieren, Löschen), über die vorhandenen Undo Wege. Der Master hat kein Menü.

### Engine und Audio
* PR 174: Echtzeit Priorität über rtkit. Der Callback legt beim ersten Aufruf nur seine Thread Kennung in Atomics ab, ein eigener Thread befördert ihn über D-Bus. Fehlt rtkit, steht einmal eine Zeile im Terminal und alles läuft weiter.
* PR 175: Die Reihenfolge der Busse kommt aus dem Audio Graph (`Plan::normalize`), die eigene Tiefensortierung ist weg. Die Ausgabe ist bitgleich, gesichert über eine Prüfsumme in `crates/engine/tests/graph_run.rs`.
* PR 173: Test Kit mit Referenz WAVs in `crates/engine/tests/golden/`, sechs Szenen, darunter Clip und Noten über einen Plan. `RUSTDAW_BLESS=1` schreibt die Referenzen neu.

### Bau und Tests
* PR 167: `cargo test -p rustdaw-app --no-default-features` kompiliert wieder
* PR 171: Dev Profil baut Abhängigkeiten und `rustdaw-io` mit `opt-level = 3`, damit MP3 im Debug Build nicht mehr rund 20 s dekodiert. Der erste Debug Build danach dauert länger.

### Entscheidungen
* PR 176: ADR 0024 „Audio Graph im Callback“, Status Vorschlag. Empfehlung ist ein Hybrid mit wenigen groben Knoten pro Spur, Tausch über einen rtrb Ring mit Rückgabe und ein Umbau in 8 kleinen, bitgleichen PRs. Die Schritte 1 bis 6 brauchen kein `model` und kein `protocol`. Acht offene Fragen an Spur A stehen im ADR.

## Braucht die Zustimmung von Spur A

Zusätzlich zur Liste in [2026-12-17.md](2026-12-17.md).

* TECHSTACK: `audio_thread_priority` 0.38.0, MPL-2.0, von Mozilla (PR 174). Sie zieht `dbus` 0.9 und damit libdbus-1.
* ADR 0024: Entscheidung über den Umbau und Antworten auf die offenen Fragen

## ROADMAP Abgleich

Ein Abgleich gegen den Code ergab, ohne Häkchen zu setzen, weil die erst nach dem Durchklicken kommen:

* M1 erledigt im Code: lock freier Ringpuffer (rtrb), Parameter Glättung, Pegel über Atomics, Test Kit (PR 173), rtkit (PR 174)
* M1 teilweise: Audio Graph, er bestimmt die Reihenfolge, gerechnet wird noch in `PlanMixer` (ADR 0024)
* M2 und M3 sind in großen Teilen gebaut. Ganz fehlen Disk Streaming, Aufnahme mit Latenzausgleich, Punch In und Out, Takes und Comping sowie Zeitdehnung.

## Von Hand zu prüfen

* Alles aus der Liste in [2026-12-17.md](2026-12-17.md)
* Master Effekt per Linksklick öffnen, Regler drehen, Klang ändert sich
* LUFS und TP im Reiter Inserts, Klick setzt zurück
* Umbenennen, Farbe, Duplizieren und Löschen am Kanalzug des Vollbild Mixers, danach Undo
* Vollbild Mixer mit vielen Spuren ruckelt nicht mehr
* Beim Start ohne rtkit nur eine Zeile im Terminal, mit rtkit keine

## Weiter offen

* Master Verstärkung nach dem Limiter bis 2,0, Entscheidung offen
* Der untere Mixer zeichnet bei jedem Meter Takt ganz neu
* Im Vollbild Mixer fehlt der Namens Tooltip für lange Namen
* Plugin Stufe 3, Beat Seite mit Patterns und weitere Punkte aus [2026-12-17.md](2026-12-17.md), die `model` oder `protocol` brauchen
* CI Abrechnung auf GitHub und Collaborator für den Partner
