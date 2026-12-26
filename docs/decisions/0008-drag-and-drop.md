# 0008 Drag and Drop

Status: angenommen

## Entscheidung

* Regelwerk ohne gpui in `ui::dnd`: `DragPayload` (Dateien, Effekt, Clip), `DropZone` (Browser, Arrangement, Spur) und `accepts`. Browser nimmt Dateien, Arrangement Dateien und Clips, eine Spur Effekte und Dateien.
* `EffectRef` und `ClipRef` sind Platzhalter über `u32` in `ui`, bis `model` passende Kennungen hat. `model` bleibt unberührt, es ist ein Vertrag.
* Nur Endungen wav, flac, mp3, ogg, aiff, aif gelten als Audio, ohne Beachtung der Groß und Kleinschreibung. Andere Dateien werden beim Drop verworfen und gezählt, die Statusleiste meldet etwa „2 Dateien abgelegt, 1 ignoriert“.
* Externe Dateien kommen über gpui `ExternalPaths` (`on_drop`, Hervorhebung mit `drag_over`), interne Drags über `on_drag` mit `DragPayload` als Wert und einem kleinen Vorschau Element.
* Der Browser (`ui::browser`) listet abgelegte Audio Dateien nur nach Namen, doppelte Pfade nur einmal. Nichts wird geladen, dekodiert oder abgespielt, das gehört zu M3.

## Plattform

gpui 0.3.0 sendet `FileDropEvent` sowohl im Wayland als auch im X11 Backend (`gpui_platform_linux`). Ein Test im echten Dateimanager steht noch aus.

## Folgen

* Neue Ziele und Nutzlasten erweitern nur `accepts` und seine Tabelle im Test.
* Wenn `model` echte Effekt und Clip Kennungen bekommt, ersetzen sie die Platzhalter.

## Nachtrag Drop auf die Song Seite

Eine Audio Datei auf der Song Seite legt jetzt einen Clip an. Das gilt für Dateien aus dem Dateimanager (`ExternalPaths`) und aus dem Browser Dock (`DragPayload::Files`). Abspielen gehört weiter nicht dazu, die Wiedergabe von Clips ist Spur A.

### Entscheidung

* **Ziel.** Die Zeitleiste rechnet die Mausposition in Spur und Tick um (`song::import::drop_target`, der Tick rastet wie beim Klick ins Lineal auf das Snap Raster ein) und meldet `FilesDropped`. Liegt der Zeiger auf einer Audio Spur, entsteht dort ein Clip ab dem Tick. Liegt er unter der letzten Spur, im Kopfbereich oder fehlt die Spur, entsteht eine neue Audio Spur mit dem Clip. MIDI und Send Spuren lehnen ab, die Titelleiste meldet "Diese Spur nimmt kein Audio an". Eine Ablage außerhalb der Zeitleiste (Spurliste, Werkzeugleiste) nimmt die Shell als Ablage auf leerer Fläche: neue Spur ab Tick 0.
* **Neue Spur.** Name ist der Dateiname ohne Endung, die Farbe die erste aus `theme.track_palette`, die keine Spur trägt (`first_unused_color`, vorläufig, bis die Farbvergabe der Spurliste das übernimmt). Sind alle vergeben, geht es reihum weiter.
* **Mehrere Dateien.** Alle Clips beginnen am selben Tick. Die erste Datei kommt auf die Zielspur, jede weitere auf die nächste Audio Spur darunter, MIDI und Send Spuren werden übersprungen. Hinter der letzten Spur entstehen neue Spuren. So bleibt die Ablage vorhersehbar ("untereinander ab hier") und nichts überlagert sich auf einer Spur. Die ganze Ablage ist ein Edit (`ImportAudioEdit`) und damit ein Undo Schritt, neue Spuren und Clips zusammen.
* **Länge.** Die Dauer der Datei wird über die Tempo Karte des Projekts in Ticks gerechnet: `seconds_to_tick(tick_to_seconds(start) + Dauer) - start`, mindestens ein Tick. Bei 120 bpm sind zwei Sekunden 3840 Ticks, bei 124 bpm 3968. Spätere Tempo Änderungen strecken den Clip nicht, das wäre Zeit Dehnung.
* **Dateien lesen steht hinter einem Trait.** `ui` kennt laut TECHSTACK nur `protocol` und `model`, nie `io`, und hat kein `hound`. `song::import::AudioProbe` liefert Dauer und grobe Spitzenwerte, die app setzt es um (`rustdaw_app::audio_probe::HoundProbe`) und gibt es mit `run_with_probe` hinein. `io::load_wav` taugt dafür nicht: es liefert nur Mono Samples ohne Abtastrate und lädt die ganze Datei. `io` bleibt unberührt, eine eigene Header Funktion dort wäre ein Wunsch an Spur A. Gelesen wird in einem Hintergrund Task der Oberfläche, nie im Audio Thread. Die Spur und die Clips legt danach der UI Thread an.
* **Nur WAV.** Andere Audio Endungen (flac, mp3, ogg, aiff) werden nicht geöffnet, die Meldung lautet "noch nicht unterstützt (nur WAV)". Die Dekodierung mit symphonia ist Spur A. Dateien ohne Audio Endung werden wie bisher als "ignoriert" gezählt, nicht lesbare und leere Dateien haben eigene Meldungen.
* **Asset Tabelle in der Oberfläche.** `model` hat `AssetId`, aber keine Zuordnung zu Dateien. Die Tabelle (`AssetTable`: Kennung zu Pfad, Dauer, grobe Spitzenwerte) hält die `SongPage`, `model` bleibt unberührt, weil es ein Vertrag ist, den beide Personen freigeben. Dieselbe Datei bekommt dieselbe Kennung. Neue Kennungen beginnen über allen Audio Clips des Projekts, damit sie sich nicht mit Demo Clips überschneiden. Die Tabelle wächst auch nach einem Undo weiter (der Eintrag ist harmlos). Beim Speichern von Projekten muss sie in die Projektdatei wandern, das ist offen.
* **Wellenform.** `AssetPeaks` ist ein `PeakSource` über der Tabelle. Die app liefert einen Spitzenwert je 256 Frames, die Tabelle fasst auf höchstens 65 536 Werte je Datei zusammen (256 KiB). Welchen Teil der Datei ein Clip zeigt, ergibt sich aus Beginn und Länge des Clips bezogen auf die Länge in Ticks beim Import. Das stimmt, solange sich das Tempo danach nicht ändert. Clips ohne Eintrag zeichnen weiter den Platzhalter.

### Folgen

* Die Song Seite abonniert `FilesDropped` der Zeitleiste und ruft `SongPage::import_files`. Die Zeitleiste bekommt `AssetPeaks` als Quelle der Wellenformen. Die Zeitleiste zeigt unter den Spuren Leerzeilen, eine Ablage dort zählt als leere Fläche.
* Clips dürfen sich auf einer Spur überlagern, das Projekt prüft das nicht (ADR 0010).
* Wer Formate über symphonia öffnet, setzt nur `AudioProbe` neu um, die Oberfläche bleibt gleich. Dann entfällt auch die Prüfung auf die WAV Endung in `probe_files`.

## Nachtrag MP3, FLAC und OGG beim Drop

Der Nutzer zog eine MP3 auf die Song Seite und sah nichts. Die Datei wurde nach der Endung als "nur WAV" abgelehnt, und die Meldung stand nur sechs Sekunden klein in der Titelleiste. Dieser Nachtrag ersetzt die Entscheidung "Nur WAV" oben.

### Entscheidung

* **symphonia in der app.** `rustdaw_app::decode_probe::SymphoniaProbe` setzt `AudioProbe` mit symphonia 0.6.1 um (MPL 2.0, reines Rust, Pflege aktiv, laut TECHSTACK erlaubt). Aktiviert sind nur die Features `mp3`, `flac`, `ogg`, `vorbis`, `id3v1` und `id3v2`, damit ID3 Tags am Dateianfang das Erkennen nicht stören. Die Abhängigkeit ist optional hinter dem Feature `gui`. Es kommt nichts unter GPL hinzu.
* **hound bleibt für WAV.** `AnyProbe` nimmt WAV über `HoundProbe` (geprüft, 8 bis 32 Bit, Gleitkomma) und alle anderen Endungen über symphonia. symphonia würde WAV auch lesen, aber ein Wechsel brächte nur Risiko ohne Gewinn, und `hound` ist für den Render Pfad ohnehin da.
* **Spitzenwerte.** Wie bei WAV ein Wert je 256 Frames. Die Gesamtlänge ist beim Dekodieren nicht bekannt (MP3 ohne Kopfzeile), deshalb werden die 256er Blöcke am Ende gruppenweise auf höchstens 65 536 Werte zusammengefasst (größter Wert je Gruppe). Die Dauer ist die Zahl der dekodierten Frames durch die Abtastrate, bei MP3 kann sie um Encoder Verzögerung und Auffüllung leicht abweichen. Ein kaputtes Paket wird übersprungen, ein Fehler am Ende einer abgeschnittenen Datei beendet das Lesen mit dem, was bis dahin dekodiert ist.
* **ui entscheidet nicht mehr nach Endung.** `probe_one` prüft nur noch, ob die Endung eine Audio Endung ist. Ob das Format lesbar ist, sagt die Leseschicht (`ProbeError::Unsupported`, etwa für AIFF). Die Meldung lautet "noch nicht unterstützt (lesbar: WAV, MP3, FLAC, OGG)". `ui` bleibt frei von symphonia und `io`.
* **Sichtbarkeit.** Jede Ablage schreibt eine Zeile `rustdaw: Ablage: N Datei(en)` auf stderr (UI Thread, nie im Audio Thread). Eine Ablage ohne Pfad meldet "Keine Datei abgelegt", statt still zurückzukehren.

### Folgen

* Importierte Clips werden angezeigt, aber noch nicht abgespielt. Die Wiedergabe gehört zu Spur A.
* Gelesen wird weiter in einem Hintergrund Task der Oberfläche. Ein langer MP3 Import dekodiert die ganze Datei einmal, der Speicherbedarf bleibt klein, weil nur die Spitzenwerte gehalten werden.
* AIFF bleibt "nicht unterstützt", bis jemand das symphonia Feature `aiff` zuschaltet.

## Nachtrag Drop legt eine neue Spur je Datei an

Der Nutzer legte mit "+ Spur" eine Spur an, zog eine MP3 darauf und bekam einen Clip auf einer Spur mit dem Standardnamen. Erwartet war: Name der Datei übernehmen und eine neue Spur anlegen. Dieser Nachtrag ersetzt die Regeln "Ziel" und "Mehrere Dateien" im ersten Nachtrag.

### Entscheidung

* **Normalfall.** Jede abgelegte Audio Datei bekommt eine eigene neue Audio Spur mit dem Dateinamen ohne Endung. Die Spur steht direkt unter der Spur unter der Maus, mehrere Dateien untereinander in Ablagereihenfolge. Der Clip beginnt wie bisher am gerasteten Tick. Liegt keine Spur unter der Maus (leere Fläche, Zeile "+ Spur") oder ist es eine Send Spur, kommen die neuen Spuren hinter die normalen Spuren, vor die Send Spuren.
* **Ausnahme leere Audio Spur.** Ist die Spur unter der Maus eine Audio Spur ohne Clips, nimmt sie die erste Datei auf und wird nach ihr benannt. Weitere Dateien bekommen neue Spuren darunter. So bleibt aus "+ Spur" und Ablegen keine leere Spur mit Standardnamen übrig.
* **MIDI und Send Spuren.** Eine Ablage darauf lehnt nicht mehr ab, sondern legt wie im Normalfall neue Audio Spuren an. Die Ablehnung gilt nur noch mit Alt.
* **Alt behält das alte Verhalten.** Mit Alt beim Ablegen kommt der Clip auf die Spur unter der Maus, ohne Umbenennen, weitere Dateien auf die nächsten Audio Spuren darunter (siehe oben). `DropTarget::keep_track` trägt das. Gpui reicht Modifikatoren nicht im Drop Ereignis mit, die Zeitleiste liest sie beim Ablegen mit `Window::modifiers()` (Stand der letzten Eingabe). Das gilt für Dateien aus dem Dateimanager (`ExternalPaths`) und aus dem Browser Dock (`DragPayload::Files`) gleich.
* **Ein Undo Schritt.** `ImportAudioEdit` bleibt ein Edit. Ein Eintrag trägt jetzt `insert_after` (hinter welcher Spur die neue Spur steht) und `rename` (alter und neuer Name einer bestehenden Spur). Undo stellt den alten Namen her und entfernt die neuen Spuren und Clips, Redo wendet alles wieder an.
* **Meldung.** Neue Spuren stehen in der Titelleiste mit Namen, etwa "1 Spur angelegt: kick" oder "2 Spuren angelegt: a, b". "Clip angelegt" erscheint nur für Clips auf bestehenden Spuren, auch für die umbenannte leere Spur.

### Folgen

* `model` und `protocol` bleiben unberührt, die Änderung liegt in `ui`.
* Wer mehrere Dateien auf bestehende Spuren verteilen will, hält Alt.
* Ob Alt beim Ablegen in jeder Plattform Umgebung ankommt (etwa Fenstermanager, die Alt Klicks für sich nehmen), ist von Hand zu prüfen.

## Nachtrag: Feine Wellenform in jeder Zoomstufe

* **Problem.** Die groben Spitzenwerte (`AudioInfo::peaks`, höchstens 65 536 Beträge) und die Spaltengrenze der Zeitleiste (`MAX_COLUMNS`) machten die Wellenform bei starkem Zoom grob und zeigten nur symmetrische Beträge.
* **Daten.** Die Leseschichten der app (`audio_probe`, `decode_probe`) füttern beim Dekodieren zusätzlich `peak_detail::DetailBuilder`. Er hält keine Samples, nur Minimum und Maximum je 256 Frames über alle Kanäle (nicht ein Mittelwert der Kanäle, der sich auslöschen könnte), und baut daraus eine `PeakPyramid` aus `rustdaw-analysis` (`PeakPyramid::from_base`). Das Dekodieren bleibt im Hintergrund Task.
* **Speichergrenze.** Ebene 0 hat höchstens 2^20 Blöcke zu 8 Bytes (8 MiB), alle Ebenen zusammen unter 16 MiB je Datei. Wird die Grenze erreicht (nach rund 2,7e8 Frames, etwa 100 Minuten bei 44,1 kHz), fasst der Sammler je zwei Blöcke zusammen und verdoppelt die Blockgröße. Minimum und Maximum bleiben erhalten, nur die feinste Auflösung wird gröber.
* **Schichten.** `ui` kennt `analysis` nicht (TECHSTACK). `ui::song::peak_levels::PeakLevels` ist ein eigener kleiner Typ (Ebenen aus `(min, max)` je Block, Ebenenwahl, Abbildung auf Spalten), die app wandelt ihre Pyramide hinein. `AudioInfo::detail` und `AssetInfo::detail` sind `Option`, Demo Assets und einfache Leseschichten haben `None`.
* **Zeichnen.** `PeakSource::detail` liefert Min/Max Spalten für den sichtbaren Ausschnitt eines Clips. Die Spalten (2 px) hängen an einem Raster ab Clip Beginn und flimmern beim Scrollen nicht. Die Ebene ist die gröbste, deren Blöcke nicht größer als eine Spalte sind. `offset` und `length` des Clips werden über `AssetInfo::nominal_ticks` auf Anteile der Datei abgebildet, Spalten hinter dem Dateiende sind still. Der Clip Gain skaliert beide Ränder (`gain::scale_range`), die Übersteuerungsmarke bleibt. Ohne Feindaten gilt weiter der Pfad mit dem `PeakCache` und dem Platzhalter.
* **Offen.** Die groben `peaks` bleiben vorerst für die Rückfallebene und werden mit dem Pyramiden Pfad nicht mehr gebraucht, sobald Spur A die Peaks im Projekt speichert.

## Nachtrag: Audio bleibt beim Tempo Wechsel gleich lang

* **Problem.** Die Länge eines Clips und `nominal_ticks` seiner Datei galten für das Tempo beim Import. Setzte die Erkennung danach ein anderes Tempo (oder der Nutzer von Hand), blieben beide stehen. Die Wellenform lief dem Ton davon, und bei höherem Tempo fehlte das Ende der Datei.
* **Regel.** Ohne Dehnung bleibt Audio in Sekunden gleich. Bei jeder Änderung der Tempo Karte rechnet `ui::song::retime::Retimer` Länge, Offset und Blenden aller Audio Clips um. Der Beginn bleibt auf dem Raster. MIDI, Automation und Marker behalten ihre Ticks.
* **Takes.** Bereich und Comp einer Gruppe bleiben auf dem Raster, die Takes rücken darunter auf ihre Sekunden, die Clips des Comps leiten sich neu ab.
* **Stücke auf einer Spur.** Zwei Clips, die sich vorher nicht überlappten, tun es auch bei höherem Tempo nicht: der vordere endet am Beginn des nächsten.
* **Undo.** Tempo und Audio sind ein Schritt (`Retimed`), der jeden Tick vorher und nachher kennt. Viele Schritte am Mausrad runden zusammen nur einmal: der `Retimer` merkt sich die genauen Sekunden, solange niemand den Clip ändert.
* **Bild und Ton.** `AssetTable::follow_tempo` hält `nominal_ticks` auf der geltenden Karte. Mit mehreren Tempo Punkten rechnet die Wellenform wie der Plan in Sekunden über die Karte. Ein Test vergleicht beide Spalte für Spalte (`rustdaw_app`, `clip_place_tests`).
* **Gespeicherte Projekte** ändert das Öffnen nicht. Ein durch den alten Fehler zu kurzer Clip ist von einem absichtlich gekürzten nicht sicher zu unterscheiden, er lässt sich am rechten Rand wieder aufziehen.
* **Grenze.** Wird ein Clip an eine Stelle mit anderem Tempo gezogen oder dort geschnitten, rechnen die Werkzeuge der Zeitleiste weiter in Ticks. Das betrifft nur Songs mit mehreren Tempo Punkten.

## Nachtrag: Wo eine Ablage beginnt

* Die erste Ablage in ein Projekt ohne Clips und jede Datei über 60 Sekunden (`MAX_LOOP_SECONDS`, ein ganzer Song) beginnen bei 0, egal wo die Maus steht. Kürzere Dateien (Loops) beginnen wie bisher am gerasteten Tick unter der Maus. Mit Alt gilt immer die Maus.
* Liegen MIDI Dateien in derselben Ablage, beginnen beide weiter an derselben Stelle.

## Nachtrag: Ordner ablegen

* Ein Ordner aus dem Dateimanager oder dem Browser steht auf der Song Seite für die Audio Dateien, die direkt darin liegen, nach Namen sortiert (Zahlen nach ihrem Wert, "2" vor "10"). Unterordner, versteckte Dateien und MIDI darin bleiben außen vor. Seine Dateien kommen an seine Stelle in der Ablage, alles zusammen ist ein Undo Schritt.
* Höchstens 64 Dateien je Ablage kommen aus Ordnern (`song::folders::MAX_FOLDER_FILES`). Was darüber hinausgeht, nennt die Statusleiste, ebenso einen Ordner ohne Audio oder einen, der sich nicht lesen lässt. Der Hinweis hängt auch an der Meldung der Tempo Erkennung, die danach kommt.
* Gelesen wird im Hintergrund. Eine Ablage, die nur aus Audio und MIDI Endungen besteht, wird nicht auf Ordner geprüft.
