# rustdaw

## Bauen und Starten

Voraussetzung für das Live Binary ist die Bibliothek `alsa-lib` (Arch: `sudo pacman -S alsa-lib`).

```
# Demo Beat offline in eine WAV Datei rendern (Datei, Takte, BPM)
cargo run --release -p rustdaw-app --bin render beat.wav 4 128

# Live Wiedergabe mit Terminal Steuerung
cargo run --release -p rustdaw-app --bin daw

# Tests
cargo test --workspace

# Ohne Audio Feature und damit ohne alsa-lib bauen
cargo build --workspace --no-default-features
```
