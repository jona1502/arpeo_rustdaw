# rustdaw Stand am 16.12.2026, Nachmittag

Fortsetzung von [2026-12-16.md](2026-12-16.md). Du bist Spur B (Oberfläche und Arbeitsablauf), dein Partner ist Spur A (Engine). Claude hat wieder als Orchestrator gearbeitet, Teilaufgaben parallel an Subagenten gegeben, jedes Ergebnis geprüft und die Pull Requests mit Merge Commit auf `main` gebracht.

## Wo der Code steht

* Alles liegt auf `main`, letzter Merge ist PR 50 (`ae8a499`).
* Offen sind PR 51 (Schrittweise Noteneingabe) und PR 52 (dieses Dokument). Beide warten auf deine Freigabe zum Merge.
* Auf `ae8a499` laufen `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (mit und ohne `--all-features`) und `cargo test` sauber durch, 1001 Tests grün.
* Die GUI startet mit `RUSTDAW_MOCK=1` ohne Panic. Dabei war der untere Bereich zu, Mixer und Piano Roll sind also nur über Tests geprüft, nicht per Auge oder Screenshot.
* Die CI auf GitHub läuft weiter nicht, weil die Abrechnung fehlt. Jeder Merge lief auf deine ausdrückliche Freigabe.

## Was gebaut wurde (PR 37 bis 50)

* PR 37: Statusdokument der Nacht
* PR 38: Hinweis in leerer Abschnittsleiste („Doppelklick legt einen Abschnitt an“) und leerer, aufgeklappter Akkordleiste („Doppelklick legt einen Akkord an“). Die Farbe `text_muted` hat einen Kontrasttest mit mindestens 4,5.
* PR 39: ROADMAP Häkchen für die Mock Engine
* PR 40: Computer Tastatur als Klavier (`keys_piano.rs`), deutsches QWERTZ Layout, untere Reihe ab C4, obere eine Oktave höher. Noch reine Logik ohne Anbindung.
* PR 41: Mixer Logik: Fader Skala in dB, Pan, Anzeige der Werte, Undo für Lautstärke und Pan mit Zusammenfassen schneller Änderungen
* PR 42: Piano Roll Logik: Noten setzen, verschieben, Länge ändern, löschen, Velocity (1 bis 127), Quantisieren, Treffertest
* PR 43: Unterer Bereich mit den Reitern Mixer (F9) und Piano Roll (F7). Ein zweiter Druck auf denselben Reiter blendet den Bereich aus. Beide Befehle stehen in der Palette.
* PR 44: Mixer Ansicht mit Kanalzügen, Fader, Pan, Mute, Solo und Pegel
* PR 45: Mixer an die Song Seite angeschlossen, Änderungen gehen über Undo. Der untere Bereich ist jetzt 320 Pixel hoch.
* PR 46: Piano Roll Ansicht mit Klaviatur, Notenraster und Velocity Spur
* PR 47: Piano Roll zeigt den ausgewählten Clip, Raster und Taktart kommen von der Song Seite
* PR 48: ADR 0014 zum unteren Bereich mit Mixer und Piano Roll
* PR 49: Doppelklick in eine leere Stelle einer Spur legt einen leeren MIDI Clip an
* PR 50: Piano Roll mit Skalen Hervorhebung (Grundton und Skala wählbar), Akkord Stempel und Ghost Notes überlappender Clips

### Entscheidungen

* ADR 0014: Unterer Bereich mit Mixer und Piano Roll. Die nächste neue ADR bekommt die Nummer 0015.
* Keine Änderung an `model` und `protocol`. Alles läuft über die vorhandenen Clip und Noten Typen.

## Zum Merge bereit

PR 51, Schrittweise Noteneingabe in der Piano Roll (Branch `feat/stepinput`): Knopf „Eingabe“ in der Kopfleiste, daneben steht die Oktave. Jede Klaviertaste setzt eine Note am Eingabe Cursor, einen Rasterschritt lang. Gleichzeitig gedrückte Tasten ergeben einen Akkord, nach dem Loslassen aller Tasten rückt der Cursor einen Schritt weiter. Pfeil hoch und runter wechseln die Oktave, Pfeil links, rechts und Rücktaste bewegen den Cursor, ein Klick auf eine leere Stelle setzt ihn. Ton gibt es dabei nicht, weil das Protokoll noch keine Note Ereignisse kennt. Die Qualitätstore sind grün (1015 Tests), von Hand getestet ist die Eingabe noch nicht.

## Selbst testen

```
cd /home/j/Dev/jx/rustdaw
git pull
cargo run -p rustdaw-app --features gui --bin gui
```

Ohne Audiogerät `RUSTDAW_MOCK=1` davor setzen. Dann:

1. „+ Spur“ drücken, in der Spur eine leere Stelle doppelt klicken. Ein MIDI Clip erscheint.
2. Den Clip anklicken und F7 drücken. Die Piano Roll öffnet den Clip.
3. Noten setzen, ziehen, in der Länge ändern, Velocity unten ändern, Strg+Z probieren.
4. Grundton, Skala und Akkord in der Kopfleiste der Piano Roll ausprobieren.
5. F9 drücken und im Mixer Fader und Pan bewegen, Doppelklick setzt zurück.
6. Nach dem Merge von PR 51: in der Piano Roll „Eingabe“ drücken und mit `y`, `x`, `c` und `q`, `w`, `e` Noten setzen.
7. Abschnitts und Akkordleiste im leeren Projekt ansehen, ob der Hinweis gut lesbar ist.

## Weiter offen

* MP3, FLAC und OGG reinziehen ist noch nicht von Hand bestätigt. Beim letzten Versuch stand keine Zeile `rustdaw: Ablage` im Terminal. Entweder wurde nichts gezogen, oder die Ablage kommt gar nicht bei gpui an.
* Die Zeile „der Audio Stream hat einen Fehler gemeldet“ kam wieder. Beobachten, ob der Ton danach fehlt.
* Die Entscheidung zum Abspielen der Clips steht weiter aus (siehe Statusdokument der Nacht).
* ROADMAP M2: Piano Roll Version 1 und Mixer Version 1 sind auf der Oberfläche weitgehend da, aber noch nicht abgehakt. Es fehlen der Klang (Spur A) und beim Mixer die Insert Slots im Kanalzug. Abhaken erst nach deinem Durchklicken.
* `piano_roll/view.rs` ist über 1200 Zeilen lang. Aufteilen, bevor weitere Funktionen dazukommen.

## Was Spur A für die neuen Teile braucht

* Note Ereignisse im Protokoll, damit die Tastatur und die Piano Roll Ton erzeugen. Das ist eine Änderung an `protocol` und braucht eure gemeinsame Zustimmung.
* MIDI Clips abspielen, mit einem Instrument auf der Spur
* Lautstärke, Pan, Mute und Solo jeder Spur im Audio Pfad, die Werte kommen schon aus dem Mixer
* Pegel pro Spur als Meldung, damit die Mixer Anzeigen sich bewegen
