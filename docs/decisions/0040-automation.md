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

## Umgesetzt Schritt 3 (Mute, Sends, Master, Insert Parameter)

* **Plan.** `PlanTarget` kennt jetzt `TrackMute(usize)`, `Send { track, slot }`, `MasterVolume`, `Insert { track, slot, param, kind }` und `MasterInsert { slot, param, kind }`. `PlanTarget::track()` liefert für die Master Ziele `None`. `PlanLane` hat ein Feld `scale: Option<ParamScale>`, nur bei den Insert Zielen gesetzt. `Plan::normalize` verwirft zusätzlich: Send Plätze ab `MAX_SENDS`, Insert Plätze ab `INSERT_SLOTS`, einen Parameter jenseits von `InsertKind::param_count`, Insert Lanes ohne `ParamScale` und andere Lanes mit einer. Die Werte werden je Ziel begrenzt (Mute und Insert auf 0 bis 1, Send auf `LANE_SILENT_DB` bis `LANE_MAX_DB`, Master auf `LANE_SILENT_DB` bis `LANE_MASTER_MAX_DB`, +6,02 dB, linear 2,0 wie `MASTER_GAIN_MAX` der Brücke). `PLAN_MAX_LANES` (256) greift jetzt: 64 Spuren mit Pegel, Pan, Mute und zehn Sends sind 832 Ziele. Es gelten die ersten 256, Test in `plan.rs` und `tests/plan_lane_targets.rs`.
* **Einheiten im Plan.** Pegel, Send und Master in **dB** (die Engine blendet linear in dB, wie bei Schritt 2), Pan -1 bis 1, Mute 0 oder 1, Insert Parameter **normalisiert** (0 bis 1). Bei den Inserts bildet die Engine im Audio Thread mit `ParamScale::value` ab (`ParamDescriptor::denormalize`, nur lesend, keine Allokation) und blendet damit **im normalisierten Raum**, genau wie `AutoLane::value_at`. Eine Frequenz Lane läuft so logarithmisch wie der Regler. Würde der Plan Bau schon in Hertz umrechnen, spränge ein Verlauf von 20 Hz auf 20 kHz fast sofort in den hohen Bereich.
* **Abbildung im Plan Bau** (`crates/app/src/plan_lanes.rs`, `insert_params.rs`).
  * **Pegel von Spur, Send und Master:** dieselbe stückweise lineare Kennlinie (0 = -72 dB stumm, 0,25 = -36 dB, 0,5 = -12 dB, 0,75 = 0 dB, 1 = +6 dB). Geprüft: Fader im Mixer und Master Zeile der Spurliste nutzen `Scale::Level`. Die Sends haben in der Oberfläche keinen Regler (nur den dB Wert mit Mausrad, Höchstwert +6 dB), die Kennlinie der Fader ist die naheliegende Bahn. Der kleine Master Regler der Titelleiste (`chrome::volume`: -60 bis +6 dB, 0 dB bei 75 Prozent, links linear in dB, rechts davon linear in dB, unter 1 Prozent stumm) hat eine **andere** Bahn für denselben Wert. Die Lane folgt `Scale::Level`, weil Mixer und Master Zeile (dort steht später die Zeile der Lane) sie benutzen.
  * **Mute:** ab 0,5 stumm (Wert 1), sonst hörbar (0), die Kurve jedes Punkts wird `Hold`.
  * **Insert Parameter:** `ParamId(n)` ist der Index `n` der Parametertabelle des Effekts im Platz (`crates/engine/src/insert.rs`). Welcher Effekt im Platz steckt, folgt aus dem Namen (`kind_from_name`, wie `FxKind::from_name`). Es gibt für die eingebauten Effekte noch keine `ParamDescriptor`, `insert_params.rs` baut sie aus einer Tabelle, die der der Oberfläche (`ui::fx_params`) und der Engine entspricht: linear, logarithmisch (`Curve::Exponential`) oder gestuft (`Curve::Stepped`, Schalter mit 2, Wahl mit n Stufen). Eine logarithmische Kennlinie mit Minimum 0 oder darunter (Delay Zeit, Hold, Hochpass) verschiebt die Oberfläche um `1 - min`, der Descriptor kennt nur `min > 0`: er deckt den verschobenen Bereich ab, `ParamScale` zieht die Verschiebung wieder ab. Ein Test (Feature `gui`) vergleicht jeden Parameter in 41 Punkten mit `KnobSpec::from_frac`, Schalter und Wahl mit den Werten der Oberfläche.
  * **Nicht automatisierbar** (`automatable = false`, die Lane fällt im Plan Bau weg): Stufenzahl des Phasers (Wahl aus 4, 6, 8, 12, nicht gleichmäßig verteilt, `Curve::Stepped` kann sie nicht abbilden), 2x Oversampling der Sättigung (ändert den Rechenweg), Hörmodus des De Essers (Abhörhilfe).
  * **Ziele und Listen:** Spurziele aus `Track::lanes` (über die `TrackId` im Ziel auf den Plan Index), Master Ziele aus `Project::master_lanes`. Ein Master Ziel in `Track::lanes` und ein Spurziel in `master_lanes` gelten nicht. Es fallen weg: unbekannte Spuren, ein Send Platz ohne Bus als Ziel, **ein stummer Send** (die Lane ersetzt den Pegel und dürfte ihn sonst gegen `Send::mute` hören lassen), Plätze ohne eingebauten Effekt, Parameter jenseits der Tabelle (auch `ParamId` ab 256) oder ohne `automatable`. Bei mehr als 256 Lanes fallen zuerst die des Masters, dann die hinteren Spuren weg (`PlanLanes::dropped`).
* **Neuer Plan statt Live Wert** (`plan_live::mix_changes`): Schaltet ein Send um, dessen Pegel eine Lane führt, oder wechselt die Art eines Effekts unter einer Insert Lane (Spur oder Master), gibt `mix_changes` `None` zurück, die Engine bekommt einen neuen Plan. Alles andere bleibt Live Wert, auch ein geänderter Send Pegel unter einer Lane (die Lane ersetzt ihn).
* **Auswertung in der Engine** (`plan_mix.rs`, `playback.rs`, `engine.rs`).
  * **Teilen an der Stufe.** `Playback::render` kürzt das Stück auf das nächste Sample, an dem eine Lane springt (`PlanMixer::next_step`): der Punkt am Ende eines `Hold` Abschnitts, bei Mute Lanes jeder Punkt (nicht der erste, vor ihm gilt sein Wert). Die Stufe beginnt damit auf ihrem Sample. Der Endwert eines Stücks vor einer Stufe ist noch der alte Wert (`lane_value_before`), sonst verschliffe das Stück davor. **`Hold` gilt jetzt auch für Pegel, Pan, Sends, Master und Insert Parameter**, nicht nur für Mute. Ein Stück von mindestens einem Frame wird nie unterschritten (`max(1)`), die Kosten sind eine Binärsuche je Lane und Stück.
  * **Mute.** Eine Mute Lane ersetzt `PlanTrack::mute` (Solo bleibt). Die Stufe läuft über die Rampe von `PARAM_RAMP_MS` (10 ms, wie das Mute heute schaltet), der erste Frame der Stufe ist noch der alte Pegel. Hat die Spur auch eine Pegel oder Pan Lane, führt die Lane den Fader (Verlauf über das Stück, Schritt 2), und Mute und Solo laufen über ein eigenes **Tor** je Spur (`gates`, Rampe über `PARAM_RAMP_MS`). Sonst spränge ein Stück von einem Frame (Stufe kurz vor dem Blockende) hart. Endet die Lane (Planwechsel), übernimmt der Fader den Stand des Tors (`fl = fl * tor`), ohne Sprung. Ohne Lane steckt Mute und Solo wie bisher im Fader.
  * **Sends.** Der Pegel einer Lane (dB am **Ende** des Stücks) ersetzt `PlanSend::level` und geht an die Rampe des Send Platzes (10 ms). Ein Send ohne Ziel bleibt still. Stumm und Solo der Spur wirken wie bisher.
  * **Master Lautstärke.** `PlanMixer::master_gain_end` meldet den Endwert (linear, höchstens 2,0), `Playback::master_lane` gibt ihn der Engine. Die Lane **ersetzt die Master Stufe der Engine** (`Command::SetMaster`): der Faktor läuft über das Stück linear vom Stand der Stufe zum Endwert, danach steht die Rampe dort. Ohne Lane läuft sie auf den festen Wert zurück (10 ms, kein Sprung).
  * **Insert Parameter.** Je Stück ein Zielwert (der Wert am Ende, vor einer Stufe der alte) an `InsertChain::set_param`, Plan Spuren über `PlanTrack::inserts`, der Master über seine eigene Kette (`Playback::render` bekommt sie mit). Nur wenn im Platz die Art `kind` des Ziels steckt (sonst wirkungslos, etwa kurz nach einem Wechsel des Effekts, bevor der neue Plan da ist). `lane_last` je Lane merkt den zuletzt gesendeten Wert und spart gleiche Aufrufe. Der Merker wird nach **jedem Befehl an eine Kette** (`Engine::chain_mut`, `PlanMixer::chain_mut`: Art, Parameter, Bypass, Sidechain) und nach jedem Planwechsel geleert, die Lane schickt ihre Werte dann neu. Sie gewinnt also gegen einen Reglerwert aus der Oberfläche (Schritt 4 macht daraus den Override).
  * **Audio Thread.** Neue Felder (`lane_mute`, `lane_send`, `master_gain`, `lane_last`, `gates`) entstehen in `PlanMixer::new`. `set_param` auf einer Instanz ist ein Setzen von Zielwerten (die Bausteine in `dsp` glätten selbst), ohne Allokation und Sperre (Parameter werden vorher gegen `param_count` und `is_finite` geprüft, `ParamScale::value` ist eine reine Rechnung). Alle Indizes laufen über `get` und `get_mut`, `n.max(1)` vor Teilungen, `checked_mul` und `checked_add` beim Send Index, `saturating_sub` bei Samples. `tests/no_alloc.rs` (`render_with_lanes_seek_loop_and_swaps_neither_allocates_nor_frees`) spielt jetzt auch Mute (Stufen), Sends (mit `Hold`), Master Lautstärke und Insert Parameter von Spur und Master, dazu Befehle an die Ketten, Seek, Schleife, Stop und Play und Planwechsel.
* **Tests.** `crates/engine/tests/plan_lane_targets.rs` (Rendern gegen `AutoLane::value_at` und gegen genaue Pegel): `Hold` bei Pegel und Pan beginnt auf dem Sample, Mute Stufe sample genau (Stufe bei 5000, 5119, 5120, 5121, 5375, Blöcke von 1 bis 300), monoton fallende Rampe von höchstens 480 Frames, größter Sprung ein Rampenschritt (mit und ohne Pegel Lane), Mute Lane ersetzt das feste Mute und Solo bleibt, Send Lane ersetzt den Pegel (feste 0, Lane -6 dB) und bleibt auf einem freien Platz wirkungslos, Master Lane ersetzt die Stufe und folgt der Referenz (dB, Toleranz 4e-3), Rückkehr zur festen Stufe ohne Sprung, Insert Parameter in Spur und Master Kette, falsche Art ohne Wirkung, Befehl an die Kette und Lane gewinnt neu, Kappung bei 256. Dazu die Tests in `lane_eval.rs` (`lane_value_before`, `next_step`), `plan.rs` (Normalisierung), `plan_lanes.rs`, `insert_params.rs`, `plan_live.rs`.
* **Abweichung von der Referenz.** Wie bei Schritt 2 blockweise linear. `Hold` ist jetzt nicht mehr verschliffen, sondern beginnt auf dem Sample und läuft dann in höchstens einem Stück (bis 256 Frames, rund 5 ms) zum neuen Wert (Pegel, Pan) oder über die 10 ms Rampe (Sends, Mute). Ein `Hold` Sprung bei Pegel oder Pan ist also eine kurze Rampe, kein harter Sprung (ein Stück von einem Frame vor dem Blockende ist dort ein harter Sprung, das gilt als die Stufe selbst). Der Verlauf der Sends und des Masters ist wie bei Pegel in dB linear.
* **Offen.**
  * **(erledigt in Schritt 4) Master Lautstärke und Brücke.** Die Master Lautstärke der Oberfläche (`MASTER_VOLUME`, Regler der Titelleiste, Mixer und Master Zeile) wirkt in der Brücke (`MasterGain`, nach `Engine::render`), nicht in der Engine. Die Lane ersetzt die Master Stufe **der Engine**, die Brücke wirkt dahinter weiter: beide Werte multiplizieren sich, solange die Oberfläche den Fader nicht auf 0 dB stellt. Außerdem steht die Master Stufe der Engine ohne `SetMaster` auf 0,8 (`Engine::new`), die app schickt `SetMaster` nur in Tests. Eine Lane bei 0 dB klingt dadurch um 1,9 dB lauter als der Fader auf 0 dB. Wer die Master Stufe besitzen soll (Engine statt Brücke, oder Kopplung beim Override), gehört zu Schritt 4 (`SetLaneOverride`, der Regler der Oberfläche sendet `SetParam` an die Brücke, nicht an die Engine).
  * **Pegel Kennlinie in `model`** (siehe Schritt 2): jetzt drei Verbraucher in `app` (Spur, Send, Master), und die Titelleiste hat eine eigene Bahn.
  * **Plugin Parameter** (Schritt 6): `ParamId` als Index der Engine Tabelle gilt nur für die eingebauten Effekte.
  * **(erledigt in Schritt 4) Send Pegel unter einer Lane** ist als Live Wert (`SendLevel`) wirkungslos, bis der Override da ist.

## Umgesetzt Schritt 5a: Automation Zeilen für Lautstärke und Pan

Die Song Seite zeigt Automation Zeilen unter einer Spur, zum Zeichnen. Aufnahme Modi (Touch, Latch, Write) und weitere Ziele (Stumm, Sends, Inserts, Master) folgten in Schritt 5b und 5c.

* **Zeigen:** Kontextmenü der Spur, Eintrag "Automation zeigen" oder "Automation verbergen". Das ist Zustand der Ansicht (`LanesShown` in `song::lane_rows`), nicht des Projekts, nicht gespeichert, ohne Undo. Unter der Spur steht je Lane eine Zeile (`LANE_ROW_H`) und, solange ein Ziel frei ist, die Zeile "+ Lane" mit je einem Knopf für "Lautstärke" und "Pan". Höchstens eine Lane je Ziel und Spur.
* **Zeilen in beiden Spalten:** die Spurliste bekommt `ListRow::Lane` und `ListRow::AddLane`, die Zeitleiste für jede dieser Zeilen eine Platzhalter Spur (`song::wiring`, Kennungen ab `LANE_ROW_ID_BASE`, Art Bus, ohne Clips, mit der Lane und der Farbe und dem festen Wert der Spur). So kommen beide Spalten aus derselben Liste und bleiben bündig (auch mit Akkord und Tempo Spur an). Platzhalter sind keine Spuren: Import und Aufnahme überspringen sie (`is_placeholder`). Das Ziehen einer Spur rechnet mit Blöcken (`track_layout::track_blocks`): eine Spur samt ihren Lane Zeilen ist eine Zeile.
* **Zeichnung** (`timeline::canvas::lanes`): Linie in der Spurfarbe nach `PointCurve::shape`, dieselbe Formel wie `AutoLane::value_at`, vor dem ersten und nach dem letzten Punkt waagrecht, `Hold` mit senkrechtem Sprung. Eine leere Lane zeigt den festen Wert der Spur gestrichelt und den Hinweis "Klick setzt einen Punkt". Eine Hilfslinie liegt bei 0 dB beziehungsweise der Pan Mitte.
* **Werte:** normalisiert 0 bis 1 wie im Modell. Lautstärke nutzt `Scale::Level` (Anteil der Bahn, dieselbe Kennlinie wie Fader und Spurkopf Regler), Anzeige in dB. Pan ist `2 * Wert - 1`, Anzeige `L 35 %`, `C`, `R 100 %`.
* **Bedienung** (`timeline::autolane`, `timeline::view::autolane`): Klick ins Leere setzt einen Punkt (Tick auf das Snap Raster, Umschalt ohne Raster, Wert aus der Mausposition; ein Punkt nach einer Stufe wird selbst eine Stufe). Ziehen verschiebt Punkte (Zeit mit Raster, Umschalt ohne, Wert frei, alles in 0 bis 1), Rahmen wählt mehrere, Umschalt oder Strg erweitern, Entf löscht, Escape bricht ab. Rechtsklick auf ein Segment wählt Hold, Linear, Ease In, Ease Out oder S Kurve, auf einen Punkt Löschen, überall "Lane entfernen". Alt+Ziehen im Segment biegt es (`PointCurve::Bend`, Betrag bis 1, nach oben ziehen hebt die Mitte). Der Wert steht als Hinweis am Zeiger und am gezogenen Punkt. Der Modus (Aus oder Lesen) ist ein Schalter im Kopf der Lane.
* **Undo:** `LaneEdit { track, before, after }` je Geste (ein Zug ist ein Schritt, die Vorschau ändert das Projekt nicht), `AddLaneEdit` und `RemoveLaneEdit` (`timeline::autolane_edit`). Sie laufen über `SongPage::edit_project` und die Historie wie alle Edits, haben keine Befehle an die Engine, und `project_edited` erhöht die Revision, damit der Song mit den Lanes an die app geht.
* **Duplizieren** einer Spur kopiert ihre Lanes mit neuen Kennungen und dem neuen Ziel.

Offen: Zeilenhöhe änderbar, Zeigen per Knopf im Spurkopf (heute nur im Menü, der Spurkopf hat keinen Platz für einen fünften Knopf), Lanes für Stumm, Sends, Inserts und Master, Aufnahme Modi.

## Umgesetzt Schritt 4 (Override, Master Besitz, fester Insert Wert)

`protocol` hat `Command::SetLaneOverride { lane: u32, on: bool }`, `PROTOCOL_VERSION` ist 3, `Command` bleibt `Copy` und 16 Bytes (Nachtrag in [0002](0002-protocol-v1.md)). Die Mock Engine der Oberfläche (`ui::mock`) ignoriert den Befehl. Das ist die einzige Änderung in `crates/ui`.

### Engine

* **Zustand nach Kennung.** `PlanMixer::overrides` ist ein beim Anlegen reserviertes Feld mit `PLAN_MAX_LANES` Einträgen (`id`, `on`, `weight`, `live`), die ersten `override_len` gelten. Der Zustand hängt an `PlanLane::id`, nicht am Index im Plan: ein Planwechsel mit anderer Reihenfolge der Lanes ändert nichts am Override. Das Feld ist nicht wie `lane_cursor` nach Index geordnet, weil der Index mit jedem Plan wechselt und sonst bei jedem Tausch umgerechnet werden müsste. Je Stück und Lane kostet das eine Suche über die belegten Einträge, bei keinem Override ein Vergleich. Sind alle 256 Plätze belegt, bleibt ein weiterer Override ohne Wirkung. Ein Eintrag verschwindet, wenn sein Rückgleiten fertig ist, auch ohne Lane im Plan.
* **An.** Die Lane wird in `PlanMixer::eval_lanes` übersprungen, als gäbe es sie nicht. Pegel, Pan, Mute und Send folgen `PlanTrack` (`SetPlanTrack`), Insert Parameter den Befehlen an die Kette. Eine **Master Lane** läuft bei Override weiter und gibt den Fader der Oberfläche weiter (siehe Master). Der Übergang vom Wert der Lane zum Live Wert läuft über die vorhandenen Wege (Rampe oder Verlauf über das Stück, Lane Ende macht der Fader über das Tor ohne Sprung).
* **Aus.** `weight` fällt von 1 auf 0, in `OVERRIDE_RELEASE_MS` = 50 ms (Echtzeit, auch bei stehendem Transport). Je Stück mischt `Release::mix` zwischen Live Wert und Kurve, am Anfang und am Ende des Stücks (damit der Verlauf stetig ist): Pegel und Send in **dB**, Master in dB gegen 0 dB, Pan in seiner Einheit, Insert Parameter in der Einheit des Effekts. **Mute** (Stufen) gleitet nicht, die Lane gilt nach dem Override sofort.
* **Live Wert eines Insert Parameters.** Die Ketten haben keinen Lesezugriff. Die Engine merkt sich deshalb den Wert des letzten `SetInsertParam` für jede Lane mit Eintrag, die genau diesen Parameter führt (`Playback::note_insert_value`, Suche über die Lanes des Plans, nur wenn ein Override besteht). Fehlt er (der Befehl kam vor dem Override), springt der Wert zur Kurve, die Effekte glätten selbst. **Reihenfolge für die Oberfläche: erst Override an, dann der Wert.**
* **Master.** `Playback::master_lane` ist jetzt ein **Faktor**: die Engine setzt `master * Faktor` (feste Stufe `Engine::master`, 0,8 ohne `SetMaster`), vorher ersetzte die Lane die Stufe. Der Faktor ist höchstens 2,0 (`MASTER_MAX_GAIN`), mit der Stufe also höchstens 1,6. Den Fader der Oberfläche bekommt die Engine als **Live Wert** der Master Lane über den engine internen Befehl `Command::SetMasterLive(f32)` (linear, kein Protokoll Befehl, `protocol` bleibt bei Version 3): bei Override gilt er statt der Lane, beim Rückgleiten ist er der Ausgangspunkt (Mischen in dB zwischen Fader und Kurve). Ohne Master Lane im Plan hat er in der Engine keine Wirkung.
* **Audio Thread.** Alle Felder entstehen in `PlanMixer::new`. `set_override`, `note_insert_value`, `advance_overrides` und `eval_lanes` allokieren nicht, sperren nicht und laufen über `get`, `get_mut`, `iter` und `max(1)`, `swap` per Zuweisung beim Entfernen. `tests/no_alloc.rs` (`render_with_lanes_seek_loop_and_swaps_neither_allocates_nor_frees`) schaltet Overrides an und aus (Lanes aller Ziele), dazu Live Werte, Plan Tausch, Seek, Schleife, Stop und Play, und füllt die Tabelle über ihre Grenze.

### Master Besitz (Entscheidung des Orchestrators)

Der Fader der Oberfläche (`MASTER_VOLUME`) wirkt in der Brücke (`MasterGain`, nach `Engine::render`), die feste Stufe 0,8 bleibt in der Engine.

* Eine Master Lautstärke Lane wirkt **als Master Fader**: die Engine multipliziert die feste Stufe mit ihr (siehe oben).
* Solange der zuletzt übergebene Plan eine Master Lautstärke Lane hat (der Plan Bau lässt Lanes mit Modus `Off` und ohne Punkte weg, `Read`, `Touch`, `Latch` und `Write` zählen), setzt die Brücke `MasterGain` auf **1,0** (`BridgeCore::apply_master_gain`, geschaltet durch `PlanInbox::has_master_lane`), **auch bei Override**: dann wirkt der Fader in der Engine (Live Wert, siehe oben), nicht in der Brücke, und der Gesamtpegel (Brücke mal Engine) geht beim Ein und Ausschalten des Overrides ohne Sprung vom Fader zur Kurve, weil die Brücke sich dabei nie ändert. Nach einem Plan ohne die Lane und ohne Plan folgt die Brücke dem Fader. Eine neue Engine (`adopt`) hat bis zu ihrem ersten Plan keine Lanes (`PlanInbox::engine_changed` leert sie), der Fader wirkt dann wieder in der Brücke. Der Wert des Faders steht in `BridgeCore::master_fader`, auch solange die Brücke auf 1,0 steht, und geht bei jedem `apply_master_gain` als `SetMasterLive` an die Engine.
* **Folge:** eine Lane bei 0 dB klingt genau so laut wie der Fader bei 0 dB (Test `a_master_lane_at_0_db_sounds_like_the_fader_at_0_db`). Das Rückgleiten läuft in 50 ms vom Fader zur Kurve, auch bei Fader ungleich 0 dB (Test `the_master_level_glides_from_the_fader_to_the_curve_without_a_jump`). Beim Wechsel zwischen Plan mit und ohne Master Lane (Plan Wechsel, nicht Override) wechseln Brücke (15 ms) und Engine unabhängig, dort bleibt es bei der Überblendung des Plans.

### Fester Insert Wert zurück

Die Engine hat keinen festen Wert der Effekt Parameter, er steckt in der Oberfläche und im Abgleich der Brücke (`InsertMirror::params`, `MasterMirror::params`, jeweils der letzte Reglerwert). `PlanInbox` kennt die Lanes des zuletzt übergebenen Plans (`LaneKind`).

* **Lane entfällt** (neuer Plan ohne sie, Modus `Off`, Lane entfernt): `PlanInbox::lanes_changed` ruft `restore_param` des Abgleichs mit `start`. Ist der Reglerwert bekannt, gilt der Ist Stand des Parameters als unbekannt und der nächste Abgleich schickt `SetInsertParam` mit dem Wert neu. Ist er unbekannt (der Regler wurde nie bewegt), schickt der Abgleich den Startwert aus `insert_params::param_start`. Die Instanz bleibt und mit ihr die Fahne eines Halls. Stetige Regler glättet der Effekt selbst, der Übergang ist weich. Wahlwerte und Schalter (Kennlinie, Detektor, Stufen) haben keinen Zwischenwert: sie gelten sofort, wie beim Umschalten von Hand, soweit der Effekt sie nicht selbst überblendet.
* **Override an** (`lane_override_changed`): derselbe Weg ohne `start`. Ein bekannter Wert geht sofort zurück (der Effekt springt nicht auf dem Wert der Lane stehen, bis der Regler sich bewegt), ein unbekannter bleibt auf dem Wert der Lane (gleich kommt der Wert der Geste).
* Der Befehl `SetLaneOverride` geht vor diesen Befehlen in den Ring, die Engine merkt sich den zurückgeschickten Wert als Live Wert für das Rückgleiten.
* Overrides von Lanes, die der nächste Plan nicht mehr hat, schaltet die Brücke aus (`SetLaneOverride { on: false }`), sonst hielten sie Plätze der Engine.

### API für die Oberfläche (nächster Schritt: Touch, Latch, Write)

Die Oberfläche schickt `Command::SetLaneOverride { lane, on }` über `EngineLink::send`, `lane` ist `AutoLane::id.0`. Dazu `BridgeCore::set_lane_override(lane, on)` und `EngineBridge::set_lane_override(lane, on)` als Abkürzung. Die Brücke setzt den Befehl um (Engine, fester Insert Wert, Master Fader, neue Engine bekommt Overrides wieder).

* **Reihenfolge:** erst Override an, dann die Reglerwerte (`SetParam` für `MASTER_VOLUME`, Mixer Werte über das Modell mit `plan_live`, `set_insert_param`, `set_master_insert_param`), zum Schluss den Override aus. Die Engine gleitet vom **zuletzt gesendeten** Wert zur Kurve in rund 50 ms.
* **Spur Regler** (Pegel, Pan, Mute, Send Pegel) kommen als Live Werte wie bisher über die Änderung des Projekts (`plan_live::mix_changes`, `SetPlanTrack`). Eine Spur Lane braucht dafür keinen Plan Wechsel.
* **Modus Logik:** Touch: an beim Greifen, aus beim Loslassen. Latch: an beim Greifen, aus beim Stopp. Write: an mit dem Start des Transports, aus beim Stopp. Beim Stopp gleitet die Engine auch bei stehendem Transport zur Kurve zurück.
* Die Lane muss im zuletzt übergebenen Plan stehen (Modus nicht `Off`, mindestens ein Punkt). Beim ersten Aufnehmen in eine leere Lane gibt es noch nichts zu überschreiben.
* **Schreiben der Punkte:** der Verlauf der Geste (`Event::Position` und Reglerwert) ist Sache der Oberfläche, ein Undo Schritt je Geste (siehe oben, "Aufnahme von Automation"). Nach dem Schreiben baut der Song einen neuen Plan, der Override überlebt ihn per Lane Kennung.

### Tests

`crates/engine/tests/lane_override.rs` (Override an folgt dem Fader, Rückgleiten in 50 ms ohne Sprung und monoton, bei stehendem Transport, Planwechsel mit anderer Reihenfolge, andere Lanes bleiben, unbekannte Kennung, Pan, Mute, Send, Master gleich laut wie die Stufe und Rückgleiten, Insert mit und ohne Live Wert), `plan_lane_targets.rs` (Master Lane multipliziert), `no_alloc.rs`, Tests in `plan_mix.rs` (Tabelle). In `app`: `bridge.rs` (Master Lane gleich Fader, Override gibt den Master dem Fader, Plan ohne Lane, neue Engine), `plan_link.rs` (fester Wert bei Override und Lane Ende, Neubau ohne bekannten Wert, Master führt, neue Engine), `master_sync.rs`. Protokoll: `protocol_version_is_3`.

### Offen

* Insert Parameter ohne bekannten Reglerwert bleiben bei einem **neuen Override** auf dem Wert der Lane. Behebbar, wenn die Oberfläche beim Öffnen eines Effektfensters alle Reglerwerte meldet oder die Ketten Werte lesen können.
* Das Rückgleiten eines Insert Parameters mischt in der Einheit des Effekts (linear), nicht im normalisierten Raum der Lane (bei Frequenzen also nicht logarithmisch). Für 50 ms unhörbar.
* Master Insert Reglerwerte sind unbekannt, solange das Effektfenster keine Master Plätze öffnet: dort greift beim Entfernen einer Lane immer der Neubau.

## Umgesetzt Schritt 5b (weitere Ziele)

Die Automation Zeilen bieten jetzt alle Ziele an, die die Engine abspielt (Schritt 3): Mute, Sends, Parameter der eingebauten Effekte und beim Master Lautstärke und Master Inserts. Aufnahme Modi und Plugin Parameter bleiben offen.

* **Menü "+ Lane".** Die Zeile "+ Lane" hat einen Knopf, der ein Menü öffnet (`song::lane_rows_view::menu`, Logik in `timeline::lane_target::add_menu`): Lautstärke, Pan, Mute, "Sends" (ein Eintrag je belegtem Send, "Send A → Hall") und "Inserts" (ein Untermenü je belegtem Platz mit eingebautem Effekt, darin die automatisierbaren Parameter mit Namen). Ein Untermenü ersetzt die Liste durch seine Einträge, "‹ Name" oben geht zurück (kein Aufklappen zur Seite). Belegte Ziele und leere Untermenüs sind ausgegraut und tun nichts. Die Zeile verschwindet, wenn nichts mehr frei ist. Plätze mit Plugins ohne Tabelle (nicht eingebaut) fehlen im Menü. Beim Master gibt es Lautstärke und "Inserts".
* **ParamId und Namen.** `ParamId(n)` ist der Index `n` der Tabelle des Effekts, die Art folgt aus dem Platznamen (`FxKind::from_name`). Die Namen und Bereiche kommen aus `ui::fx_params` (`FxKind::param`, `param_label`, beim EQ mit dem Band: "Peak 1 Freq"). `ui` kennt `app` nicht, die Tabelle in `app/src/insert_params.rs` steht deshalb noch einmal. Die Reihenfolge hält in `ui` ein Test fest (`the_param_order_is_pinned_to_the_ui_table`: alle Namen aller Arten in Reihenfolge), in `app` vergleicht ein Test (Feature `gui`) die Abbildung mit `KnobSpec`. Nicht automatisierbar ist, was `app` ausnimmt: Phaser Stufen, Sättigung 2x Oversampling, De Esser Hörmodus. Dieselbe Liste steht als `FxKind::automatable` in `ui` (drei Einträge, doppelt gepflegt, der Test in `fx_params` hält sie fest).
* **Anzeige der Werte** (`LaneScale`): Lautstärke von Spur und Master und Send Pegel über `Scale::Level` in dB (wie die Fader), Pan wie bisher, Mute als "an" (ab 0,5) und "aus", Insert Parameter über `KnobSpec::from_frac` und `format` in der Einheit des Reglers (Hz, ms, dB, %), Schalter als "an" und "aus", eine Wahl mit der Beschriftung des Segments. Das ist dieselbe Abbildung wie in `app`, damit zeigt die Zeile, was die Engine spielt.
* **Stufen.** Mute, Schalter und Wahl springen: `normalize_steps` setzt beim Melden eines Edits jeden Punkt auf eine Stufe (gleichmäßig zwischen 0 und 1, wie `Curve::Stepped`) und auf `Hold`. Die Vorschau beim Ziehen zeigt noch den freien Wert, der Edit hat die Stufen.
* **Leere Lane.** Sie zeigt den festen Wert gestrichelt: Fader, Pan und Mute der Spur, den Pegel des Sends. Master Lautstärke zeigt 0 dB und Insert Parameter den Standard des Reglers, denn diese Werte stehen nicht im Projekt (die Regler halten sie in der Oberfläche).
* **Master.** Rechtsklick auf die Master Zeile: "Automation zeigen" oder "Automation verbergen" (`LanesShown::master`, Zustand der Ansicht). Die Zeilen (`ListRow::MasterLane`, `ListRow::MasterAddLane`) stehen ganz oben im scrollenden Teil der Spurliste, direkt unter der festen Master Zeile und vor der ersten Spur, mit einem Platzhalter in der Zeitleiste (grau, `wiring::MASTER_LANE_COLOR`). Die Höhe zählt nicht zu den Blöcken der Spuren (`master_lanes_h`): Ziehen einer Spur und die Einfügemarke ziehen sie ab. Edits laufen gegen `Project::master_lanes`.
* **Edits.** `LaneEdit`, `AddLaneEdit` und `RemoveLaneEdit` tragen statt `track: TrackId` einen `owner: LaneOwner` (`Track(TrackId)` oder `Master`), `add_lane_edit` weist ein Ziel ab, das nicht zum Besitzer passt. Ein Undo Schritt je Geste wie bisher, keine Befehle an die Engine.
* **Ziel fehlt.** Wird ein Send geleert oder sein Zielbus gelöscht, ein Insert Platz geleert oder durch ein Plugin ohne Tabelle ersetzt oder liegt der Parameter außerhalb der Tabelle, bleibt die Lane im Projekt. Ihr Kopf zeigt "… · Ziel fehlt", Kopf und Linie sind gedimmt, Entfernen geht weiter. Die Engine spielt solche Lanes nicht (Plan Bau lässt sie weg). Es wird nichts automatisch gelöscht.
* **Offen.**
  * **Wechsel der Effektart.** Das Ziel einer Insert Lane (`Insert { track, slot, param }`) speichert die Art des Effekts nicht. Wird `EQ` auf Platz A durch `Comp` ersetzt, zeigt die Lane denselben Index im neuen Effekt (Name und Einheit folgen dem neuen Effekt), solange er in der Tabelle liegt, und "Ziel fehlt" erst, wenn der Index fehlt. Die Anzeige kann einen Wechsel nicht erkennen, ohne dass das Modell die Art im Ziel führt (Änderung an `model`, braucht beide Personen). `plan_live` gibt beim Wechsel schon einen neuen Plan.
  * **Plugin Parameter** (Schritt 6) und Aufnahme Modi.
  * Der EQ Eintrag im Menü hat 20 Parameter, das Menü scrollt ab 360 Pixel Höhe.
  * Die Master Zeilen scrollen mit (sie liegen im scrollenden Teil, nicht im festen Kopf): bei vielen Spuren sind sie oben aus dem Bild.

## Umgesetzt Schritt 5c (Aufnahme)

Touch, Latch und Write schreiben Automation per Regler. Alles liegt in `crates/ui`, `model`, `protocol` und `engine` bleiben unverändert, `app` braucht nichts (der Befehl `SetLaneOverride` kommt über `EngineLink::send` an die Brücke, Schritt 4).

### Bedienung

* Der Schalter im Kopf der Lane schaltet bei jedem Klick weiter: **Lesen, Touch, Latch, Write, Aus**, dann wieder Lesen. Die aufnehmenden Modi stehen in der Farbe der scharfen Aufnahme (`Theme::rec_armed`). Der Modus ist ein `LaneEdit` wie bisher (undo bar).
* Aufgenommen wird nur bei **laufendem Transport**. Bei stehendem Transport tut kein Regler etwas Besonderes.
* **Touch:** der erste Wert beim Greifen schaltet den Override der Lane an, die Strecke läuft bis zum Loslassen, dann geht der Override aus und die Strecke wird geschrieben. Loslassen ist der Zeiger (linke Maustaste, im ganzen Fenster erfasst, auch in den Effektfenstern, die als Overlay im selben Fenster liegen) oder, bei Mausrad und Tasten ohne gehaltenen Zeiger, [`IDLE_RELEASE`] = 300 ms ohne neuen Wert. Hält der Zeiger still, bleibt die Berührung; dabei schreibt die Lane den gehaltenen Wert weiter.
* **Latch:** wie Touch ab der ersten Berührung, aber Override und Schreiben des letzten Werts laufen bis zum **Stopp** (auch Pause). Loslassen ändert nichts.
* **Write:** ab Play schreibt die Lane durchgehend den aktuellen Reglerwert, der Override bleibt bis zum Stopp an. Der Anfangswert ist der Stand des Reglers (Spur Regler aus dem Projekt, Master Fader, Effekt Regler aus `fx_values`, Standard solange nie bewegt). Ist er unbekannt (Send ohne Ziel), beginnt die Strecke mit der ersten Bewegung.
* Ein Durchlauf ist ein Undo Schritt (`RecordLaneEdit`, Name "Automation aufnehmen"): bei Touch je Berührung, bei Latch und Write je Durchlauf bis Stopp.
* Während der Aufnahme zeigt die Zeile die neue Strecke live (Vorschau), das Projekt, die Revision und der Plan ändern sich erst beim Abschluss.

### Wo die Regler eingehängt sind

Die gemeinsame Stelle ist die Shell (`shell/record.rs`): jede Quelle ruft `Shell::rec_control` **vor** dem Weitergeben des Werts, damit `SetLaneOverride { on: true }` vor dem ersten Wert bei der Engine ist (Reihenfolge aus Schritt 4).

| Regler | Stelle in der Shell |
|---|---|
| Fader, Pan, Send Pegel, Mute im Dock Mixer, im Vollbild Mixer und im Fenster der Spur | `apply_mixer` (`MixerEvent::Volume`, `Pan`, `SendLevel`, `Flag`) |
| Fader im Spurkopf, Send Pegel der Spurliste, Mute Knopf | `SongEvent::Volume`, `SetSend`, `Edit` |
| Master Fader (Transportleiste, Vollbild Mixer, Master Zeile) | `send_volume` |
| Regler der Effekte (Fenster und Inspektor des Vollbild Mixers, Spur und Master) | `set_effect_param`, `set_inspector_param` |

Normalisiert wird wie in der Lane Zeile: Pegel über `Scale::Level`, Pan über `Scale::Pan`, Effekt Regler über `FxParam::frac_of` (Umkehrung von `value_at`), Mute 0 oder 1. Parameter, die `app` nicht automatisiert (`FxKind::automatable`), geben kein Ziel. Das Zurücksetzen eines Fensters und Befehle wie `FxDrop` sind keine Regler Gesten und werden nicht aufgenommen. Der Spurkopf hat keinen Pan Regler (Pan geht über Mixer und Spurfenster).

### Position und Strecken

* Die Position ist die des Abspielkopfs der Oberfläche (`SongPage::playhead_at`, tempotreu seit PR 278), je Bild des 16 ms Takts und bei jedem Reglerwert abgetastet. Gleiche Werte in Folge bleiben ein Segment, damit ein langes Halten nichts anhäuft. Ab `COMPACT_AT` = 2048 Messpunkten vereinfacht der Recorder die Strecke zwischendurch.
* **Rücksprung** der Position um mehr als `BACK_JUMP` (eine Viertelnote, Schleife) oder ein **Seek** (`Shell::seek`) schließt die Strecke ab und beginnt eine neue. Beim Schreiben gewinnt die spätere Strecke (Overdub), eine Lücke wird nicht überbrückt.
* **Stopp** holt den Kopf zurück an den Start. Die Strecke endet deshalb an der letzten gespielten Position, nicht an der zurückgeholten.
* **Vereinfachung** beim Abschluss: Ramer Douglas Peucker im Tick/Wert Raum (`autorec::simplify`). Der Raum ist so skaliert, dass ein Takt (4/4) auf der Zeitachse eine Einheit und der Wertebereich eine Einheit lang ist. Die Toleranz ist die Konstante `RDP_EPSILON` = 0,01: höchstens ein Hundertstel des Wertebereichs oder ein Hundertstel Takt Abweichung. Auf das Raster der Oberfläche wird nicht gerundet (eigene Entscheidung des Auftrags), bei gestuften Zielen (Mute, Schalter, Wahl) setzt `normalize_steps` die Stufen.
* **Schreiben** (`autorec::punch`): die neuen Punkte ersetzen alle alten im Bereich `[Start, Ende]` der Strecke. Links liegt ein Übergangspunkt einen Tick vor dem Start (Wert der alten Kurve dort, `Hold`), rechts einer einen Tick nach dem Ende (Wert und Verlauf der alten Kurve dort). Ein alter Punkt auf einem dieser Ticks bleibt. Bei `Linear` und `Hold` Segmenten ist die Kurve außerhalb des Bereichs danach genau die alte, bei gekrümmten Segmenten (Ease, S Kurve, Bend), die der Bereich anschneidet, läuft der Rest als Linie vom Übergangspunkt weiter. Eine leere Lane bekommt nur die neuen Punkte.

### Normalisierung der Modi beim Laden

`Project::normalise_lane_modes` macht aus Touch, Latch und Write `Read`. Eine Projektdatei gibt es noch nicht (kein `Deserialize` im Modell), den einzigen Weg, ein ganzes Projekt in die Oberfläche zu bringen, gehen heute Demo und "Neues Projekt": beide laufen durch `song::demo::loaded`. Ein späterer Datei Lader muss denselben Weg nehmen.

### Tests

`timeline/autorec/` (44 Tests): Vereinfachung (gerade Linie, Knick, Zittern, Toleranz, Reihenfolge), Schreiben (Ersetzen, Ränder bei Linear und Hold, vor dem ersten und nach dem letzten Punkt, Punkte auf den Übergangs Ticks, Tick 0), Abläufe mit simulierter Position und Reglerwerten (Override an vor dem Wert und aus am Ende, je einmal, Touch Loslassen und Ruhe, gehaltener Zeiger, Latch bis Stopp, Write mit und ohne Anfangswert, nichts bei stehendem Transport, Stopp an der letzten gespielten Position, Schleife und Seek, Modus Wechsel und entfernte Lane mitten im Lauf, ein Undo Schritt je Geste, Vorschau, kein Anwachsen bei langem Halten, Stufen, NaN). `shell/record.rs`: Zuordnung der Regler zu Zielen und Werten, die Befehlsfolge eines Master Zugs am `RecordingLink` (an, drei Werte, aus). `autolane`: Modus Reihenfolge. `fx_params`: `frac_of`. `song::demo`: Normalisierung. `autolane_edit`: Name des Undo Schritts.

### Offen

* **Rückgleiten in der Kurve.** Die Engine gleitet beim Loslassen in 50 ms zur alten Kurve zurück, die geschriebene Strecke endet dagegen mit einer Stufe (`Hold` bis einen Tick nach dem Ende). Wer die Aufnahme wieder abspielt, hört an dieser Stelle einen Sprung statt der Rampe. Eine Rampe von `OVERRIDE_RELEASE_MS` im rechten Übergangspunkt wäre der nächste Schritt.
* Mute ist aufnehmbar, Touch auf einer Mute Lane schreibt aber nur die Zeit zwischen Klick und Loslassen beziehungsweise Ruhe (ein Knopf hat keine Geste). Für Mute ist Latch oder Write die brauchbare Wahl.
* Die Position kommt mit der Verzögerung der Ereignis Ringe und der Interpolation der Anzeige (wie im Entwurf), für Handbewegungen unkritisch. Der genauere Weg (die Engine liefert die Punkte zurück) bleibt offen.
* Das Fenster eines Effekts, das **nicht** im selben Fenster liegt, wäre für den Zeiger blind (heute liegen alle Fenster als Overlay in der Shell). Dann endet Touch nach der Ruhe von 300 ms.
* Eine Strecke über den Rand des Songs (Seek hinter das Ende) wird wie jede andere geschrieben. Eine Lane mit Ziel "fehlt" nimmt nicht auf.
* Kein Test mit gpui Fenster (das Projekt hat dafür noch keine Vorlage): das Anschließen in `Shell` ist über die Logik Tests und die Befehlsfolge am `RecordingLink` abgedeckt, nicht über echte Mausereignisse.

## Nachtrag: dichte Stufen (Issue #304)

Jede Stufe einer `Hold` oder Mute Lane teilte das Stück, danach liefen `begin_at` über alle Lanes, die Effektketten und `finish` aller Spuren für jedes Teilstück erneut. Bei dichten Lanes (64 Spuren mit je einer `Hold` Lane, ein Punkt alle 16 Samples, die Lanes gegeneinander versetzt) wuchs die Vereinigung aller Stufen auf einen Punkt je Sample, die Stücke schrumpften auf wenige Frames.

* **Entscheidung.** `LANE_MIN_STEP_FRAMES` = 32 (rund 0,7 ms bei 48 kHz) ist der kleinste Abstand zwischen zwei Teilungen an Stufen (`playback.rs`, `step_cut`). Die Wiedergabe merkt sich das Ende der Sperrzeit nach der letzten Teilung an einer Stufe (`Playback::step_hold`). Eine Stufe **davor** teilt nicht, das Stück läuft bis zum Ende der Sperrzeit, dort sieht die Auswertung am Anfang des Stücks alle Stufen davor. Jede Teilung an einer Stufe setzt die Sperrzeit neu. Eine einzelne Stufe und jede, die mindestens 32 Frames hinter der letzten Teilung liegt, beginnt weiter **genau auf ihrem Sample**, unabhängig von der Lage zum Block.
* **Abweichung von Punkt 3 der Entscheidung (Sample genau nur bei Bedarf).** Eine Stufe, die weniger als 32 Frames nach der letzten Teilung liegt, wirkt bis zu 31 Frames später. Mute und `Hold` laufen über eine Rampe von mehreren Millisekunden (10 ms bei Mute und Sends, bis 5 ms bei Pegel und Pan), der Versatz ist dort nicht zu hören. Bei Pegel und Pan werden mehrere Stufen in einem Stück zu einer linearen Fahrt vom Wert am Anfang zum Wert am Ende, bei Mute zählt der Zustand am Anfang des Stücks (ein Mute Puls unter 32 Frames fällt weg oder wird auf 32 Frames gedehnt). Kürzere Blöcke der Audio Schnittstelle als die Sperrzeit teilen weiter an der Blockgrenze und sehen die Stufen dann früher, die Kosten sind dort ohnehin die des Blocks.
* **Verworfen.** (1) Eine Rampe von einem Sample je Lane im Stück statt Teilen: lässt `begin_at`, Effekte und Mixer einmal laufen, braucht aber eine sample genaue Fader Stufe im Mischer und in den Ketten und ändert die Regel für Mute (Tor) und Insert Parameter. (2) Teilungen pro Lane getrennt: die Effektketten laufen je Stück für alle Spuren, Teilen pro Lane geht nicht. (3) Vorberechnung im Plan: der Plan kennt die Blockgrenzen nicht, die Teilung hängt von Position und Blockgröße ab.
* **Messung** (release, 48 kHz, Blöcke zu 128 Frames, 64 Spuren, `tests/dense_lanes_bench.rs`, ignoriert, Mittel je Block in Prozent des Budgets, der Rechner war ausgelastet, die Zahlen schwanken um einige Zehntel):

  | Fall | ohne Lanes | vorher | nachher |
  |---|---|---|---|
  | `Hold` alle 16, gleich, ohne Effekte | 1,4 % | 4,5 % | 3,7 % |
  | `Hold` alle 16, versetzt, ohne Effekte | 1,4 % | 50,2 % | 3,7 % |
  | `Hold` und Mute, versetzt, ohne Effekte | 1,4 % | 67,8 % | 4,2 % |
  | `Hold` alle 16, gleich, EQ und Kompressor | 25,5 % bis 26,5 % | 30,0 % | 28,0 % |
  | `Hold` alle 16, versetzt, EQ und Kompressor | 25,5 % bis 26,5 % | 92,4 % | 28,0 % |
  | `Hold` und Mute, versetzt, EQ und Kompressor | 25,5 % bis 26,5 % | 117,3 % | 28,9 % |

  "Gleich" heißt: alle Lanes springen auf denselben Samples (Vereinigung alle 16 Samples), "versetzt": je Spur um 5 Samples verschoben (Vereinigung ein Punkt je Sample). Der zweite Fall war der teuerste, das Stück schrumpfte dort auf 1 Frame.
* **Tests.** `plan_lane_targets.rs` (dichte Mute Stufen wechseln die Rampe nicht mehr bei jeder Stufe, eine einzelne Stufe nach der Gruppe bleibt sample genau, dichte Pegel Stufen überschreiten ihre Werte nicht), Tests von `step_cut` in `playback.rs`, `no_alloc.rs` (`render_with_dense_hold_and_mute_lanes_neither_allocates_nor_frees`). Die bestehenden Tests zur Stufe auf dem Sample (einzelne Stufen, Blöcke von 1 bis 300) laufen unverändert.

## Umgesetzt Schritt 6 (Parameter von Plugins)

Eine Lane kann jeden Parameter eines Plugins führen, den das Plugin als automatisierbar meldet. `model` und `protocol` bleiben unverändert.

* **Kennung.** `ParamId` ist bei einem Plugin die Kennung des Parameters aus dem Plugin, nicht sein Platz in einer Liste. Sie bleibt über Versionen des Plugins gleich. Der Wert der Lane ist wie überall normalisiert, den Bereich kennt der Host Prozess.
* **Weg.** Der Plan trägt `PlanTarget::External` und `MasterExternal`. Der Mischer rechnet je Stück einen Wert und gibt ihn über `ExternalFx::set_param` an das Plugin, nur wenn er sich ändert. In den Host Prozess geht er über einen eigenen Ring im geteilten Speicher (`PARAM_RING`, Version 4 des Aufbaus), ohne Allokation, Sperre oder Systemaufruf. Ist der Ring voll, kommt der Wert mit dem nächsten Stück. Alle 100 ms geht er erneut hinaus, auch unverändert: Regler im Fenster des Plugins gehen an der Engine vorbei, und die Lane soll sie zurückholen wie bei den eingebauten Effekten. Im Block gilt der Wert ab dem Anfang des Stücks, höchstens 256 Frames.
* **Oberfläche.** Namen, Bereiche und Stufen kommen vom laufenden Plugin (`timeline::plugin_params`). Sie bleiben gemerkt, solange das Plugin im Projekt steht, eine Lane verliert ihren Namen also nicht, während es neu startet. Bis das Plugin nach dem Öffnen läuft, zeigt die Lane "Ziel fehlt", sie spielt aber schon mit.
* **Aufnahme.** Touch, Latch und Write folgen den Reglern im Effektfenster von Arpeo. Ein Write Lauf beginnt mit dem Wert, den der Regler zeigt, und gibt ihn dem Plugin.
* **Grenzen.** Regler, die jemand im eigenen Fenster des Plugins bewegt, nimmt Arpeo nicht auf. Nach dem Entfernen einer Lane behält das Plugin den letzten Wert der Kurve. Setzt jemand ein anderes Plugin in denselben Platz, gilt die Lane für dessen Parameter mit derselben Kennung, sonst wirkt sie nicht.
