# 0016 Patterns, Channel Rack und Playlist

Status: Vorschlag. Braucht die Zustimmung beider Personen, weil `model` und `protocol` sich ändern.

## Kontext

M2 Beat Maker verlangt in Spur B den Channel Rack mit Step Sequencer und Pattern Liste und eine Playlist Version 1, in der Patterns als Blöcke angeordnet werden. Spur A liefert dazu Pattern Wiedergabe mit Swing und Shuffle und sample genaue Note Ereignisse (siehe [ROADMAP.md](../project/ROADMAP.md)).

Was heute da ist:

* `model` kennt `Project` mit `Track`s und `Clip`s. Ein `Clip` hat `ClipContent::Audio { asset, gain_db }` oder `ClipContent::Midi { notes }`, `Note { start, length, pitch, velocity }` in `Tick`s (960 pro Viertelnote, ADR 0010). Der Doc Kommentar an `Note` sagt "nur zur Anzeige", die Piano Roll bearbeitet `ClipContent::Midi::notes` (ADR 0014).
* Es gibt kein Pattern, keinen Channel und keine Quelle für Klang. Eine `Track` ist Mixer Zug und Zeitleisten Zeile in einem (`volume_db`, `pan`, Inserts, Sends, `clips`).
* Das Step Grid ist fest verdrahtet. Die Engine hat ein eigenes `Command` Enum mit mpsc (`crates/engine/src/engine.rs`) und pro Spur ein Sample mit `STEPS = 16` Steps. `ui::step_grid::TrackRow` hält `steps: Vec<bool>`, die Beat Seite (ADR 0011, `pages/beat.rs`) hängt nur dieses Grid ein. `protocol::Command::ToggleStep { track, step }` und `Event::Playhead { step }` kennen weder Pattern noch Länge.
* `model` hat kein `serde`. TECHSTACK.md verlangt später eine Versionsnummer in der Projektdatei mit Migration beim Laden. Eine Versionierung im Modell gibt es heute nicht.

Ohne neue Typen in `model` kann Spur B Patterns nicht speichern, nicht rückgängig machen und nicht in der Playlist anordnen. Ohne neue Befehle in `protocol` kann Spur A sie nicht spielen. Beides ist Gemeinschaftsbesitz (0001, 0002).

## Entscheidung

### Modell

Neue Kennungen in `id.rs`, wie `ClipId` kopierbare `u32` Newtypes, im Projekt eindeutig: `ChannelId`, `PatternId`. `Project` bekommt dafür `next_channel_id` und `next_pattern_id` (ab 0, sättigend) und die öffentlichen Listen `channels` und `patterns`.

```rust
/// Ein Instrument im Channel Rack. Eine Zeile im Rack, ein Klangerzeuger.
pub struct Channel {
    pub id: ChannelId,
    pub name: String,
    pub color: Rgb,
    pub source: ChannelSource,
    pub volume_db: f32,
    pub pan: f32,
    pub mute: bool,
    pub solo: bool,
    /// Mixer Zug, in den der Channel spielt. `None` ist der Master.
    pub target: Option<TrackId>,
}

pub enum ChannelSource {
    /// Ein Sample aus dem Datei Pool, One Shot (Tonhöhe ab M2 per Sampler).
    Sample { asset: AssetId },
    /// Platzhalter für Sampler und Synth aus Spur A, nur eine Art Kennung.
    Instrument { kind: InstrumentKind },
}

pub struct Pattern {
    pub id: PatternId,
    pub name: String,
    pub color: Rgb,
    /// Länge, ein Vielfaches des Step Rasters (`STEP_TICKS`). Standard ein Takt 4/4.
    pub length: Tick,
    /// Pro Channel die Noten. Beginn relativ zum Patternanfang.
    pub lanes: Vec<PatternLane>,
}

pub struct PatternLane {
    pub channel: ChannelId,
    pub notes: Vec<Note>,
}
```

Die Typen leiten wie ihre Nachbarn `Debug, Clone, PartialEq` ab. `STEP_TICKS` ist `PPQ / 4 = 240` (ein Sechzehntel, wie `step_to_tick` der Song Seite). `Project::channel`, `pattern` und `_mut` folgen `Project::track`.

**Steps sind Noten.** Ein aktiver Step ist eine `Note` im Raster, `start = i * STEP_TICKS`, `length = STEP_TICKS` (oder kürzer), `pitch` des Channels (Standard 60), `velocity` aus dem Step. Das Step Grid ist eine Ansicht auf `PatternLane::notes`, die Piano Roll bearbeitet dieselben Noten. Ein Step gilt als an, wenn eine Note genau dort beginnt. Eine Note abseits des Rasters zeigt das Grid als "nicht darstellbar" (gedämpft), sie geht nicht verloren.

**Playlist ist die Zeitleiste.** Neu: `ClipContent::Pattern { pattern: PatternId }`. Ein solcher `Clip` liegt auf einer normalen Spur der Song Seite, `start` und `length` bestimmen den Block, das Pattern wiederholt sich bis zum Ende des Clips, `offset` verschiebt den Einstieg ins Pattern. Der Block wird bei `length` abgeschnitten. Die Spur dient nur als Zeile der Anordnung, der Klang kommt aus den Channels des Patterns und läuft über `Channel::target`. Pattern Clips liegen auf Spuren der Art `TrackKind::Midi` (keine neue Art, siehe Frage 3).

Mit dem bestehenden Aufbau verträglich: Song Seite, Auswahl, Verschieben, Schneiden und Undo (`clips_in_range`, die Clip Edits aus ADR 0010) arbeiten ohne Änderung, nur der Inhalt wird anders gezeichnet. Matches über `ClipContent` im Workspace brauchen einen Arm (Compiler zeigt sie, ADR 0002).

**Alternative: eigene Playlist.** `Project::playlist: Vec<PlaylistItem { pattern, track_row, start, length }>` getrennt von den Spuren.

* Pro: Pattern Blöcke bekommen eigene, einfache Regeln (kein `offset`, keine Audio Clip Operationen). Entspricht dem FL Studio Modell 1:1.
* Contra: Zweite Zeitleiste mit eigener Auswahl, eigenem Scroll, Zoom, Snap, Undo und Drop Logik. Audio Clips und Pattern lassen sich nicht in einer Zeile mischen. Die Song Seite (ADR 0011) müsste zwei Ansichten tragen. Mehr Arbeit für Spur B, mehr Typen in `model`.

Empfehlung bleibt `ClipContent::Pattern`: eine Zeitleiste, weniger Code, und der spätere Schnappschuss (siehe unten) behandelt Clips ohnehin einheitlich.

**Swing.** `Project::swing: f32` (0.0 bis 1.0, 0 = gerade), global, wirkt auf Sechzehntel Steps. Wo Swing wirklich gerechnet wird, entscheidet Spur A (Frage 5).

**Versionierung.** Alle Felder sind additiv, `Project::new` und `Default` bleiben gültig (leere Listen). Solange `model` kein `serde` hat, gibt es nichts zu migrieren. Kommt die Projektdatei, bekommen die neuen Felder in Version 1 des Formats Standardwerte beim Lesen älterer Dateien. `ClipContent::Pattern` ist dort eine neue Variante.

### Protokoll

Regel aus ADR 0002 gilt: `Command` und `Event` bleiben `Copy`, ohne Heap, klein (16 und 24 Bytes). Patterns tragen `Vec`s und gehören deshalb nicht in einen Befehl.

* **Struktur per Schnappschuss.** Die app baut aus `Project` (Channels, Patterns, Clips, `TempoMap`, `swing`) außerhalb des Audio Threads einen unveränderlichen Schnappschuss und tauscht ihn per `arc_swap` gegen den alten, alter Speicher geht an den Aufräum Thread (TECHSTACK.md, ADR 0010, Wunschliste von Spur A in `docs/status/2026-12-16.md`). Jede Änderung an Pattern, Channel oder Playlist erzeugt einen neuen Schnappschuss. Kein neuer Befehl nötig, kein Protokoll Bruch. Der Tausch ist wegen der Kopie nicht für Drag Bewegungen gedacht (ein Tausch pro Loslassen oder gedrosselt).
* **Kleine Befehle für direkte Rückmeldung** (neue Varianten, `PROTOCOL_VERSION` 2, zusammen mit `Event::Position { tick }` aus dem Nachtrag zu ADR 0011):

```rust
Command::NoteOn  { channel: ChannelId, pitch: u8, velocity: u8 }  // Vorhören, Tastatur, Step Eingabe
Command::NoteOff { channel: ChannelId, pitch: u8 }
Command::SetStep { pattern: PatternId, channel: ChannelId, step: u16, on: bool }
Command::SetPlayMode { mode: PlayMode }   // Pattern(PatternId) oder Song
```

  `SetStep` schaltet im laufenden Takt hörbar um, ohne auf den nächsten Schnappschuss zu warten. Die Engine gleicht ihn beim nächsten Tausch mit dem Modell ab (das Modell gewinnt). `NoteOn` und `NoteOff` lösen eine Stimme sofort aus, das ist die Vorhörfunktion für Piano Roll und Computer Tastatur. Größe: `ChannelId` 4, `PatternId` 4, `u16` 2, `bool` 1 plus Tag, passt in 16.
* **`ToggleStep { track, step }` entfällt** in Version 2, ersetzt durch `SetStep`. Das ist ein Breaking Change nach ADR 0002 und Teil dieses Vorschlags.
* **Ereignisse.** `Event::Position { tick }` löst `Playhead { step }` ab. Optional `Event::PatternStep { pattern, step }` fürs Mitlaufen im Grid, wenn `Position` mit `Pattern` Länge und Modus nicht reicht (Frage 6).
* **Gemeinsame Parameter.** Lautstärke und Pan eines Channels laufen über `SetParam`, sobald die Vergabe der `ParamId`s feststeht (offen seit ADR 0002). Bis dahin wirken sie nur über den Schnappschuss.
* **Sample genau.** Die Engine rechnet Ticks mit der `TempoMap` des Schnappschusses in Frames und plant Noten mit Frame Versatz im Puffer. Swing verschiebt dort die Note, nicht im Modell.

## Abgrenzung Spur A und Spur B

Spur A (Engine): Schnappschuss mit `arc_swap`, Pattern und Playlist Wiedergabe aus dem Schnappschuss, Stimmen Verwaltung, Note Planung mit Frame Versatz, Swing, Umstellung auf `protocol` Typen statt eigenem mpsc `Command`, `Position` Ereignis, `NoteOn`/`NoteOff`.

Spur B (Oberfläche): Channel Rack (Zeilen aus `Project::channels`, Step Grid als Ansicht auf `PatternLane::notes`), Pattern Liste (anlegen, umbenennen, duplizieren, Farbe), Playlist als `ClipContent::Pattern` auf der Song Seite (Ziehen aus der Pattern Liste), Piano Roll auf dem gewählten Channel eines Patterns, Edits mit Undo (`ui::history`) über `SongPage::edit_project`, Mixer Zuordnung `Channel::target`.

Reihenfolge:

1. Beide stimmen diesem ADR zu, Fragen unten sind beantwortet.
2. Ein kleiner PR in `model` und `protocol` (Typen, IDs, Tests vor Code), von beiden geprüft.
3. Spur B baut gegen die Mock Engine (`NoteOn`, `SetStep` werden nur mitgeschrieben): Channel Rack, Pattern Liste, Playlist Blöcke, Undo, Piano Roll Kopplung. Hören ist dafür nicht nötig.
4. Spur A baut Schnappschuss und Pattern Wiedergabe, zuerst Modus `Pattern` (Schleife eines Patterns), dann `Song`.
5. Integration: Mock durch echte Engine ersetzen, `step_to_tick` durch `Position` ersetzen.

## Offene Fragen

1. Steps als Noten (empfohlen) oder eigene Step Spuren mit Velocity?
2. Playlist als `ClipContent::Pattern` (empfohlen) oder eigene Playlist?
3. Eigene `TrackKind::Pattern`, oder Pattern Clips auf `Midi` Spuren? Dann auch die Frage, ob Audio Clips und Pattern Clips auf einer Spur mischen dürfen.
4. Pro Channel genau ein Pitch im Step Grid, oder darf ein Channel mehrere Tonhöhen im Pattern haben (Piano Roll Zeile)? Wir schlagen vor: mehrere, das Grid zeigt nur eine Zeile pro Channel.
5. Swing global im `Project` oder pro Pattern? Und rechnet die Engine Swing beim Planen (wir schlagen vor: ja)?
6. Genügen `Position { tick }` und `SetPlayMode`, oder braucht das Grid ein eigenes `PatternStep` Ereignis?
7. Wer schreibt den PR für `model` und `protocol`, und wer gibt die Doc Zeile "nur zur Anzeige" an `Note` frei?
8. `ChannelSource` Umfang für M2: nur `Sample`, oder schon der Sampler und der Synth als Hülle?

## Folgen

* `model` wächst um zwei IDs, drei Typen, zwei Listen und eine Variante in `ClipContent`. Jeder Match darüber im Workspace braucht einen Arm.
* `protocol` geht auf Version 2, `ToggleStep` fällt weg, das Step Grid nutzt `SetStep`. Die Engine muss ihr eigenes `Command` Enum ablösen, sonst gilt das Protokoll nicht.
* Die Song Seite zeigt Pattern Blöcke ohne neuen Zeitleisten Code, aber mit eigenem Zeichnen im Clip Inhalt (Mini Vorschau der Noten).
* Der Schnappschuss kopiert Patterns pro Änderung. Bei vielen Channels und langen Patterns ist das messbar, Spur A beobachtet das und kann später auf geteilte `Arc` pro Pattern wechseln.
* Der Mixer (ADR 0014) bleibt unverändert: `Channel::target` zeigt auf `Track`s, `volume_db` des Channels wirkt vor dem Zug.
* Noten außerhalb des Rasters sind im Step Grid nur gedämpft sichtbar, Bearbeitung dort läuft über die Piano Roll.

## Nachtrag: Beat Seite nach den Entwürfen beatidee1.1 und beatidee1.2

Status dieses ADR bleibt Vorschlag. Die Beat Seite bekommt trotzdem schon den Aufbau der Entwürfe, aber nur mit dem, was `model` und `protocol` heute kennen. `model`, `protocol`, `engine` und `app` bleiben unverändert.

* **Aufbau.** Werkzeugleiste (Auswahl, Snap, Zoom, Pattern, Add to Song), links die Seitenleiste mit dem aufklappbaren Ordner Samples und dem Pattern Pool, oben die Anordnung mit der Spalte TRACK und Takten 1 bis 16, unten der Editor mit den Reitern Steps, Piano Roll, Clips und Devices und einem Knopf zum Maximieren. Reine Logik ohne gpui in `ui::beat` (`layout`, `pads`, `preview`, `editor`), Ansicht in `pages/beat.rs`, die Zeilen des Reiters Steps zeichnet weiter `step_grid.rs`.
* **Was echt ist.** Die Zeilen sind die Zeilen des Step Grids (die Schleife der Engine mit 16 Steps, `ToggleStep`), Malen, Zeilenmenü, Tastaturcursor und Undo bleiben wie bisher. In der Anordnung steht pro Zeile ein Block "Pattern 1" im ersten Takt mit den Steps der Zeile als Punkte oder, ab mehr als der Hälfte aktiver Steps, als Striche, dazu der Abspielkopf aus `Event::Playhead`. Zoom, Maximieren, Ordner Samples und Reiterwahl sind Sitzungszustand der Seite (`BeatUi`). Der Reiter Piano Roll zeigt dieselbe `PianoRollView` wie das untere Dock (der in der Zeitleiste gewählte MIDI Clip). Solange die Beat Seite sie zeigt, steht im unteren Dock nur ein Hinweis, eine Ansicht hängt nie an zwei Stellen. `focus_guard::orphaned` kennt dafür den Reiter des Editors: Fokus im Step Grid gilt nur im Reiter Steps, Fokus in der Piano Roll auch im Reiter Piano Roll der sichtbaren Beat Seite.
* **Platzhalter.** Alles Weitere steht gedämpft und ohne Wirkung da, der Hinweis beim Überfahren nennt den Grund (`beat::editor::Placeholder`). Jede Lücke braucht eine Entscheidung beider Personen:
  1. Pattern Pool mit mehreren Patterns, Pattern Wahl, neues Pattern: `Pattern`, `PatternId`, `Project::patterns` aus diesem ADR.
  2. Pattern Blöcke an beliebiger Stelle und Länge der Anordnung: `ClipContent::Pattern` oder eigene Playlist (Frage 2), dazu ein eigenes Beat Arrangement im Projekt, wie es `docs/concepts/BEAT-TO-SONG.md` Abschnitt 7 verlangt. Dieser ADR kennt bisher nur Pattern Clips auf der Song Zeitleiste.
  3. Add to Song: braucht 1 und 2 und eine Undo Transaktion über beide Arrangements.
  4. Steps pro Pattern (der Entwurf zeigt 16 als Auswahl): `Pattern::length`, heute fest `STEPS = 16` in der Engine.
  5. Swing pro Pattern im Entwurf, dieser ADR schlägt `Project::swing` global vor (Frage 5).
  6. Probability pro Step und die Lanes Pan, Fine Pitch und Probability unter der Piano Roll: weder `Note` noch dieser ADR kennen solche Felder. Vorschlag für später: optionale Felder an `Note` oder eine eigene Lane pro Pattern.
  7. Sample Wahl, Lautstärke, Pan, Stumm und Solo pro Channel: `Channel` mit `ChannelSource::Sample`, `volume_db`, `pan`, `mute`, `solo`.
  8. Sample Editor mit Wellenform, Start, Ende und Tonhöhe in Halbtönen: Felder an `ChannelSource::Sample` (oder an einem Sampler Zustand) und der Sampler aus Spur A. Die Wellenform braucht die Peaks aus ADR 0022 für das Sample des Channels.
  9. Aufnahme scharf in einer Pattern Zeile: offen, ob eine Zeile der Beat Anordnung überhaupt aufnehmen kann oder nur auf Song Spuren.
  10. Reiter Clips (Clip Launcher, M5) und Devices (Instrumente und Inserts pro Channel, `Channel::target`).
  11. Werkzeuge, Scale, Chords, Arp, Strum und Humanize in der Kopfleiste der Piano Roll laut beatidee1.1: Skala und Akkord Stempel gibt es schon in der Piano Roll, Arp, Strum und Humanize nicht. Das betrifft nur `ui`, gehört aber zur Piano Roll und nicht zu diesem Umbau. Inzwischen umgesetzt, Humanize gab es schon, siehe ADR 0014, Nachtrag Arp, Strum und Reiter der Velocity Spur. Die Reiter Pan, Fine Pitch und Probability bleiben bis Punkt 6 gedämpft.
* **Snap.** Die Werkzeugleiste zeigt fest 1/16, weil ein Step ein Sechzehntel ist. Ein wählbares Raster wird erst mit freien Pattern Blöcken sinnvoll.
* Nicht von Hand geprüft: Aussehen gegen die Entwürfe, Aufteilung bei kleinen Fenstern (die Zeile im Reiter Steps braucht rund 1200 Pixel Breite), Hinweise beim Überfahren, Fokus beim Reiterwechsel, Malen in den Pads, Zoom und waagrechtes Scrollen der Anordnung, Hinweis im unteren Dock bei gleichzeitig offener Piano Roll.

## Nachtrag: gemeinsame Zeitleiste auf Song und Beat

Die gezeichnete Anordnung aus dem Nachtrag oben entfällt. Oben auf der Beat Seite steht jetzt dieselbe `SongPage` wie auf der Song Seite, mit Werkzeugleiste, Spurliste und Zeitleiste. `model`, `protocol` und `engine` bleiben unverändert.

* **Eine Ansicht, zwei Orte.** Es gibt keine zweite Instanz und kein zweites Arrangement. Was man auf Beat verschiebt, ist auch im Song verschoben. Zoom, Scroll, Auswahl, Raster und Schleife gelten für beide Seiten.
* **Kompakt.** Auf Beat sind Inserts und Sends eingeklappt. Das ist nur Anzeige, die Wahl der Song Seite bleibt.
* **Befehle.** Ablage (Audio, MIDI, Stems, Ordner), Zwischenablage und Spur Befehle gelten auf beiden Seiten. Hat der Editor unten den Fokus, bekommt er seine Tasten. Verdeckt ein maximierter Editor die Zeitleiste, ruhen die Befehle für Clips und die gewählte Spur.
* **Editor.** Steps und Piano Roll bleiben unten. Ein Doppelklick auf einen MIDI Clip öffnet auf Beat den Reiter Piano Roll statt des unteren Docks. Der Step Sequencer spielt weiter seine eigene Schleife.
* **Entfallen.** Der feste Block "Pattern 1" in der Anordnung, ihr eigener Zoom, das feste Raster 1/16 und "Add to Song". Mit nur einer Zeitleiste gibt es nichts zu übertragen. Pattern Pool, Pattern Wahl und die übrigen Platzhalter bleiben gedämpft.
* **Offen.** Patterns im Projekt folgen in einem eigenen Schritt. Erst dann stellt sich die Frage nach einem eigenen Beat Arrangement (Punkt 2 und 3 der Platzhalter oben) neu.
