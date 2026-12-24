# 0038 Takes und Comping (Vorschlag)

Status: Vorschlag, **an Spur A zur Zustimmung**. Der Vorschlag ändert `model` (neue Typen, ein neues Feld an `Track`) und braucht deshalb beide Personen. `protocol` und `engine` bleiben unberührt. Baut auf [0027-recording.md](0027-recording.md) (Aufnahme, Punch), [0019-clip-playback.md](0019-clip-playback.md) (Clips im Plan) und [0010-song-data-model.md](0010-song-data-model.md) auf. Roadmap: M3 "Punch In und Punch Out, Loop Aufnahme mit Takes" (Spur A) und "Playlists und Comping Ansicht für Takes" (Spur B).

## Kontext

Eine Aufnahme legt heute auf jeder scharfen Spur genau einen Clip an (`plan_recording`), im Loop entsteht eine einzige lange Datei. Takes, mehrere Durchgänge zum Auswählen, fehlen im Modell (ADR 0010 nennt "Comping und Takes" ausdrücklich als nicht enthalten). "Fertig, wenn" für M3 verlangt, einen Gesangs Take mehrfach aufzunehmen, die besten Teile zusammenzusetzen und sauber zu überblenden.

Die Engine kennt nur `AudioRegion` aus `build_plan` ([`plan_build.rs`](../../crates/app/src/plan_build.rs)), die aus `Track::clips` entstehen. Zeitleiste, Undo (`ReplaceClipEdit`), Clip Sync und Plan Bau arbeiten alle auf `Track::clips`. Der Vorschlag hält das so: das Comp ist ein Auswahlmodell, die gespielten Clips sind sein Ergebnis.

## Entscheidung

### Modell (`model`, neu)

```rust
// id.rs
pub struct TakeId(pub u32);
pub struct TakeGroupId(pub u32);

/// Ein Durchgang. Verweist auf Material, hat keine eigene Datei.
pub struct Take {
    pub id: TakeId,
    pub name: String,            // "Take 3"
    pub asset: AssetId,          // bei Loop Aufnahme dieselbe Datei für alle Takes
    pub offset: Tick,            // erstes Material in der Datei, wie Clip::offset
    pub lead: Tick,              // Material beginnt so weit hinter der Gruppe (Nachtrag)
    pub length: Tick,            // Material reicht bis hier, ab Gruppenbeginn
    pub gain_db: f32,
}

/// Ein Stück Comp: aus welchem Take, welcher Bereich der Zeitleiste.
pub struct CompSegment {
    pub take: TakeId,
    pub start: Tick,
    pub length: Tick,
    pub fade_in: Tick,           // Überblendung zum Vorgänger, siehe unten
    pub fade_out: Tick,
}

/// Alle Takes einer Aufnahme Stelle plus das Comp darüber.
pub struct TakeGroup {
    pub id: TakeGroupId,
    pub start: Tick,             // Bereich der Aufnahme (nach Punch gekürzt)
    pub length: Tick,
    pub takes: Vec<Take>,        // in Aufnahme Reihenfolge, Take 1 zuerst
    pub comp: Vec<CompSegment>,  // lückenlos oder mit Lücken (Stille), sortiert, ohne Überlapp
}

// track.rs: ein Feld, Default leer
pub struct Track { /* ... */ pub take_groups: Vec<TakeGroup> }

// clip.rs: Herkunft eines abgeleiteten Clips (None für normale Clips)
pub struct Clip { /* ... */ pub comp_of: Option<TakeGroupId> }
```

* Ein Take ist **keine eigene Datei**. Die Loop Aufnahme schreibt wie heute eine durchgehende WAV. Take `n` beginnt in der Datei bei `n * Schleifenlänge` (in Sekunden über die Tempo Karte der Aufnahme), `offset` hält das. Das spart Dateien, Latenzausgleich (ADR 0027) gilt einmal für alle Takes.
* `CompSegment::start` und `length` sind Ticks der Zeitleiste. Das Material kommt aus `take.offset + (segment.start - group.start)` (gleiche Zeit Beziehung, kein Versatz zwischen Takes).
* **Überblendung:** Segmente grenzen genau aneinander, `fade_out` des Vorgängers und `fade_in` des Nachfolgers sind gleich lang und reichen je zur Hälfte über die Grenze (Material ist dort vorhanden, weil alle Takes den ganzen Bereich abdecken). Sonst gilt die Voreinstellung aus `edge_fade_ticks` (5 ms).

### Abbildung auf die Wiedergabe: ohne Änderung an Engine, Plan und `protocol`

Eine reine Funktion in `model` leitet aus einer `TakeGroup` die Clips ab:

```rust
impl TakeGroup {
    /// Ein Clip je Segment: start/length/offset aus Segment und Take,
    /// Fades aus dem Segment, comp_of = Some(self.id).
    pub fn materialize(&self, new_clip_id: impl FnMut() -> ClipId) -> Vec<Clip>;
}
```

`Track::clips` enthält die abgeleiteten Clips **gespeichert** (nicht erst im Plan Bau erzeugt). Gründe: die Zeitleiste zeigt sie ohne Sonderfall, `build_plan`, `clip_sync`, Streaming und Wellenform laufen unverändert, Clips mit `comp_of` sind nur für normales Bearbeiten gesperrt oder lösen "Comp auflösen" aus (Spur B entscheidet die Bedienung). Jede Comp Änderung ersetzt die Clips der Gruppe in **einem** Undo Schritt.

Die Alternative, im Plan Bau aus `take_groups` zu expandieren, spart die gespeicherten Clips, würde aber `plan_build`, Zeitleiste und alle Clip Funktionen (Teilen, Anzeige, Auswahl) zu Sonderfällen machen.

### Beziehung zu Punch (ADR 0027)

Punch kürzt heute zerstörungsfrei den Clip. Mit Takes kürzt er den **Bereich der Gruppe** (`start`, `length`), die Takes behalten ihre Datei. Loop Aufnahme plus Punch: Bereich der Gruppe ist der Schnitt aus Schleife und Punch Bereich. Ohne Loop und ohne Takes bleibt der heutige Weg (ein Clip, keine Gruppe). Eine Gruppe entsteht erst ab dem zweiten Durchgang.

### Ablauf der Aufnahme (Spur A, `app`)

`plan_recording` kennt nach dem Stopp die Schleifenlänge und die Dauer der Datei. Bei Loop Aufnahme mit mindestens zwei vollen oder angefangenen Durchgängen legt es eine `TakeGroup` an (alle Takes, Comp = der letzte Take über den ganzen Bereich) und materialisiert die Clips. Ein angefangener letzter Durchgang wird ein Take mit kürzerem Material (Segment darf nur dort liegen, wo Material ist, siehe Offen).

## Umgesetzt Schritt 1

`model` (`take.rs`): `Take`, `CompSegment`, `TakeGroup`, `materialize`, `playable_comp`, `Track::take_groups`, `Clip::comp_of`, in der Projektdatei (ADR 0056). Offene Fragen nach dem Vorschlag entschieden: Takes sind Ausschnitte einer Datei, die Clips werden gespeichert, `comp_of` steht im Clip, ein Segment reicht nie über das Material seines Takes. Dazu hat `Take` das Feld `length` (Material ab Gruppenbeginn), sonst ließe sich das nicht prüfen. Die Überblendung zwischen Takes nutzt `EqualPower`, weil zwei Durchgänge verschiedenes Material sind.

Nachtrag `Take::lead` (Vorschlag, braucht wie jede Modelländerung beide Personen): Der Eingabestream öffnet erst nach dem Play. Eine Aufnahme ab dem Schleifenanfang beginnt deshalb einige Millisekunden spät, der erste Durchgang hat am Anfang der Gruppe noch kein Material, und seine Stelle in der Datei dort wäre negativ. Dasselbe gilt, wenn mitten in der Schleife aufgenommen wird. `lead` sagt, wie weit hinter dem Anfang der Gruppe das Material beginnt (Vorgabe 0, alte Dateien laden unverändert), `offset` ist die Stelle dieses ersten Materials in der Datei, `length` bleibt ab dem Anfang der Gruppe gemessen. `playable_comp` klemmt jedes Segment auf `[start + lead, start + length]`, `materialize` rechnet `offset + (t - start - lead)` und verlängert die Überblendung vor einem Segment höchstens bis `start + lead`. Ist `lead` nicht kleiner als `length`, klingt der Take nicht. Beim Teilen einer Gruppe (ADR 0039) behält die linke Hälfte nur die Takes, deren Material vor dem Schnitt beginnt; in der rechten ist `lead` um den Schnitt kleiner (mindestens 0), und `offset` rückt nur um den Teil des Schnitts vor, der hinter dem alten `lead` liegt.

Takes selbst klingen nicht: eine Änderung nur an ihnen baut keinen neuen Plan. Wer Clips mit `comp_of` kopiert, verschiebt oder teilt (Oberfläche, Schritt 2 und 4), muss entscheiden, ob die Kopie zum Comp gehört.

## Umgesetzt Schritte 2 bis 5

**Undo (`ui`, `song/comp_edit.rs`).** `CompEdit` hält je betroffener Spur den Stand vorher und nachher (Gruppe mit Platz in `take_groups`, ihre Clips mit Platz in `clips`), dazu bei "Take als eigene Spur" die neue Spur. Ein Schritt ändert Gruppe und Clips zusammen, Zurücknehmen stellt Kennungen und Reihenfolge wieder her. Anders als oben skizziert hält er mehrere Spuren, damit eine Loop Aufnahme auf mehreren scharfen Spuren ein Schritt ist.

**Aufnahme (`ui`, `song/loop_takes.rs`, `song/record_takes.rs`).** Die Planung liegt wie `plan_recording` in `ui`, nicht in `app`.

* Die Datei läuft über den Sprung am Schleifenende durch. Der erste Sprung liegt `Schleifenende - Start + Latenz + Wartezeit` hinter dem Dateianfang, danach einer je Schleifenlänge, Latenz und Wartezeit zählen also nur einmal. Ein Test lässt die echte Engine ohne Gerät eine Schleife rendern, auch mit Vorzähler und Warten auf ladende Dateien, und prüft, dass jeder Take an seinem Platz dasselbe spielt.
* **Warten vor dem Lauf** (Vorzähler, ladende Dateien, ADR 0027): die Datei läuft schon, die Position noch nicht. Diese Zeit bleibt in der Datei, der erste Durchgang beginnt frühestens beim späteren von Schleifenanfang und `Start - Latenz`, Material aus dem Vorzähler gehört zu keinem Take. Ein Sprung beim Warten verschiebt nur den Start, ein Stopp beim Warten legt weder Takes noch Clip an.
* Ein Durchgang zählt ab 0,5 s (oder einem Viertel des Bereichs, wenn das kürzer ist), damit ein Stopp kurz nach dem Schleifenende nicht den Anfang des Comps überschreibt. Höchstens 256 Takes, bei mehr zählen die letzten.
* Zählt nur der erste Durchgang, bleibt alles wie ohne Schleife (ein Clip). Zählt nur ein späterer, entsteht ein normaler Clip an seiner Stelle. Ab zwei zählenden entsteht je scharfer Audio Spur eine Gruppe, alle auf derselben Datei.
* **Comp nach der Aufnahme:** der letzte Take. Wo er kein Material hat (angefangener letzter Durchgang, später erster), füllt der jüngste Take, der dort etwas hat. Stille gibt es nur, wo kein Take Material hat.
* Punch: die Gruppe reicht über den Schnitt aus Schleife und Punch Bereich.
* Springen während der Aufnahme (bei laufender Position), die Schleife aus- und einschalten oder ein anderer Bereich: keine Takes, sondern wie bisher ein Clip.

**Bedienung (`ui`).** Take Zeilen unter der Spur, auf- und zuklappbar (Spur Menü "Takes zeigen", Fußzeile "Zuklappen", Zustand der Ansicht, nach einer Loop Aufnahme offen). Ein Klick in eine Zeile holt das Stück an dieser Stelle aus dem Take, ein Zug den gerasteten Bereich. Ein Zug unten an einer Grenze verschiebt sie, der Griff oben an der Grenze stellt die Überblendung ein. "Als Spur" legt eine Kopie der Spur (Fader, Effekte, Automation) mit nur diesem Take als normalem Clip darunter, die Gruppe bleibt. Ein gelöschter Take wird im Comp von den anderen gefüllt, mit dem letzten fällt die Gruppe samt Clips weg. "Comp auflösen" (Fußzeile oder Clip Menü) macht aus den abgeleiteten Clips normale.

**Regel für Clips mit `comp_of`.** Sie werden nicht direkt bearbeitet: Verschieben, Kürzen, Teilen, Löschen, Blende, Gain, Name, Farbe, Ausrichten, Quantisieren und Dehnen werden abgelehnt, die Statuszeile nennt "Comp auflösen". Sonst ginge die Änderung beim nächsten Comp Schritt verloren, und stilles Auflösen hätte die Takes unbemerkt abgekoppelt. Kopieren, Duplizieren und Einfügen gehen, die Kopie ist ein normaler Clip (`comp_of = None`). Die ganze Spur duplizieren behält die Gruppen mit neuen Kennungen, verschieben lässt sie, wie sie sind, löschen nimmt sie mit. Einfrieren ändert keine Clips, die eingefrorene Spur spielt ihr Comp.

**Grenzen.** Eine zweite Loop Aufnahme an derselben Stelle legt eine zweite Gruppe an, beide klingen übereinander (wie zwei normale Aufnahmen auch), sie hängt ihre Takes nicht an die erste. Ein Edit, der im Modus Shuffle Clips eines Comps nachrücken ließe, und jeder gemeinsame Edit, zu dem einer davon gehört, werden ganz abgelehnt. Ausschneiden legt den Clip in die Zwischenablage, lässt ihn aber stehen.

**Offen.** Viele kurze Stücke bedeuten viele Ströme (nicht gemessen). Ein Tempowechsel innerhalb der Schleife macht die Offsets im Comp leicht ungenau (sie sind über das Verhältnis des Bereichs gerechnet). Der wachsende Clip während der Loop Aufnahme läuft über das Schleifenende hinaus.

## Folgen

### Zurückwärts Kompatibilität

Es gibt noch kein Projektformat auf der Platte (Speichern ist M7, ADR 0010). Die Regel für das künftige Format steht schon dort: fehlende Felder werden mit `Default` gefüllt. `take_groups` ist `Vec` (leer), `comp_of` ist `Option` (`None`). Ein altes Projekt lädt also unverändert und hat keine Takes. Mit `serde` später: `#[serde(default)]` an beiden Feldern. Ein neues Projekt in einem alten Programm verliert nur die Gruppen, die abgeleiteten Clips bleiben abspielbar (auch deshalb gespeichert). Ein Test in `track.rs` hält den Default fest.

### Engine und Plan

Keine Änderung. `build_plan` sieht ganz normale Clips, auch gleichzeitig mehrere Takes hört niemand, weil nur das Comp als Clips existiert. Streaming (ADR 0026): Clips desselben Assets mit verschiedenen Offsets sind je ein Strom, bei sehr vielen Segmenten steigt die Zahl der Ströme (Offen).

### Oberfläche (Spur B)

Take Spuren ("Lanes") unter der Spur: je Take eine Zeile mit der Wellenform des Take Ausschnitts, Klick oder Bereichswahl auf einer Zeile setzt das Comp (`CompSegment` ersetzen und zuschneiden), Ziehen an der Grenze verschiebt sie. Aus-/Einklappen ist reiner Oberflächen Zustand. Für Undo braucht es einen neuen Edit:

```rust
pub struct CompEdit {
    pub track: TrackId,
    pub group: TakeGroupId,
    pub before: (TakeGroup, Vec<Clip>),   // Gruppe und abgeleitete Clips
    pub after: (TakeGroup, Vec<Clip>),
}
```

Er folgt dem Muster von `ReplaceClipEdit` (vorher/nachher, Reihenfolge der Clip Liste wird wiederhergestellt). Zum Erzeugen und zum "Take löschen" gehören dieselben Daten.

### Aufwand und Reihenfolge

Siehe Schrittplan unten. Der erste Schritt ist klein und änderungsarm (reine Typen mit Tests).

## Schrittplan (PR Schnitt)

1. `model`: Typen, `materialize`, Tests (Grenzen, Überlapp, Lücken, leere Gruppe). **Zustimmung beider.**
2. `ui`: `CompEdit` mit Undo und Redo, Tests auf Reihenfolge und Kennungen (`reserve_ids`).
3. `app`: Loop Aufnahme legt Gruppe an (`plan_recording`), Punch kürzt die Gruppe. Tests ohne Gerät mit synthetischer Datei.
4. `ui`: Take Zeilen anzeigen, Comp setzen, Überblendung ziehen (Spur B).
5. Aufräumen: "Comp auflösen" (Clips behalten, Gruppe löschen), "Take als eigene Spur".

## Offen (Fragen an Spur A)

* Stimmt "Takes sind Ausschnitte einer Datei, nicht eigene Dateien"? Alternative: jeder Durchgang eine WAV (einfacher zu löschen und zu teilen, mehr Dateien, Latenz je Datei).
* Gespeicherte abgeleitete Clips (Vorschlag) oder Ableitung im Plan Bau? Die erste Variante dupliziert Daten, die zweite zieht Sonderfälle durch Zeitleiste und Clip Funktionen.
* Darf ein Segment über das Ende des Materials eines kürzeren Takes reichen? Vorschlag: nein, beim Anlegen zugeschnitten, `materialize` prüft es.
* Takes bei Mehrspur Aufnahme (heute dieselbe Datei für alle scharfen Spuren): eine Gruppe je Spur mit demselben Asset, oder erst mit Kanalwahl pro Spur (eigener Punkt der offenen Liste).
* Wie viele Ströme sind bei vielen kurzen Segmenten vertretbar? Gemessen ist das nicht.
* Soll `comp_of` im Clip stehen (Vorschlag) oder die Gruppe die Kennungen ihrer Clips halten (`Vec<ClipId>`)?
