# ORCHESTRA

Arbeitsweise für rustdaw mit mehreren Agenten. Ein Orchestrator leitet, kleine Spezialisten setzen um, und alles läuft über saubere Pull Requests auf main.

## Rollen

### Orchestrator
Claude Opus 5.5 mit Effort medium.

* zerlegt jede Anforderung in kleine, unabhängige Aufgaben
* wählt für jede Aufgabe den passenden Subagent und dessen Effort
* schreibt ein knappes, vollständiges Briefing für jede Aufgabe
* prüft jedes Ergebnis per Review, bevor etwas in main landet
* entscheidet bei Konflikten, Rückschlägen und Zielkonflikten
* schreibt selbst nur wenig Code, vor allem Plan, Briefings und Review Kommentare

### Subagents
Claude Sonnet 5.5 mit Effort low, medium oder high, je nach Anforderung.

* arbeiten genau eine Aufgabe auf einem eigenen Branch ab
* ändern nur die Dateien, die im Briefing genannt sind
* melden am Ende, was sie getan haben, welche Tests laufen und was offen blieb
* raten nicht bei Unklarheiten, sondern fragen den Orchestrator

## Effort Wahl für Subagents

Der Orchestrator wählt den niedrigsten Effort, der die Aufgabe sicher löst.

### Low
* Formatierung, Umbenennungen, Kommentare und Dokumentation
* Boilerplate und Tests nach einer vorhandenen Vorlage
* kleine, mechanische Änderungen über mehrere Dateien

### Medium
* normale Funktionen innerhalb eines Crates
* neue Tests zu klar beschriebenem Verhalten
* Refactoring mit eindeutigen Grenzen
* Oberflächen Komponenten nach einem bestehenden Muster

### High
* alles im Audio Thread, lock freie Strukturen und unsafe Code
* Plugin Hosting und Prozessgrenzen
* Performance Probleme bei gpui Rendering oder Engine
* schwer reproduzierbare Fehler und Aussetzer
* Änderungen, die die Architektur berühren

### Eskalation
Scheitert eine Aufgabe, erhöht der Orchestrator den Effort genau eine Stufe und gibt das Ergebnis des ersten Versuchs mit. Scheitert sie wieder, ändert der Orchestrator den Plan oder übernimmt selbst. Nie dreimal dasselbe versuchen.

## Reihenfolge der Arbeit

Immer in dieser Reihenfolge, ohne Abkürzung.

### 1 Testen
* Den Ist Zustand prüfen, also alle vorhandenen Tests, Format und Clippy laufen lassen und festhalten, was grün oder rot ist
* Für das gewünschte neue Verhalten zuerst Tests schreiben, die erwartungsgemäß scheitern
* Für Audio Änderungen gehört ein Offline Render Test dazu, der Pegel und Timing prüft
* Test Commits kommen vor dem Code Commit

### 2 Planen
* Aus den Testergebnissen und der Anforderung einen kurzen Plan machen
* In Aufgaben zerlegen, die unabhängig voneinander umsetzbar sind
* Pro Aufgabe festlegen, welche Dateien betroffen sind, welcher Subagent mit welchem Effort arbeitet und wann sie fertig ist
* Abhängigkeiten ordnen und parallelisierbare Aufgaben markieren
* Der Plan steht in der Beschreibung des ersten Pull Requests oder in einem Ticket, nicht nur im Kopf

### 3 Umsetzen
* Jeder Subagent arbeitet auf seinem Branch bis seine Tests grün sind
* Danach Review durch den Orchestrator, Korrekturen, dann Merge
* Am Ende läuft die komplette Testsuite noch einmal auf main

## Git Regeln

### Branches
* Jede Aufgabe bekommt einen eigenen Branch direkt von main
* Namensschema ist Typ, Schrägstrich, kurzer Name in einem Wort, zum Beispiel feat/stepgrid oder fix/panclick
* Parallele Subagents arbeiten in getrennten Worktrees, damit sie sich nicht in die Quere kommen
* Branches bleiben kurzlebig und werden nach dem Merge gelöscht

### Pull Requests
* Jeder Pull Request geht auf main
* Kein Squash Merge, weder per Einstellung noch von Hand. Die einzelnen Commits bleiben in der Historie erhalten
* In GitHub wird Squash Merging in den Repository Einstellungen ausgeschaltet. Erlaubt sind Merge Commit oder Rebase Merge, bevorzugt Merge Commit
* Branch Schutz für main ist aktiv. Kein direkter Push, Checks müssen grün sein
* Ein Pull Request erledigt eine Sache und bleibt klein, grob unter 400 geänderten Zeilen
* Der Orchestrator mergt erst nach Review und grünen Checks

### Commits
Systematisch und nach Conventional Commits.

```
typ(bereich): kurze Aussage im Imperativ

Optionaler Text, der erklärt warum die Änderung nötig ist
und worauf man achten muss.
```

Erlaubte Typen sind feat, fix, test, refactor, perf, docs, build, ci und chore. Bereiche sind zum Beispiel engine, ui, app, samples, mixer, synth, plugins.

Regeln für jeden Commit.

1. Eine logische Änderung pro Commit
2. Betreffzeile bis etwa 72 Zeichen, Imperativ, ohne Punkt am Ende
3. Der Text erklärt das Warum und nicht das Wie
4. Jeder Commit baut und alle Tests laufen, damit git bisect funktioniert
5. Test Commit vor dem Implementierungs Commit
6. Keine Zwischenstände wie wip, fix fix oder nochmal in der Historie. Vor dem Pull Request wird mit Rebase aufgeräumt
7. Formatierungs und Umbenennungs Änderungen stehen in eigenen Commits, getrennt von Logik
8. Ein Breaking Change wird im Text ausdrücklich benannt

## Briefing Vorlage für Subagents

Jedes Briefing enthält diese Punkte.

1. Ziel in ein bis zwei Sätzen
2. Kontext, der zum Verständnis nötig ist
3. Betroffene Dateien und Dateien, die nicht angefasst werden dürfen
4. Regeln, die gelten, vor allem die Audio Thread Regeln
5. Akzeptanzkriterien und welche Tests grün sein müssen
6. Branch Name und gewünschte Commit Aufteilung
7. Zugewiesener Effort
8. Was bei Unklarheiten zu tun ist, nämlich zurückfragen statt raten

## Review Checkliste

Der Orchestrator prüft bei jedem Pull Request.

* Erfüllt die Änderung genau das Briefing, nicht mehr und nicht weniger
* Sind neue Tests vorhanden und prüfen sie wirklich das Verhalten
* Bleibt der Audio Thread frei von Allokation, Mutex, Dateizugriff und Ausgabe
* Gibt es neue unsafe Blöcke, und sind sie begründet und kommentiert
* Gibt es mögliche Panics durch unwrap, Indexzugriffe oder Division
* Sind öffentliche Schnittstellen sinnvoll und dokumentiert
* Sind die Commits sauber, kleinschrittig und gut beschrieben
* Für Audio Thread, unsafe und Plugin Code gibt es eine zweite Prüfung durch einen Sonnet Reviewer mit Effort high

## Qualitätstore

Vor jedem Merge müssen diese Prüfungen grün sein.

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test
cargo test --workspace --all-features
cargo test -p rustdaw-app --no-default-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps
```

Dazu bei Audio Änderungen der Offline Render Test und bei größeren Änderungen der Dauertest aus Phase 2 der Roadmap.

## Parallel arbeiten

* Aufgaben werden so geschnitten, dass sie verschiedene Dateien betreffen
* Der Orchestrator achtet auf Überschneidungen und legt eine Reihenfolge fest
* Konflikte löst der Orchestrator oder ein High Subagent, nie mehrere gleichzeitig
* Gemeinsame Änderungen an Schnittstellen kommen zuerst in main, bevor abhängige Aufgaben starten

## Sicherheit und Disziplin

* Keine Geheimnisse, Schlüssel oder Zugangsdaten im Repository
* Neue Abhängigkeiten nur mit Begründung im Pull Request, mit Lizenz und Pflegezustand
* Keine Änderungen außerhalb des Auftrags, auch nicht gut gemeinte
* Entscheidungen mit Gewicht werden kurz im Ordner docs/decisions festgehalten, damit man später weiß warum. Jede neue Entscheidung bekommt eine Datei mit fortlaufender Nummer und eine Zeile im Index in docs/decisions/README.md

## Definition of Done

Eine Aufgabe ist fertig, wenn

1. alle Akzeptanzkriterien erfüllt sind
2. alle Qualitätstore grün sind
3. der Review bestanden ist
4. die Commits sauber sind
5. der Pull Request ohne Squash in main gemergt ist
6. die Roadmap bei Bedarf abgehakt oder ergänzt wurde
