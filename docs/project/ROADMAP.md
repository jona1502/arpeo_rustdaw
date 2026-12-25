# rustdaw Roadmap

Neue Fassung für ein Team aus zwei Personen. Stand Dezember 2026.

rustdaw soll eine moderne DAW für Linux werden, die das Beste aus FL Studio, Ableton Live, Studio One (heute unter dem Namen Fender Studio Pro) und Pro Tools vereint. Sie soll schnell Ideen festhalten, sauber aufnehmen und schneiden, live spielbar sein und am Ende fertige Musik ausgeben. Lokal, ohne Anmeldung und ohne Cloud Zwang.

Aufwand wird grob in S, M und L angegeben. S ist ein Abend bis ein Wochenende, M ist ein bis zwei Wochen, L ist mehrere Wochen.

## Leitbild, was wir von wem übernehmen

### FL Studio, der schnelle Einstieg in Ideen
* Channel Rack mit Step Sequencer und Patterns, ein Beat steht in Minuten
* Piano Roll als Maßstab, mit Ghost Notes, Skalen Hervorhebung, Akkord Stempel, Slide Noten, Strum und Humanize
* Akkord Erkennung im Piano Roll
* Flexibles Mixer Routing, jeder Kanal kann zu jedem Bus
* Playlist, in der Patterns, Audio und Automation gemischt liegen
* Computer Tastatur als Klavier
* Audio Logger, der dauernd die letzten Minuten mitschneidet, damit keine Idee verloren geht
* Loop Starter und gute mitgelieferte Sounds, damit man nie bei null beginnt

### Ableton Live, spielen und experimentieren
* Session View mit Clip Raster, Szenen und Follow Actions
* Warping mit mehreren Modi für Beats, Töne und Flächen
* Racks mit Macro Reglern, Drum Rack mit Pads und Choke Gruppen
* Browser mit Tags, Suche, Favoriten und Hot Swap
* Capture MIDI, also das nachträgliche Einfangen von gerade Gespieltem
* Groove Pool und Clip Hüllkurven
* Resampling, also Aufnahme von Spuren und Master in neue Spuren
* Netzwerk Sync von Tempo und später Audio, in Anlehnung an Link
* Lernansicht mit interaktiven Modulen direkt im Programm

### Studio One bzw. Fender Studio Pro, ein Fenster für alles
* Eine einzige Oberfläche, in der alles per Drag and Drop geht, Effekte auf Spuren ziehen, Instrumente in den Song ziehen
* Arranger Spur zum Umsortieren ganzer Abschnitte
* Scratch Pad für alternative Arrangements, ohne den Song anzufassen
* Akkord Spur, an der Instrumente und Audio harmonisch ausgerichtet werden
* Mastering Seite im selben Programm
* Show Seite für Live Auftritte
* Übersicht über den ganzen Song am oberen Rand und Kanal Übersicht
* Makro Leiste und frei konfigurierbare Spurbedienung

### Pro Tools, präzises Aufnehmen und Schneiden
* Edit Modi Slip, Grid, Shuffle und Spot
* Clip Gain und sample genaue Fades und Crossfades
* Playlists und Comping, mehrere Takes pro Spur, daraus den besten Durchgang bauen
* Automatischer Latenzausgleich im ganzen Signalweg
* Beat Detective ähnliche Werkzeuge, um Audio auf das Raster zu bringen
* Aux Spuren, VCA und Gruppen
* Track Commit und Freeze
* Spur Fixierung für große Sessions
* Disziplin bei Stabilität, Metering und Tastenkürzeln

### Was wir bewusst anders machen
* Linux zuerst, mit PipeWire und JACK
* Offene Formate wie CLAP und DAWproject
* Lokal und ohne Anmeldung, KI Funktionen nur optional und lokal
* Eine saubere Engine, die unabhängig von der Oberfläche testbar bleibt

## Team und Aufteilung

Zwei Spuren, die lange parallel laufen und sich an klaren Punkten treffen.

### Spur A Audio Kern
Zuständig für alles, was klingt und schnell sein muss.
* Crates engine, dsp, io und plugins
* Audio Graph, Transport, Zeit, Warping, MIDI Engine, Instrumente, Effekte, Plugin Hosting, Dateien lesen und schreiben, Export, Performance

### Spur B Oberfläche und Workflow
Zuständig für alles, was man sieht und bedient.
* Crates ui und app
* gpui Shell, Editoren, Mixer Ansicht, Browser, Projektverwaltung, Undo und Redo, Tastenkürzel, Austauschformate, Dokumentation und Paketierung

### Gemeinsame Verträge
* Crate model für Projektdaten, Parameter und IDs
* Crate protocol für Befehle von der Oberfläche zur Engine und Ereignisse zurück
* Änderungen an diesen beiden Crates gehen nur per Pull Request mit Zustimmung beider
* Spur B entwickelt gegen eine Mock Engine, Spur A gegen ein Test Harness und Offline Rendering, damit keiner auf den anderen warten muss
* Unfertige Funktionen laufen hinter Feature Flags, damit main immer startbar bleibt

### Arbeitsweise
* Jede Spur arbeitet nach ORCHESTRA.md mit eigenem Orchestrator und eigenen Subagents, getrennt nach den eigenen Crates
* Reihenfolge immer testen, planen, umsetzen
* Pull Requests auf main, kein Squash, saubere Commits
* Einmal pro Woche ein Integrationstag, an dem beide Spuren zusammengeführt, gemeinsam gehört und Verträge angepasst werden
* Jeder Meilenstein endet mit einer Demo, die man starten kann

## Leistungsziele als Richtwerte

* Ausgabe Latenz unter 10 ms bei 128 Frames Puffer unter PipeWire
* Kein einziger Aussetzer in 30 Minuten Dauerlauf mit 64 Spuren
* 100 Spuren mit je zwei Effekten auf einem aktuellen Achtkern Rechner unter 50 Prozent CPU
* Oberfläche mit 60 Bildern pro Sekunde bei 200 Clips auf der Timeline
* Programmstart unter 2 Sekunden, Projekt laden unter 5 Sekunden bei mittlerer Größe

## Phase 0 Fundament (erledigt)

* [x] Engine mit Transport, BPM und 16 Step Sequencer
* [x] Drei Drum Spuren mit Gain, Pan und Mute
* [x] Befehlskanal von der Oberfläche zur Engine
* [x] Offline Render in WAV und Live Ausgabe über cpal
* [x] Engine Tests

## M1 Gemeinsames Fundament

**Ziel** Beide Spuren können unabhängig losarbeiten. Aufwand je Spur M.

### Zusammen
* [x] Workspace Umbau in model, protocol, engine, dsp, io, plugins, ui und app
* [x] Parameter System entwerfen, mit ID, Name, Bereich, Einheit, Kurve, Standardwert, Automatisierbarkeit und Gruppe
* [x] Protokoll Version 1 für Befehle und Ereignisse
* [x] CI mit fmt, clippy und Tests, Branch Schutz auf main, Squash abgeschaltet
* [ ] Test Kit mit Offline Rendering und Referenzdateien für Audio
* [x] CLAUDE.md, ORCHESTRA.md und Pull Request Vorlage im Repository

### Spur A
* [ ] Lock freier Ringpuffer für Befehle statt std Kanal
* [ ] Parameter Glättung gegen Zipper Geräusche
* [x] Wahl von Gerät, Puffergröße und Sample Rate, Anzeige von Latenz und Aussetzern
* [ ] Echtzeit Priorität über rtkit
* [ ] Audio Graph Grundgerüst mit Knoten, Kanten und Reihenfolge Berechnung
* [ ] Pegel Daten (Peak und RMS) für die Oberfläche über Atomics

### Spur B
* [x] gpui Fenster mit Einzelfenster Layout und andockbaren Bereichen
* [x] Theme System mit hell und dunkel
* [x] Eingabesystem mit Tastenkürzeln und Befehlspalette
* [x] Undo und Redo Gerüst nach dem Command Muster
* [x] Drag and Drop Grundlage für Dateien, Effekte und Clips
* [x] Mock Engine, damit die Oberfläche ohne Audio entwickelt werden kann

**Fertig, wenn** ein gpui Fenster Play und Stop an die echte Engine schickt, Pegel anzeigt und beide Spuren sich nicht mehr blockieren.

## M2 Beat Maker (inspiriert von FL Studio)

**Ziel** In fünf Minuten steht ein Beat. Aufwand je Spur L.

### Spur A
* [x] Sampler Instrument mit Tonhöhe, Hüllkurve, One Shot und Loop Modus (ADR 0077)
* [x] Subtraktiver Synth mit Oszillatoren, Filter, ADSR und LFO (ADR 0077)
* [ ] Stimmen Verwaltung ohne Allokation
* [ ] Grund Effekte Gain, Filter, EQ, Delay, Hall und Limiter
* [ ] Sidechain Routing im Graph
* [ ] Pattern Wiedergabe mit Swing und Shuffle
* [ ] Sample genaue Note Ereignisse
* [ ] Resampling beim Laden von Dateien mit anderer Sample Rate

### Spur B
* [ ] Channel Rack mit Step Sequencer und Pattern Liste
* [ ] Piano Roll Version 1 mit Noten setzen, Länge, Raster, Quantisieren und Velocity Spur
* [ ] Ghost Notes, Skalen Hervorhebung und Akkord Stempel
* [ ] Computer Tastatur als Klavier
* [ ] Mixer Version 1 mit Fader, Pan, Meter und Insert Slots
* [ ] Browser Version 1 mit Dateien, Vorhören und Ziehen in den Channel Rack
* [ ] Playlist Version 1, in der Patterns als Blöcke angeordnet werden

**Fertig, wenn** man einen Beat mit Drums, Bass und Melodie baut, mischt und anhört, ohne das Terminal zu benutzen.

## M3 Audio Recorder und Editor (inspiriert von Pro Tools)

**Ziel** Aufnehmen, schneiden, die besten Takes zusammensetzen. Aufwand je Spur L.

### Spur A
* [ ] Disk Streaming in einem eigenen Thread
* [ ] Dekodierung mit symphonia für WAV, FLAC, MP3 und OGG
* [ ] Wellenform Cache
* [ ] Aufnahme mit Eingangswahl, Monitoring und Latenz Kompensation
* [ ] Punch In und Punch Out, Loop Aufnahme mit Takes
* [ ] Clip Gain, sample genaue Fades und Crossfades
* [ ] Nicht destruktives Bearbeiten
* [ ] Tempo Karte, Taktarten und Metronom
* [ ] Zeit Dehnung Version 1

### Spur B
* [ ] Timeline mit Spuren, Clips und Lineal in Takt und Zeit
* [ ] Edit Modi Slip, Grid, Shuffle und Spot
* [ ] Werkzeuge für Auswahl, Trimmen, Teilen und Radieren
* [ ] Zoom, Scrollen und Wellenform Darstellung
* [ ] Clip Gain Linie und Fade Griffe
* [ ] Marker und Loop Bereich
* [ ] Playlists und Comping Ansicht für Takes
* [ ] Spur Fixierung und Spur Typen
* [ ] Aufnahme Bereitschaft und Eingangswahl

**Fertig, wenn** man einen Gesangs Take mehrfach aufnimmt, die besten Teile zusammensetzt und sauber überblendet.

## M4 Song Builder (FL Studio, Studio One und Pro Tools gemischt)

**Ziel** Ein ganzes Lied von der Idee bis zur Struktur. Aufwand je Spur L.

### Spur A
* [ ] Automation Engine mit Kurven und den Modi Touch, Latch und Write
* [ ] Tempo Automation
* [ ] Transienten Erkennung und Audio Quantisierung nach dem Vorbild von Beat Detective
* [ ] MIDI Clips und Capture MIDI mit Ringpuffer der letzten Noten
* [ ] Arpeggiator
* [ ] Akkord und Skalen Engine als Grundlage für die Akkord Spur
* [ ] Audio Logger, der dauernd die letzten Minuten mitschneidet
* [ ] Zeit Dehnung Version 2 mit besserer Qualität

### Spur B
* [ ] Arranger Spur zum Umsortieren von Abschnitten
* [ ] Scratch Pad für alternative Arrangements
* [ ] Akkord Spur Oberfläche
* [ ] Automation Spuren zum Zeichnen mit Punkten und Kurven
* [ ] Playlist mit gemischten Patterns und Audio
* [ ] Piano Roll Version 2 mit Slide Noten, Strum, Humanize, Mehrfach Auswahl und Skalen Sperre
* [ ] Akkord Erkennung Panel
* [ ] Tempo Spur und Marker
* [ ] Übersichtsleiste über den ganzen Song

**Fertig, wenn** man ein vier minütiges Stück mit Strophe, Refrain und Brücke baut, Teile verschiebt und eine Alternative im Scratch Pad probiert.

## M5 Live und Racks (inspiriert von Ableton Live)

**Ziel** Ideen spielen statt nur programmieren. Aufwand je Spur L.

### Spur A
* [ ] Warp Engine mit Modi für Beats, Töne, Flächen und Re Pitch
* [ ] Clip Start mit Quantisierung im Transport
* [ ] Follow Actions und Szenen
* [ ] Rack System im Graph mit parallelen Ketten, Zonen und Macro Reglern
* [ ] Drum Rack mit Pads und Choke Gruppen
* [ ] Modulatoren und Hüllkurven pro Clip
* [ ] Groove Pool
* [ ] Resampling, also Aufnahme von Spuren oder Master in neue Spuren
* [ ] Tempo Sync im Netzwerk als optionales Ziel

### Spur B
* [ ] Session View mit Clip Raster und Szenen
* [ ] Clip Ansicht mit Warp Markern
* [ ] Rack Oberfläche mit Macro Reglern
* [ ] Drum Rack Pads
* [ ] Browser Version 2 mit Tags, Suche, Favoriten und Hot Swap
* [ ] Aufnahme von Session in Arrangement
* [x] Controller Zuweisung per MIDI Learn
* [ ] Lernansicht mit interaktiven Modulen

**Fertig, wenn** man live Clips startet, Racks mit einem Regler verändert und das Ergebnis in die Timeline aufnimmt.

## M6 Mixer, Plugins und Latenzausgleich (Pro Tools und Studio One)

**Ziel** Ein vollwertiger Mix mit fremden Plugins. Aufwand je Spur L, der schwierigste Abschnitt.

### Spur A
* [x] CLAP, LV2 und VST3 Hosting
* [x] Plugin Scan in einem eigenen Prozess, Absturz Isolation
* [x] Plugin Zustand speichern und laden
* [ ] Automatischer Latenzausgleich im ganzen Graph
* [ ] Mehrkern Rendering des Graphs
* [ ] Aux Spuren, Sends, VCA und Gruppen
* [ ] Freeze und Track Commit
* [ ] Windows VST über yabridge nutzbar machen
* [ ] Lautheit nach LUFS und True Peak Messung

### Spur B
* [ ] Vollständiger Mixer mit Inserts, Sends, Aux, VCA, Gruppen, Ordnern und Farben
* [ ] Effekte per Drag and Drop auf Spuren ziehen
* [x] Plugin Browser und Plugin Fenster Verwaltung
* [ ] Ansicht für parallele Ketten im Kanal
* [ ] Kanal Übersicht und Metering Panel
* [ ] Spur Vorlagen und Preset Verwaltung
* [ ] Dialog für fehlende Plugins

**Fertig, wenn** ein Projekt mit zehn Plugins, Gruppen und Sends sauber läuft, nichts versetzt klingt und ein Plugin Absturz die DAW nicht mitreißt.

## M7 Projekt, Austausch und Beta

**Ziel** Arbeit sicher speichern, herausgeben und teilen. Aufwand je Spur M bis L.

### Spur A
* [ ] Export als WAV und FLAC, bei Bedarf MP3 und OGG, mit Dither
* [ ] Stems und Offline Bounce schneller als Echtzeit
* [ ] Serialisierung des Projekts mit Versionsnummer und Migration
* [ ] Wiederherstellung nach Absturz über Schnappschüsse
* [ ] Leistungstests und Benchmarks, auch als Teil der CI
* [ ] Speicher und Festplatten Verwaltung

### Spur B
* [ ] Speichern, Laden und Autosave mit Oberfläche
* [ ] Projekt Browser und Projekt Vorlagen
* [ ] Projekt sammeln als Archiv mit allen Dateien
* [ ] Import und Export im offenen Format DAWproject und für MIDI Dateien
* [ ] Einstellungsfenster und Tastenkürzel Editor
* [ ] Erste Schritte Anleitung im Programm, Dokumentation
* [ ] PKGBUILD für das AUR und ein Release Prozess

**Fertig, wenn** ein Dritter rustdaw per AUR installiert, ein Lied baut, speichert, wieder lädt und exportiert, ohne dass etwas fehlt.

## Danach

* Mastering Seite im selben Programm mit Reihenfolge, Metadaten und Lautheit
* Show Seite für Live Auftritte
* Lokale Stem Separation und Audio zu MIDI
* Netzwerk Sync von Tempo und Audio
* Erweiterungen per Skript oder WASM, ähnlich wie Pro Tools Extensions oder Max for Live
* Kontext Hilfe im Programm, die lokal läuft
* Notenansicht
* Windows und macOS Builds
* Surround und immersive Formate
* Optionale Cloud Sicherung, selbst gehostet oder mit eigenem Speicher

## Abhängigkeiten

* Piano Roll braucht Note Ereignisse im Protokoll, also früh in M1 und M2 abstimmen
* Mixer Oberfläche braucht den Audio Graph aus M1
* Comping Ansicht braucht Takes und Playlists aus der Engine
* Warp Marker Oberfläche braucht die Warp Engine, bis dahin mit Attrappen entwickeln
* Plugin Fenster brauchen den Plugin Prozess, Fensterhandling muss mit gpui früh geklärt werden
* DAWproject Export braucht ein stabiles Projektmodell, daher Versionierung ab M1

## Risiken

* gpui ist noch vor Version 1.0 und kann sich zwischen Releases ändern, deshalb bleibt die Oberfläche strikt hinter dem Protokoll
* Plugin Hosting und Plugin Fenster unter Wayland und X11 sind aufwendig
* Warping in guter Qualität ist ein eigenes Forschungsthema, notfalls Bibliothek einbinden
* Zwei Spuren können auseinanderlaufen, deshalb Integrationstag und Verträge
* Der Umfang ist riesig, deshalb nach jedem Meilenstein ein nutzbares Programm
* Reiner Funktionsvergleich mit vier großen DAWs führt zu Feature Wildwuchs, daher gilt pro Meilenstein die Regel, lieber wenige Dinge sehr gut

## Nächster Schritt

M1 starten. Zuerst der Workspace Umbau und der Entwurf von model und protocol gemeinsam, danach teilen sich die Spuren auf.
