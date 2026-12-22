# 0041 Tempo Spur und Original Tempo pro Clip (Vorschlag)

Status: Schritt 2 angenommen am 18.12.2026, vom Nutzer für beide Personen freigegeben (Schritt 1 und 3 bis 6 weiter Vorschlag, an Spur A zur Zustimmung). Ändert `model` (Feld an `ClipContent::Audio`, Erweiterung von `TempoPoint` und `TempoMap`), `protocol` und `engine` bleiben unberührt. Baut auf [0025-time-stretch.md](0025-time-stretch.md), [0033-zeit-dehnung-v2.md](0033-zeit-dehnung-v2.md), [0010-song-data-model.md](0010-song-data-model.md) (Tempo Karte) und [0040-automation.md](0040-automation.md) auf. Roadmap M4: "Tempo Automation" (Spur A), "Tempo Spur und Marker" (Spur B). Das Warp System mit Modi ist M5 und nicht Teil hier.

## Kontext

* **Original Tempo:** Der Befehl "Clip an Projekt Tempo anpassen" (PR 215 und 217) bestimmt das Tempo der Datei aus dem Dateinamen oder per Schätzung, rechnet die Datei offline um und **schreibt eine neue WAV** (`~/.local/share/rustdaw/stretched/`). Der Clip zeigt danach auf die neue Datei, das ursprüngliche Tempo steht nirgends. Ändert sich das Projekt Tempo, muss der Nutzer von Hand neu dehnen, und aus der gedehnten Datei lässt sich das Original nicht wiederfinden.
* **Tempo Karte:** `TempoMap` hat `TempoPoint { tick, bpm }`, konstantes Tempo zwischen Punkten, `set_tempo`, `tempo_at`, `tick_to_seconds`. Der Plan Bau macht daraus `TempoTable` (konstante Abschnitte in Samples je Tick, ADR 0019). Eine Oberfläche zum Bearbeiten gibt es nicht, nur `SetTempo` (ein globales Tempo).
* Clips liegen in Ticks (musikalische Zeit). Bei Tempo Änderung wandert der Beginn eines Clips mit, seine **Dauer in Sekunden** bleibt (siehe Test "a tempo change moves later clips but does not stretch them").

## Entscheidung

### Original Tempo am Clip

```rust
// clip.rs
pub enum ClipContent {
    Audio {
        asset: AssetId,
        gain_db: f32,
        fades: Fades,
        warp: Option<Warp>,       // neu, None = kein Tempo Bezug (Verhalten wie heute)
    },
    Midi { notes: Vec<Note> },
}

pub struct Warp {
    pub source_bpm: f64,          // Tempo des Materials, 20..=400, von Hand, Dateiname oder Schätzung
    pub follow: bool,             // true: Clip folgt dem Projekt Tempo (Dehnung), false: nur Anzeige
    pub quality: WarpQuality,     // Beats (WSOLA, ADR 0025) oder Tonal (Phase Vocoder, ADR 0033)
}
```

Der Typ steht als eigenes `Option<Warp>` und nicht als lose Felder, damit M5 (Warp Marker, Modi) in `Warp` wächst, ohne `ClipContent` noch einmal zu ändern. Alle Stellen, die `ClipContent::Audio { asset, gain_db, fades }` ohne `..` zerlegen, brauchen einen Zusatz (mechanisch, Compiler findet sie, Aufwand im Schnitt von ein paar Dateien in `ui` und `app`).

`source_bpm` ist die Wahrheit über das Material. Beim Import setzt `tempo_decode` den Wert (heute nur für die Anzeige und den Dehnen Befehl), "Clip anpassen" setzt `follow: true`, ohne die Datei zu ersetzen.

### Warp Verhalten bei Tempo Wechsel

Gilt nur für Clips mit `follow: true`. Verhältnis `r = source_bpm / projekt_bpm` an der Clip Position (am Beginn, bei Tempo Wechsel mitten im Clip siehe Offen).

* **Dauer:** Die Länge des Clips in Ticks bleibt. Das Material wird auf diese Länge gedehnt, also klingt der Clip immer genau so lang wie sein Platz im Raster.
* **Wiedergabe ohne Engine Änderung:** `app` hält für jeden `follow` Clip eine **gedehnte Fassung im Cache** (Schlüssel: Asset, `source_bpm`, Ziel Tempo auf 0,01 gerundet, Qualität, Algorithmus Version, Engine Rate). Der Plan Bau tauscht in `audio(asset)` die Quelle gegen die gedehnte Fassung (wie heute die Assets aus `AssetTable` kommen) und rechnet `offset` mit dem Verhältnis. Fehlt die Fassung noch, spielt der Plan die Original Datei **ungedehnt** und löst den Auftrag an einen Hintergrund Thread aus. Fertig, wird ein neuer Plan gebaut. So gibt es nie Stille und nie Rechnung im Audio Thread.
* **Der heutige Weg "neue Datei, Clip zeigt darauf" entfällt** zugunsten des Cache. Der Cache liegt unter `stretched/` (heutiger Ordner), Aufräumen alter Einträge ist Offen. Ein Projekt trägt dann nur Original Dateien.
* **Mehrere Tempi:** Mit Tempo Rampe oder Tempo Wechsel im Clip dehnt der Cache den Clip stückweise nach Tempo Abschnitten (jeder Abschnitt ein Verhältnis) und fügt sie mit kurzer Überblendung aneinander. Erste Version: nur das Tempo am Beginn zählt, Rest ungedehnt (Offen).
* M5 (Warp Engine mit Warp Markern) ersetzt den Cache durch ein Echtzeit Verfahren, `Warp` wird um Marker erweitert.

### Tempo Spur (Tempo Karte bearbeiten)

`TempoMap` bekommt die fehlenden Bearbeitungen und Rampen:

```rust
pub enum TempoCurve { Step, Linear }       // Verlauf zum nächsten Punkt

pub struct TempoPoint {
    pub tick: Tick,
    pub bpm: f64,
    pub curve: TempoCurve,                 // neu, Default Step
}

impl TempoMap {
    pub fn remove_tempo(&mut self, tick: Tick) -> bool;   // Punkt bei Tick 0 bleibt
    pub fn move_tempo(&mut self, from: Tick, to: Tick) -> bool;
    pub fn set_curve(&mut self, tick: Tick, curve: TempoCurve);
    pub fn remove_time_sig(&mut self, bar: u32) -> bool;
}
```

* **Rampe** (`Linear`): bpm ändert sich über die Ticks linear von diesem Punkt zum nächsten. Die Sekunden Rechnung ist geschlossen lösbar (Integral von 1 / bpm(t) ist ein Logarithmus), `tick_to_seconds` und `seconds_to_tick` bleiben exakt, Tests gegen numerische Summe.
* **Engine:** `TempoTable` kennt nur konstante Abschnitte. Der Plan Bau zerlegt eine Rampe in viele kurze konstante Abschnitte (Obergrenze: höchstens 1/64 Note je Abschnitt, höchstens 2048 Abschnitte je Rampe, ab da gröber). Damit bleibt die Engine unverändert, der Fehler der Treppe ist unter einem Sample je Schlag bei üblichen Rampen (wird gemessen und im Test begrenzt).
* **Tempo Spur** (Spur B): Streifen über dem Lineal mit Punkten, Zahl am Punkt, Ziehen ändert bpm (Doppelklick tippt), Alt+Ziehen bewegt den Punkt, Rechtsklick wechselt Step und Linear, Taktart Wechsel als Marker (`set_time_sig`). Marker Spur (Text Marker auf der Zeitleiste) ist ein eigener, kleinerer Schritt: `Project::markers: Vec<Marker { tick, name }>`, nicht im Schnitt dieses ADR (Offen).
* **Undo:** `TempoEdit { before: TempoMap, after: TempoMap }` (die Karte ist klein und `Clone`). Das Wiederherstellen ruft den Plan Bau, wie `SetTempo` heute.
* `SetTempo` (`protocol`) bleibt das schnelle globale Tempo (Transportleiste), es setzt den Punkt bei Tick 0.

## Folgen

### Rückwärts Kompatibilität

`warp: Option<Warp>` mit `None` heißt "wie heute". `TempoPoint::curve` mit `Step` als Default heißt "wie heute". Alte Projekte laden und klingen gleich. Mit `serde` später `#[serde(default)]` an `warp` und `curve`. Bereits mit PR 215 gedehnte Clips zeigen auf die gedehnte Datei und haben `warp: None`, sie bleiben so bestehen (eine Wiederherstellung des Originals gibt es nicht).

### Engine und Plan

Keine Änderung an `engine` und `protocol`. `plan_build` bekommt (1) die gedehnte Quelle aus dem Cache und (2) die Rampen Zerlegung in `tempo_table`. Tests: Referenz Dauer von Rampen, Quelle Tausch, ungedehnt als Rückfall.

### Oberfläche

Menü "Clip an Projekt Tempo anpassen" setzt `follow` und `source_bpm` (statt Datei schreiben). Zahl "Original Tempo" im Clip Menü (Eingabe, Verdoppeln, Halbieren, Schätzen). Dehnen Auftrag und Anzeige "wird gedehnt" laufen über dieselbe Statuszeile wie heute. Edit: `WarpEdit { clip, before: Option<Warp>, after: Option<Warp> }`, ersetzt den heutigen `ClipEditKind::Stretch` (der den Clip tauscht).

## Schrittplan (PR Schnitt)

1. `model`: `Warp`, `WarpQuality`, `ClipContent::Audio::warp`, Anpassung aller Muster (mechanisch), Tests. **Zustimmung beider.**
2. `model`: `TempoCurve`, `remove_tempo`, `move_tempo`, Rampen Rechnung mit Tests. **Zustimmung beider.**
3. `app`: gedehnter Cache, Quelle Tausch im Plan Bau, Rückfall, Auftrag im Hintergrund. `stretch_file` wird Cache Schlüssel Funktion.
4. `app`: Rampen Zerlegung in `tempo_table`.
5. `ui`: `WarpEdit`, Clip Menü, "Original Tempo" Feld. Danach Tempo Spur mit `TempoEdit` (Spur B).
6. Aufräumen des Caches (nach Alter und Größe).
   * Stand 18.12.2026 (Issue #303), solange es den Cache noch nicht gibt und jedes Dehnen eine Datei schreibt: `app` führt Buch über die Dateien, die der Dehner selbst geschrieben hat (`StretchCache`), und löscht sie, sobald die `AssetTable` sie nicht mehr nennt, also weder ein Clip noch ein Undo Schritt sie braucht. Gelöscht wird nur direkt im Ausgabeordner, nur `.wav`, nur gewöhnliche Dateien, nie Nutzerdateien oder Dateien aus früheren Läufen. Eine frische Datei, die noch nie genutzt wurde, bleibt 10 Minuten geschützt. Aufräumen nach Alter und Größe bleibt offen.
   * Stand 22.12.2026 (Issue #334): Vor dem Löschen liest `app` die Projektdateien im Projekt Ordner und in `Backup/`. Nennt ein Stand die Datei, bleibt sie für immer, lässt sich ein Stand nicht lesen, bleibt alles liegen. Laufende Aufträge (Dehnen, Einfrieren, Export) halten die Dateien, die sie lesen. Gesucht wird nur im Projekt Ordner, in dem die Datei liegt: Verweise aus anderen Projekten und auf den alten globalen Ordner ohne Projekt Ordner sind nicht geschützt. Wer Projektdateien schreibt, muss deren Dateien halten, bis die Datei auf der Platte ist; beim Speichern und Autosave ist das noch zu verbinden.

## Umgesetzt Tempo Spur

Stand 18.12.2026, `ui` (Spur B), ohne Änderung an `model`, `protocol` und `engine`.

* **Streifen** `timeline/tempolane.rs` (Logik ohne gpui) und `timeline/view/tempolane.rs` (Ansicht): unter der Akkord Spur, über der Master Spur, `TEMPO_LANE_H` 52 Pixel mit 12 Pixel Streifen für Taktart Wechsel. Aus dem Menü Ansicht oder der Befehlspalette "Tempo Spur anzeigen" (`view.toggle_tempo_track`) ein und ausblendbar, standardmäßig aus. Die Spurliste rückt mit (`header_height(chord, tempo, master)`).
* **Zeichnung:** Punkte mit Zahl, Linie waagrecht mit Sprung bei Step, schräg bei Linear. Maßstab aus Minimum und Maximum der Punkte (mindestens 20 BPM Spanne). Mit nur dem Punkt bei Tick 0 steht der Hinweis "Doppelklick setzt einen Tempo Punkt".
* **Bedienung:** Doppelklick ins Leere setzt einen Punkt (Raster, Tempo wie dort gültig), Doppelklick auf einen Punkt öffnet die Zahleneingabe (Komma oder Punkt, 20 bis 400), Ziehen ändert das Tempo in ganzen BPM, Alt+Ziehen verschiebt den Punkt in der Zeit (Raster, nicht auf belegte Ticks und nicht auf Tick 0, der Punkt bei Tick 0 bleibt zeitlich fest), Escape bricht einen Zug ab. Rechtsklick auf einen Punkt: Step, Linear (nicht beim letzten Punkt), Löschen (nicht bei Tick 0). Rechtsklick auf einen Taktart Marker oder eine freie Stelle: Taktart ab diesem Takt (2/4 bis 12/8) und "Wechsel entfernen" (nicht bei Takt 1). Ein einfacher Klick ins Leere setzt den Abspielkopf.
* **Undo:** `TempoEdit { before, after }`. Ein Zug ist ein Edit beim Loslassen, das Projekt der Seite bleibt bis dahin unberührt.
* **Weg zur Engine:** Die Karte liegt in `Project::tempo_map` der Song Seite und geht mit jedem Stand des Songs (`SongSnapshot`) an die app, dort baut `plan_build` die `TempoTable`. Das Tempo bei Tick 0 zeigt zusätzlich die Transportleiste: `TempoEdit::apply` und `revert` erzeugen dafür `Command::SetTempo` (nur wenn sich der Wert bei Tick 0 ändert), die Shell schickt es nach dem Aufzeichnen ohne zweiten Historien Schritt. Umgekehrt zieht `SongPage::set_tempo` den Punkt bei Tick 0 nach, wenn die Transportleiste ein neues Tempo meldet. `build_snapshot` setzt Tick 0 weiter auf das Tempo der Transportleiste, beide stimmen damit überein.
* **Transportleiste:** zeigt das Tempo der Karte an der Abspielposition, am Songanfang das bestätigte Tempo der Engine.

## Umgesetzt Schritt 1

`model` (`warp.rs`): `Warp`, `WarpQuality`, `ClipContent::Audio::warp` (Standard `None`), in der Projektdatei. Nach dem Vorschlag als eigene `Option<Warp>`. Beim Laden wird `source_bpm` auf 20 bis 400 begrenzt, nicht endliche Werte sind ein Fehler. Jede Änderung baut einen neuen Plan, auch bei `follow: false`; gespielt wird der Wert erst ab Schritt 3.

## Offen (Fragen an Spur A)

* `Warp` als `Option` am Audio Clip (Vorschlag) oder `source_bpm: Option<f64>` direkt? Die direkte Form ist einfacher, die Struktur trägt aber M5 besser.
* Verhalten bei Tempo Wechsel *im* Clip: nur Beginn zählt (erste Version) oder stückweise?
* Soll es Clips geben, die an die **Zeit** statt an die Ticks gebunden sind ("Zeit Sperre", Klangflächen, Sprache), damit sie bei Tempo Änderung nicht wandern?
* Gedehnter Cache oder weiter eine Datei im Projekt? Der Cache hält das Projekt klein und macht Tempo Änderungen billig, kostet aber die Rechenzeit beim Öffnen.
* ~~Rampen Zerlegung in `app` oder `TempoTable` lernt Rampen?~~ **Entschieden am 18.12.2026:** Zerlegung im Plan Bau in `app`, Engine unverändert.
* Marker (Text) gleich mit aufnehmen oder in ADR 0039 Abschnitte als Marker verwenden?

## Umgesetzt Schritt 4

`crates/app/src/tempo_ramp.rs` (`tempo_changes`) zerlegt jede `Linear` Strecke der `TempoMap` in höchstens `PPQ/16` Ticks (1/64 Note) lange Stücke, höchstens 2048 je Rampe (darüber gröber). Das Tempo eines Stücks ist das mittlere Tempo, gerechnet aus der exakten Dauer von `TempoMap::tick_to_seconds`, die Stückgrenzen stimmen also exakt mit der geschlossenen Rechnung überein. `plan_build::tempo_table` ruft nur diese Funktion auf, `Step` Karten ergeben dieselbe Tabelle wie vorher. Die Engine ist unverändert. Das Metronom und das Zählen vor der Aufnahme lesen `plan.tempo` und folgen damit den Rampen ohne eigene Änderung, Clip Offsets nutzen schon `tick_to_seconds`.

Gemessen bei 48 kHz, Abstand zwischen Tabelle und exakter Rechnung an jedem Schlag:

* Rampen 60 zu 180, 180 zu 60, 20 zu 400 bpm über 16 Schläge (64 Stücke je 4 Schläge): höchstens 0,50 Sample (Rundung auf ganze Samples), gleiche bpm: 0.
* 60 zu 180 bpm über 1000 Schläge (2048 Stücke, gröber als 1/64): höchstens 3,04 Samples innerhalb eines Stücks, kein Aufsummieren. Der Test begrenzt auf 4 Samples.

~~Offen: `bridge.rs` hält für den Positionsbalken weiter ein einzelnes `bpm`.~~ **Erledigt:** `PlanInbox` merkt sich die `TempoTable` und Rate des zuletzt an die Engine übergebenen Plans, `BridgeCore::shown_tick` rechnet mit `latency::heard_tick_in` (Tick → Sample, Laufzeit abziehen, Sample → Tick über dieselbe Tabelle wie die Engine). Die Anzeige folgt damit Tempo Wechseln und Rampen, abgeglichen mit `TempoMap::seconds_to_tick` (±1 Tick, Test in `latency`). Das Transport `bpm` (`SetBpm`) gilt nur noch als Rückfall ohne Plan. Läuft im UI Thread, nicht im Audio Thread. Offen bleibt `crates/ui/src/capture.rs` (Live Spiel erfassen): `us_to_ticks` rechnet weiter mit einem konstanten Projekt bpm.
