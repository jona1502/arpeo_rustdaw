# TECHSTACK

Die technische Grundlage von rustdaw. Versionen und Lizenzen wurden am 16.12.2026 auf crates.io geprüft. Alles hier ist ein Stand, keine Bindung. Wer etwas ändert, ändert auch dieses Dokument und schreibt die Begründung ins Entscheidungslog unten.

## Grundsätze

1. Rust stable, Edition 2024, Toolchain per Datei im Repository festgelegt. Aktuell Rust 1.100.1
2. Echtzeit zuerst. Im Audio Thread gibt es keine Allokation, keine Sperren, keine Dateizugriffe, keine Ausgabe und keine Panics
3. Wenige Abhängigkeiten, gut gepflegt, mit passender Lizenz. Jede neue Abhängigkeit wird im Pull Request mit Version, Lizenz und Pflegezustand begründet
4. Abhängigkeiten stehen hinter eigenen Schnittstellen, damit sie sich später tauschen lassen, vor allem Oberfläche, Zeit Dehnung und Plugin Formate
5. Messen statt vermuten. Jede Leistungsbehauptung hat einen Benchmark oder einen Dauertest
6. Linux zuerst, Arch und CachyOS, Wayland und X11. Windows und macOS später

## Überblick über die Schichten

* ui zeichnet die Oberfläche mit gpui und kennt nur protocol und model, dazu das reine Theorie Modul `analysis::theory` (Skalen und Akkorde, ohne Audio und ohne Abhängigkeiten, ADR 0034)
* app startet alles, verbindet Oberfläche und Engine, öffnet das Audio Gerät und lädt Projekte
* protocol enthält Befehle von der Oberfläche zur Engine und Ereignisse zurück
* model enthält Projektdaten, Parameter und IDs und ist das gemeinsame Gedächtnis von Oberfläche und Engine
* engine enthält Transport, Graph, Spuren, Mixer, Automation und Zeitverwaltung und kennt keine Oberfläche
* dsp enthält Filter, Hüllkurven, Oszillatoren, Effekte und Instrumente
* io enthält Audio Dateien, Streaming, Resampling und MIDI Ein und Ausgabe
* plugins enthält das Hosting für CLAP, VST3 und LV2 und den Plugin Prozess
* analysis enthält Tempo Erkennung, Transienten, Peaks, Lautheit und später Modelle

Abhängigkeiten gehen nur nach unten. dsp, io und analysis dürfen nichts von ui oder app wissen. engine darf nichts von ui wissen.

## Threads und Prozesse

* UI Thread, Oberfläche und Eingaben, gpui
* Audio Thread, ruft die Engine im Takt der Soundkarte auf, höchste Priorität, strikt Echtzeit
* Disk Thread, liest und schreibt Audio Dateien, füllt Puffer für den Audio Thread vor
* Analyse Threads, rechnen Peaks, Tempo, Transienten und Lautheit, niedrige Priorität
* Worker Pool, für Export, Bounce und Freeze
* Plugin Prozesse, ein Prozess pro Plugin oder pro Gruppe, damit Abstürze die DAW nicht mitreißen

### Datenfluss
* Befehle gehen von der Oberfläche über einen lock freien Ringpuffer in den Audio Thread
* Ereignisse und Pegel gehen über einen zweiten Ringpuffer und über Atomics zurück
* Große Strukturen wie der Graph oder die Tempo Karte werden außerhalb des Audio Threads gebaut und dort nur noch als fertiger Schnappschuss gegen den alten getauscht
* Alter Speicher wird nicht im Audio Thread freigegeben, sondern an einen Aufräum Thread gereicht
* Audio aus Dateien kommt über Ringpuffer vom Disk Thread, nie direkt von der Platte

## Bausteine im Einzelnen

### Sprache und Build
* Rust 1.100.1 stable, Cargo Workspace mit den Crates oben
* Linker mold oder lld für schnelle Builds, bleibt austauschbar
* Dev Profil optimiert Abhängigkeiten und `rustdaw-io` mit `opt-level = 3`, weil MP3 Dekodierung in Debug Builds sonst etwa vierzig mal langsamer läuft; die übrigen eigenen Crates bleiben bei `opt-level = 0` zum Debuggen
* Prüfungen fmt, clippy und Tests in der CI
* Tester nextest für schnellere Testläufe
* cargo deny prüft Lizenzen und bekannte Sicherheitslücken in jeder CI
* Status gewählt

### Oberfläche
* gpui 0.3.0, Lizenz Apache 2.0, GPU beschleunigt, aus dem Zed Projekt, Version noch vor 1.0 und damit mit möglichen Brüchen
* gpui component als Bausteine für Standard Elemente wie Buttons, Listen, Eingaben, Prüfen auf Version und Pflege
* Eigene gpui Elemente für Timeline, Piano Roll, Step Grid, Wellenformen, Regler und Pegelanzeigen, mit einem gemeinsamen Zeichen Baukasten
* Schrift Inter und Icons Lucide, beide mit freier Lizenz, Lizenzhinweise im Repository
* Wellenformen werden aus dem Peak Cache gezeichnet, nie aus den Rohdaten
* Alternativen, egui 0.38.1 mit MIT oder Apache Lizenz, iced 0.14.0 mit MIT, Slint 1.19.1 mit GPL oder eigener Lizenz, die vor jeder Nutzung gelesen werden muss
* Status gewählt, mit Rückfalloption egui, falls gpui blockiert

### Audio Ein und Ausgabe
* cpal 0.18.2, Apache 2.0, für Linux über ALSA, in der Praxis meist über PipeWire
* Seit dem 17.12.2026 nutzt das Grundgerüst cpal 0.18.2 ohne Zusatzfeatures, also nur den ALSA Host, Details in ADR 0013 Nachtrag cpal 0.18
* cpal 0.18 bringt hinter den Features `pipewire` und `pulseaudio` eigene Hosts mit, `pipewire` zieht pipewire 0.10 und braucht libpipewire zum Bauen, das ist die direkte Anbindung unten und bleibt eine eigene Entscheidung
* Optional später direkte Anbindung an PipeWire (pipewire 0.10.1) und JACK (jack 0.14.0), wenn die Messung zeigt, dass cpal zu viel Latenz hat
* audio thread priority 0.38.0, Lizenz MPL 2.0 (Mozilla, Dateiebene, Nutzung unkritisch), hebt den Callback Thread von einem Kontroll Thread aus (der Callback legt nur seine Thread Kennung ab) über rtkit (D-Bus `org.freedesktop.RealtimeKit1`) auf Echtzeit, hinter dem Feature `audio`. Zieht dbus 0.9 und damit libdbus-1 (auf Arch mit `dbus` schon da, sonst Header nötig), eine reine Rust Lösung mit zbus wäre deutlich größer und braucht eine Laufzeit für async. Ohne rtkit läuft der Callback mit normaler Priorität weiter, einmalige Meldung. Braucht Zustimmung von Spur A
* Status gewählt, direkte Backends offen

### Echtzeit Kommunikation und Speicher
* rtrb 0.4.1, wartefreier Ringpuffer für einen Sender und einen Empfänger
* arc swap 1.9.5, um fertige Schnappschüsse atomar auszutauschen
* basedrop 0.1.3, damit Speicher nicht im Audio Thread freigegeben wird
* Atomics aus der Standardbibliothek für Pegel und Wiedergabeposition
* Vorab angelegte Puffer und feste Stimmen Felder in der Engine
* Status gewählt

### Datenmodell und Projekt
* slotmap 1.1.1 für stabile IDs von Spuren, Clips und Parametern
* uuid 1.29.3 für Projekte und Dateien
* serde 1.0.230 mit JSON (serde_json 1.0.157), lesbar, vergleichbar und gut für Versionsverwaltung
* zip 9.9.0 für das Archiv Format beim Sammeln und Teilen von Projekten
* thiserror 2.0.21 für Fehlertypen
* Projektformat ist ein Ordner mit Projektdatei, Audio Ordner und Cache Ordner, dazu ein Archiv zum Weitergeben. Jede Projektdatei trägt eine Versionsnummer, ältere werden beim Laden migriert
* rkyv 0.8.18 als schnelle Alternative für große Daten, nur bei Bedarf
* Status gewählt, Ordner gegen Einzeldatei offen

### Audio Dateien und Resampling
* symphonia 0.6.1 zum Dekodieren von WAV, FLAC, MP3, OGG und weiteren Formaten, Lizenz MPL 2.0, Änderungen an symphonia selbst müssten offengelegt werden, die Nutzung ist unkritisch
* hound 3.5.1 zum Schreiben und Lesen von WAV
* rubato 5.1.1, Lizenz MIT oder Apache 2.0, für hochwertiges Resampling
* FLAC schreibt ein eigener kleiner Encoder in `io` (ADR 0054), ohne neue Abhängigkeit. MP3 packt ein Programm auf dem Rechner (`lame`, sonst `ffmpeg`) als eigener Prozess, Arpeo linkt und liefert keinen Encoder (ADR 0054). Encoder für OGG noch offen
* Status gewählt, Encoder für OGG offen

### DSP
* Eigene Bausteine für Filter, Hüllkurven, Oszillatoren, Delay, Hall, Kompressor und Limiter, damit alles ohne Allokation im Audio Thread läuft
* fundsp 0.23.0 als Hilfe zum Ausprobieren und für Prototypen
* dasp 0.11.0 für Umwandlungen zwischen Sample Formaten
* realfft 3.5.1 und rustfft 6.4.1 für FFT, Spektrum und Faltung
* ebur128 0.1.11, Lizenz MIT, für Lautheit nach LUFS und True Peak
* SIMD erst nach Messung, zuerst auf Auto Vektorisierung setzen
* Denormale Zahlen werden im Audio Thread abgeschaltet, jeder Ausgang wird gegen NaN und unendliche Werte abgesichert
* Status gewählt

### Zeit Dehnung und Tonhöhe
* Kandidat eins ist die Crate signalsmith stretch 0.1.3, Lizenz MIT, also mit jeder Projekt Lizenz verträglich, sie bindet eine C++ Bibliothek ein
* Kandidat zwei ist die Crate rubberband 0.1.7, Lizenz GPL 2 oder neuer, nur sinnvoll, wenn rustdaw selbst unter der GPL steht oder eine kommerzielle Lizenz gekauft wird
* Kandidat drei ist die Crate soundtouch 0.5.4, Lizenz LGPL 2.1, nur mit dynamischem Linken
* Langfristig ein eigener Algorithmus für den Beats Modus, der auf Transienten reagiert
* Der Build braucht für diese Crates einen C++ Compiler, auf Arch reicht base devel
* Status offen, hängt an der Lizenz Entscheidung für rustdaw

### Tempo und Beat Erkennung
* Erste Wahl ist eine eigene Umsetzung mit Spektralfluss für Einsätze, Autokorrelation und Kammfilter für das Tempo und dynamische Programmierung für die Schlag Folge, auf Basis von realfft
* Die Crate aubio 0.2.1 steht unter GPL 3 und passt nur zu einem GPL Projekt
* Ein lokales Modell über ort 2.0.0 rc 15 oder tract 0.23.11 wäre später möglich, ort ist noch eine Vorabversion
* Status gewählt, eigene Umsetzung

### MIDI
* midir 0.11.2, Lizenz MIT, für Ein und Ausgabe unter Linux über ALSA
* Standard MIDI Dateien liest und schreibt eine eigene Umsetzung in `io`, ohne Abhängigkeit (ADR 0069)
* Eigenes Ereignis Modell mit Zeitstempeln in Samples, damit Noten sample genau ankommen
* Status gewählt

### Plugins
* CLAP über clack host 0.2.0 für das Hosting, bei eigenen Plugins clack plugin 0.2.0, beide MIT oder Apache 2.0
* clack extensions 0.2.0, MIT oder Apache 2.0, Hüllen für die Standard Erweiterungen von CLAP wie Audio Ports, Parameter, Zustand und Latenz, Aufnahme vom Nutzer am 2026-12-17 freigegeben
* rustix 1.1.6, Apache 2.0 mit LLVM Ausnahme oder Apache 2.0 oder MIT, sichere Hüllen für Linux Systemaufrufe, heute für Prozessgruppen, `PR_SET_PDEATHSIG`, `no_new_privs`, `setrlimit`, Subreaper und Zufallszahlen (`getrandom`) beim Plugin Scan, später für geteilten Speicher (`memfd_create`, `mmap`) und `futex` zwischen Engine und Plugin Prozess, Aufnahme vom Nutzer am 2026-12-17 freigegeben
* libloading 0.8.9, Lizenz ISC, über clack host ohnehin dabei, direkt für die Oberflächen von LV2 Plugins
* VST3 über die Crate vst3 0.3.0, MIT oder Apache 2.0, zieht nur com-scrape-types 0.1.1 mit denselben Lizenzen. Sie enthält aus den Headern des SDK 3.8 erzeugte Bindungen, das SDK steht seit 3.8 unter MIT (geprüft am 2026-12-24, ADR 0059)
* LV2 über livi 0.9.0 für das Hosting, MIT. Es zieht lilv 0.3.1 (MIT) und damit die C Bibliothek lilv (ISC, Paket `lilv`), dazu lv2-sys 2.0.0 (MIT oder Apache 2.0) für die Typen der Oberflächen (ADR 0058). lv2 0.6.0, MIT, bliebe für eigene Plugins
* Windows Plugins laufen über yabridge und Wine als eigener Prozess, die GPL von yabridge betrifft uns nicht, solange wir es nicht einbinden
* Plugins laufen in eigenen Prozessen, Audio über geteilten Speicher, Steuerung über einen eigenen Kanal
* Plugin Fenster sind eigene X11 Fenster des Host Prozesses, unter Wayland über XWayland (ADR 0057)
* Prozess Modell, Scan und Sperrliste siehe ADR 0023
* Status CLAP, LV2 und VST3 gewählt

### Austausch
* dawproject 0.12.0, MIT oder Apache 2.0, für Import und Export des offenen Austauschformats
* Standard MIDI Dateien, WAV und FLAC Stems
* Status Kandidat

### Diagnose und Tests
* tracing 0.1.45 für Protokolle, nur außerhalb des Audio Threads
* Im Audio Thread zählen wir nur mit Atomics und lesen sie von außen aus
* rtsan 0.3.0, Apache 2.0, prüft in Tests, ob im Audio Thread etwas Verbotenes passiert
* assert no alloc 1.1.2 als Schutz in Debug Builds gegen Allokation im Audio Thread
* proptest 1.12.0 für Eigenschaften Tests, zum Beispiel Pegel bleibt beschränkt bei beliebigen Parametern
* insta 1.49.0 für Schnappschuss Tests mit Referenzdateien
* criterion 0.8.2 für Benchmarks von DSP und Engine
* Offline Renderer als Standard Werkzeug, jede Funktion bekommt einen Render Test
* Dauertest für 30 Minuten mit 64 Spuren in der nächtlichen CI
* Status gewählt

### Lieferkette und Veröffentlichung
* Cargo deny für Lizenzen und Sicherheit, dazu automatische Updates von Abhängigkeiten
* Paketierung als PKGBUILD für das AUR und als Tarball, Flatpak ist nicht geplant
* CI auf GitHub Actions mit Arch Container, damit Bibliotheken wie ALSA und Vulkan zur Zielumgebung passen
* Dazu je ein Job für Windows und macOS, der baut und testet, noch ohne fremde Plugins und ohne Auslieferung (ADR 0078)
* Versionierung nach SemVer, Changelog aus den Commit Typen
* Status gewählt

## Lizenzübersicht und Entscheidung

Drei Gruppen.

### Unkritisch
MIT, Apache 2.0, BSD, ISC und Zlib. Das gilt für gpui, cpal, rtrb, arc swap, rubato, midir, clack, rustix, libloading, slotmap, uuid, serde, zip, fundsp, dasp, realfft, rustfft, ebur128, tracing, criterion, proptest, insta und dawproject.

### Mit Auflagen
* symphonia, MPL 2.0, Dateiebene Copyleft
* assert no alloc, BSD 1 Clause, nur für Tests
* Slint, mehrfach lizenziert, daher nicht gewählt
* soundtouch, LGPL 2.1, nur dynamisch linken
* vst3 und das zugehörige SDK, vor dem Einsatz Lizenz lesen

### Nur bei GPL für rustdaw
* rubberband, GPL 2 oder neuer
* aubio, GPL 3

### Entscheidung die vorher fallen muss
Unter welcher Lizenz soll rustdaw selbst stehen. Davon hängen Zeit Dehnung, Tempo Erkennung und die Frage ab, ob später ein kommerzielles Angebot möglich ist.
* Variante A, GPL 3 für alles, dann sind die GPL Bibliotheken erlaubt und die Wahl ist einfach
* Variante B, MPL 2.0 oder Apache 2.0, dann bleiben wir bei MIT Bausteinen wie signalsmith stretch und eigener Tempo Erkennung
* Variante C, offener Kern mit kommerzieller Zusatzlizenz, braucht eine saubere Rechtefrage zu Beiträgen von außen

## Aufgaben aus dem bestehenden Grundgerüst

* cpal von 0.15 auf 0.18 heben und die Stream Erzeugung anpassen, erledigt am 17.12.2026 (ADR 0013 Nachtrag cpal 0.18)
* std Kanal durch rtrb ersetzen
* Edition auf 2024 heben
* Workspace in die Crates aus dem Überblick aufteilen
* Toolchain Datei, cargo deny und Nextest in die CI aufnehmen
* assert no alloc in Debug Builds und rtsan in den Engine Tests einbinden

## Offene Entscheidungen

1. Lizenz von rustdaw, siehe oben
2. gpui gegen egui als Rückfall, mit einem kleinen Test Fenster für Timeline Zeichnen und 200 Clips prüfen
3. cpal gegen direktes PipeWire, nach Latenzmessung
4. Projektformat als Ordner oder als einzelne Datei
5. Zeit Dehnung, Bibliothek oder eigener Algorithmus
6. Tempo Erkennung selbst bauen oder lokales Modell, und welche Modelle mit welcher Lizenz erlaubt sind
7. Plugin Prozess Modell, beantwortet durch ADR 0023 (Vorschlag): ein Prozess pro Instanz, Scan in eigenem Prozess. Fenster zeichnet das Plugin im Host Prozess in ein eigenes X11 Fenster (ADR 0057)
8. Encoder für OGG. FLAC und MP3 beantwortet ADR 0054
9. Entschieden: Standard MIDI Dateien ohne Bibliothek, eigene Umsetzung in `io` (ADR 0069)

## Entscheidungslog

* 16.12.2026 Rust, gpui, cpal, rtrb, symphonia, rubato, midir, clack als Grundlage gewählt, Begründung siehe oben
* 16.12.2026 Flatpak nicht geplant, Auslieferung über AUR und Tarball
* 16.12.2026 Toolchain auf Rust 1.100.1 statt 1.97 festgelegt, weil das die installierte stabile Version ist und es keinen Grund gibt, älter zu bauen
* 17.12.2026 clack extensions 0.2.0 und rustix 1.1.6 aufgenommen, vom Nutzer freigegeben, für den Plugin Scan und den Plugin Prozess (ADR 0023)
* 18.12.2026 `engine` hängt von `model` ab (Pfad Abhängigkeit im Workspace, keine neue externe), für `PointCurve::shape`, die gemeinsame Kurvenformel von Referenz und Engine (ADR 0040 Schritt 2). `model` hat selbst keine Abhängigkeiten, die Richtung bleibt nach unten
* 22.12.2026 `model` hängt von serde ab, `app` zusätzlich von serde_json (beide MIT oder Apache 2.0, gepflegt, schon über gpui in der Lockdatei), für die Projektdatei (ADR 0056)
* 24.12.2026 Standard MIDI Dateien mit eigener Umsetzung in `io` statt einer Bibliothek (ADR 0069)
