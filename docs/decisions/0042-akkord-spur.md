# 0042 Akkord Spur (Vorschlag)

Status: Vorschlag, **an Spur A zur Zustimmung**. Ändert `model` (ersetzt den ungenutzten `ChordMark` durch strukturierte Typen, neue Felder am `Project`), `protocol` und `engine` bleiben unberührt. Baut auf [0034-akkord-und-skalen-engine.md](0034-akkord-und-skalen-engine.md) (Theorie Modul) und [0035-akkord-erkennung.md](0035-akkord-erkennung.md) (Erkennung, nur Anzeige) auf. Roadmap M4: "Akkord und Skalen Engine als Grundlage für die Akkord Spur" (Spur A), "Akkord Spur Oberfläche" und "Akkord Erkennung Panel" (Spur B).

## Kontext

`model` hat `ChordMark { at: Tick, name: String }` und `Project::chords`, benutzt wird beides nirgends. Ein Name als Text lässt sich nicht transponieren, nicht zu Noten aufbauen und nicht vergleichen. Das Panel "Akkorde" (PR 211) zeigt die Erkennung für den gewählten Clip, schreibt aber nichts ins Projekt. `analysis::theory` (ADR 0034) hat `Chord { root, quality, bass }`, `ChordQuality` (30 Arten), `Scale`, `PitchClass`. `analysis` liegt in der Schichtung neben `model` (TECHSTACK), eine Abhängigkeit von `model` auf `analysis` ist nicht erlaubt (und `model` hängt nur von `std` ab).

## Entscheidung

### Modell (`model`, ersetzt `ChordMark`)

```rust
/// Akkord als Zahlen, ohne Abhängigkeit von analysis. Die Bedeutung von `kind`
/// legt eine feste Tabelle fest (siehe unten).
pub struct ChordSym {
    pub root: u8,            // 0 = C .. 11 = H
    pub kind: u8,            // Index in die Tabelle der Akkordarten, nur anhängen, nie umordnen
    pub bass: Option<u8>,    // Slash Bass als Tonklasse
}

pub struct ChordEvent {
    pub id: ChordId,
    pub start: Tick,
    pub length: Tick,                // bis zum nächsten Ereignis oder Ende, Lücken erlaubt
    pub chord: Option<ChordSym>,     // None = "kein Akkord" (bewusste Pause)
}

pub enum KeyMode { Major, Minor }    // Skalen Wahl bleibt in theory, hier nur die zwei Haupt Arten

pub struct KeyChange {
    pub at: Tick,
    pub tonic: u8,
    pub mode: KeyMode,               // später durch eine Skalen Kennung (u8) erweiterbar
}

// project.rs (ChordMark und Project::chords entfallen)
pub struct Project { /* ... */ pub chords: Vec<ChordEvent>, pub keys: Vec<KeyChange> }
```

* **Tabelle der Akkordarten:** `kind` ist der Index in `ChordQuality::ALL` aus `analysis::theory`. Damit er stabil bleibt, steht die Reihenfolge fest ("nur anhängen") und ein **Test in `analysis`** prüft, dass `ALL[kind]` die erwarteten Namen hat (Tabelle als Konstante `&[&str]` im Test). `model` selbst kennt die Namen nicht. Alternative: die Enum nach `model` ziehen und `theory` darauf bauen (Offen).
* `ChordEvent` statt Punkt: ein Akkord hat eine **Dauer**, Lücken sind erlaubt. Sortiert nach `start`, ohne Überlapp, `insert_chord` schneidet überlappende zu.
* **Tonart:** `keys` ist eine Liste von Wechseln (der erste bei Tick 0, fehlt er, ist keine Tonart gesetzt). Sie bestimmt Stufen Anzeige (`diatonic_chords`), Skalen Hervorhebung und das Einrasten im Piano Roll.
* **Verschieben:** Akkorde und Tonarten wandern mit Abschnitten (ADR 0039).

### Import aus der Erkennung (ADR 0035)

`ChordAnalysis` hat Segmente in Sekunden, `Quality` mit 9 Arten, `Key` mit Tonika und Modus. Der Import ist eine reine Funktion in `app` (`chord_import`):

```rust
fn import_chords(analysis: &ChordAnalysis, clip: &Clip, tempo: &TempoMap, opts: ImportOpts) -> (Vec<ChordEvent>, Option<KeyChange>)
```

* Sekunden im Material werden mit `clip.offset` und der Tempo Karte in Ticks der Zeitleiste umgerechnet (der Clip gibt die Lage vor, bei gedehnten Clips mit dem Verhältnis aus ADR 0041).
* Abbildung `Quality` auf `kind` (feste Tabelle in `app`, 9 von 30 Arten). `confidence` unter einer Schwelle wird zu `None` oder gar nicht importiert (`ImportOpts::min_confidence`, Standard 0,5).
* **Quantisierung:** Optional auf den nächsten Schlag oder Takt (`ImportOpts::grid`), kurze Segmente unter einer Viertel werden mit dem Nachbarn verschmolzen.
* Ersetzt den Bereich des Clips (ein Undo Schritt, `ChordEdit`), die bisherigen Akkorde dort gehen mit.
* Das Panel "Akkorde" bekommt "Als Akkord Spur übernehmen". Die Anzeige im Panel (read only) bleibt davon unberührt.

### Spätere Nutzung

* **Arpeggiator (ADR 0036)** und **Akkord Stempel**: lesen die Akkorde an der Position und bauen Noten mit `Chord::notes` und `nearest_voicing` (Stimmführung über die Folge der Ereignisse). Die Berechnung läuft in `app` oder im Planer, nicht im Audio Thread. Der Plan bekommt fertige `NoteEvent`s (ADR 0019), die Engine bleibt unverändert.
* **Piano Roll:** Skalen Sperre und Hervorhebung aus `keys`, Akkordtöne als Hilfslinien aus dem Ereignis unter dem Cursor, "Akkord einfügen" erzeugt Noten.
* **Transponieren:** `transpose(semitones)` auf `ChordSym` und `KeyChange` (Rechnung auf Tonklassen).

## Umgesetzt Schritt 1

`model` (`chord.rs`): `ChordSym`, `ChordEvent`, `KeyMode`, `KeyChange`, `ChordId`, `Project::chords` und `keys`, `insert_chord`, `chord_at`, `set_key`, `key_at`, `transposed`. `ChordMark` ist entfernt. Die offenen Fragen nach dem Vorschlag entschieden: `kind: u8` mit fester Tabelle (Test in `analysis/tests/theory.rs`), nur Dur und Moll, Ereignisse mit Dauer, Akkorde hängen an der Zeitleiste. Akkorde und Tonarten klingen nicht und bauen keinen neuen Plan. Die Projektdatei hat dafür Version 2 (ADR 0056).

## Umgesetzt Schritte 2 bis 4

* **Umwandlung** (`ui`, `song::chord_names`): `ChordSym` zu `theory::Chord` und zurück liegt in `ui` statt in `app`, weil die Oberfläche die Namen braucht und laut TECHSTACK `analysis::theory` nutzen darf. Eine unbekannte Art bleibt unverändert und zeigt sich als `D(?200)/F#`. Die Schreibweise (Kreuze oder Been) folgt der Tonart an der Stelle.
* **Import** (`ui`, `song::chord_import`): Die Oberfläche bekommt die Erkennung nur über ihren Bericht, deshalb liefert `app` darin jetzt auch Akkorde und Tonart als Zahlen (`chord_decode`), und die reine Import Funktion liegt in `ui`. Reihenfolge: unsichere Abschnitte (unter 0,5) und "kein Akkord" werden Lücken, Abschnitte unter einer Viertel gehen im angrenzenden Nachbarn auf (ohne Nachbarn fallen sie weg), dann rasten die inneren Grenzen auf Schlag oder Takt. Der Bereich des Clips wird ersetzt, angeschnittene Akkorde außerhalb bleiben. Die erkannte Tonart gilt ab dem Clip Anfang, hinter dem Clip wieder die vorige. Alles ist ein Schritt.
* **Edits:** `ChordEdit` und `KeyEdit` halten die ganze Liste davor und danach (die Listen sind klein). Ein `ChordEdit` kann beim Import den `KeyEdit` mitführen.
* **Erkannt oder im Projekt:** Es bleibt eine Spur. Akkorde des Projekts sind gefüllte, bearbeitbare Blöcke. Erkannte Akkorde der Bezugsspur erscheinen nur als gestrichelter Umriss mit "?" darunter, also in den Lücken des Projekts. Sie sind nie bearbeitbar. Ein neuer Akkord an einer erkannten Stelle schlägt den erkannten vor.
* **Bedienung:** Oben in der Spur liegt ein Streifen für die Tonarten. Klick wählt (Strg oder Umschalt: mehrere) und zieht, an den Rändern ändert der Zug die Länge, mit Alt ohne Raster. Doppelklick legt an oder öffnet die Wahl, Rechtsklick das Menü (Löschen, Transponieren, Tonart, Schleife, Bezugsspur). Entf löscht die gewählten Akkorde. Der Zug zeigt eine Vorschau und wird beim Loslassen genau ein Edit. Der frühere Doppelklick (Bereich als Schleife) ist in das Menü gewandert. Das Panel hat "Als Akkord Spur übernehmen" mit dem Raster Schlag oder Takt.
* "Alle transponieren" ändert die Akkorde, nicht die Tonarten.

## Folgen

### Rückwärts Kompatibilität

`ChordMark` und `Project::chords: Vec<ChordMark>` werden ersetzt. Da kein Code sie benutzt und es kein Projektformat auf der Platte gibt, bricht nichts. Ein später geladenes altes Format mit Text Akkorden: Der Lader versucht `ChordSym` aus dem Namen zu lesen (`theory` kann Namen parsen, falls ergänzt), sonst Verwerfen mit Meldung. Neue Felder `keys` und `chords` sind `Vec`, Default leer. Mit `serde` später `#[serde(default)]`. `kind` Werte außerhalb der Tabelle (neueres Projekt in älterem Programm) werden als "unbekannt" angezeigt und beim Speichern erhalten.

### Engine und Protokoll

Keine Änderung. Akkorde sind Daten der Oberfläche und des Planers.

### Oberfläche und Undo (Spur B)

Streifen über oder unter dem Lineal: Blöcke mit Akkordnamen (`chord_label` mit Tonart für Schreibweise), Klick wählt, Doppelklick tippt den Namen (Parser aus `theory`), Ziehen der Kanten ändert die Länge, Tonart Marker im Lineal. Edits: `ChordEdit { before: Vec<ChordEvent>, after: Vec<ChordEvent> }` für den betroffenen Bereich, `KeyEdit` ebenso. Die Anzeige unterstützt Stufen (I, vi, IV) nach `keys`.

### Aufwand

Klein, weil die Rechnung schon in `theory` und `analysis` liegt. Der Hauptaufwand ist die Oberfläche (Spur B) und die Abstimmung der Tabelle.

## Schrittplan (PR Schnitt)

1. `model`: `ChordSym`, `ChordEvent`, `KeyChange`, `ChordId`, Einfüge und Schnitt Regeln, `transpose`, Tests. `ChordMark` entfernen. **Zustimmung beider.**
2. `analysis`: Test für die feste Tabelle der Akkordarten (`kind` zu Name), Hilfsfunktionen `ChordSym` zu `Chord` und zurück (in `app`, da dort beide Seiten sichtbar sind).
3. `app`: `chord_import` mit Tests an synthetischen Segmenten (Tempo Karte, Offset, Quantisierung).
4. `ui`: `ChordEdit`, `KeyEdit`, Akkord Spur Anzeige und Bearbeitung (Spur B), Panel Knopf "übernehmen".
5. Folge Arbeiten: Planer erzeugt Noten (Akkord Stempel, Arpeggiator), Piano Roll Skalen Sperre.

## Offen (Fragen an Spur A)

* `kind: u8` mit fester Tabelle (Vorschlag) oder die Akkord Enum nach `model` ziehen, `theory` baut darauf auf? Zweites ist sauberer, macht aber `model` zum Besitzer der Musiktheorie Namen und ändert ADR 0034.
* Genügt `KeyMode { Major, Minor }`, oder gleich eine Skalen Kennung (`u8` wie bei `kind`), damit Modi (Dorisch, Blues) in der Akkord Spur nutzbar sind?
* Dauer im Ereignis (Vorschlag) oder nur Startpunkte (Akkord gilt bis zum nächsten)? Mit Dauer sind Pausen und Importlücken einfach, ohne Dauer ist das Modell kleiner.
* Slash Bass und Erweiterungen (9, 11, 13) aus der Erkennung: die Erkennung liefert beides noch nicht, das Modell ist darauf vorbereitet.
* Bleibt der Chord Lane Inhalt bei Clip Verschiebung an den Clip gebunden (Akkorde gehören zur Datei) oder an die Zeitleiste (Vorschlag)?
