# 0045 Live Noten und MIDI Eingang (Vorschlag)

Status: Vorschlag. Ändert die Engine (Spur A, `engine`) und die app, aber weder `model` noch `protocol`. Die Engine Änderung braucht wie der Monitoring Ring (ADR 0027) die Zustimmung von Spur A. Baut auf [0019-clip-playback.md](0019-clip-playback.md) (Instrumente der Plan Spuren), [0027-aufnahme-vom-eingang.md](0027-aufnahme-vom-eingang.md) (Ring Muster) und [0044-midi-erfassen.md](0044-midi-erfassen.md) (Erfassen) auf.

## Problem

Das Tastaturklavier der Piano Roll (Strg+K) macht keinen Ton: es meldet Noten nur an den Erfassen Ring der Oberfläche (ADR 0044). Einen MIDI Eingang gibt es nicht.

## Entscheidung

### Live Noten Ring (PR 1, `feat/live-notes`)

* **Ring:** Ein vorab angelegter `rtrb` Ring (1024 Ereignisse, `engine::live`) von der app zur Engine, übergeben wie der Monitoring Ring: `Engine::take_live_notes` liefert die Schreibseite genau einmal vor dem Verschieben der Engine in den Audio Callback, die Leseseite bleibt in der Engine. Kein neuer Befehl, kein `protocol`.
* **Ereignis:** `LiveNote { track, kind, pitch, velocity }` mit `On`, `Off`, `AllOff`. Das Ziel ist der Index der Plan Spur (gleich dem Index in `Project::tracks`, wie bei `set_monitor`), nicht die `TrackId`: die Engine kennt keine Kennungen. Die Oberfläche löst `TrackId` in den Index auf (`live_route`).
* **Zeit:** Ein Ereignis hat keinen Zeitstempel und wirkt am Anfang (Versatz 0) des nächsten Stücks, das die Engine liest, höchstens 256 Ereignisse je Stück. Die Genauigkeit ist ein Stück (höchstens `LIMITER_BLOCK`, die Latenz des Ausgabepuffers kommt dazu). Eine Zeitmarke wäre erst mit MIDI Eingang sinnvoll (siehe Offen).
* **Verarbeitung:** `Playback::render` reicht sie an dieselbe `NoteBank::apply` wie die Noten des Plans: gleiche Stimmen, Bus, Fader, Pan, Mute, Solo und Inserts, auch bei stehendem Transport (die Stimmen rechnen ohne `play` weiter). Ein `On` auf einer stummen Spur fällt weg, ein `Off` geht immer durch. Ohne Plan (noch keine Spuren) wird verworfen.
* **Ausklingen:** `AllOff` lässt alle Stimmen der Spur in `PLAN_FADE_FRAMES` ausklingen (auch die des Plans auf dieser Spur). Gesendet wird es beim Wechsel des Ziels, beim Ausschalten des Tastaturklaviers, bei Fokusverlust und beim Wechsel des Clips, damit ein verlorenes `Off` (Ring voll) keine Note hängen lässt. Eine neue Engine (Geräte oder Raten Wechsel) bekommt einen neuen Ring, die Stimmen der alten enden mit ihr.
* **Ziel:** die Spur der geöffneten Piano Roll, sonst die gewählte MIDI Spur.
* **Audio Thread:** Der Ring wird im Konstruktor angelegt, das Lesen ist `pop` in einen vorab angelegten Puffer. Keine Allokation, Sperre, Ausgabe oder Panic. `tests/no_alloc.rs` deckt Schreiben und Rendern ab.
* **Schreiber:** Der Ring hat einen Erzeuger. Die app legt ihn in einen `Mutex` (`LiveSlot`, wie `MonitorSlot`), den nur Oberfläche und der MIDI Thread (PR 2) kurz nehmen, nie der Audio Thread.

### MIDI Eingang (PR 2, `feat/midi-input`)

* **Eingang:** `midir` (Version und Lizenz vor dem Hinzufügen mit `cargo info` geprüft) öffnet einen Eingangs Port in einem eigenen Thread. Der Audio Thread kommt nicht vor.
* **Wahl:** Im Audio Fenster, Zeile "MIDI Eingang": keiner oder ein Port, gespeichert in `audio.conf` (`midi_input`, Name des Ports). Ohne Eintrag ist der Eingang aus.
* **Weg der Ereignisse:** Note Ein (Velocity > 0) und Note Aus (auch Ein mit Velocity 0) gehen aus dem MIDI Thread in denselben Ring wie das Tastaturklavier (Ziel: das der Oberfläche, über eine gemeinsame Zielangabe) und als dieselben `LiveNote` Ereignisse in den Erfassen Ring der Oberfläche (ADR 0044). Alles andere (Controller, Pitch Bend, Sustain) wird verworfen.
* **Gerät weg:** Verschwindet der Port, endet die Verbindung, der Thread meldet es, die Statuszeile zeigt "MIDI Eingang getrennt", alle Stimmen klingen aus, und der Eingang ist bis zur nächsten Wahl aus. Kein Panic, kein Neustart Zwang.
* **Tests** laufen mit einem falschen Port, kein echtes Gerät wird geöffnet.

## Folgen

Wer das Tastaturklavier oder ein MIDI Keyboard spielt, hört das Instrument der Spur samt Inserts und Fader. Mit "MIDI erfassen" landet das Gespielte auch ohne Aufnahme im Clip.

## Offen

* Zeitstempel: Ein Ereignis wirkt am Anfang des nächsten Stücks, ein MIDI Keyboard spielt damit mit dem Jitter eines Stücks. Für sample genaue Aufnahme bräuchte der Ring eine Zeitmarke (Frames seit dem letzten Stück).
* Aufnahme des MIDI Eingangs direkt in einen Clip (ohne Erfassen) und Eingang auf scharfe Spuren statt auf die gewählte.
* Sustain Pedal, Pitch Bend, Controller und MIDI Learn (braucht `model` oder `protocol`, siehe [VORSCHLAEGE-SPUR-A.md](../project/VORSCHLAEGE-SPUR-A.md)).
* Das eingebaute Instrument ist ein fester Synth ohne Parameter je Spur (ADR 0016).
* Die Spur Wahl über `TrackId` und Index setzt voraus, dass der Index der Plan Spur der der Projekt Spur ist (heute `plan_build`).
