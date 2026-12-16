# rustdaw Stand am 16.12.2026, Nachmittag

Fortsetzung von [2026-12-16.md](2026-12-16.md). Du bist Spur B (Oberfläche und Arbeitsablauf), dein Partner ist Spur A (Engine). Claude hat wieder als Orchestrator gearbeitet, Teilaufgaben parallel an Subagenten gegeben, jedes Ergebnis geprüft und die Pull Requests mit Merge Commit auf `main` gebracht.

## Wo der Code steht

* Alles liegt auf `main`, letzter Merge ist PR 56 (`6dad835`).
* Keine offenen Pull Requests.
* Auf `6dad835` laufen `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings` (mit und ohne `--all-features`) und `cargo test` sauber durch, 1047 Tests grün.
* Die GUI startet mit `RUSTDAW_MOCK=1` ohne Panic. Dabei war der untere Bereich zu, Mixer und Piano Roll sind also nur über Tests geprüft, nicht per Auge oder Screenshot.
* Die CI auf GitHub läuft weiter nicht, weil die Abrechnung fehlt. Jeder Merge lief auf deine ausdrückliche Freigabe.

## Was gebaut wurde (PR 37 bis 56)

* PR 37: Statusdokument der Nacht
* PR 38: Hinweis in leerer Abschnittsleiste („Doppelklick legt einen Abschnitt an“) und leerer, aufgeklappter Akkordleiste („Doppelklick legt einen Akkord an“). Die Akkordleiste ist später entfernt worden, es bleibt der Abschnittshinweis. Die Farbe `text_muted` hat einen Kontrasttest mit mindestens 4,5.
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
* PR 51: Schrittweise Noteneingabe in der Piano Roll. Knopf „Eingabe“, jede Klaviertaste setzt eine Note am Cursor, gleichzeitig gedrückte Tasten ergeben einen Akkord, nach dem Loslassen rückt der Cursor einen Rasterschritt weiter. Pfeil hoch und runter wechseln die Oktave. Ohne Ton, das Protokoll kennt noch keine Note Ereignisse.
* PR 52: dieses Dokument
* PR 53: Insert Slots im Mixer Kanalzug, 5 Plätze mit Umschalter A bis E und F bis J, Menü mit den 8 eingebauten Effekten oder „Entfernen“. Nachtrag in ADR 0014.
* PR 54: `piano_roll/view.rs` in Untermodule aufgeteilt, ohne Änderung im Verhalten
* PR 55: Browser Version 1 mit Orten (Home, Musikordner, hineingezogene Ordner) und aufklappbarem Ordnerbaum. Audiodateien aus dem Baum lassen sich auf die Zeitleiste ziehen. ADR 0015.
* PR 56: Strg+A, C, X, V und D in der Piano Roll, Pfeiltasten verschieben die Auswahl (Umschalt um eine Oktave)

### Entscheidungen

* ADR 0014: Unterer Bereich mit Mixer und Piano Roll, mit Nachtrag zu den Insert Slots
* ADR 0015: Browser Version 1
* Die nächste neue ADR bekommt die Nummer 0016.
* Keine Änderung an `model` und `protocol`. Alles läuft über die vorhandenen Clip und Noten Typen.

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
6. In der Piano Roll „Eingabe“ drücken und mit `y`, `x`, `c` und `q`, `w`, `e` Noten setzen. Danach „Eingabe“ aus, Noten mit Strg+A wählen, Strg+D duplizieren, mit den Pfeiltasten verschieben.
7. Im Mixer auf einen Insert Platz klicken und einen Effekt einsetzen, dann Strg+Z.
8. Im Browser links einen Ort aufklappen und eine Audiodatei auf die Zeitleiste ziehen.
9. Abschnittsleiste im leeren Projekt ansehen, ob der Hinweis gut lesbar ist.

## Weiter offen

* MP3, FLAC und OGG reinziehen ist noch nicht von Hand bestätigt. Beim letzten Versuch stand keine Zeile `rustdaw: Ablage` im Terminal. Entweder wurde nichts gezogen, oder die Ablage kommt gar nicht bei gpui an.
* Die Zeile „der Audio Stream hat einen Fehler gemeldet“ kam wieder. Beobachten, ob der Ton danach fehlt.
* Die Entscheidung zum Abspielen der Clips steht weiter aus (siehe Statusdokument der Nacht).
* ROADMAP M2: Piano Roll Version 1, Ghost Notes mit Skalen und Akkord Stempel, Tastatur als Klavier und Mixer Version 1 sind auf der Oberfläche da, aber noch nicht abgehakt. Abhaken erst nach deinem Durchklicken. Klang fehlt überall (Spur A).
* Browser Version 1: Ordner und Ziehen sind da, Vorhören braucht die Engine.
* Channel Rack, Pattern Liste und Playlist brauchen Änderungen an `model` und `protocol`. Dafür liegt ein Vorschlag als ADR 0016 bereit, den ihr beide entscheiden müsst.

## Was Spur A für die neuen Teile braucht

* Note Ereignisse im Protokoll, damit die Tastatur und die Piano Roll Ton erzeugen. Das ist eine Änderung an `protocol` und braucht eure gemeinsame Zustimmung.
* MIDI Clips abspielen, mit einem Instrument auf der Spur
* Lautstärke, Pan, Mute und Solo jeder Spur im Audio Pfad, die Werte kommen schon aus dem Mixer
* Pegel pro Spur als Meldung, damit die Mixer Anzeigen sich bewegen
