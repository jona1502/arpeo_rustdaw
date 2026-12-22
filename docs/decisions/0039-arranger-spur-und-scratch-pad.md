# 0039 Arranger Spur und Scratch Pad (Vorschlag)

Status: Vorschlag, **an Spur A zur Zustimmung**. Ändert `model` (neue Typen, Operationen auf `Project`), `protocol` und `engine` bleiben unberührt. Baut auf [0010-song-data-model.md](0010-song-data-model.md) und [0019-clip-playback.md](0019-clip-playback.md) auf. Roadmap M4: "Arranger Spur zum Umsortieren von Abschnitten" und "Scratch Pad für alternative Arrangements" (beide Spur B), "Fertig, wenn ... Teile verschiebt und eine Alternative im Scratch Pad probiert".

## Kontext

`model` hat schon `Section { id, name, start, length, color }` (`Project::sections`, `SectionId`, `next_section_id`), aber nichts benutzt sie: kein Code in `ui`, `app` oder `engine` liest sie. Die Typen sind also frei, sie zu präzisieren. Es fehlen die Bearbeitungen (verschieben, duplizieren, löschen verschiebt den Inhalt mit) und das Scratch Pad.

Clips liegen in `Track::clips` mit Tick Positionen. Es gibt noch keine Automation (ADR 0040), aber sobald sie existiert, liegt auch sie auf der Zeitleiste und muss mit.

## Entscheidung

### Abschnitte

`Section` bleibt wie sie ist. Neu sind Regeln, die in `model` als reine Funktionen auf `Project` stehen:

```rust
impl Project {
    /// Welche Abschnitte überlappen den Bereich, sortiert nach Beginn.
    pub fn section_at(&self, tick: Tick) -> Option<&Section>;
    /// Verschiebt Abschnitt samt Inhalt. Rückgabe: was sich geändert hat (für Undo).
    pub fn move_section(&mut self, id: SectionId, to: Tick, mode: MoveMode) -> Option<SectionMove>;
    pub fn duplicate_section(&mut self, id: SectionId, to: Tick, ids: &mut IdSource) -> Option<SectionMove>;
    pub fn delete_section(&mut self, id: SectionId, close_gap: bool) -> Option<SectionMove>;
}
pub enum MoveMode { Overwrite, Insert /* schiebt alles dahinter weiter */ }
```

* **Inhalt eines Abschnitts** sind alle Clips, deren `start` im Bereich `[section.start, section.end())` liegt. Ein Clip, der über die Grenze hinaus reicht, wird beim Verschieben **an der Grenze geteilt** (zwei Clips mit angepasstem `offset`, wie "Teilen" in `edit.rs`), damit der Rest nicht mit dem falschen Abschnitt wandert. Alternative: Clip gehört nach `start`, ragt hinaus und überlappt dann den Nachbarn (Offen).
* **Automation** (ADR 0040): Punkte in `[start, end)` wandern mit, an den Grenzen werden Randpunkte eingefügt (Wert an der Grenze berechnet), damit der Verlauf außerhalb unverändert bleibt.
* **Tempo und Taktart:** die Tempo Karte wandert **nicht** mit (Standard). Wandert der Abschnitt über Takte mit anderem Tempo, ändern sich seine Sekunden, nicht seine Ticks. Schalter "Tempo mitnehmen" ist Offen.
* **Akkorde** (ADR 0042) wandern wie Clips mit.
* Der Rückgabewert `SectionMove` enthält vorher und nachher aller betroffenen Clips, Punkte und Abschnitte. Der Edit in `ui` wendet ihn an und macht ihn rückgängig (wie `ReplaceClipEdit`), ein Undo Schritt je Bedienung.

### Scratch Pad

Ein Pad ist eine **Reihenfolge von Abschnitten**, kein Klon der Spuren:

```rust
pub struct PadId(pub u32);

pub struct ScratchPad {
    pub id: PadId,
    pub name: String,
    pub items: Vec<PadItem>,
}
pub struct PadItem {
    pub section: SectionId,    // Quelle im Hauptarrangement
    pub repeat: u16,           // 1 = einmal
}

// project.rs, beide mit Default (leer, None)
pub struct Project { /* ... */ pub pads: Vec<ScratchPad>, pub active_pad: Option<PadId> }
```

Die Quelle bleibt das Hauptarrangement (die Clips auf den Spuren). Das Pad sagt nur, in welcher Reihenfolge Bereiche davon gespielt werden. **Alle Dateien (`AssetId`) sind geteilt**, ein Pad kostet keinen Speicher und keine Datei.

**Welches gespielt wird:** `active_pad`. `None` heißt Hauptarrangement. Der Plan Bau (`build_plan`) bekommt eine Funktion `played_clips(project)`, die bei aktivem Pad die Clips der Quellbereiche nacheinander an neue Startpositionen setzt (jeder Clip wird an Bereichsgrenzen zugeschnitten: `start`, `length`, `offset` angepasst). Der Rest des Plan Baus ist unverändert, **die Engine sieht einen normalen Plan**. Dasselbe gilt für MIDI Noten, Automation und `song_end`. Die Tempo Karte bleibt die des Projekts (siehe oben). Die Oberfläche zeigt bei aktivem Pad die Pad Zeitleiste (Spur B), die Hauptspuren sind dann schreibgeschützt.

**Übernehmen:** "Pad ins Arrangement" setzt die Abschnitte tatsächlich um (`move_section` und `duplicate_section` in der Reihenfolge des Pads, ein Undo Schritt) und löscht oder behält das Pad.

## Folgen

### Rückwärts Kompatibilität

`pads` leer, `active_pad` `None`: ein altes Projekt lädt und spielt wie vorher. `Section` und `ChordMark` ändern sich in dieser Entscheidung nicht (ChordMark siehe ADR 0042). Mit `serde` später `#[serde(default)]` an den zwei neuen Feldern. Wird eine `SectionId` in einem Pad gelöscht, räumt `delete_section` die Einträge auf (oder markiert sie, Offen).

### Engine und Plan

Keine Änderung an `engine` und `protocol`. `build_plan` wird um die Zuordnung Quellbereich nach Zielposition erweitert (rein in `app`, testbar ohne Gerät). Eine Änderung am Pad baut einen neuen Plan wie jede andere Bearbeitung (`plan_link`).

### Oberfläche

Arranger Spur über den Spuren: Blöcke je Abschnitt (Name, Farbe), Ziehen verschiebt (`MoveMode` per Umschalt Taste), Alt oder Strg dupliziert, Doppelklick benennt, Kontextmenü Farbe. Das Lineal kann Abschnitte als Marker anzeigen. Pad Ansicht als eigene Zeile oder Dock. Neue Edits: `SectionEdit` (vorher/nachher `SectionMove`), `PadEdit` (Pad Liste vorher/nachher). Beide nach dem Muster von `ReplaceClipEdit`.

### Mehraufwand

`move_section` ist die einzige Stelle, die wissen muss, was alles auf der Zeitleiste liegt (Clips, Automation, Akkorde). Neue Zeitleisten Daten (spätere Marker, Gruppen) müssen dort eingetragen werden, ein Test pro Datenart soll das erzwingen.

## Schrittplan (PR Schnitt)

1. `model`: `move_section`, `duplicate_section`, `delete_section`, `section_at` plus Tests (nur Clips). **Zustimmung beider.**
2. `ui`: `SectionEdit` mit Undo, Arranger Spur (Anzeige, Verschieben, Duplizieren).
3. `model`: `ScratchPad`, `PadItem`, Felder am `Project`, Tests.
4. `app`: `played_clips` im Plan Bau, Tests mit zwei Abschnitten in vertauschter Reihenfolge.
5. `ui`: Pad Ansicht und "Übernehmen".
6. Nach ADR 0040 und 0042: Automation und Akkorde in `move_section` aufnehmen (eigener PR mit Test).

## Umgesetzt Schritt 1, 3 und 6

`model`: `arrange.rs` (`section_at`, `move_section`, `duplicate_section`, `delete_section`, `MoveMode`, `SectionMove`), `pad.rs` (`ScratchPad`, `PadItem`, `Project::pads`, `active_pad`). Offene Fragen nach dem Vorschlag: Clips über die Grenze werden geteilt, die Tempo Karte bleibt, ein Pad verweist nur auf Abschnitte, `active_pad` wird gespeichert.

Abweichungen und Festlegungen:

* `duplicate_section` hat wie das Verschieben einen `MoveMode`. Statt eines eigenen `IdSource` zählen die `next_*` Zähler des Projekts.
* `SectionMove` hält vorher und nachher (geänderte Spuren, Master Automation, Abschnitte, Akkorde, Tonarten, Marker, Pads) und hat `apply` und `revert`.
* Mit wandern auch Take Gruppen (an der Grenze geteilt), Tonarten, Marker und Abschnitte, die ganz im Bereich liegen. Die Schleife bleibt.
* Automation und Tonarten: außerhalb des Bereichs bleibt der Verlauf. An den Grenzen entstehen Punkte, gerade und gestufte Verläufe bleiben genau, gebogene ungefähr. Eine Lane mit nur einem Wert wird nicht angefasst.
* Verschieben, Duplizieren oder Löschen eines Abschnitts ändert den Inhalt betroffener eingefrorener Spuren, ihr eingefrorener Stand (ADR 0043) ist danach veraltet. Die Oberfläche muss ihn verwerfen oder neu erzeugen. Der Hash des eingefrorenen Stands sieht geänderte Clips, geänderte Automation allein sieht er nicht.
* Beim Teilen einer Take Gruppe behält jede Hälfte nur die Takes mit Material in ihr, `lead` und `offset` der rechten rücken mit (ADR 0038).
* Überschreiben kürzt einen halb überdeckten Abschnitt am Ziel. Gelöschte Abschnitte fallen aus allen Pads.
* Abschnitte und nicht gespielte Pads klingen nicht und bauen keinen neuen Plan.

## Umgesetzt Schritt 2, 4 und 5

Arranger Spur (`ui`: `timeline/sectionedit.rs`, `timeline/view/sections.rs`):

* Die vorhandene Abschnitts Leiste ist die Arranger Spur, es gibt keine neue Zeile. Ziehen am Block verschiebt den Abschnitt samt Inhalt, an den Rändern ändert es weiter nur die Länge.
* Ohne Taste gilt `Insert`, mit Umschalt `Overwrite`, Alt oder Strg kopiert. Ziele sind Taktanfänge. Im Modus `Insert` gilt über einem anderen Abschnitt dessen Anfang oder Ende (je nach Hälfte). Ein kleiner Versatz in eine freie Stelle daneben geht im Modus `Insert` nicht, dafür gibt es Umschalt.
* Kontextmenü: Farbe, Umbenennen, Duplizieren, Löschen, Löschen mit Lücke schließen, Nur Abschnitt entfernen (Inhalt bleibt, Pad Einträge fallen weg). Auf freier Fläche: Abschnitt anlegen, aus Schleife, aus Auswahl (auf ganze Takte erweitert, ohne Überschneidung).
* Ein Undo Schritt je Aktion (`SectionEdit` um `SectionMove`). Während einer Aufnahme sind diese Änderungen erlaubt wie jede andere Bearbeitung, der Take landet an seiner Stelle auf der Zeitleiste.
* Eingefrorene Spuren folgen der vorhandenen Regel: geänderte Clips machen den Stand veraltet, die Spur läuft wieder live, Undo macht ihn wieder gültig.

Plan Bau (`app`: `pad_plan.rs`):

* Mit `active_pad` baut der Plan Bauer aus einem umgestellten Projekt: Clips an den Abschnittsgrenzen geschnitten, MIDI Noten und Automation mit ihnen, Songende am Ende des Pads (auch bei Stille), keine Schleife, Tempo Karte unverändert. Ohne `active_pad` bleibt der Weg wie vorher. Export nutzt denselben Plan Bauer. Einfrieren rendert weiter die Zeitleiste.
* Wiederholungen sind auf 99 begrenzt.

Pad Ansicht (`ui`: `song/pads.rs`, `pages/song/pads.rs`, `shell/pads.rs`):

* Ein Feld über den Knopf "Pads" neben der Arranger Spur: anlegen, umbenennen, löschen, Abschnitte anhängen, ordnen, wiederholen, wählen, "Übernehmen". Jede Änderung ist ein Undo Schritt (`PadEdit`).
* "Übernehmen" baut das Arrangement so um, dass es spielt wie das Pad, mit `move_section`, `duplicate_section` und `delete_section`: das erste Vorkommen eines Abschnitts behält seine Kennung, weitere sind Kopien. Was das Pad nicht spielt, ist danach weg (ein Undo holt alles zurück). Das Pad bleibt, gewählt ist danach das Arrangement.
* Während ein Pad spielt, sind die Spuren nur lesbar: Zeitleiste, Ablage von Dateien, Piano Roll und MIDI Mitschnitt lehnen ab, mit Hinweis in der Statuszeile. Regler, Mute, Solo, Effekte, Marker und Tempo bleiben bedienbar.
* Abspielkopf: die Engine läuft auf der Zeitleiste des Pads. Die Zeitleiste zeigt die Stelle, die gerade klingt, die Zeitanzeige die Zeit im Pad. Ein Sprung geht an die erste Stelle im Pad, die sie spielt, außerhalb des Pads geschieht nichts. Ein Wechsel, was spielt, springt an den Anfang. Eine Schleife gibt es nicht.
* Aufnahme: während eines Pads startet keine, während einer Aufnahme ändert sich nicht, was spielt. Wählt Undo oder Redo dabei ein Pad, endet die Aufnahme. Automation wird während eines Pads nicht geschrieben.

Offene Grenzen:

* An den Schnitten im Pad liegt keine Blende, ein Sprung im Material kann knacken.
* Ein Schnitt durch eine MIDI Note schlägt sie im nächsten Stück neu an, wie beim Teilen.
* Der Versatz eines geschnittenen Audio Clips rechnet wie beim Teilen. Bei Tempo Wechseln ist das für Dateien ohne eigenes Tempo ungenau, auch für eingefrorene Spuren im Pad.
* Gesperrt sind die Änderungen aus Zeitleiste, Ablage, Piano Roll und MIDI Mitschnitt. Spur Verwaltung (etwa eine Spur löschen) und Wege daneben (etwa Stretch oder Tempo Erkennung über andere Ansichten) sind nicht gesperrt.
* Eine Namenseingabe im Pad Feld endet nur mit Enter, Escape oder Schließen des Felds.
* Geänderte Automation allein macht einen eingefrorenen Stand nicht veraltet.

## Offen (Fragen an Spur A)

* Clips über Abschnittsgrenzen: teilen (Vorschlag) oder dem Abschnitt des Beginns zuordnen?
* Gehören Tempo Wechsel zum Abschnitt (mit verschieben) oder bleiben sie fest? Vorschlag: fest, Schalter später.
* Pad als Reihenfolge von Referenzen (Vorschlag, nichts wird kopiert) oder als echte Kopie der Clips je Alternative? Die Kopie erlaubt, im Pad einzelne Clips zu ändern, kostet aber Platz und Synchronität.
* Soll ein Pad eigene Abschnitte haben, die im Hauptarrangement nicht vorkommen (neue Idee im Pad ausprobieren)? Dann braucht es pro Pad Clips, also die Kopie.
* Gilt `active_pad` im gespeicherten Projekt, oder ist es Oberflächen Zustand (wie Punch heute)?
