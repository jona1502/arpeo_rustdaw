# 0040 Automation (Vorschlag)

Status: Vorschlag, **an Spur A zur Zustimmung**. Ändert `model` (neue Typen, Felder an `Track` und `Project`) und `protocol` (ein neuer Befehl, Protokoll Version 3). Baut auf [0010-song-data-model.md](0010-song-data-model.md), [0019-clip-playback.md](0019-clip-playback.md) (Plan als Schnappschuss) und [0024-graph-in-callback.md](0024-graph-in-callback.md) auf. Roadmap M4: "Automation Engine mit Kurven und den Modi Touch, Latch und Write" und "Tempo Automation" (Spur A), "Automation Spuren zum Zeichnen mit Punkten und Kurven" (Spur B).

## Kontext

Heute gibt es keine Automation. Fader, Pan, Mute und Insert Parameter sind Werte im `Track` (`volume_db`, `pan`, `mute`), der Plan Bau übernimmt sie als Konstanten in `PlanTrack`. `Command::SetParam { param, value }` setzt einen Parameter live, `ParamDescriptor` (`model::param`) kennt Bereich, Kurve (`Curve::Linear`, `Exponential`, `Stepped`), `normalize` und `denormalize` und ein Flag `automatable`. Die Tempo Karte (`TempoMap`) hat Tempo Punkte, das Tempo ist zwischen zwei Punkten konstant.

Wichtig für den Entwurf: die Engine bekommt ihre Daten als **unveränderlichen Plan**, den `app` außerhalb des Audio Threads baut und per `arc_swap` tauscht (ADR 0019). Der Audio Thread muss keine Kurve entgegennehmen, er muss nur eine im Plan lesen.

## Entscheidung

### Modell (`model`, neu)

```rust
pub struct LaneId(pub u32);              // stabil im Projekt, wie ClipId

/// Was automatisiert wird.
pub enum AutoTarget {
    TrackVolume(TrackId),
    TrackPan(TrackId),
    TrackMute(TrackId),                  // Stufen, 0 oder 1
    Send { track: TrackId, slot: u8 },   // Pegel
    Insert { track: TrackId, slot: u8, param: ParamId },   // Effekt und Plugin
    MasterVolume,
    MasterInsert { slot: u8, param: ParamId },
}

pub enum PointCurve {                    // Verlauf VOM Punkt ZUM nächsten
    Hold,                                // Stufe
    Linear,
    EaseIn, EaseOut, SCurve,             // feste Formen
    Bend(f32),                           // -1..1, Krümmung (Exponent), 0 = linear
}

pub struct AutoPoint {
    pub tick: Tick,
    pub value: f32,                      // normalisiert 0..1 (ParamDescriptor::normalize)
    pub curve: PointCurve,
}

pub enum AutoMode { Off, Read, Touch, Latch, Write }

pub struct AutoLane {
    pub id: LaneId,
    pub target: AutoTarget,
    pub mode: AutoMode,
    pub points: Vec<AutoPoint>,          // nach tick sortiert, Ticks eindeutig
}

// track.rs und project.rs, Default: leer
pub struct Track   { /* ... */ pub lanes: Vec<AutoLane> }        // Ziele dieser Spur
pub struct Project { /* ... */ pub master_lanes: Vec<AutoLane> } // Master
```

* **Werte normalisiert** (0 bis 1), weil sie dann von der Einheit unabhängig sind. Die Umrechnung macht der Plan Bau mit dem `ParamDescriptor`. Ändert sich ein Bereich, bleibt die Kurve gültig (Dezibel und Hertz sind in der Kurve nicht sichtbar, die Anzeige rechnet zurück).
* Insert Parameter brauchen **Platz und `ParamId`**. Ob das Plugin später dieselbe `ParamId` Zählung nutzt, ist Teil von ADR 0023 (Stufe 3) und Offen.
* `AutoMode` im Modell: `Off` und `Read` sind Zustand des Projekts. `Touch`, `Latch` und `Write` sind Aufnahme Modi, die beim Laden zu `Read` werden (Normalisierung im Lader), damit ein Projekt nie schreibend startet.
* Punkte sind sortiert, `insert_point` hält das, zwei Punkte auf demselben Tick werden zu einem (letzter gewinnt). Ein Punkt erzeugt einen Verlauf zum nächsten, der letzte hält seinen Wert.

### Wie die Kurve in den Audio Thread kommt: Teil des Plans, kein Datenstrom

`app` übersetzt jede Lane im Plan Bau in eine Tabelle (`crates/engine/src/plan.rs`, neu):

```rust
pub struct PlanLane {
    pub id: u32,                         // LaneId
    pub target: PlanTarget,              // Plan Spur Index + Art, bereits aufgelöst
    pub points: Box<[PlanPoint]>,        // Sample statt Tick, Wert denormalisiert
}
pub struct PlanPoint { pub sample: u64, pub value: f32, pub curve: PointCurve }
// Plan { ... , lanes: Vec<PlanLane> }
```

Das ist dieselbe Technik wie `regions`: sortiert, unveränderlich, im Plan Bau mit der Tempo Tabelle von Ticks in Samples umgerechnet (`TempoTable::tick_to_sample`). Der Audio Thread:

1. **Nichts allokiert:** der Zustand je Lane (`cursor: usize`, letzter Wert) liegt in einem beim Start angelegten Feld fester Größe im `PlanMixer` (wie die 64 Insert Ketten, Obergrenze `PLAN_MAX_LANES`, Überzählige entfallen mit Zähler). Die Tabellen gehören dem Plan, Freigabe läuft über den Aufräum Thread wie heute.
2. **Auswertung pro Block**, nicht pro Sample: am Blockanfang wird der Wert an `block_start_sample` und an `block_end_sample` berechnet (Cursor weiter schieben, höchstens ein paar Schritte, bei Seek und Schleifen Wechsel Binärsuche), und der Wert läuft **linear innerhalb des Blocks** vom Anfangs zum Endwert. Fader und Pan haben dafür schon Rampen, Insert Parameter gehen mit einem Zielwert je Block an `set_param` der Kette (die Bausteine in `dsp` glätten selbst, siehe `smooth.rs`). Das ist blockweise mit Glättung, nicht sample genau.
3. **Sample genau nur bei Bedarf:** `Hold` und Mute Stufen schaltet der Mischer an der Sample Grenze im Block (Block wird dort geteilt). Alles Übrige bleibt blockweise. Ein späterer Schritt kann Parameter Ereignisse mit Sample Versatz an Plugins schicken (CLAP erlaubt das), ohne am Modell etwas zu ändern.
4. **Nach Seek, Plan Wechsel, Schleife:** der Cursor wird neu gesucht (Binärsuche über `points`), ohne Allokation. Ein Plan Wechsel mitten im Lauf nimmt dieselbe Position, es gibt keinen Sprung, weil beide Pläne dieselbe Kurve an dieser Stelle haben.

### Aufnahme von Automation (Touch, Latch, Write)

Der Audio Thread schreibt **nichts** ins Projekt. Aufnehmen läuft in der Oberfläche:

* Die Oberfläche kennt die Position (`Event::Position`) und schickt Reglerbewegungen weiter wie bisher (`SetParam`). Sie sammelt bei aktivem Modus `(tick, value)` Paare und vereinfacht sie beim Loslassen (Ramer Douglas Peucker auf dem Abstand im Tick/Wert Raum) zu wenigen Punkten. Ein Undo Schritt je Geste.
* **Neu im `protocol`:** `Command::SetLaneOverride { lane: u32, on: bool }`. Solange der Regler gehalten wird, ignoriert die Engine die Lane und folgt `SetParam`. Bei `Touch` ruft die Oberfläche beim Loslassen `on: false` (die Engine gleitet in ~50 ms zur Kurve zurück), bei `Latch` erst beim Stopp, bei `Write` bleibt der Override an, solange der Transport läuft. `Command` bleibt `Copy`, `PROTOCOL_VERSION` wird 3. Ein Befehl für alle Modi, die Modus Logik liegt in der Oberfläche.
* Genauigkeit: Position und Reglerwert kommen mit der Verzögerung des Ereignis Rings, das ist für Handbewegungen unkritisch, nicht für exakt getimte Sprünge. Die Punkte werden auf das Raster der Oberfläche gerundet.

Die Alternative (die Engine schreibt Punkte in einen Ring zurück an die Oberfläche) ist genauer, verlangt aber einen weiteren Ereignis Typ mit hoher Rate und Rückwärts Daten. Sie bleibt für später offen.

### Tempo Automation

Tempo ist **keine `AutoLane`**, sondern die vorhandene `TempoMap`. Rampen dort sind eigene Entscheidung in [0041-tempo-spur-und-original-tempo.md](0041-tempo-spur-und-original-tempo.md), weil die Tempo Karte die Umrechnung Tick zu Sekunden für alles ist (Plan, Lineal, Metronom, Clips). Eine Lane für Tempo würde zwei Quellen der Wahrheit schaffen.

## Folgen

### Rückwärts Kompatibilität

`lanes` und `master_lanes` sind leer: alte Projekte laden und klingen gleich. Mit `serde` später `#[serde(default)]` an beiden Feldern, `AutoMode` normalisiert der Lader, `PlanPoint` wird nie gespeichert (nur im Plan). Unbekannte `AutoTarget` Arten beim Laden: die Lane wird verworfen (mit Meldung), nicht das Projekt. `PROTOCOL_VERSION` 3 wird nur von `app` und `engine` gebraucht, sie liegen im selben Build.

### Engine

Neu: `PlanLane`, Feld `Plan::lanes`, `PlanMixer` wertet sie aus, ein Befehl im `protocol`. Alles Weitere (Fader Rampen, Insert `set_param`) ist da. Tests: `tests/no_alloc.rs` bekommt einen Plan mit Lanes, ein Test pro Kurvenform gegen eine Referenz, ein Seek Test.

### Oberfläche und Undo

Automation Spuren (Spur B) als Zeilen unter der Spur: Auswahl des Ziels, Punkte setzen, ziehen, löschen, Kurvenform je Segment. Edits (`ui`): `LaneEdit { track, before: AutoLane, after: AutoLane }` je Bearbeitung (ganze Lane vorher und nachher, Lanes sind klein), `AddLaneEdit` und `RemoveLaneEdit`. Aufnahme ist ein `LaneEdit`.

### Verschieben von Abschnitten und Clips

`move_section` (ADR 0039) nimmt Punkte der Lanes mit. Clip Automation (Gain Hüllkurve im Clip, "Modulatoren pro Clip" in M5) ist **nicht** Teil dieses Vorschlags.

## Schrittplan (PR Schnitt)

1. `model`: Typen, `AutoLane::insert_point`, `value_at(tick)` (Referenz Auswertung für Anzeige und Tests), Tests zu allen Kurven. **Zustimmung beider.**
2. `engine`: `PlanLane`, `PlanMixer` Auswertung für Spur Volume und Pan, Test gegen Referenz und `no_alloc`. `app`: Plan Bau.
3. `engine`: Mute Stufen, Sends, Master, Insert Parameter.
4. `protocol`: `SetLaneOverride`, Version 3. **Zustimmung beider.** Engine und `app` Brücke.
5. `ui`: Automation Zeilen, Edits, danach Aufnahme Modi (Spur B).
6. Plugin Parameter (nach ADR 0023, Stufe 3).

## Offen (Fragen an Spur A)

* Sind normalisierte Werte im Modell richtig, oder lieber Einheiten (dB, Hz)? Normalisiert ist stabil gegen Bereichsänderungen, Einheiten sind lesbarer in Testdaten.
* Blockweise mit Glättung statt sample genau: ausreichend für Fader, Pan und Filter? Für Gate und Sidechain Schwellen ja, für Choppy Effekte (schnelle Mute Muster) wird die Stufen Regel nötig, die schon vorgesehen ist.
* `SetLaneOverride` (ein Befehl, Logik in der Oberfläche) oder drei Befehle (Touch Start, Touch Ende, Modus) mit Logik in der Engine? Erstes ist kleiner, zweites präziser bei hoher Last der Oberfläche.
* Wo hängen Plugin Parameter: `ParamId` im Insert `Slot::Plugin` (heute nur `name`, `bypass`), oder eigener Typ? Hängt von ADR 0023 ab.
* Obergrenze `PLAN_MAX_LANES` (Vorschlag 256) und was bei Überschreitung passiert.
* Soll `mode` je Lane oder global je Spur gelten (wie in Pro Tools "Auto Mode")?
