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

* **Eingang:** `midir` 0.11.2 (MIT, in TECHSTACK.md, Feature `audio`, ALSA wie cpal) öffnet einen Eingangs Port. `midir` ruft den Callback in einem eigenen Thread, der Audio Thread kommt nicht vor. Der Zugang steckt hinter `MidiBackend`, Tests nehmen einen falschen Port und öffnen nie ein Gerät.
* **Wahl:** Im Audio Fenster die Zeile "MIDI Eingang": "Kein MIDI Eingang" oder ein Port, gespeichert in `audio.conf` (`midi_input`, Name ohne die ALSA Adresse am Ende, die sich beim Anstecken ändert). Die Wahl wirkt sofort, ohne neuen Ausgabestream. Ein gewählter, aber fehlender Port bleibt sichtbar und gewählt.
* **Weg der Ereignisse:** Der Callback liest Note Ein (auch Aus mit Anschlag 0), Note Aus und Controller 120 und 123 (alle Noten aus). Pitch Rad, Druck und Controller gehen seit [0060](0060-regler-der-tastatur.md) mit, alles andere fällt weg. Die Noten gehen direkt in denselben Ring wie das Tastaturklavier (über den `LiveSlot`, ohne Umweg über die Oberfläche, damit kein Takt der Oberfläche dazukommt) und als gleiche Ereignisse (Tonhöhe, Anschlag, 0 beim Loslassen) über einen Kanal an die Oberfläche, die sie wie `PianoRollEvent::LiveNote` in den Erfassen Ring legt.
* **Ziel:** Die Oberfläche meldet das Ziel (Index der Plan Spur: Spur der Piano Roll, sonst gewählte MIDI Spur) bei jeder Änderung in einen Atomic (`EngineLink::set_live_target`). Der MIDI Thread liest ihn je Nachricht. Wechselt er, klingt die alte Spur aus, bevor die neue spielt. Ohne Ziel hört die Engine nichts, die Erfassung läuft trotzdem.
* **Gerät weg:** Der Hub (Oberflächen Thread) sieht alle zwei Sekunden nach, ob der Port noch aufgelistet ist. Verschwindet er, endet die Verbindung, alle Stimmen klingen aus, die Statuszeile meldet "MIDI Eingang getrennt: NAME", die Wahl bleibt. Kommt er wieder, verbindet der Hub neu ("MIDI Eingang verbunden"). Ein Port, der sich nicht öffnen lässt, wird gemeldet, nie ein Panic.

## Folgen

Wer das Tastaturklavier oder ein MIDI Keyboard spielt, hört das Instrument der Spur samt Inserts und Fader. Mit "MIDI erfassen" landet das Gespielte auch ohne Aufnahme im Clip.

## Offen

* Zeitstempel: Ein Ereignis wirkt am Anfang des nächsten Stücks, ein MIDI Keyboard spielt damit mit dem Jitter eines Stücks. Der Zeitstempel von `midir` bleibt ungenutzt. Für sample genaue Aufnahme bräuchte der Ring eine Zeitmarke (Frames seit dem letzten Stück).
* Die Prüfung auf verschwundene Ports ist ein Abfragen alle zwei Sekunden, kein Ereignis des Systems (ALSA meldet das über `midir` nicht).
* Aufnahme des MIDI Eingangs direkt in einen Clip (ohne Erfassen) und Eingang auf scharfe Spuren statt auf die gewählte.
* Regler der Tastatur im Clip aufnehmen und MIDI Learn (braucht `model` oder `protocol`, siehe [VORSCHLAEGE-SPUR-A.md](../project/VORSCHLAEGE-SPUR-A.md)).
* Das eingebaute Instrument ist ein fester Synth ohne Parameter je Spur (ADR 0016).
* Die Spur Wahl über `TrackId` und Index setzt voraus, dass der Index der Plan Spur der der Projekt Spur ist (heute `plan_build`).

## Nachtrag: Noten in der Piano Roll anhören

* **Weg:** Ein Klick auf eine Taste der Klaviatur und das Setzen, Anfassen, Ziehen und Transponieren einer Note spielen kurz über denselben Ring (`PianoRollEvent::Audition`, Logik in `piano_roll/audition.rs`). Der Erfassen Ring (ADR 0044) bekommt davon nichts, angehört ist nicht gespielt.
* **Dauer:** Der Ton endet beim Loslassen, frühestens nach 250 ms. Beim Ziehen klingt jede Tonhöhe einmal an, das Aus der vorigen geht immer vor dem Ein der nächsten hinaus. Anderer Clip, verdeckte Ansicht, Fokusverlust, Escape und der Schalter beenden ihn sofort.
* **Plan Tausch:** Ein neuer Plan beendet in der Engine alle Stimmen. Solange eine Note angehört wird, wartet die Meldung des Songs (wie während eines Zugs in der Zeitleiste), sonst bräche eine gesetzte Note nach etwa 50 ms ab. Höchstens eine Sekunde ab der ersten wartenden Änderung, damit schnelles Spielen den Plan nicht aufhält.
* **Schalter:** "Noten anhören" in der Kopfleiste, Vorgabe an, `note_audition` in `ui.conf`.
* **Grenze:** Klingt während der Wiedergabe dieselbe Tonhöhe der Spur schon, beendet das Aus der angehörten Note auch diese. Dasselbe gilt im Stillstand für eine Taste, die gerade auf dem Keyboard oder Tastaturklavier gehalten wird. Der Ring kennt keine Stimmen, nur Tonhöhen.
