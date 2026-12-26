# VERGLEICH

Was FL Studio und Logic Pro können, was Arpeo davon hat und was wir als Nächstes bauen sollten. Maßstab ist ein Rap oder Pop Song mit eigenem Beat und eigener Stimme.

Stand 25.12.2026. Verglichen mit FL Studio 2026.1.2 ([F1]) und Logic Pro für Mac 13.0.1 ([L1], 13.0 erschien am 05.11.2026 laut [L3]). Arpeo ist `origin/main` bei `39837f7`.

Die Auswahl nach Herkunft, Priorität und Meilenstein steht in [BESTOF.md](BESTOF.md) und wird hier nicht wiederholt. Dieses Dokument zeigt den Abstand und schlägt eine Reihenfolge vor.

## Kurzfassung

* Von 204 geprüften Funktionen sind 87 da, 18 teilweise da, 11 in Arbeit und 88 fehlen. Unter den 94 wichtigen sind 53 da, 9 teilweise, 9 in Arbeit und 23 fehlen.
* Stark ist Arpeo bei Stimme und Mischung: Aufnahme mit Takes und Comping, Tune, 48 eingebaute Effekte, Sends, Busse, Automation, fremde Plugins mit Absturzschutz, Export mit Stems.
* Die größte Lücke ist der Beat. Es gibt ein festes Muster mit 16 Steps und drei Klängen. Es verstummt, sobald der Song einen Clip hat, und fehlt im Export.
* Die zweite Lücke sind Klänge: kein Vorhören im Browser, keine mitgelieferten Sounds, ein einziger fester Synth Klang. Sampler Spur und einstellbarer Synth sind in Arbeit.
* Die dritte Lücke ist die Feinarbeit an Clips: Loopen, Umkehren, Tonhöhe je Clip, Töne der Stimme einzeln korrigieren.
* Zuerst: Patterns im Projekt beschließen und bauen, die offenen Branches abschließen, dazu kleine Dinge mit großer Wirkung wie Delay im Takt und Töne beim Setzen von Noten.

## Zahlen je Bereich

| Bereich | Funktionen | da | teilweise | in Arbeit | fehlt |
| --- | --- | --- | --- | --- | --- |
| Aufnahme | 12 | 10 | 2 | 0 | 0 |
| Audio Bearbeitung | 17 | 6 | 2 | 1 | 8 |
| MIDI und Piano Roll | 15 | 7 | 0 | 0 | 8 |
| Beat und Patterns | 12 | 1 | 2 | 1 | 8 |
| Arrangement | 13 | 7 | 0 | 0 | 6 |
| Instrumente | 10 | 0 | 0 | 2 | 8 |
| Effekte | 16 | 10 | 1 | 1 | 4 |
| Vocals und Tonhöhe | 11 | 6 | 1 | 0 | 4 |
| Mixer und Routing | 12 | 7 | 2 | 1 | 2 |
| Automation | 8 | 4 | 0 | 0 | 4 |
| Zeit und Tempo | 11 | 6 | 1 | 1 | 3 |
| Stems Trennung und KI Helfer | 6 | 1 | 0 | 0 | 5 |
| Sounds und Browser | 9 | 2 | 0 | 1 | 6 |
| Mastering | 8 | 2 | 2 | 1 | 3 |
| Export | 10 | 6 | 0 | 1 | 3 |
| Projekt und Zusammenarbeit | 9 | 2 | 3 | 0 | 4 |
| Live Spiel | 6 | 1 | 0 | 0 | 5 |
| Plugins | 9 | 5 | 1 | 1 | 2 |
| Bedienung | 10 | 4 | 1 | 0 | 5 |
| **Summe** | **204** | **87** | **18** | **11** | **88** |
| davon Wichtigkeit hoch | 94 | 53 | 9 | 9 | 23 |

Die Zahlen zählen Zeilen, nicht den Wert. FL Studio und Logic Pro haben in jedem Bereich viele weitere Funktionen, die für dieses Ziel keine Rolle spielen und hier fehlen.

## So ist die Liste zu lesen

* **da**: auf `origin/main` in der Oberfläche erreichbar. Geprüft am Code, nicht durch Probehören
* **teilweise**: ein Teil geht, die Anmerkung nennt die Grenze
* **in Arbeit**: es gibt einen offenen Branch, auf `origin/main` ist es noch nicht nutzbar
* **fehlt**: im Code nicht gefunden oder nur als Platzhalter
* **Beleg**: `ui/timeline/fade.rs` steht für `crates/ui/src/timeline/fade.rs`, ebenso bei den anderen Crates
* **Wichtig**: für einen Rap oder Pop Song mit Stimme, nach unserer Einschätzung
* **Aufwand**: geschätzt für das, was noch fehlt. Klein sind Tage, mittel ein bis zwei Wochen, groß mehrere Wochen
* **[F1], [L1]**: Quelle am Ende. **°**: bekannt, aber in dieser Recherche nicht belegt, vor einer Entscheidung nachprüfen. **nicht gefunden**: kein Hinweis in den Quellen, das ist kein Beweis, dass es fehlt
* Einige Funktionen von FL Studio gibt es nur in teureren Editionen ([F21]), der Assistent von Logic Pro braucht ein Abo ([L1])

## Vergleich

### 1 Aufnahme

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Audio aufnehmen, mit wachsender Wellenform | ja [F11] | ja [L25] | da | `ui/timeline/livetake.rs`, `app/record.rs` | hoch | - |
| Mithören durch die Effekte der Spur | ja [F12] | ja [L27] | da | Knopf "I", `ui/monitor.rs`, `engine/monitor.rs` | hoch | - |
| Latenz der Aufnahme ausgleichen | ja, Versatz einstellbar [F12] | ja [L27] | da | `ui/song/record_place.rs`, laut ADR 0027 nicht am Gerät gemessen, kein Versatz von Hand | hoch | - |
| Eigener Eingang je Spur, mehrere Spuren zugleich | ja [F12] | ja [L4] | teilweise | Mehrere scharfe Spuren bekommen dieselbe Aufnahme. `Track::input` steht in `model/input.rs`, nichts wertet es aus, die Wahl gilt global (`ui/audio_settings/view.rs`) | hoch | mittel |
| Punch In und Out | ja [F11] | ja [L25] | da | Knopf "Punch" über den Schleifenbereich, `ui/chrome/transport_bar.rs` | hoch | - |
| Vorzähler | ja [F31] | ja, 1 bis 6 Takte [L26] | da | Aus, 1 oder 2 Takte, `ui/chrome/popup_view.rs` | hoch | - |
| Loop Aufnahme mit Takes | ja, am besten in Edison [F11] | ja [L8] | da | `ui/song/loop_takes.rs`, `ui/song/record_takes.rs` | hoch | - |
| Comping durch Wischen | nicht gefunden | ja, Quick Swipe [L8] | da | `ui/timeline/takelane.rs`, `ui/song/comp.rs` | hoch | - |
| Letzte Minuten Audio nachträglich sichern | ja, 60 Sekunden [F3] | nur alte Fassung belegt [L58] | da | Master, 1 bis 30 Minuten, `app/capture.rs` | mittel | - |
| MIDI nachträglich erfassen | ja, Score Log [F26] | nur alte Fassung belegt [L58] | da | `ui/capture.rs` | hoch | - |
| MIDI Keyboard direkt aufnehmen | ja [F38] | ja ° | teilweise | Direkt nimmt nur die Computer Tastatur auf (`ui/piano_roll/typing.rs`). Noten vom Keyboard landen nur im Ring für "MIDI erfassen" (`ui/shell.rs`, `sync_midi`) | hoch | mittel |
| Master in eine neue Spur aufnehmen (Resampling) | ja ° | ja, Bounce in Place [L17] | da | `ui/shell.rs`, `app/take_feed.rs` | niedrig | - |

### 2 Audio Bearbeitung

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Teilen, Trimmen, Radieren, Duplizieren | ja [F9] | ja [L46] | da | `ui/timeline/scissors.rs`, `ui/timeline/edit.rs`, `ui/timeline/eraser.rs` | hoch | - |
| Inhalt im Clip verschieben (Slip) | ja [F9] | ja ° | da | Strg+Alt und Ziehen, `ui/timeline/slip.rs` | mittel | - |
| Grid, Slip, Shuffle, Spot | teilweise, Raster und Slip [F9] | ja ° | da | `ui/timeline/editmode.rs` | mittel | - |
| Bereich über mehrere Spuren wählen, ohne vorher zu teilen | nicht gefunden | ja, Marquee [L46] | fehlt | Der Rahmen wählt nur ganze Clips, `ui/timeline/selection.rs` | mittel | mittel |
| Clip Gain | ja ° | ja [L37] | da | `ui/timeline/gain.rs` | hoch | - |
| Blenden mit Griffen | ja, auch die Form [F16] | ja ° | teilweise | Länge ja, Form nicht wählbar, `ui/timeline/fade.rs` | hoch | klein |
| Crossfade bei Überlappung | ja, auf Wunsch automatisch [F15] | ja ° | teilweise | Nur über das Clip Menü, `ui/timeline/split.rs` | hoch | klein |
| Clip umkehren (Reverse) | ja, je Clip [F5] | ja [L38] | fehlt | Kein Eintrag in `ui/timeline/split.rs` | mittel | mittel |
| Clip normalisieren | ja [F16] | ja, Peak oder LUFS [L37] | fehlt | Nur Clip Gain von Hand | mittel | klein |
| Clip Tonhöhe in Halbtönen | ja, je Clip [F5] | ja ° | fehlt | `model/clip.rs` kennt keine Tonhöhe, nur der Effekt "Pitch" für die ganze Spur | hoch | mittel |
| Clip ans Tempo anpassen | ja [F16] | ja [L7] | da | Zwei Verfahren, `ui/stretch_dialog.rs`, `ui/song/warp.rs` | hoch | - |
| Clip durch Ziehen am Rand dehnen | ja ° | ja ° | fehlt | Der Rand kürzt nur, `ui/timeline/edit.rs` | mittel | mittel |
| Warp Marker, einzelne Stellen im Clip verschieben | ja, NewTime ° | ja, Flex Time [L6] | fehlt | `model/warp.rs` kennt nur Original Tempo, Folgen und Qualität | hoch | groß |
| Transienten zeigen, teilen, aufs Raster ziehen | ja, Slicex [F22] | ja [L6] | da | Verschiebt die Teile, dehnt sie nicht, `ui/timeline/transients.rs` | mittel | - |
| Stille entfernen | nicht gefunden | ja [L36] | fehlt | Kein Code gefunden | mittel | klein |
| Clips zusammenfügen | ja, Consolidate [F9] | ja [L48] | fehlt | Kein Eintrag in `ui/timeline/split.rs` | mittel | mittel |
| Clip bei Wiedergabe verschieben, ohne Aussetzer | ja ° | ja ° | in Arbeit | Branch zu "Clip Verschieben" und Knacksern | hoch | mittel |

### 3 MIDI und Piano Roll

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Noten setzen, ziehen, Velocity Spur | ja [F8] | ja [L10] | da | `ui/piano_roll/view.rs` | hoch | - |
| Ton hören beim Setzen und Verschieben | ja ° | ja ° | fehlt | Live Noten sendet nur `ui/piano_roll/view/typing.rs`, die Maus nicht | hoch | klein |
| Ghost Notes | ja [F8] | nicht gefunden | da | Strg+Klick öffnet den anderen Clip, `ui/piano_roll/ghosts.rs` | mittel | - |
| Skala zeigen und Noten darauf einrasten | ja [F8] | ja [L10] | da | 7 Skalen und Aus, `ui/piano_roll/scale.rs`, `ui/piano_roll/lock.rs` | hoch | - |
| Skala aus der Tonart des Projekts übernehmen | ja, erkennt sie aus den Noten [F8] | ja ° | fehlt | `ui/piano_roll/view/header.rs` stellt Grundton und Skala getrennt | mittel | klein |
| Akkord Stempel | ja ° | ja, Chord Trigger [L51] | da | 30 Arten und leitereigen, `ui/piano_roll/stamp.rs` | hoch | - |
| Quantisieren mit Stärke und Swing | ja [F7] | ja [L11] | da | `ui/piano_roll/tools/quantize.rs` | hoch | - |
| Strum, Arpeggio, Legato, Humanisieren | ja [F36] [F7] | ja [L12] [L51] | da | `ui/piano_roll/tools` | mittel | - |
| Noten zerteilen (Chop, Hi Hat Rolls) | ja [F7] | ja, Note Repeat im Step Sequencer [L19] | fehlt | Kein Werkzeug in `ui/piano_roll/tools` | hoch | klein |
| Slide und Portamento Noten (808) | ja, nur eigene Instrumente [F7] | ja ° | fehlt | `Note` hat nur Beginn, Länge, Höhe, Velocity, `model/clip.rs` | hoch | mittel |
| Pan, Feinstimmung, Filter je Note | ja [F6] | teilweise ° | fehlt | Reiter sind da, aber gesperrt, `ui/piano_roll/lanes.rs` | mittel | mittel |
| Wahrscheinlichkeit je Note | ja ° | ja, je Step [L19] | fehlt | Reiter gesperrt, `ui/piano_roll/lanes.rs` | mittel | mittel |
| Pitchbend und Controller im Clip | ja ° | ja [L12] | fehlt | Live gehen sie ans Plugin (ADR 0060), `model/clip.rs` speichert sie nicht | mittel | mittel |
| Schritteingabe und Computer Tastatur als Klavier | ja ° | ja ° | da | `ui/piano_roll/step_input.rs`, `ui/keys_piano.rs` | mittel | - |
| Melodien und Akkordfolgen erzeugen | ja, Riff Machine, Chord Progression [F45] [F37] | ja, Session Players [L24] | fehlt | Nur Zufall im Arpeggio | niedrig | mittel |

### 4 Beat und Patterns

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Step Sequencer | ja [F6] | ja [L19] | teilweise | Fest 3 Klänge (Kick, Snare, Hat) und 16 Steps, `ui/step_grid.rs`, `engine/engine.rs` | hoch | groß |
| Beat im Song hören und exportieren | ja [F9] | ja [L18] | fehlt | Das Muster schweigt, sobald der Song Clips hat, und fehlt im Export (`engine/engine.rs`, `app/export/render.rs`). "Add to Song" ist ein Platzhalter | hoch | groß |
| Mehrere Patterns | ja [F6] | ja, Pattern Regionen [L18] | fehlt | `ui/beat/editor.rs` nennt den Grund, ADR 0016 wartet auf beide Personen | hoch | groß |
| Pattern Länge und eigene Länge je Zeile | ja, 1 bis 512 Steps [F6] | ja, je Zeile [L19] | fehlt | `STEPS = 16` in `engine/engine.rs` | hoch | mittel |
| Beat Seite mit Zeitleiste | ja, Playlist [F9] | ja ° | in Arbeit | Branch "Beat Seite mit Zeitleiste" | hoch | groß |
| Eigene Samples auf Beat Zeilen | ja [F6] | ja [L20] | fehlt | Feld zeigt "Kein Sample", `ui/pages/beat.rs` | hoch | mittel |
| Velocity je Step | ja [F6] | ja [L19] | fehlt | Steps sind nur an oder aus, `model/document.rs` | hoch | mittel |
| Swing im Beat | ja, gesamt und je Channel [F6] | ja [L11] | teilweise | Die Engine rechnet ihn, die Oberfläche hat nur einen Platzhalter, `ui/beat/editor.rs` | hoch | klein |
| Wahrscheinlichkeit und Wiederholung je Step | teilweise ° | ja, 1 bis 16 Wiederholungen [L19] | fehlt | Platzhalter, `ui/beat/editor.rs` | mittel | mittel |
| Jeden 2. oder 4. Step füllen, drehen, umkehren | ja [F6] | teilweise, Drehen [L19] | da | `ui/step_grid.rs` | mittel | - |
| Lautstärke, Pan, Mute je Beat Zeile | ja [F6] | ja ° | fehlt | Platzhalter, `ui/beat/editor.rs` | hoch | mittel |
| Genre Loops zum Start | ja, Loop Starter [F4] | ja, Apple Loops [L4] | fehlt | Es gibt keine mitgelieferten Klänge | mittel | groß |

### 5 Arrangement

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Zeitleiste mit Audio, MIDI und Automation | ja [F9] | ja [L46] | da | `ui/timeline/view.rs` | hoch | - |
| Clip loopen durch Ziehen | ja, Pattern Clips ° | ja [L47] | fehlt | `model/clip.rs` kennt keine Wiederholung, es bleibt Strg+D | hoch | mittel |
| Marker | ja [F9] | ja [L52] | da | `ui/timeline/markers.rs` | hoch | - |
| Abschnitte (Strophe, Refrain) als Block verschieben | nicht gefunden | ja [L52] | da | `ui/timeline/sectionedit.rs`, `model/arrange.rs` | hoch | - |
| Andere Fassungen des Songs | ja, Arrangements ° | ja, Projekt Alternativen [L14] | da | Scratch Pads, `ui/song/pads.rs` | mittel | - |
| Fassungen je Spur | nicht gefunden | ja [L15] | fehlt | Nur Takes | niedrig | mittel |
| Ordner Spuren und Gruppen zum Zuklappen | ja [F9] | ja, zwei Arten [L13] | fehlt | ADR 0052 ist ein Vorschlag, `model/track.rs` hat kein Eltern Feld | hoch | groß |
| Akkord Spur | ja, Chord Panel seit 2026 [F2] | ja [L23] | da | `ui/timeline/chordtrack.rs` | mittel | - |
| MIDI folgt der Akkord Spur | nicht gefunden | teilweise, Session Players [L23] | fehlt | ADR 0042 nennt es als Folge Arbeit | mittel | mittel |
| Übersicht über den ganzen Song | ja ° | ja ° | da | `ui/timeline/overview_strip.rs` | niedrig | - |
| Clip stumm schalten | ja ° | ja ° | fehlt | `model/clip.rs` hat kein Feld | mittel | klein |
| Spur einfrieren | nicht gefunden | ja [L16] | da | Auch mit Plugins, `app/freeze.rs` | mittel | - |
| Spur oder Clip in neue Audio Spur rendern | ja, Consolidate [F9] | ja [L17] | fehlt | Umweg über Export mit Stems oder Resampling | mittel | mittel |

### 6 Instrumente

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Eingebauter Synth mit einstellbarem Klang | ja, viele [F35] | ja, 28 Instrumente [L4] | in Arbeit | Heute ein fester Klang je MIDI Spur (`engine/notes.rs`), Branch "Klang der eingebauten Instrumente" | hoch | mittel |
| Sampler Spur | ja [F16] | ja, Quick Sampler [L21] | in Arbeit | Baustein `dsp/sampler.rs`, für MIDI Spuren nicht erreichbar, Branch "Sampler Spur" | hoch | mittel |
| Drum Sampler mit Pads | ja, FPC [F35] | ja, Drum Machine Designer [L20] | fehlt | Kein Code gefunden | hoch | groß |
| Choke Gruppen (Hi Hat zu stoppt offen) | ja, Cut Gruppen [F29] | ja ° | fehlt | Kein Code gefunden | hoch | klein |
| Loop zerschneiden und auf Tasten legen | ja, Slicex [F22] | ja, Slice Modus [L21] | fehlt | Teilen in der Zeitleiste geht, Tasten nicht | hoch | mittel |
| Mehrere Samples je Tonlage (Multisample) | ja, DirectWave [F35] | ja, Sampler [L21] | fehlt | Nur über Plugins | mittel | groß |
| 808 mit Gleiten | ja, Porta und Mono [F29] | ja ° | fehlt | Weder Mono Spiel noch Gleiten in `dsp/synth.rs` | hoch | mittel |
| Arpeggiator beim Spielen | ja [F29] | ja [L51] | fehlt | Baustein `dsp/arp.rs` ist da, nichts nutzt ihn. In der Piano Roll gibt es ihn als Werkzeug | niedrig | mittel |
| Große Synths (Wavetable, FM, Granular) | ja, Harmor, Sytrus [F35] | ja, Alchemy [L22] | fehlt | Freie Plugins wie Surge XT decken das ab | mittel | groß |
| Schlagzeuger und Begleiter | ja, Loop Starter [F4] | ja, Session Players [L24] | fehlt | BESTOF V4 | niedrig | groß |

### 7 Effekte

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| EQ mit Live Spektrum | ja, Parametric EQ 2 [F34] | ja ° | da | Dazu passiv, dynamisch und linearphasig, `ui/popup/eq_plot.rs` | hoch | - |
| Kompressor | ja [F34] | ja [L56] | da | Dazu vier alte Bauarten und einer für Stimme, `dsp/rack/vintage_comp.rs` | hoch | - |
| Sidechain, Bass weicht der Kick | ja [F12] [F44] | ja [L39] | in Arbeit | Engine und Host können es (ADR 0063), im Song fehlt die Wahl der Quelle. Vorschlag ändert `model` | hoch | mittel |
| Multiband Kompressor | ja, Maximus [F34] | ja, Multipressor [L56] | da | `dsp/rack/multiband.rs` | mittel | - |
| Gate und De Esser | ja ° | ja [L56] | da | `dsp/gate.rs`, `dsp/deesser.rs` | hoch | - |
| Hall | ja, auch Faltung [F34] | ja ° | da | Algorithmisch, Platte und berechnete Räume, `dsp/reverb.rs`, `dsp/rack/plate.rs`, `dsp/rack/room.rs` | hoch | - |
| Eigene Impulsantworten laden | ja, Convolver [F34] | ja, Space Designer ° | fehlt | `dsp/rack/room.rs` rechnet seine Räume selbst | niedrig | mittel |
| Delay | ja [F34] | ja, Delay Designer ° | da | Dazu ein Bandecho, `dsp/delay.rs`, `dsp/rack/tape_echo.rs` | hoch | - |
| Delay im Takt (1/4, 1/8 punktiert) | ja ° | ja ° | teilweise | `dsp/delay.rs` kann es (`set_sync`), das Fenster zeigt nur Millisekunden, `ui/fx_params.rs` | hoch | klein |
| Sättigung, Band, Verstärker, Pedal, Bitcrusher | ja [F34] | ja ° | da | 10 Effekte im Ordner Verzerrung, `ui/song/inserts.rs` | mittel | - |
| Chorus, Flanger, Phaser, Tremolo, Auto Filter | ja [F34] | ja ° | da | `dsp/chorus.rs`, `dsp/rack/tremolo.rs`, `dsp/rack/auto_filter.rs` | mittel | - |
| Stutter, Halftime, Tape Stop | ja, Gross Beat [F32] | ja, Beat Breaker [L2], Remix FX [L57] | fehlt | Kein Code gefunden | hoch | mittel |
| Rauschen, Brummen, Knackser entfernen | ja, Edison ° | teilweise ° | da | `dsp/denoise.rs`, `dsp/rack/hum_remover.rs`, `dsp/rack/declick.rs` | hoch | - |
| Hall aus einer Aufnahme entfernen | ja, Deverb [F5] | nicht gefunden | fehlt | NS Eins senkt Rauschen und Raum, entfernt Hall aber nicht | mittel | groß |
| Phase drehen, Mono hören, Pegel (Utility) | ja, in jeder Mixer Spur [F43] | ja, Gain [L54] | fehlt | `dsp/gain.rs` steht nicht in der Auswahl. Bei "S Breite" lässt sich nur die Breite senken | mittel | klein |
| Eigene Presets und ganze Effektketten | ja ° | ja, 4529 Einstellungen [L4] | da | 9 Werksketten, darunter "Rap", `ui/fx_presets.rs`, `ui/fx_chains.rs` | hoch | - |

### 8 Vocals und Tonhöhe

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Autotune in Echtzeit, hart oder natürlich | ja, Pitcher [F21] | ja, Pitch Correction ° | da | `dsp/rack/tuner.rs`, `ui/popup/tune_view.rs`, Verbesserungen laufen | hoch | - |
| Tonart selbst erkennen | nicht gefunden | nicht gefunden | da | `dsp/rack/tuner/key.rs` | hoch | - |
| Tune folgt einer Melodie aus MIDI | ja, Pitcher [F21] | nicht gefunden | da | `ui/tune_melody.rs`, ADR 0075 | mittel | - |
| Töne grafisch einzeln bearbeiten | ja, NewTone [F20] | ja, Flex Pitch [L6] | fehlt | Kein Editor, Tune arbeitet nur als Effekt | hoch | groß |
| Tonhöhe und Formant verschieben | ja, NewTone [F20] | ja, Vocal Transformer [L29] | da | `dsp/rack/pitch_shifter.rs` | hoch | - |
| Doppler für Stimmen | ja ° | ja ° | da | `dsp/rack/doubler.rs` | hoch | - |
| Harmonien, mehrere Stimmen nach Noten | ja, Pitcher vierstimmig [F21] | ja ° | fehlt | Doubler verstimmt nur, Pitch macht eine Stimme | mittel | groß |
| Vocoder | ja, Vocodex [F21] | ja, EVOC 20 [L59] | teilweise | Eigener Klang mit festem Akkord, spielt keine MIDI Noten, `dsp/rack/vocoder.rs` | niedrig | mittel |
| Atmer senken, Pegel der Stimme halten | nicht gefunden | nicht gefunden | da | "Atem" und "Rider", `dsp/rack/breath.rs`, `dsp/rack/rider.rs` | hoch | - |
| Ad Libs und Doppel an die Hauptstimme anpassen | nicht gefunden | teilweise, Groove Spur [L33] | fehlt | Kein Code gefunden | hoch | groß |
| Songtext neben der Spur | teilweise ° | ja, Notizen ° | fehlt | `model/project.rs` hat kein Feld für Text | mittel | klein |

### 9 Mixer und Routing

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Fader, Pan, Mute, Solo, Pegel | ja [F12] | ja [L4] | da | Unten und im Vollbild, `ui/mixer/view.rs`, `ui/mixer/full/view.rs` | hoch | - |
| Insert Plätze | ja, 10, neuer bis 25 [F12] | ja, 15 [L4] | da | 10, `model/track.rs` | hoch | - |
| Effekte umsortieren | ja ° | ja ° | da | Auf Spuren, `ui/mixer/full/insert_move.rs` | mittel | - |
| Effekte auf dem Master umsortieren | ja ° | ja ° | in Arbeit | Branch "Master Effekte umsortieren" | mittel | klein |
| Sends, vor oder nach dem Fader | ja [F12] | ja, 12 [L4] | da | 10 je Spur, `ui/popup/send.rs` | hoch | - |
| Busse und freier Ausgang | ja, jede Spur in jede [F12] | ja, 256 Busse [L4] | da | Ziel sind Bus Spuren, `ui/mixer/output.rs`. Im Inspektor des Vollbilds steht fest "Main" | hoch | - |
| VCA und Fader Gruppen | teilweise, Gruppen [F13] | ja [L40] | fehlt | Kein Code gefunden, ADR 0052 plant es für Ordner | mittel | groß |
| Automatischer Latenzausgleich | ja [F13] | ja [L27] | da | `engine/delay_comp.rs` | hoch | - |
| Latenz beim Einsingen niedrig halten | teilweise, Ausgleich umgehen [F12] | ja, Low Latency Mode [L27] | teilweise | Schalter "Live" je Effekt (ADR 0074), kein Schalter für alles | hoch | klein |
| Kanalzug mit Effekten als Preset | ja ° | ja [L4] | teilweise | Ketten nur mit eingebauten Effekten, ohne Plugins, Sends und Fader, `ui/fx_chains.rs` | mittel | mittel |
| Anzahl Spuren | 500 Mixer Spuren [F4] | je 1000 Audio und Instrument [L4] | da | 128, `engine/plan_mix.rs` | mittel | - |
| Rechnen auf mehreren Kernen | ja ° | ja ° | fehlt | Alles auf einem Thread, ADR 0053 Teil 2 ist ein Vorschlag | mittel | groß |

### 10 Automation

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Kurven zeichnen, mit Form | ja [F18] | ja [L30] | da | `ui/timeline/autolane.rs` | hoch | - |
| Alle Ziele: Pegel, Pan, Sends, Effekte, Plugins | ja [F18] | ja [L30] | da | `ui/timeline/lane_target.rs` | hoch | - |
| Aufnehmen mit Touch, Latch, Write | teilweise, Aufnahme von Reglern ° | ja [L30] | da | `ui/timeline/autorec/mod.rs` | mittel | - |
| Trim, vorhandene Kurve versetzen | nicht gefunden | ja, Trim und Relative [L30] | fehlt | `model/automation/mod.rs` kennt es nicht | niedrig | mittel |
| Automation im Clip, wandert mit | ja, Automation Clips [F18] | ja, Region [L30] | fehlt | Lanes gehören zur Spur. Verschobene Abschnitte nehmen sie mit | mittel | groß |
| LFO und Hüllkurve auf beliebige Regler | ja, Peak Controller [F19] | ja, Modulator [L51] | fehlt | LFO nur in einzelnen Effekten | mittel | groß |
| Regler am Keyboard zuweisen (MIDI Learn) | ja [F39] | ja ° | da | `ui/midi_learn/mod.rs` | mittel | - |
| Makro Regler | ja ° | ja, Smart Controls [L31] | fehlt | BESTOF V21 | mittel | groß |

### 11 Zeit und Tempo

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Metronom mit Lautstärke und Akzent | ja [F31] | ja [L26] | da | `ui/chrome/popup_view.rs` | hoch | - |
| BPM eintippen | ja ° | ja ° | in Arbeit | Heute nur Mausrad (`ui/chrome/transport_bar.rs`) und Tempo Spur, Branch "BPM eintippen" | hoch | klein |
| Tempo klopfen (Tap) | ja [F31] | ja ° | fehlt | Kein Code gefunden | mittel | klein |
| Tempo aus Audio erkennen | ja [F16] | ja, Smart Tempo [L7] | da | `ui/bpm_dialog.rs`, `analysis/beats.rs`. Das Popup "Auto BPM" sagt veraltet "Noch ohne Erkennung" | hoch | - |
| Loops beim Import ans Tempo anpassen | ja ° | ja ° | da | `ui/song/warp.rs` | hoch | - |
| Aufnahme auf den Takt ausrichten | teilweise ° | ja, Align Bars [L7] | da | Ein Versatz je Clip, `ui/song/align.rs` | hoch | - |
| Tempo Spur mit Rampen | ja [F18] | ja ° | da | `ui/timeline/tempolane.rs` | niedrig | - |
| Taktart Wechsel | ja [F9] | ja ° | da | `ui/timeline/tempolane.rs` | niedrig | - |
| Audio läuft bei Tempo Wechsel mit | ja [F16] | ja [L7] | teilweise | Der Beginn bleibt am Takt, das Material behält seine Geschwindigkeit, bis man neu anpasst, `ui/song/retime.rs` | mittel | mittel |
| Groove Vorlagen aus einem Clip | teilweise ° | ja [L34] | fehlt | BESTOF V11 | mittel | mittel |
| Ganzen Song schneller oder tiefer (Varispeed) | nicht gefunden | ja [L35] | fehlt | Kein Code gefunden | niedrig | mittel |

### 12 Stems Trennung und KI Helfer

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Song in Stimme, Drums, Bass, Rest trennen | ja, 4 oder 6 Teile [F14] [F21] | ja, 6 Teile [L9] | fehlt | BESTOF V35 | mittel | groß |
| Drums in Einzelteile trennen | nicht gefunden | ja, seit 13 [L1] | fehlt | Kein Code gefunden | niedrig | groß |
| Akkorde und Tonart aus Audio erkennen | teilweise, Edition 2026 aus Noten [F2] | ja, Chord ID ° | da | `analysis/chords.rs`, `ui/chords_view.rs` | mittel | - |
| Audio zu MIDI | ja, Edison [F33] | ja, Flex Pitch [L28] | fehlt | BESTOF V36 | mittel | groß |
| Drum Aufnahme durch Samples ersetzen | teilweise ° | ja [L53] | fehlt | Transienten sind da, der Schritt zu MIDI fehlt | niedrig | mittel |
| Assistent, der das Projekt bedient | ja, Gopher [F2] | ja, Beta im Abo [L1] | fehlt | Bewusst nicht, siehe unten | niedrig | groß |

### 13 Sounds und Browser

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Dateien suchen und in den Song ziehen | ja [F23] | ja [L5] | da | Filter über den Namen, `ui/browser/mod.rs`, `ui/browser/tree.rs` | hoch | - |
| Sounds im Browser vorhören | ja ° | ja ° | fehlt | `ui/browser/mod.rs` listet nur und spielt nichts | hoch | mittel |
| Vorhören im Tempo und in der Tonart des Projekts | teilweise ° | ja ° | fehlt | Setzt das Vorhören voraus | mittel | mittel |
| Mitgelieferte Klänge | ja, über 200 neue FLEX Presets in 2026 [F2] | ja, 5953 Patches, 13552 Loops [L4] | fehlt | Nur drei berechnete Drums, `dsp/samples.rs` | hoch | groß |
| Ordner als Favoriten | teilweise, einzelne Dateien [F23] | ja ° | da | `ui/browser/favorites.rs` | mittel | - |
| Einzelne Sounds merken, Tags | ja [F23] | ja, Filter [L5] | fehlt | Nur Ordner | mittel | mittel |
| Tempo und Tonart je Datei anzeigen | teilweise ° | ja ° | fehlt | Erkennung liegt in `analysis/lib.rs`, der Browser nutzt sie nicht | mittel | mittel |
| Ähnliche Sounds finden | ja, in FL Cloud [F23] | ja, Find Similar [L5] | fehlt | Kein Code gefunden | niedrig | groß |
| Stems und Ordner gemeinsam ablegen | teilweise ° | ja ° | in Arbeit | Branch "Stems und Ordner Ablage" | hoch | mittel |

### 14 Mastering

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Limiter und Maximizer | ja [F34] | ja [L56] | da | Dazu ein fester Begrenzer am Ausgang, `dsp/rack/maximizer.rs`, `engine/engine.rs` | hoch | - |
| Lautheit in LUFS und True Peak | teilweise, BS.1770 [F24] | ja [L41] | da | `ui/metering_view.rs`, die Hilfslinie steht fest auf -23 LUFS | hoch | - |
| Lautheit mit Ziel, Verlauf und Messung des ganzen Songs | teilweise, beim Mastern [F42] | teilweise ° | in Arbeit | Branch "Loudness Messer" | hoch | mittel |
| Mastering per Knopf | ja, in der Cloud [F42] | ja, Mastering Assistant [L44] | teilweise | Feste Werkskette "Mastering" ohne Analyse, `ui/fx_chains/factory.rs` | mittel | groß |
| Korrelation, Mono Prüfung | ja, Vectorscope [F24] | ja [L42] | fehlt | Kein Messer in `ui/metering_view.rs` | mittel | klein |
| Spektrum des Masters | ja [F24] | ja [L41] | teilweise | Nur im Fenster eines EQ auf dem Master, `app/spectrum_port.rs` | mittel | klein |
| Referenz Song zum Vergleich, gleich laut | teilweise, "Reference" beim Mastern [F42] | nicht gefunden | fehlt | Kein Code gefunden | mittel | mittel |
| Album mit mehreren Songs | nicht gefunden | nicht gefunden | fehlt | BESTOF V37 | niedrig | groß |

### 15 Export

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| WAV, 16 bis 32 Bit, mit Dither | ja [F17] | ja [L43] | da | 44,1, 48 und 96 kHz, `app/export/mod.rs` | hoch | - |
| FLAC | ja [F41] | nein, dafür Apple Lossless [L4] | da | `io/flac.rs` | mittel | - |
| MP3 | ja [F17] | ja [L43] | in Arbeit | Über installiertes lame oder ffmpeg, Branch "MP3 Export" | hoch | klein |
| OGG oder AAC | ja, OGG und M4A [F41] | ja, AAC [L4] | fehlt | TECHSTACK lässt den Encoder offen | niedrig | mittel |
| Stems, eine Datei je Spur | ja [F17] | ja ° | da | `app/export/render.rs` | hoch | - |
| Nur den Loop Bereich | ja ° | ja [L43] | da | `ui/export_dialog.rs` | mittel | - |
| Beim Export normalisieren | nicht gefunden | ja [L43] | fehlt | Nicht in `ui/song/export.rs` | mittel | klein |
| Titel, Künstler, Cover in der Datei | teilweise ° | ja ° | fehlt | Nicht in `ui/song/export.rs` | niedrig | klein |
| MIDI Datei | ja [F17] | ja [L4] | da | Lesen und Schreiben, `io/midifile.rs` | mittel | - |
| Plugins im Export | ja ° | ja ° | da | `app/export/port.rs`. ADR 0054 sagt noch das Gegenteil | hoch | - |

### 16 Projekt und Zusammenarbeit

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Speichern, Öffnen, zuletzt geöffnet | ja [F28] | ja [L49] | da | `ui/shell/project.rs`, `app/project_store.rs` | hoch | - |
| Automatisch sichern, nach Absturz anbieten | ja, alle 5, 10 oder 15 Minuten [F25] | ja, bis 10 Sicherungen beim Speichern [L14] | da | Alle 5 Minuten, 20 Stände, `app/backup.rs` | hoch | - |
| Sicherung aus einer Liste zurückholen | ja [F25] | ja [L14] | teilweise | Dateien liegen in `Backup/`, man öffnet sie von Hand, `app/backup.rs` | mittel | klein |
| Projekt Vorlagen | ja [F28] | ja [L49] | fehlt | Nur leer oder Demo, `ui/song/demo.rs` | hoch | klein |
| Alles im Projekt Ordner sammeln | ja, Zip [F28] | ja ° | teilweise | Projekt Ordner mit `Audio Files`, `app/project_dirs.rs`, kein Archiv | mittel | mittel |
| Verlorene Dateien neu verbinden | teilweise, Suchordner ° | ja ° | fehlt | Der Clip meldet "Datei fehlt" (`ui/timeline/loading.rs`), einen Dialog gibt es nicht | mittel | mittel |
| Austausch mit anderen DAWs | teilweise, MIDI [F17] | ja, AAF, XML, MusicXML [L4] | teilweise | MIDI und Stems, kein DAWproject | niedrig | groß |
| Sicherung in der Cloud | ja, 500 MB frei [F2] | nicht gefunden | fehlt | Bewusst nicht | niedrig | groß |
| Notizen zum Projekt | ja ° | ja ° | fehlt | Kein Feld in `model/project.rs` | niedrig | klein |

### 17 Live Spiel

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Clips starten im Raster (Session View) | ja, Performance Mode [F10] | ja, Live Loops [L18] | fehlt | Reiter "Clips" ist ein Platzhalter, `ui/beat/editor.rs` | niedrig | groß |
| Auftritt ins Arrangement aufnehmen | ja [F10] | ja [L18] | fehlt | Setzt das Raster voraus | niedrig | groß |
| Instrument live spielen, über MIDI | ja [F38] | ja ° | da | Ein Eingang, `app/midi_input.rs`, `ui/live_route.rs` | mittel | - |
| Effekte spielen wie ein DJ | ja, Gross Beat [F32] | ja, Remix FX [L57] | fehlt | Kein Code gefunden | niedrig | mittel |
| Tempo mit anderen Programmen teilen | ja, MIDI Clock [F30] | ja, Ableton Link [L45] | fehlt | BESTOF V12 | niedrig | groß |
| Fernbedienung per Tablet | ja ° | ja, Sidecar [L1] | fehlt | Kein Code gefunden | niedrig | groß |

### 18 Plugins

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Fremde Plugins laden | VST, VST3, CLAP [F41] | Audio Units [L55] | da | CLAP, LV2, VST3, `plugins/plugin_host.rs` | hoch | - |
| Windows Plugins | ja, läuft unter Windows | nein | teilweise | yabridge ist laut TECHSTACK der Weg, dafür gibt es weder Hilfe in der Oberfläche noch einen Test | hoch | mittel |
| Absturz reißt die DAW nicht mit | teilweise, "bridged" ° | ja ° | da | Eigener Prozess je Plugin, "Neu laden", `ui/popup/effect_plugin.rs` | hoch | - |
| Eigenes Fenster des Plugins | ja ° | ja ° | da | `plugins/x11.rs`, `plugins/lv2_ui.rs` | hoch | - |
| Presets der Plugins | ja ° | ja ° | da | `plugins/preset_files.rs` | mittel | - |
| Mehrere Ausgänge eines Plugins | ja ° | ja ° | in Arbeit | Engine und Host können es (ADR 0063), die Wahl der Zielspur kommt mit den Kabeln | mittel | mittel |
| Suchordner, gesperrte Plugins freigeben | ja [F27] | ja, Plug-in Manager [L55] | da | `ui/settings_view.rs` | mittel | - |
| Plugins als Favoriten | ja ° | ja ° | fehlt | Ordner je Hersteller und Suche, `ui/song/effect_folders.rs` | niedrig | klein |
| Ketten verschachteln, parallel führen | ja, Patcher ° | teilweise ° | fehlt | Parallel nur über Busse und Mix Regler | niedrig | groß |

### 19 Bedienung

| Funktion | FL Studio | Logic Pro | Arpeo | Beleg oder Anmerkung | Wichtig | Aufwand |
| --- | --- | --- | --- | --- | --- | --- |
| Undo mit Verlauf als Liste | ja [F46] | ja [L50] | da | `ui/history_panel.rs` | hoch | - |
| Werte fremder Plugins im Undo | ja, einschaltbar [F25] | ja, einschaltbar [L50] | fehlt | `ui/popup/effect_plugin.rs` schreibt: gehen nicht ins Undo | mittel | mittel |
| Befehlspalette | nicht gefunden | teilweise ° | da | `ui/palette.rs` | mittel | - |
| Tastenkürzel ansehen | ja ° | ja [L32] | da | F1, `ui/shortcuts_view.rs` | mittel | - |
| Tastenkürzel ändern | teilweise ° | ja, ganze Sätze [L32] | fehlt | Fest im Code, `ui/shortcuts.rs` | mittel | mittel |
| Helles und dunkles Theme | ja ° | ja ° | da | `ui/theme.rs` | niedrig | - |
| Größe der Oberfläche einstellen | ja ° | teilweise ° | fehlt | Nicht in `ui/settings.rs` | mittel | mittel |
| Hilfe im Programm, erste Schritte | ja, Gopher [F4] | ja ° | fehlt | Nur die Liste der Kürzel | mittel | mittel |
| Alles in einer Sprache | ja ° | ja ° | teilweise | Menüs und Beat Seite englisch, der Rest deutsch, `ui/chrome/menu.rs` | niedrig | klein |
| Eigene Skripte und Makros | ja, Python [F40] | ja, Scripter [L51] | fehlt | Kein Code gefunden | niedrig | groß |

## Was wir machen sollten

Drei Stufen, darin nach Nutzen geordnet. "Zustimmung" heißt, dass sich `model` oder `protocol` ändert und beide Personen zustimmen müssen. Wo noch kein Entwurf vorliegt, ist die Angabe eine Einschätzung.

### Jetzt: ein ganzer Song aus Beat und Stimme

| Nr | Was | Nutzen | Aufwand | Zustimmung |
| --- | --- | --- | --- | --- |
| 1 | Patterns im Projekt, mit eigenen Samples, Velocity, Länge und Swing (ADR 0016) | Der Beat landet im Song und im Export, ohne das bleibt Arpeo ein Aufnahmegerät | groß | ja, `model` und `protocol` |
| 2 | Sampler Spur und Klang der eingebauten Instrumente abschließen | Eigene 808 und Melodien ohne fremdes Plugin | mittel | ja, beide Branches ändern `model` |
| 3 | Sidechain für Plugins und eigene Dynamik abschließen | Die Kick setzt sich gegen den Bass durch | mittel | ja, `model` (Vorschlag ADR 0064 im Branch) |
| 4 | Knackser, Clip Verschieben, Stems Ablage, MP3, BPM eintippen, Loudness, Master umsortieren, Tune abschließen | Alles schon begonnen, der Song läuft sauber und lässt sich verschicken | klein bis mittel | nein |
| 5 | Vorhören im Browser | Sounds finden, ohne jeden erst in den Song zu ziehen | mittel | voraussichtlich nein |
| 6 | Ton beim Setzen und Verschieben von Noten | Melodien nach Gehör bauen, der Weg für Live Noten ist da | klein | nein |
| 7 | MIDI Keyboard direkt in den Clip aufnehmen | Einspielen wie gewohnt, statt hinterher zu erfassen | mittel | nein |
| 8 | Delay im Takt | Vocal Delays sitzen sofort, der Baustein kann es schon | klein | nein |
| 9 | Clips loopen durch Ziehen | Aus vier Takten wird eine Strophe | mittel | ja, `model` |
| 10 | Projekt Vorlagen, zuerst "Rap" und "Pop" | Spuren, Ketten und Busse stehen beim Start bereit | klein | nein |
| 11 | Noten zerteilen | Hi Hat Rolls mit einem Griff | klein | nein |

### Danach: schneller arbeiten und besser klingen

| Nr | Was | Nutzen | Aufwand | Zustimmung |
| --- | --- | --- | --- | --- |
| 12 | Kleines Paket mitgelieferter Sounds, eigene oder frei lizenzierte | Wer startet, hat sofort Kick, Snare, Hats und 808 | groß, vor allem Inhalt und Recht | nein |
| 13 | Drum Pads mit Choke Gruppen und Loops auf Tasten legen | Samples zerschneiden und neu spielen | groß | ja, `model` |
| 14 | Eigener Eingang je Spur | Stimme und Instrument zugleich aufnehmen | mittel | voraussichtlich nein, das Feld `Track::input` gibt es schon |
| 15 | Tonhöhe je Clip und Umkehren | Samples in die Tonart bringen, Übergänge bauen | mittel | ja, `model` |
| 16 | Slide Noten, Pan und Feinstimmung je Note | Gleitende 808 | mittel | ja, `model`, zusammen mit Nummer 1 beschließen |
| 17 | Ordner Spuren (ADR 0052) | Lead, Doppel und Ad Libs als eine Zeile mit einem Fader | groß | ja, `model` und `protocol` |
| 18 | Töne der Stimme grafisch bearbeiten | Einen schiefen Ton retten, ohne neu aufzunehmen | groß | ja, `model` |
| 19 | Automatische Crossfades, Form der Blenden, Normalisieren, Stille entfernen, Clips verbinden | Schnitte ohne Knackser und weniger Handarbeit | mittel | nein, nur Verbinden ist zu prüfen |
| 20 | Stutter, Halftime und Tape Stop als Effekt | Typische Effekte für Rap und Übergänge | mittel | nein |
| 21 | Utility Effekt mit Phase, Mono und Pegel, dazu Korrelation und Spektrum am Master | Der Mix hält auch auf dem Telefon | klein | nein |
| 22 | Ein Schalter für niedrige Latenz beim Einsingen | Ohne Verzögerung mithören, ohne Effekte einzeln umzustellen | klein | voraussichtlich nein |
| 23 | Verlorene Dateien verbinden, Projekt als Archiv, Sicherungen als Liste | Kein Projekt geht beim Umzug kaputt | mittel | nein |
| 24 | Tastenkürzel ändern, Größe der Oberfläche, Tempo klopfen | Bedienung nach Gewohnheit | mittel | nein |

### Später: große Themen

| Nr | Was | Nutzen | Aufwand | Zustimmung |
| --- | --- | --- | --- | --- |
| 25 | Rechnen auf mehreren Kernen (ADR 0053 Teil 2) | Große Songs mit vielen Plugins ohne Einfrieren, bei Aussetzern vorziehen | groß | ja, laut ADR beide Personen |
| 26 | Warp Marker und Groove Vorlagen | Freie Aufnahmen genau ins Raster, Gefühl aus einem Loop übernehmen | groß | ja, `model` |
| 27 | Ad Libs und Doppel an die Hauptstimme anpassen | Gestapelte Stimmen klingen wie eine | groß | nein, wenn eine neue Datei entsteht |
| 28 | Stems trennen, lokal und ohne Netz | Remixe und Übungsspuren aus fertigen Songs | groß | nein, aber neue Abhängigkeit und Modell mit passender Lizenz |
| 29 | Makro Regler und LFO auf beliebige Ziele | Klang bewegen, ohne Kurven zu zeichnen | groß | ja, `model` |
| 30 | Audio zu MIDI | Gesummte Melodie wird zum Instrument | groß | nein |
| 31 | Session View | Ideen und Auftritte im Raster | groß | ja, `model` und `protocol` |
| 32 | DAWproject | Austausch mit Studio One und Bitwig, die Crate ist Kandidat in TECHSTACK | groß | nein |

## Bewusst nicht

* **Windows und macOS.** Linux zuerst, siehe [TECHSTACK.md](TECHSTACK.md). Audio Units entfallen damit
* **Cloud als Pflicht, Anmeldung, Abo, Laden für Sounds.** BESTOF schließt es aus. Ein Projekt Ordner lässt sich mit jedem eigenen Werkzeug sichern
* **Assistent, der das Projekt bedient.** Bei Logic Pro braucht er ein Abo und ein Apple Konto ([L1]). Höchstens später, lokal und abschaltbar
* **Bibliotheken unter GPL**, etwa Rubber Band und aubio, solange die Lizenz von rustdaw offen ist. Zeit Dehnung und Tempo Erkennung sind deshalb selbst gebaut
* **Zwanzig eigene Synthesizer.** Ein guter Synth, ein Sampler und Drum Pads reichen, den Rest laden wir als Plugin
* **Sounds, Presets oder Aussehen der Vorbilder.** Nur eigene oder frei lizenzierte Inhalte, siehe BESTOF, Rechtliches und Fairness
* **Surround und Dolby Atmos, Notensatz, Video.** Für einen Rap oder Pop Song unwichtig, großer Aufwand
* **Zufalls Generatoren und Begleiter vor den Grundlagen.** Erst Patterns und Sampler, dann BESTOF V4

## Beim Prüfen aufgefallen

Kleine Widersprüche zwischen Code, Oberfläche und Dokumenten, hier nicht geändert:

* Das Popup "Auto BPM" sagt "Noch ohne Erkennung, nur Anzeige.", obwohl die Erkennung läuft (`ui/chrome/popup_view.rs`)
* Der Inspektor im Vollbild Mixer zeigt als Ausgang fest "Main", auch wenn die Spur auf einen Bus geht (`ui/mixer/full/inspector.rs`)
* ADR 0054 sagt, fremde Plugins würden offline nicht gerendert. `app/export/port.rs` rendert sie
* [ROADMAP.md](ROADMAP.md) hat viele offene Häkchen bei Dingen, die da sind, etwa Metronom, Takes, Automation, Freeze und Latenzausgleich
* Der Index in [decisions/README.md](../decisions/README.md) endet bei 0057, Dateien gibt es bis 0075

## Quellen

Abgefragt am 25.12.2026 über die Websuche. Die Seiten der Hersteller ließen sich aus der Arbeitsumgebung nicht direkt öffnen, gelesen wurden Auszüge aus der Suche. Die Handbuchseiten tragen meist kein Datum, einige beschreiben ältere Versionen.

### FL Studio

* F1: [FL Studio 2026.1.2, Ankündigung im Forum des Herstellers, 20.07.2026](https://forum.image-line.com/viewtopic.php?p=2067080)
* F2: [ProSoundWeb zu FL Studio 2026, Juli 2026 (Zweitquelle)](https://www.prosoundweb.com/new-fl-studio-2026-digital-audio-workstation-now-available/)
* F3: [KnowsAudio zum Audio Logger in 2026 Beta 2 (Zweitquelle)](https://www.knowsaudio.com/fl-studio-2026-beta-2-introduces-always-on-audio-logger/)
* F4: [Neuigkeiten FL Studio 2025.2](https://www.image-line.com/news/fl-studio-2025-2)
* F5: [FL Studio 2025, Ankündigung im Forum des Herstellers, 09.07.2025](https://forum.image-line.com/viewtopic.php?t=334852)
* F6: [Handbuch, Channel Rack](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/channelrack.htm)
* F7: [Handbuch, Piano Roll Menü](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_menu.htm)
* F8: [Handbuch, Piano Roll](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll.htm)
* F9: [Handbuch, Playlist](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/playlist.htm)
* F10: [Handbuch, Performance Mode](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/playlist_performance.htm)
* F11: [Handbuch, Audio aufnehmen](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/recording_audio.htm)
* F12: [Handbuch, Mixer](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer.htm)
* F13: [Handbuch, Mixer Menü](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_mixermenu.htm)
* F14: [Handbuch, Stem Separation](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/playlist_stemseparation.htm)
* F15: [Handbuch, Audio Clips](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/playlist_audioclip.htm)
* F16: [Handbuch, Sampler Channel](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/chansettings_sampler.htm)
* F17: [Handbuch, Export](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/fformats_save_export.htm)
* F18: [Handbuch, Automation Clips](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/playlist_automationclip.htm)
* F19: [Handbuch, Peak Controller](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Fruity%20Peak%20Controller.htm)
* F20: [Handbuch, NewTone](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Newtone.htm)
* F21: [Editionen im Vergleich](https://www.image-line.com/fl-studio/editions)
* F22: [Handbuch, Slicex](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Slicex.htm)
* F23: [Handbuch, Browser](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/browser.htm)
* F24: [Handbuch, Wave Candy](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Wave%20Candy.htm)
* F25: [Handbuch, allgemeine Einstellungen mit Sicherung und Undo](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/envsettings_general.htm)
* F26: [Handbuch, Menü Tools](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/menu_tools.htm)
* F27: [Handbuch, Plugin Formate](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins_supported.htm)
* F28: [Handbuch, Menü File](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/menu_file.htm)
* F29: [Handbuch, Channel Settings](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/chansettings_misc.htm)
* F30: [Handbuch, MIDI Einstellungen](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/envsettings_midi.htm)
* F31: [Handbuch, Toolbar](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/toolbar_panels.htm)
* F32: [Produktseite Gross Beat](https://www.image-line.com/fl-studio/plugins/gross-beat)
* F33: [Handbuch, Edison Menü](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Edison_3.htm)
* F34: [Handbuch, Liste der Effekte](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/effects_plugins.htm)
* F35: [Handbuch, Liste der Instrumente](https://image-line.com/support/flstudio_online_manual/html/generator_plugins.htm)
* F36: [Handbuch, Strum](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_strum.htm)
* F37: [Handbuch, Chord Progression](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_chordprogression.htm)
* F38: [Handbuch, Noten aufnehmen](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/recording_scores.htm)
* F39: [Handbuch, Controller verbinden](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/automation_linking.htm)
* F40: [Handbuch, MIDI Scripting](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/midi_scripting.htm)
* F41: [Produktseite FL Studio](https://www.image-line.com/fl-studio)
* F42: [Neuigkeiten FL Studio 21.2 mit Mastering](https://www.image-line.com/fl-studio-news/fl-studio-21-2-whats-new)
* F43: [Handbuch, Effekte je Mixer Spur](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_trackprops.htm)
* F44: [Handbuch, Fruity Limiter](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Fruity%20Limiter.htm)
* F45: [Handbuch, Riff Machine](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_riff.htm)
* F46: [Handbuch, Menü Edit](https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/menu_edit.htm)

### Logic Pro

* L1: [Versionshinweise Logic Pro für Mac, 13.0 und 13.0.1](https://support.apple.com/en-us/109503)
* L2: [Versionshinweise Logic Pro 12, bis 12.4](https://support.apple.com/en-ae/149604)
* L3: [MacRumors zum Start von 13.0, 05.11.2026 (Zweitquelle)](https://macrumors.com/2026/11/05/apples-creator-studio-updates-start-rolling-out)
* L4: [Technische Daten Logic Pro](https://support.apple.com/en-us/111899)
* L5: [Handbuch, Neues in 13](https://support.apple.com/guide/logicpro/whats-new-in-logic-pro-13-lgcp4a62a494/mac)
* L6: [Handbuch, Flex Time und Flex Pitch](https://support.apple.com/guide/logicpro/flex-time-and-pitch-overview-lgcp15968647/mac)
* L7: [Handbuch, Flex Time Algorithmen](https://support.apple.com/guide/logicpro/flex-time-algorithms-and-parameters-lgcpa77a4a3f/mac)
* L8: [Handbuch, Comps](https://support.apple.com/guide/logicpro/create-and-save-comps-lgcpb193382e/mac)
* L9: [Handbuch, Stem Splitter](https://support.apple.com/guide/logicpro/extract-vocal-instrumental-stems-stem-lgcp61bae908/mac)
* L10: [Handbuch, Tonhöhe quantisieren](https://support.apple.com/guide/logicpro/quantize-the-pitch-of-notes-lgcpf4f544d2/mac)
* L11: [Handbuch, Timing quantisieren](https://support.apple.com/en-mo/guide/logicpro/lgcpfa6e7f80/10.7/mac/11.0)
* L12: [Handbuch, MIDI Transform](https://support.apple.com/guide/logicpro/midi-transform-window-overview-lgcp2158341a/mac)
* L13: [Handbuch, Track Stacks](https://support.apple.com/guide/logicpro/track-stacks-overview-lgcp9bc4b63d/mac)
* L14: [Handbuch, Projekt Alternativen und Sicherungen](https://support.apple.com/guide/logicpro/use-project-alternatives-and-backups-lgcpa158ef77/mac)
* L15: [Spur Alternativen](https://support.apple.com/en-us/101922)
* L16: [Handbuch, Freeze](https://support.apple.com/guide/logicpro/freeze-tracks-lgcpf1cbfd51/mac)
* L17: [Handbuch, Bounce in Place](https://support.apple.com/guide/logicpro/bounce-in-place-overview-lgcpe2a9f868/mac)
* L18: [Live Loops](https://support.apple.com/en-us/102113)
* L19: [Handbuch, Step Sequencer Einstellungen](https://support.apple.com/guide/logicpro/step-sequencer-inspector-lgcp8efada20/mac)
* L20: [Handbuch, Drum Machine Designer](https://support.apple.com/guide/logicpro/drum-machine-designer-interface-lgcp2bed48e3/mac)
* L21: [Quick Sampler](https://support.apple.com/en-us/102041)
* L22: [Handbuch, Alchemy](https://support.apple.com/en-gb/guide/logicpro/lgsiba1e6194/10.7/mac/11.0)
* L23: [Handbuch, Akkorde](https://support.apple.com/guide/logicpro/chords-overview-lgcp2633963f/mac)
* L24: [Handbuch, Session Players](https://support.apple.com/guide/logicpro/session-players-overview-lgcpbf624405/mac)
* L25: [Handbuch, Punch In und Out](https://support.apple.com/guide/logicpro/punch-in-and-out-of-audio-recordings-lgcpb19bfd0d/mac)
* L26: [Handbuch, Aufnahme Einstellungen](https://support.apple.com/guide/logicpro/recording-settings-lgcpbc10f1ea/mac)
* L27: [Handbuch, Plugin Latenz und Low Latency Mode](https://support.apple.com/guide/logicpro/work-with-plug-in-latencies-lgcpe11997ba/mac)
* L28: [Handbuch, MIDI aus Audio](https://support.apple.com/guide/logicpro/create-midi-from-audio-recordings-lgcpe2fd1b83/mac)
* L29: [Handbuch, Vocal Transformer](https://support.apple.com/guide/logicpro/vocal-transformer-overview-lgcef2835aea/mac)
* L30: [Handbuch, Automation Modi](https://support.apple.com/guide/logicpro/choose-automation-modes-lgcpb1a6ab26/mac)
* L31: [Handbuch, Smart Controls](https://support.apple.com/guide/logicpro/smart-controls-overview-lgcp7e59f24b/mac)
* L32: [Handbuch, Tastenkürzel](https://support.apple.com/guide/logicpro/key-commands-overview-lgcp32e85cd9/10.7/mac/11.0)
* L33: [Handbuch, Groove Spur](https://support.apple.com/guide/logicpro/control-timing-with-the-groove-track-lgcp9a69ce11/mac)
* L34: [Handbuch, Groove Vorlagen](https://support.apple.com/guide/logicpro/create-groove-templates-lgcp3fe6a76e/mac)
* L35: [Handbuch, Varispeed](https://support.apple.com/guide/logicpro/varispeed-alter-speed-pitch-audio-lgcp1cc678a7/mac)
* L36: [Handbuch, Stille entfernen](https://support.apple.com/guide/logicpro/lgcp86ee7672/mac)
* L37: [Handbuch, Regionen normalisieren](https://support.apple.com/guide/logicpro/normalize-audio-regions-in-the-tracks-area-lgcp663fdd13/mac)
* L38: [Handbuch, Regionen umkehren](https://support.apple.com/guide/logicpro/reverse-audio-regions-lgcp99b0012e/mac)
* L39: [Handbuch, Side Chain](https://support.apple.com/guide/logicpro/compressor-side-chain-parameters-lgce0b2501de/mac)
* L40: [Handbuch, VCA Gruppen](https://support.apple.com/guide/logicpro/use-vca-groups-lgcp4d50f425/mac)
* L41: [Handbuch, MultiMeter](https://support.apple.com/guide/logicpro/multimeter-overview-lgcef24f4a02/mac)
* L42: [Handbuch, Korrelation](https://support.apple.com/guide/logicpro/correlation-meter-lgcef24f45d0/mac)
* L43: [Handbuch, Bounce](https://support.apple.com/guide/logicpro/bounce-a-project-to-an-audio-file-lgcp785a41c3/mac)
* L44: [Mastering Assistant](https://support.apple.com/en-us/108294)
* L45: [Handbuch, Ableton Link](https://support.apple.com/guide/logicpro/ableton-link-in-logic-pro-for-mac-lgcp528602e4/mac)
* L46: [Handbuch, Teile von Regionen wählen](https://support.apple.com/guide/logicpro/select-parts-of-regions-lgcpf7c0ae21/mac)
* L47: [Handbuch, Regionen loopen](https://support.apple.com/guide/logicpro/loop-regions-lgcpf7c0e0db/10.7/mac/11.0)
* L48: [Handbuch, Regionen verbinden](https://support.apple.com/guide/logicpro/join-regions-lgcpaa45acde/mac)
* L49: [Handbuch, Projekte und Vorlagen](https://support.apple.com/guide/logicpro/save-projects-lgcpce128e82/mac)
* L50: [Handbuch, Undo Verlauf](https://support.apple.com/guide/logicpro/undo-and-redo-edits-lgcp1dbd67ab/mac)
* L51: [Handbuch, MIDI Plugins](https://support.apple.com/guide/logicpro/use-midi-plug-ins-lgcef1c11e8f/mac)
* L52: [Handbuch, Arrangement Marker](https://support.apple.com/guide/logicpro/edit-arrangement-markers-lgcpf7c0a3d7/mac)
* L53: [Handbuch, Drum Spur ersetzen](https://support.apple.com/guide/logicpro/replace-or-double-drum-sounds-lgcpc6df7141/mac)
* L54: [Handbuch, Gain Plugin](https://support.apple.com/en-gb/guide/logicpro/lgcef2d8c650/mac)
* L55: [Handbuch, Audio Units](https://support.apple.com/guide/logicpro/work-with-audio-units-in-logic-pro-for-mac-lgcp22a0dab0/mac)
* L56: [Handbuch, Dynamik Effekte](https://support.apple.com/guide/logicpro/dynamics-processors-overview-lgcef1bee254/mac)
* L57: [Handbuch, Remix FX](https://support.apple.com/guide/logicpro/remix-fx-lgcpe9906785/mac)
* L58: [Handbuch, gespieltes nachträglich erfassen (alte Fassung 10.1)](https://help.apple.com/logicpro/mac/10.1/en.lproj/lgcpdc0bf889.html)
* L59: [Handbuch, Vocoder](https://support.apple.com/guide/logicpro/vocoder-basics-lgsifc369f38/mac)

[F1]: https://forum.image-line.com/viewtopic.php?p=2067080
[F2]: https://www.prosoundweb.com/new-fl-studio-2026-digital-audio-workstation-now-available/
[F3]: https://www.knowsaudio.com/fl-studio-2026-beta-2-introduces-always-on-audio-logger/
[F4]: https://www.image-line.com/news/fl-studio-2025-2
[F5]: https://forum.image-line.com/viewtopic.php?t=334852
[F6]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/channelrack.htm
[F7]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_menu.htm
[F8]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll.htm
[F9]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/playlist.htm
[F10]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/playlist_performance.htm
[F11]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/recording_audio.htm
[F12]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer.htm
[F13]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_mixermenu.htm
[F14]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/playlist_stemseparation.htm
[F15]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/playlist_audioclip.htm
[F16]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/chansettings_sampler.htm
[F17]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/fformats_save_export.htm
[F18]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/playlist_automationclip.htm
[F19]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Fruity%20Peak%20Controller.htm
[F20]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Newtone.htm
[F21]: https://www.image-line.com/fl-studio/editions
[F22]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Slicex.htm
[F23]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/browser.htm
[F24]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Wave%20Candy.htm
[F25]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/envsettings_general.htm
[F26]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/menu_tools.htm
[F27]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins_supported.htm
[F28]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/menu_file.htm
[F29]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/chansettings_misc.htm
[F30]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/envsettings_midi.htm
[F31]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/toolbar_panels.htm
[F32]: https://www.image-line.com/fl-studio/plugins/gross-beat
[F33]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Edison_3.htm
[F34]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/effects_plugins.htm
[F35]: https://image-line.com/support/flstudio_online_manual/html/generator_plugins.htm
[F36]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_strum.htm
[F37]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_chordprogression.htm
[F38]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/recording_scores.htm
[F39]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/automation_linking.htm
[F40]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/midi_scripting.htm
[F41]: https://www.image-line.com/fl-studio
[F42]: https://www.image-line.com/fl-studio-news/fl-studio-21-2-whats-new
[F43]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/mixer_trackprops.htm
[F44]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/plugins/Fruity%20Limiter.htm
[F45]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/pianoroll_riff.htm
[F46]: https://www.image-line.com/fl-studio-learning/fl-studio-online-manual/html/menu_edit.htm
[L1]: https://support.apple.com/en-us/109503
[L2]: https://support.apple.com/en-ae/149604
[L3]: https://macrumors.com/2026/11/05/apples-creator-studio-updates-start-rolling-out
[L4]: https://support.apple.com/en-us/111899
[L5]: https://support.apple.com/guide/logicpro/whats-new-in-logic-pro-13-lgcp4a62a494/mac
[L6]: https://support.apple.com/guide/logicpro/flex-time-and-pitch-overview-lgcp15968647/mac
[L7]: https://support.apple.com/guide/logicpro/flex-time-algorithms-and-parameters-lgcpa77a4a3f/mac
[L8]: https://support.apple.com/guide/logicpro/create-and-save-comps-lgcpb193382e/mac
[L9]: https://support.apple.com/guide/logicpro/extract-vocal-instrumental-stems-stem-lgcp61bae908/mac
[L10]: https://support.apple.com/guide/logicpro/quantize-the-pitch-of-notes-lgcpf4f544d2/mac
[L11]: https://support.apple.com/en-mo/guide/logicpro/lgcpfa6e7f80/10.7/mac/11.0
[L12]: https://support.apple.com/guide/logicpro/midi-transform-window-overview-lgcp2158341a/mac
[L13]: https://support.apple.com/guide/logicpro/track-stacks-overview-lgcp9bc4b63d/mac
[L14]: https://support.apple.com/guide/logicpro/use-project-alternatives-and-backups-lgcpa158ef77/mac
[L15]: https://support.apple.com/en-us/101922
[L16]: https://support.apple.com/guide/logicpro/freeze-tracks-lgcpf1cbfd51/mac
[L17]: https://support.apple.com/guide/logicpro/bounce-in-place-overview-lgcpe2a9f868/mac
[L18]: https://support.apple.com/en-us/102113
[L19]: https://support.apple.com/guide/logicpro/step-sequencer-inspector-lgcp8efada20/mac
[L20]: https://support.apple.com/guide/logicpro/drum-machine-designer-interface-lgcp2bed48e3/mac
[L21]: https://support.apple.com/en-us/102041
[L22]: https://support.apple.com/en-gb/guide/logicpro/lgsiba1e6194/10.7/mac/11.0
[L23]: https://support.apple.com/guide/logicpro/chords-overview-lgcp2633963f/mac
[L24]: https://support.apple.com/guide/logicpro/session-players-overview-lgcpbf624405/mac
[L25]: https://support.apple.com/guide/logicpro/punch-in-and-out-of-audio-recordings-lgcpb19bfd0d/mac
[L26]: https://support.apple.com/guide/logicpro/recording-settings-lgcpbc10f1ea/mac
[L27]: https://support.apple.com/guide/logicpro/work-with-plug-in-latencies-lgcpe11997ba/mac
[L28]: https://support.apple.com/guide/logicpro/create-midi-from-audio-recordings-lgcpe2fd1b83/mac
[L29]: https://support.apple.com/guide/logicpro/vocal-transformer-overview-lgcef2835aea/mac
[L30]: https://support.apple.com/guide/logicpro/choose-automation-modes-lgcpb1a6ab26/mac
[L31]: https://support.apple.com/guide/logicpro/smart-controls-overview-lgcp7e59f24b/mac
[L32]: https://support.apple.com/guide/logicpro/key-commands-overview-lgcp32e85cd9/10.7/mac/11.0
[L33]: https://support.apple.com/guide/logicpro/control-timing-with-the-groove-track-lgcp9a69ce11/mac
[L34]: https://support.apple.com/guide/logicpro/create-groove-templates-lgcp3fe6a76e/mac
[L35]: https://support.apple.com/guide/logicpro/varispeed-alter-speed-pitch-audio-lgcp1cc678a7/mac
[L36]: https://support.apple.com/guide/logicpro/lgcp86ee7672/mac
[L37]: https://support.apple.com/guide/logicpro/normalize-audio-regions-in-the-tracks-area-lgcp663fdd13/mac
[L38]: https://support.apple.com/guide/logicpro/reverse-audio-regions-lgcp99b0012e/mac
[L39]: https://support.apple.com/guide/logicpro/compressor-side-chain-parameters-lgce0b2501de/mac
[L40]: https://support.apple.com/guide/logicpro/use-vca-groups-lgcp4d50f425/mac
[L41]: https://support.apple.com/guide/logicpro/multimeter-overview-lgcef24f4a02/mac
[L42]: https://support.apple.com/guide/logicpro/correlation-meter-lgcef24f45d0/mac
[L43]: https://support.apple.com/guide/logicpro/bounce-a-project-to-an-audio-file-lgcp785a41c3/mac
[L44]: https://support.apple.com/en-us/108294
[L45]: https://support.apple.com/guide/logicpro/ableton-link-in-logic-pro-for-mac-lgcp528602e4/mac
[L46]: https://support.apple.com/guide/logicpro/select-parts-of-regions-lgcpf7c0ae21/mac
[L47]: https://support.apple.com/guide/logicpro/loop-regions-lgcpf7c0e0db/10.7/mac/11.0
[L48]: https://support.apple.com/guide/logicpro/join-regions-lgcpaa45acde/mac
[L49]: https://support.apple.com/guide/logicpro/save-projects-lgcpce128e82/mac
[L50]: https://support.apple.com/guide/logicpro/undo-and-redo-edits-lgcp1dbd67ab/mac
[L51]: https://support.apple.com/guide/logicpro/use-midi-plug-ins-lgcef1c11e8f/mac
[L52]: https://support.apple.com/guide/logicpro/edit-arrangement-markers-lgcpf7c0a3d7/mac
[L53]: https://support.apple.com/guide/logicpro/replace-or-double-drum-sounds-lgcpc6df7141/mac
[L54]: https://support.apple.com/en-gb/guide/logicpro/lgcef2d8c650/mac
[L55]: https://support.apple.com/guide/logicpro/work-with-audio-units-in-logic-pro-for-mac-lgcp22a0dab0/mac
[L56]: https://support.apple.com/guide/logicpro/dynamics-processors-overview-lgcef1bee254/mac
[L57]: https://support.apple.com/guide/logicpro/remix-fx-lgcpe9906785/mac
[L58]: https://help.apple.com/logicpro/mac/10.1/en.lproj/lgcpdc0bf889.html
[L59]: https://support.apple.com/guide/logicpro/vocoder-basics-lgsifc369f38/mac
