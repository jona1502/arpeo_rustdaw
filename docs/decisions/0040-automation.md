# 0040 Automation

Status: Angenommen am 18.12.2026, vom Nutzer für beide Personen freigegeben. Ändert `model` (neue Typen, Felder an `Track` und `Project`) und `protocol` (ein neuer Befehl, Protokoll Version 3). Baut auf [0010-song-data-model.md](0010-song-data-model.md), [0019-clip-playback.md](0019-clip-playback.md) (Plan als Schnappschuss) und [0024-graph-in-callback.md](0024-graph-in-callback.md) auf. Roadmap M4: "Automation Engine mit Kurven und den Modi Touch, Latch und Write" und "Tempo Automation" (Spur A), "Automation Spuren zum Zeichnen mit Punkten und Kurven" (Spur B).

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

## Entschieden (18.12.2026): wie vorgeschlagen

* Werte im Modell sind normalisiert (0 bis 1). Entschieden: wie vorgeschlagen.
* Blockweise Auswertung mit Glättung, Stufen Regel für `Hold` und Mute. Entschieden: wie vorgeschlagen.
* Ein Befehl `SetLaneOverride`, Modus Logik in der Oberfläche. Entschieden: wie vorgeschlagen.
* Plugin Parameter: `ParamId` je Insert, Details mit ADR 0023. Entschieden: wie vorgeschlagen.
* `PLAN_MAX_LANES` ist 256, Überzählige entfallen mit Zähler (Engine, später). Entschieden: wie vorgeschlagen.
* `mode` gilt je Lane. Entschieden: wie vorgeschlagen.

## Umgesetzt

Schritt 1 steht in `crates/model/src/automation/`. Kurvenformeln und Referenz Auswertung: `PointCurve::shape` und `AutoLane::value_at`. `Bend(b)` ist `t^(4^b)`.

## Umgesetzt Schritt 2 (Engine und Plan Bau, Pegel und Pan)

* **Plan.** `Plan::lanes: Vec<PlanLane>` mit `PlanLane { id, target: PlanTarget, points: Box<[PlanPoint]> }` und `PlanPoint { sample, value, curve: PointCurve }`. `PlanTarget` kennt in dieser Stufe `TrackVolume(usize)` und `TrackPan(usize)` (Index der Plan Spur). `PLAN_MAX_LANES` ist 256. `Plan::normalize` verwirft Lanes auf Spuren, die es nicht gibt oder die keinen Bus haben (ab `PLAN_MIX_TRACKS`), Lanes ohne brauchbaren Punkt und jede weitere Lane auf dasselbe Ziel (die erste gilt), entfernt nicht endliche Punkte, sortiert nach Sample (bei gleichem Sample gewinnt der letzte), begrenzt die Werte (Pegel auf `LANE_SILENT_DB` bis `LANE_MAX_DB`, Pan auf -1 bis 1) und kürzt auf `PLAN_MAX_LANES`. Mit Pegel und Pan sind es höchstens 128 Ziele, die Grenze greift erst mit Schritt 3.
* **`engine` hängt von `model` ab** (Pfad Abhängigkeit), damit `PlanPoint::curve` der Typ des Modells ist und die Engine `PointCurve::shape` benutzt, also dieselbe Formel wie `AutoLane::value_at`. Eingetragen im Entscheidungslog von TECHSTACK.
* **Auswertung** in `engine/src/lane_eval.rs` (`lane_value`, dieselbe Rechnung wie `value_at` auf Samples) und `PlanMixer::begin_at`. Je Stück (höchstens `NOTE_BLOCK` = 256 Frames, rund 5 ms) wird der Wert am Anfang und am Ende des Stücks berechnet. Der Cursor je Lane liegt im beim Anlegen reservierten Feld `lane_cursor` (`PLAN_MAX_LANES` Einträge) und ist nur ein Hinweis: passt er nicht zur Stelle, sucht `lane_value` nach vier Schritten vorwärts per Binärsuche neu. Seek, Schleifen Sprung und Plan Wechsel brauchen deshalb keine Sonderbehandlung (ein Plan Wechsel liest mit dem Cursor der Lane an dieser Stelle im Feld und findet die Stelle per Binärsuche).
* **Fader.** Eine Lane ersetzt Pegel oder Pan der Spur (nicht multipliziert), Mute und Solo wirken weiter über den Fader. Der Faktor links und rechts läuft **linear über das Stück** vom Wert, auf dem der Fader steht, zum Endwert (`Sweep` in `plan_mix.rs`), statt über die feste Rampe von 10 ms. Der erste Frame hat den Anfangswert, der Endwert gilt im ersten Frame des nächsten Stücks, bei Wiedergabe ist das also genau die Lane, bei linearen Abschnitten bis auf die Rundung. Nach einem Seek oder Plan Wechsel fährt der Fader in einem Stück vom alten zum neuen Wert (kein Knacken). Hatte die Spur im letzten Stück keinen Inhalt, springt er auf den Wert der Lane. Bei stehender Position oder im Vorzähler ist der Endwert gleich dem Anfangswert (Wert an der Stelle).
* **Abweichung von der Referenz:** blockweise linear, nicht sample genau. Der Fehler hängt von der Krümmung ab (im Test unter 1e-3 beim Pan und unter 4e-3 beim Pegel bei Blöcken bis 64 Frames, bei 256 Frames entsprechend größer). Ein Knick oder eine Stufe (`Hold`) wird über das Stück verschliffen, die Stufen Regel mit Teilen des Stücks an der Sample Grenze (ADR oben, Punkt 3) kommt mit Schritt 3 für Mute, `Hold` bei Pegel und Pan bleibt verschliffen (höchstens 5 ms). Fremde Rate des Plans: Lanes gelten nicht, die Spuren spielen mit ihren festen Werten, wie bei den Bereichen.
* **Live Werte.** `SetPlanTrack` für Pegel und Pan einer Spur mit Lane ist wirkungslos, solange die Lane Punkte hat. Der Override (`SetLaneOverride`) kommt mit Schritt 4.
* **Allokationsfrei.** Alle Felder (`lane_cursor`, `lane_gain`, `lane_pan`, `sweep`) entstehen in `PlanMixer::new`, die Tabellen der Lanes gehören dem Plan (Freigabe über den Rückgabe Ring wie bisher). Die Schleifen laufen über `plan.lanes.iter().take(PLAN_MAX_LANES)` und `get`/`get_mut`, keine Division durch 0 (`n.max(1)`, Spanne 0 liefert den linken Wert), nicht endliche Werte sind schon in `normalize` entfernt und werden in `lane_factors` zusätzlich abgefangen. `tests/no_alloc.rs` (`render_with_lanes_seek_loop_and_swaps_neither_allocates_nor_frees`) prüft Wiedergabe mit Lanes samt Seek, Schleife, Stop, Play und Plan Tausch.
* **Plan Bau** in `crates/app/src/plan_lanes.rs` (`build`), von `plan_build::build_plan` mit zwei Zeilen aufgerufen. `Off` wird ignoriert, `Read`, `Touch`, `Latch` und `Write` spielen wie `Read`. Ziele außer Pegel und Pan einer Spur des Projekts (Mute, Sends, Inserts, Master) fallen weg (Schritt 3), ebenso Lanes auf unbekannte `TrackId`. Mehr als 256 Lanes werden gekürzt, die Zahl steht auf `stderr`.
* **Abbildung der Werte.** Tick zu Sample über `TempoTable::tick_to_sample` des Plans. **Pegel:** der normalisierte Wert ist der Anteil der Bahn des Pegel Reglers (`Scale::Level`, ADR 0014 Nachtrag Spurkopf), stückweise linear zwischen (0, -72 dB), (0,25, -36 dB), (0,5, -12 dB), (0,75, 0 dB) und (1, +6 dB). Der Wert im Plan ist der Pegel in **dB**, `-72` und darunter ist stumm, die Engine blendet linear in dB und rechnet pro Stück in linear um (`10^(dB/20)`, höchstens `MAX_TRACK_GAIN`). Die Kennlinie steht in `plan_lanes.rs` noch einmal, weil `app` ohne das Feature `gui` `ui` nicht kennt (Hinweis im Quelltext). Im Modell gibt es keinen `ParamDescriptor` für den Spurpegel. Der Verlauf in dB stimmt mit `AutoLane::value_at` überein, solange beide Punkte eines Segments im selben Stück der Kennlinie liegen, sonst weicht er zwischen den Punkten leicht ab, die Punkte selbst stimmen. **Pan:** `2 * Wert - 1`, linear, also genau wie die Referenz.
* **Offen.** Mute Stufen, Sends, Master und Insert Parameter (Schritt 3), `SetLaneOverride` (Schritt 4). Die Kennlinie des Pegels sollte langfristig in `model` stehen (Änderung an `model`, braucht beide Personen), damit `ui` und `app` nicht zwei Kopien pflegen.

## Umgesetzt Schritt 5a: Automation Zeilen für Lautstärke und Pan

Die Song Seite zeigt Automation Zeilen unter einer Spur, zum Zeichnen. Aufnahme Modi (Touch, Latch, Write) und weitere Ziele (Stumm, Sends, Inserts, Master) sind Schritt 5b und später und werden nicht angeboten.

* **Zeigen:** Kontextmenü der Spur, Eintrag "Automation zeigen" oder "Automation verbergen". Das ist Zustand der Ansicht (`LanesShown` in `song::lane_rows`), nicht des Projekts, nicht gespeichert, ohne Undo. Unter der Spur steht je Lane eine Zeile (`LANE_ROW_H`) und, solange ein Ziel frei ist, die Zeile "+ Lane" mit je einem Knopf für "Lautstärke" und "Pan". Höchstens eine Lane je Ziel und Spur.
* **Zeilen in beiden Spalten:** die Spurliste bekommt `ListRow::Lane` und `ListRow::AddLane`, die Zeitleiste für jede dieser Zeilen eine Platzhalter Spur (`song::wiring`, Kennungen ab `LANE_ROW_ID_BASE`, Art Bus, ohne Clips, mit der Lane und der Farbe und dem festen Wert der Spur). So kommen beide Spalten aus derselben Liste und bleiben bündig (auch mit Akkord und Tempo Spur an). Platzhalter sind keine Spuren: Import und Aufnahme überspringen sie (`is_placeholder`). Das Ziehen einer Spur rechnet mit Blöcken (`track_layout::track_blocks`): eine Spur samt ihren Lane Zeilen ist eine Zeile.
* **Zeichnung** (`timeline::canvas::lanes`): Linie in der Spurfarbe nach `PointCurve::shape`, dieselbe Formel wie `AutoLane::value_at`, vor dem ersten und nach dem letzten Punkt waagrecht, `Hold` mit senkrechtem Sprung. Eine leere Lane zeigt den festen Wert der Spur gestrichelt und den Hinweis "Klick setzt einen Punkt". Eine Hilfslinie liegt bei 0 dB beziehungsweise der Pan Mitte.
* **Werte:** normalisiert 0 bis 1 wie im Modell. Lautstärke nutzt `Scale::Level` (Anteil der Bahn, dieselbe Kennlinie wie Fader und Spurkopf Regler), Anzeige in dB. Pan ist `2 * Wert - 1`, Anzeige `L 35 %`, `C`, `R 100 %`.
* **Bedienung** (`timeline::autolane`, `timeline::view::autolane`): Klick ins Leere setzt einen Punkt (Tick auf das Snap Raster, Umschalt ohne Raster, Wert aus der Mausposition; ein Punkt nach einer Stufe wird selbst eine Stufe). Ziehen verschiebt Punkte (Zeit mit Raster, Umschalt ohne, Wert frei, alles in 0 bis 1), Rahmen wählt mehrere, Umschalt oder Strg erweitern, Entf löscht, Escape bricht ab. Rechtsklick auf ein Segment wählt Hold, Linear, Ease In, Ease Out oder S Kurve, auf einen Punkt Löschen, überall "Lane entfernen". Alt+Ziehen im Segment biegt es (`PointCurve::Bend`, Betrag bis 1, nach oben ziehen hebt die Mitte). Der Wert steht als Hinweis am Zeiger und am gezogenen Punkt. Der Modus (Aus oder Lesen) ist ein Schalter im Kopf der Lane.
* **Undo:** `LaneEdit { track, before, after }` je Geste (ein Zug ist ein Schritt, die Vorschau ändert das Projekt nicht), `AddLaneEdit` und `RemoveLaneEdit` (`timeline::autolane_edit`). Sie laufen über `SongPage::edit_project` und die Historie wie alle Edits, haben keine Befehle an die Engine, und `project_edited` erhöht die Revision, damit der Song mit den Lanes an die app geht.
* **Duplizieren** einer Spur kopiert ihre Lanes mit neuen Kennungen und dem neuen Ziel.

Offen: Zeilenhöhe änderbar, Zeigen per Knopf im Spurkopf (heute nur im Menü, der Spurkopf hat keinen Platz für einen fünften Knopf), Lanes für Stumm, Sends, Inserts und Master, Aufnahme Modi.
