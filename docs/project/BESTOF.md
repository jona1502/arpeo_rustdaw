# BESTOF

Hier klären wir, was die besten Dinge aus FL Studio, Ableton Live, Pro Tools, Studio One (heute Fender Studio Pro) und Logic Pro sind und was davon in rustdaw gehört. Ziel ist das Beste vom Besten, ohne den Wildwuchs.

Dieses Dokument ist die Grundlage für ROADMAP.md. Was hier als gesetzt oder als P1 steht, wandert in die Meilensteine.

## So entscheiden wir

### Status
* gesetzt, vom Team entschieden
* Vorschlag, wartet auf Zustimmung beider
* offen, es fehlt eine Entscheidung oder mehr Wissen
* später, gut aber nicht jetzt
* verworfen, mit Grund im Entscheidungslog

### Priorität
* P1 gehört in die Beta
* P2 kommt kurz nach der Beta
* P3 ist eine spätere Idee

### Bewertung
Jede Person bewertet unabhängig von 1 bis 5 den Nutzen, den Aufwand (5 ist wenig Aufwand), die Alleinstellung und die Passung zu rustdaw. Weicht die Bewertung um mehr als 2 Punkte ab, wird am Integrationstag darüber gesprochen. Die Zuständigkeit steht jeweils dabei, Spur A ist der Audio Kern, Spur B die Oberfläche.

## Wer ist worin am besten

* Ideen schnell festhalten und Beats bauen, FL Studio
* Piano Roll, FL Studio
* Live spielen, Clips, Warping, Racks, Browser, Ableton Live
* Audio aufnehmen, schneiden, comping, Latenzausgleich, Stabilität, Pro Tools
* Ein Fenster, Drag and Drop, Arrangement Werkzeuge, Studio One bzw. Fender Studio Pro
* Tempo Erkennung, Flex Time, Smart Controls, Inspector mit Kanalzug, Session Player, Logic Pro
* Mixer Routing, FL Studio
* Lernen im Programm, Ableton und FL Studio

## Gesetzt

### G1 Piano Roll nach FL Studio
* Herkunft FL Studio
* Warum Sie gilt als die beste Piano Roll, weil man damit Melodien und Akkorde schneller baut als irgendwo sonst
* Umfang Ghost Notes, Skalen Hervorhebung, Akkord Stempel, Akkord Erkennung, Arpeggiator, Strum, Humanize, Randomize, Legato, Slide Noten, Eigenschaften pro Note wie Panorama, Feintonhöhe und Filter, Auswahl mit Rechteck, Verschieben mit Tastatur, Piano Roll für jeden Clip und jedes Instrument, Vorhören beim Setzen
* Aufwand L, Spur B für die Oberfläche, Spur A für Note Ereignisse und Eigenschaften pro Note
* Meilenstein M2 und M4
* Status gesetzt, P1

### G2 Inserts direkt neben der Spur
* Herkunft Pro Tools mit der Inserts Ansicht im Edit Fenster, ähnlich der Inspector Spalte links in Logic Pro und der Kanal Spalte in Studio One
* Warum Effekte sieht man dort, wo man arbeitet, ohne in den Mixer zu springen
* Umfang Slots für Inserts direkt in der Spurzeile, eine linke Seitenleiste mit der ganzen Effektkette der gewählten Spur, Bypass per Klick, Reihenfolge per Drag and Drop, Effekte aus dem Browser auf die Spur ziehen
* Aufwand M, Spur B, Spur A für Graph und Bypass ohne Knacken
* Meilenstein M3 und M6
* Status gesetzt, P1

### G3 Automatische Tempo Erkennung
* Herkunft Ableton Live, noch weiter geht Smart Tempo in Logic Pro
* Warum Importierte Loops und freie Aufnahmen passen sich dem Projekt an, ohne dass man zählen oder tippen muss
* Umfang BPM, Taktart und erster Schlag erkennen, Projekt Tempo vorschlagen, Tempo Karte aus einer frei gespielten Aufnahme ableiten, Ergebnis jederzeit korrigierbar, Browser zeigt Tempo und Tonart von Samples an
* Aufwand L, Spur A, Spur B für die Korrektur Oberfläche
* Meilenstein M3 und M5
* Status gesetzt, P1

### G4 Automatisch auf den Schlag bringen
* Herkunft Warp Marker und Auto Warp in Ableton, Flex Time in Logic Pro, Elastic Audio und Beat Detective in Pro Tools
* Warum Aufgenommenes Audio liegt sofort sauber im Raster
* Umfang Transienten Erkennung, automatische Warp Marker, Quantisieren mit einstellbarer Stärke, mehrere Warp Modi für Schlagzeug, Töne und Flächen, Groove Vorlagen, mehrere Spuren gemeinsam anpassen, damit die Phase zusammenpasst
* Aufwand L, Spur A, Spur B für Marker Bedienung
* Meilenstein M3, M4 und M5
* Status gesetzt, P1

### G5 Metronom
* Herkunft Alle
* Umfang Klick, Vorzähler, Lautstärke und Ton wählbar, mehr nicht
* Aufwand S, Spur A
* Status gesetzt, P1, bewusst nur Standard

## Vorschläge

### Ideen festhalten und schneller Start

#### V1 Immer mitschneiden
* Herkunft Capture MIDI in Ableton, Capture Recording in Logic Pro, Audio Logger in FL Studio 2026
* Warum Die beste Idee kommt dann, wenn man nicht auf Aufnahme gedrückt hat
* Umfang Ringpuffer für MIDI Eingaben und für Audio der letzten Minuten, ein Klick macht daraus einen Clip
* Aufwand M, Spur A, Spur B für die Oberfläche
* Meilenstein M4
* Status Vorschlag, P1

#### V2 Step Sequencer mit Spielmodi
* Herkunft FL Studio Channel Rack, Step Sequencer in Logic Pro mit Spielmodi wie Wander, Shuffle und Random
* Warum Schnell Beats bauen und trotzdem Überraschungen zulassen
* Umfang Pro Step Wahrscheinlichkeit, Rhythmus Varianten, Spielrichtungen, pro Spur eigene Länge
* Aufwand M, Spur A und B
* Meilenstein M2
* Status Vorschlag, P1

#### V3 Startpunkte und Vorlagen
* Herkunft Loop Starter in FL Studio, Jam Spuren in Fender Studio Pro, Vorlagen in Logic Pro
* Warum Man beginnt nie bei einer leeren Seite
* Umfang Projektvorlagen, Pattern Bausteine, Beispiel Projekte zum Lernen
* Aufwand M, vor allem Inhalt, Spur B
* Meilenstein M7
* Status Vorschlag, P2

#### V4 Regelbasierte Begleit Spieler
* Herkunft Drummer und Session Player in Logic Pro, die über Chord ID der Akkordfolge des Songs folgen
* Warum Schlagzeug, Bass und Tasten als Ausgangspunkt, wenn man allein arbeitet
* Umfang Regelbasierte Muster ohne Cloud und ohne Modell, folgen der Akkord Spur, Intensität und Komplexität per Regler
* Aufwand L, Spur A, Spur B
* Meilenstein nach M7
* Status später, P3

### Aufnehmen und Schneiden

#### V5 Comping mit Takes
* Herkunft Playlists in Pro Tools, Quick Swipe Comping in Logic Pro
* Warum Aus mehreren Gesangs Takes in Minuten den besten Durchgang bauen
* Umfang Take Spuren, Wischen über Bereiche, automatische Crossfades, Take Farben, Aufnahme im Loop mit neuen Takes
* Aufwand L, Spur A und B
* Meilenstein M3
* Status Vorschlag, P1

#### V6 Smart Tool
* Herkunft Pro Tools
* Warum Das Werkzeug ändert sich je nach Mausposition im Clip, zum Beispiel Trimmen am Rand, Fade oben am Eck, Verschieben in der Mitte, weniger Werkzeugwechsel
* Aufwand M, Spur B
* Meilenstein M3
* Status Vorschlag, P1

#### V7 Bereichs Auswahl
* Herkunft Marquee Werkzeug in Logic Pro, Selektor in Pro Tools
* Warum Einen Bereich über mehrere Spuren markieren und bearbeiten, ohne Clips vorher zu zerschneiden
* Aufwand M, Spur A und B
* Meilenstein M3
* Status Vorschlag, P2

#### V8 Genaue Edit Modi, Clip Gain und Fades
* Herkunft Pro Tools mit Slip, Grid, Shuffle und Spot, Clip Gain und sample genauen Fades
* Warum Präzision beim Schneiden ist der Grund, warum Studios bei Pro Tools bleiben
* Aufwand M, Spur A und B
* Meilenstein M3
* Status Vorschlag, P1

#### V9 Tonhöhen Korrektur
* Herkunft Flex Pitch in Logic Pro, Vocal Tune in Fender Studio Pro 8.1
* Warum Gesang und Einzelnoten nachträglich korrigieren
* Aufwand L, Spur A
* Meilenstein nach M7
* Status später, P3

### Zeit und Tempo

#### V10 Tempo Karte
* Herkunft Pro Tools, Logic Pro
* Umfang Tempo Spur mit Rampen, Taktartwechsel, Marker, ein Projekt kann ein Intro in freier Zeit haben
* Aufwand M, Spur A und B
* Meilenstein M3
* Status Vorschlag, P1

#### V11 Groove Vorlagen
* Herkunft Groove Pool in Ableton
* Warum Mit einem Klick Swing und Gefühl aus einem Referenz Clip übernehmen
* Aufwand M, Spur A
* Meilenstein M5
* Status Vorschlag, P2

#### V12 Tempo Sync im Netzwerk
* Herkunft Ableton Link, in Live 12.4 mit Link Audio erweitert
* Aufwand M bis L, Spur A
* Meilenstein nach M7
* Status später, P3

### Arrangement

#### V13 Arranger Spur und Scratch Pad
* Herkunft Studio One bzw. Fender Studio Pro
* Warum Abschnitte wie Strophe und Refrain als Blöcke umsortieren, und alternative Arrangements ausprobieren, ohne den Song zu zerstören
* Aufwand M, Spur A und B
* Meilenstein M4
* Status Vorschlag, P2

#### V14 Akkord Spur
* Herkunft Studio One, Logic Pro, in Logic zusätzlich Chord ID zur Erkennung
* Warum Instrumente und Loops folgen den Akkorden, Transponieren wird trivial
* Umfang Akkord Spur, Transponieren von MIDI, später Erkennung aus Audio
* Aufwand L, Spur A und B
* Meilenstein M4
* Status Vorschlag, P2, die Erkennung aus Audio P3

#### V15 Session View
* Herkunft Ableton Live, Live Loops in Logic Pro
* Warum Ideen spielerisch kombinieren, live auftreten, aus der Session ins Arrangement aufnehmen
* Aufwand L, Spur A und B
* Meilenstein M5
* Status Vorschlag, P2

#### V16 Spur Stapel und Ordner
* Herkunft Track Stacks in Logic Pro, Ordner und Gruppen in Pro Tools und Studio One
* Warum Ein Schlagzeug aus zwölf Spuren ist eine Spur, die man auf und zuklappt und die einen eigenen Summenkanal hat
* Aufwand M, Spur A und B
* Meilenstein M3 und M6
* Status Vorschlag, P1

#### V17 Übersicht
* Herkunft Overview in Fender Studio Pro 8
* Warum Der ganze Song am oberen Rand, mit einem Klick dorthin springen
* Aufwand S, Spur B
* Meilenstein M4
* Status Vorschlag, P2

### Mixer und Routing

#### V18 Freies Routing
* Herkunft FL Studio, wo jeder Kanal zu jedem Bus geschickt werden kann
* Aufwand M, Spur A und B
* Meilenstein M6
* Status Vorschlag, P1

#### V19 Automatischer Latenzausgleich
* Herkunft Pro Tools
* Warum Plugins mit Latenz verschieben nichts mehr, auch bei Sends und Gruppen
* Aufwand L, Spur A
* Meilenstein M6
* Status Vorschlag, P1, ohne das ist ein Mix unbrauchbar

#### V20 Aux, VCA und Gruppen
* Herkunft Pro Tools
* Aufwand M, Spur A und B
* Meilenstein M6
* Status Vorschlag, P1

#### V21 Makro Regler
* Herkunft Smart Controls in Logic Pro, Macros in Ableton Racks, Macro Controls in Studio One
* Warum Pro Instrument oder Effektkette acht Regler, die mehrere Parameter bewegen, gut zum Spielen, Automatisieren und Steuern per Controller
* Aufwand M, Spur A und B
* Meilenstein M5
* Status Vorschlag, P1

#### V22 Kanalzug Presets
* Herkunft Logic Pro Channel Strip Einstellungen
* Warum Eine ganze Kette aus Effekten und Reglern als Preset speichern und auf andere Spuren ziehen
* Aufwand S bis M, Spur B
* Meilenstein M6
* Status Vorschlag, P2

#### V23 Messung
* Herkunft Pro Tools und Logic Pro
* Umfang Peak, RMS, LUFS, True Peak, Spektrum in EQ und auf dem Master, Korrelation
* Aufwand M, Spur A und B
* Meilenstein M6
* Status Vorschlag, P1

#### V24 Seitenketten leicht gemacht
* Herkunft FL Studio und Ableton Live, wo Sidechain per Menü auswählbar ist
* Warum Pumpen und Ducking ohne Verkabelungs Wissen
* Aufwand S, Spur B, Spur A für Graph
* Meilenstein M2 und M6
* Status Vorschlag, P1

### Instrumente und Klang

#### V25 Samples schneiden und verteilen
* Herkunft Slice to Drum Rack in Ableton, Slicex in FL Studio, Quick Sampler und Drum Machine Designer in Logic Pro
* Aufwand M, Spur A und B
* Meilenstein M5
* Status Vorschlag, P2

#### V26 Mitgelieferte Klänge
* Herkunft FL Studio mit FLEX, Logic Pro mit Sound Library
* Warum Ohne gute Sounds fühlt sich die beste DAW leer an
* Umfang Eigene oder frei lizenzierte Drum Kits, Loops und Presets, Lizenzen sauber dokumentieren
* Aufwand L, vor allem Inhalt und Recht
* Meilenstein M7
* Status offen, P1

### Bedienung und Arbeitsfluss

#### V27 Befehlspalette und Tastenkürzel
* Herkunft Key Commands in Logic Pro, Tastenkürzel in Pro Tools
* Umfang Alles ist belegbar, eine Suche nach jedem Befehl, Schemas wie FL Studio, Pro Tools und Logic Pro zur Auswahl
* Aufwand M, Spur B
* Meilenstein M1 und M7
* Status Vorschlag, P1

#### V28 Ein Fenster
* Herkunft Studio One
* Umfang Alles per Drag and Drop, Effekte auf Spuren, Instrumente in den Song, Dateien ins Arrangement
* Aufwand M, Spur B
* Meilenstein M1
* Status Vorschlag, P1

#### V29 Browser mit Analyse
* Herkunft Ableton Live mit Tags, Hot Swap und Favoriten, Logic Pro, das Ordner nach Tempo und Tonart analysiert, FL Studio mit Vorhören
* Warum Sounds finden ist der größte Zeitfresser
* Umfang Suche, Tags, Vorhören im Projekt Tempo und in der Projekt Tonart, Hot Swap für Effekte und Instrumente
* Aufwand L, Spur A für Analyse, Spur B für Oberfläche
* Meilenstein M2 und M5
* Status Vorschlag, P1

#### V30 Lernen im Programm
* Herkunft Lernansicht in Ableton Live 12.4, Gopher in FL Studio
* Aufwand M, Spur B
* Meilenstein M5 und M7
* Status Vorschlag, P2, lokal und ohne Pflicht zur Anmeldung

#### V31 Undo Verlauf
* Herkunft Studio One und Logic Pro
* Umfang Verlauf als Liste, an jeden Punkt zurückspringen
* Aufwand M, Spur B
* Meilenstein M1
* Status Vorschlag, P1

#### V32 Schnappschüsse und Versionen
* Herkunft eigene Idee, ähnlich Versionen bei Code
* Warum Mit einem Klick eine Version festhalten, vergleichen und zurückholen
* Aufwand M, Spur B, Spur A für Projekt Format
* Meilenstein M7
* Status Vorschlag, P2

### Stabilität und Austausch

#### V33 Absturz Sicherheit
* Herkunft Pro Tools mit seiner Disziplin bei Stabilität, Crash Wiederherstellung in Ableton
* Umfang Autosave, Schnappschüsse, Plugin Absturz reißt die DAW nicht mit
* Aufwand M, Spur A und B
* Meilenstein M6 und M7
* Status Vorschlag, P1

#### V34 Austausch
* Herkunft DAWproject als offenes Format, bekannt aus Studio One und Bitwig
* Umfang Projekt Import und Export, MIDI, Stems
* Aufwand L, Spur B
* Meilenstein M7
* Status Vorschlag, P2

#### V35 Stems trennen
* Herkunft Ableton Live Suite, Logic Pro, Pro Tools und Fender Studio Pro haben es inzwischen alle
* Umfang Lokal und offline, Vocals, Drums, Bass und Rest
* Aufwand L, Spur A
* Meilenstein nach M7
* Status später, P3

#### V36 Audio zu MIDI
* Herkunft Ableton Live, Studio One, Logic Pro
* Aufwand L, Spur A
* Meilenstein nach M7
* Status später, P3

#### V37 Mastering Seite
* Herkunft Studio One, Mastering Assistent in Logic Pro
* Aufwand L, Spur A und B
* Meilenstein nach M7
* Status später, P3

## Was wir nicht übernehmen

* Menüs, die über Jahre wuchern. Wir setzen auf Befehlspalette und Kontext statt Menü Berge
* Anmeldung bei jedem Start, Abo Zwang und Funktionen, die ohne Cloud nicht laufen
* KI Funktionen als Pflicht. Falls es sie gibt, dann lokal und abschaltbar
* Versteckte Modi mit Fachsprache. Jede Funktion bekommt einen klaren deutschen und englischen Namen
* Das Pattern Modell von FL Studio unerklärt. Patterns müssen sich im Arrangement wie Clips verhalten und für Anfänger verständlich sein
* Die lange Lernkurve von Pro Tools bei einfachen Aufgaben. Präzision ja, Bürokratie nein
* Features nur um sie zu haben. Jede Funktion muss einen Meilenstein, einen Verantwortlichen und einen Test haben

## Rechtliches und Fairness

Das ist keine Rechtsberatung, aber diese Leitplanken helfen.
* Ideen und Arbeitsweisen dürfen wir uns anschauen und selbst bauen, aber Gestaltung nicht abpausen. Keine Icons, Farben, Layouts, Texte oder Namen eins zu eins kopieren
* Eigene Namen für Funktionen, nicht Warp, Flex, Elastic oder Drummer
* Keine Sounds, Loops oder Presets aus anderen DAWs mitliefern. Nur eigene oder frei lizenzierte Inhalte mit dokumentierter Lizenz
* Bei Zeit Dehnung, Tempo Erkennung und Tonhöhen Korrektur auf Patente und Lizenzen achten. Manche Bibliotheken wie Rubber Band stehen unter GPL oder einer kommerziellen Lizenz, das beeinflusst die Lizenz von rustdaw
* Abhängigkeiten immer mit Lizenz im Pull Request nennen

## Offene Fragen an uns

1. Pattern Modell oder Clip Modell oder beides. Vorschlag, beides, Patterns sind eine Art von Clip
2. Welche Tastenkürzel sind Standard. Vorschlag, ein eigenes Schema und Umschalter für FL Studio, Pro Tools und Logic Pro
3. Warp Engine selbst bauen oder eine Bibliothek einbinden. Hängt von der Lizenz ab
4. Tempo Erkennung selbst bauen mit Onset Erkennung und Autokorrelation oder ein lokales Modell nutzen
5. Soll es regelbasierte Session Player geben und wann
6. Woher kommen die mitgelieferten Sounds
7. Für wen bauen wir zuerst, für Beat Maker, Songwriter oder Aufnahme
8. Soll es ein eigenes Format für Erweiterungen geben oder reicht CLAP
9. Wie viel Platz bekommt Live Betrieb in der Beta, also die Session View

## Entscheidungslog

* 16.12.2026 Piano Roll nach FL Studio gesetzt, Vorgabe vom Team
* 16.12.2026 Inserts direkt neben der Spur gesetzt, Vorgabe vom Team
* 16.12.2026 Automatische Tempo Erkennung und Auto Warp gesetzt, Vorgabe vom Team
* 16.12.2026 Metronom nur als Standard, Vorgabe vom Team

## Nächste Schritte

1. Beide gehen die Vorschläge durch und bewerten sie
2. Am nächsten Integrationstag werden Abweichungen besprochen und die offenen Fragen geklärt
3. Gesetzte und P1 Punkte werden in ROADMAP.md den Meilensteinen zugeordnet
4. Danach wird dieses Dokument bei jeder Entscheidung nachgeführt
