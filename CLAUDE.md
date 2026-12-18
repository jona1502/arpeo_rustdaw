# rustdaw

Produktname: Arpeo, Code heißt weiter rustdaw.

DAW in Rust für Linux (Arch, CachyOS), gebaut von zwei Personen in zwei Spuren.

## Pflichtlektüre vor jeder Arbeit

1. [ROADMAP.md](docs/project/ROADMAP.md) Umfang, Meilensteine, Spuren A und B
2. [ORCHESTRA.md](docs/project/ORCHESTRA.md) Arbeitsweise, Git Regeln, Briefings, Review, Qualitätstore
3. [TECHSTACK.md](docs/project/TECHSTACK.md) erlaubte Abhängigkeiten, Schichten, Threads
4. [BESTOF.md](docs/project/BESTOF.md) Funktionsauswahl und Prioritäten

Bei Widerspruch gilt [ORCHESTRA.md](docs/project/ORCHESTRA.md) für das Vorgehen und [TECHSTACK.md](docs/project/TECHSTACK.md) für die Technik.

## Harte Regeln

* Audio Thread: keine Allokation, keine Sperren, keine Dateizugriffe, keine Ausgabe, keine Panics
* Neue Abhängigkeiten nur aus [TECHSTACK.md](docs/project/TECHSTACK.md), vorher Version, Lizenz und Pflege mit `cargo info` prüfen
* Keine GPL Abhängigkeiten, solange die Lizenz von rustdaw offen ist
* Änderungen an den Crates `model` und `protocol` brauchen die Zustimmung beider Personen
* Ein Branch pro Aufgabe von `main`, Pull Requests auf `main`, kein Squash, kein direkter Push
* Conventional Commits, eine logische Änderung pro Commit, Test Commit vor Code Commit
* Nur im Umfang des aktuellen Meilensteins arbeiten

## Qualitätstore

```
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo clippy --workspace --all-targets --all-features -- -D warnings
cargo test
cargo test --workspace --all-features
cargo test -p rustdaw-app --no-default-features
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps
```
