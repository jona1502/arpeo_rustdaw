# 0001 Workspace Layout

## Kontext

Das Phase 0 Grundgerüst war ein einzelnes Crate `rustdaw` mit Engine, Klangerzeugung, Datei Laden und beiden Binaries. [TECHSTACK.md](../project/TECHSTACK.md) sieht dagegen neun Schichten vor, deren Abhängigkeiten nur nach unten gehen. Ohne getrennte Crates prüft der Compiler diese Regel nicht.

## Entscheidung

* Cargo Workspace mit `resolver = "3"`, Edition 2024 und `members = ["crates/*"]`.
* Virtuelles Manifest in der Wurzel. Gemeinsame Werte (Version, Edition, rust-version, publish) und Abhängigkeiten (`hound`, `cpal`) stehen in `[workspace.package]` und `[workspace.dependencies]`, die Crates erben sie. Kein `license` Feld, solange die Lizenz offen ist.
* Paketnamen mit Präfix `rustdaw-`, Ordnernamen ohne: `crates/engine` ist `rustdaw-engine`. So kollidieren die Namen nicht mit Crates auf crates.io und die Ordner bleiben kurz.
* `samples.rs` ist aufgeteilt: `kick`, `snare`, `hat` und der Rauschgenerator liegen in `rustdaw-dsp` (`rustdaw_dsp::samples`, ohne Abhängigkeiten), `load_wav` liegt in `rustdaw-io` (`rustdaw_io::load_wav`, Abhängigkeit `hound`).
* `rustdaw-engine` hängt von `rustdaw-dsp` ab und exportiert wie bisher `demo_engine`, `Command`, `Engine`, `Track`, `STEPS`.
* Die Binaries `render` und `daw` liegen in `rustdaw-app`. `daw` braucht das Feature `audio` (cpal), das standardmäßig an ist. `cargo run -p rustdaw-app` startet `daw`.
* `model`, `protocol`, `plugins`, `analysis` und `ui` sind vorerst leere Crates mit Doc Kommentar.

## Folgen

* Aufrufe brauchen `-p rustdaw-app`, zum Beispiel `cargo run --release -p rustdaw-app --bin render out.wav 4 128`.
* Qualitätstore laufen mit `--workspace`.
* Falsche Abhängigkeitsrichtungen scheitern am Build.
* Änderungen an `model` und `protocol` brauchen weiterhin die Zustimmung beider Personen.
* `load_wav` ist heute nirgends aufgerufen, der Umzug in `io` ändert nichts am Verhalten.
