# 0034 Akkord und Skalen Engine (Vorschlag)

Status: Vorschlag, Spur A. Bausteine für die Akkord Spur, den Akkord Stempel, die Skalen Hervorhebung und die Akkord Erkennung im Piano Roll (siehe ROADMAP). `model` und `protocol` bleiben unberührt, es gibt keine neue Abhängigkeit.

## Kontext

Die Akkord Spur, der Akkord Stempel und die Akkord Erkennung brauchen dieselbe Musiktheorie: Tonklassen, Skalen, Akkordarten, Benennung und Stimmführung. Im Code gibt es dafür noch nichts (die Treffer auf "scale" und "chord" in `dsp` und `app` betreffen Pegel Skalierung und den Chorus Effekt). Die Rechnung ist reine Logik auf Zahlen, ohne Audio, Zeit und Zustand.

## Entscheidung

* **Ort:** `crates/analysis/src/theory/`, öffentlich als `rustdaw_analysis::theory`. TECHSTACK nennt in `analysis` Erkennung, also gehört die Akkord Erkennung dorthin, und `analysis` darf von `engine`, `ui` und `app` genutzt werden (Abhängigkeiten gehen nur nach unten). `dsp` bleibt Signalverarbeitung und `model` bleibt Datenhaltung. Das Modul selbst importiert nichts aus der Crate und keine Abhängigkeit. Wächst es, lässt es sich ohne API Änderung in eine eigene Crate `theory` ziehen (Änderung am Workspace Layout wäre dann eine eigene Entscheidung).
* **Daten:** Töne sind MIDI Noten (`u8`, 60 ist C4) oder `PitchClass` (0 bis 11, 0 ist C). Mengen von Tonklassen sind `PcSet`, eine `u16` Bitmaske mit Drehung als Transposition. Akkordtöne liegen in `ChordNotes`, einem Feld für acht Töne, das zu `&[u8]` dereferenziert. Skalen und Akkordarten sind Aufzählungen mit `const` Intervalltabellen.
* **Skalen (`ScaleKind`, 22):** Major, Natural, Harmonic und Melodic Minor, die sieben Kirchentonarten (Dorian bis Locrian, Ionisch ist Major, Äolisch ist Natural Minor), Major und Minor Pentatonic, Blues und Major Blues, Whole Tone, zwei Diminished, Phrygian Dominant, Harmonic Major, Lydian Dominant, Altered, Hungarian Minor, Chromatic. Tonarten, Skalen und Akkordarten heißen in der ganzen Oberfläche englisch, gespeichert werden nur Nummern und feste Kennungen. `Scale { root, kind }` kennt `pcs`, `contains`, `degree`, `degree_of` und `snap`.
* **Einrasten:** `snap(note, SnapMode::{Nearest, Down, Up})`. Bei Gleichstand gewinnt unten, das Ergebnis liegt immer in 0 bis 127 und in der Skala. Gibt es in einer Richtung keine Note, wird die andere genommen.
* **Schreibweise:** Namen kommen mit Kreuzen oder Been (`PitchClass::name(flats)`). `Scale::prefers_flats` leitet das aus der verwandten Dur Tonart ab (F, B, Es, As, Des).
* **Akkorde (`ChordQuality`, 30):** Dur, Moll, vermindert, übermäßig, sus2, sus4, Powerchord, Septakkorde (7, maj7, m7, mMaj7, dim7, m7b5, 7#5, 7sus4), 6, m6, add9, madd9, 6/9, 9, maj9, m9, 7b9, 7#9, 11, m11, 13, maj13, m13. Erweiterungen liegen innerhalb der Oktave (9 als 2, 11 als 5, 13 als 9), `Chord { root, quality, bass }` baut mit `notes(root_note)` die Grundstellung, mit `inversion(root_note, n)` Umkehrungen und mit `voice_in_range(low, high)` die Lage, deren Schwerpunkt der Mitte des Bereichs am nächsten liegt, oder `None`.
* **Slash Akkorde:** `bass` ist ein Ton, der unter den Akkord tritt, höchstens eine Oktave unter den tiefsten Ton. Ist der Basston ein Akkordton, wird er verdoppelt.
* **Benennung:** `chord_from_notes(&[u8])` nimmt den tiefsten Ton als Bass. Passt die Tonmenge mit dem Bass als Grundton auf eine Akkordart, ist das der Akkord (Am7 mit Bass A, C6 mit Bass C). Sonst werden alle Töne als Grundton probiert und die Art mit höchstem Vorrang (Reihenfolge in `ChordQuality`, Septakkorde vor Sexten) wird zum Slash Akkord (Am7/E). Unbekannte Tonmengen und weniger als zwei Tonklassen ergeben `None`. Jede Akkordart hat eine eigene Tonmenge, sodass der Rückweg Bauen und Benennen eindeutig ist (getestet für alle Arten und Grundtöne).
* **Leitereigene Akkorde:** `diatonic_chords(scale, sevenths)` schichtet Terzen auf die sieben Stufen jeder siebenstufigen Skala. Stufenzahlen stehen im `Display` (`I`, `ii`, `vii°`, `V7`, `IVmaj7`, `viiø7`) und zählen die Stufe der Skala selbst, ohne Vorzeichen vor der Zahl (in Moll also `III` und `VI`). Ergibt eine Stufe keine bekannte Akkordart (einige exotische Skalen), ist `quality` `None`.
* **Stimmführung:** `nearest_voicing(prev, chord)` probiert alle Umkehrungen in allen Oktaven und wählt die mit der kleinsten Summe der Abstände jedes Tons zum nächsten Ton des anderen Akkords, in beide Richtungen. Gemeinsame Töne bleiben liegen. Gleichstand: kleinerer Schwerpunkt Abstand, dann tiefere Lage. Ohne Vorgänger gilt die Lage um die Mitte von 48 bis 79.
* **Echtzeit:** Nichts davon ist für den Audio Thread gedacht, auch wenn die Kernrechnung (`pcs`, `contains`, `snap`, `notes`, `inversion`, `chord_from_notes`, `nearest_voicing`) ohne Allokation auskommt. Nur Textfunktionen (`Scale::name`, `Chord::name`) legen einen `String` an. Der Audio Thread bekommt fertige Noten aus der Oberfläche oder dem Planer.

## Folgen

* Akkord Stempel, Skalen Hervorhebung, Einrasten und Akkord Erkennung im Piano Roll können sofort auf `rustdaw_analysis::theory` aufsetzen, ohne `model` oder `protocol` zu ändern. Die Akkord Spur braucht später eigene Datentypen in `model` (Zustimmung beider Personen), die `Scale` und `Chord` nur verwenden.
* `analysis` zieht damit kein neues Gewicht nach, das Modul ist klein und hat eigene Tests (`crates/analysis/tests/theory.rs`).
* Die Namensgebung bleibt bei der englischen Akkord Schreibweise (C, Cm, Cmaj7, C7) und deutschen Skalennamen. Das deutsche H und B (B für Bb) ist nicht vorgesehen, die Anzeige kann es später abbilden.

## Offen

* Enharmonische Schreibweise folgt nur der Tonart (Kreuze oder Been), nicht der Stufe. Fis und Ges lassen sich nicht pro Ton unterscheiden.
* Die Benennung kennt keine Auslassungen (7 ohne Quinte, 9 ohne Terz) und keine Alterationen jenseits 7b9, 7#9 und 7#5. Akkorde mit mehr als einer Alteration (Alt) werden nicht erkannt.
* Stimmführung ist ein Greedy Verfahren je Akkordpaar, kein Verlauf über die ganze Folge. Parallele Quinten und Oktaven werden nicht vermieden.
* Weite Lagen (Drop 2, Drop 3, Spread) fehlen, `voice_in_range` kennt nur Umkehrungen.
