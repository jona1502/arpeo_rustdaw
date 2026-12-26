# 0018 Auto BPM Abfrage und UI Einstellungen

## Kontext

Auto BPM ist in der Transportleiste ein Schalter (ADR 0011 Nachtrag, PR 72), eine Tempo Erkennung gibt es noch nicht (TECHSTACK, offene Frage 6). Der Nutzer will: zieht er eine Audio Datei auf die Song Seite, fragt die Oberfläche, ob das Tempo erkannt werden soll, mit einem Haken, die Antwort für die Zukunft zu merken.

## Entscheidung

* **Wann gefragt wird.** Nach einem Import (ein Undo Schritt wie bisher) mit mindestens einem angelegten Clip meldet die Song Seite `SongEvent::AudioImported(Dateinamen)`. `bpm_ask::decide(auto_bpm, gemerkt)` entscheidet: Auto BPM aus heißt nie fragen und nie erkennen, sonst gilt eine gemerkte Antwort still, und ohne sie öffnet die Shell das Fenster.
* **Fenster.** `bpm_dialog::BpmDialog` ist modal (abgedunkelter Hintergrund, `deferred` mit Priorität 5 wie Palette und Audio Einstellungen), Titel "BPM automatisch erkennen?", Text mit Dateiname oder Anzahl, Haken "Antwort merken" (Aussehen wie im Auto BPM Popup), Knöpfe "Erkennen" und "Nicht erkennen". Escape heißt "Nicht erkennen" ohne Merken, Enter "Erkennen". Ein Klick daneben tut nichts. Die Shell öffnet es beim nächsten Zeichnen, dort gibt es das Fenster für den Fokus.
* **Noch keine Erkennung.** "Erkennen" (oder eine gemerkte Antwort "immer erkennen") ruft `Shell::detect_tempo` auf. Das ist die eine Stelle, an die später der Detektor kommt. Heute setzt sie nur die Meldung "Tempo Erkennung folgt noch" und ändert nichts am Song.
* **Popup.** Das Auto BPM Popup zeigt "Gemerkt: immer erkennen" oder "Gemerkt: nie erkennen" und den Knopf "Gemerkte Antwort zurücksetzen". Ohne gemerkte Antwort fehlen beide.
* **Speichern.** `ui` greift nicht auf Dateien zu (TECHSTACK, Schichten). Das Trait `bpm_ask::Preferences` (`bpm_answer`, `set_bpm_answer`, nur im Oberflächen Thread, nicht `Send`) setzt die app um, wie `AudioProbe` und `AudioDevices`. `run_with_preferences` nimmt es entgegen, `run_with_devices` und die älteren Einstiege behalten ihre Signatur und nehmen `MemoryPreferences` (nur Arbeitsspeicher). `app::ui_conf` schreibt `$XDG_CONFIG_HOME/rustdaw/ui.conf`, sonst `~/.config/rustdaw/ui.conf`, im Stil von `audio.conf` (ADR 0013): Schlüssel=Wert, bisher nur `bpm_answer=detect|skip|` (leer heißt fragen), unbekannte Schlüssel und Kommentare werden übergangen, schlechte Zeilen ergeben eine Warnung auf stderr, geschrieben wird über eine Nebendatei und `rename`. Beim Lesen bleiben unbekannte Schlüssel nicht erhalten, die Datei hat nur diesen einen. Ein Schreibfehler stört die Arbeit nicht, die Antwort gilt dann bis zum Ende der Sitzung. Die Datei kennt einen eigenen Typ `Answer`, damit `ui_conf` ohne das Feature `gui` baut und testet.
* **Mock.** Mit `RUSTDAW_MOCK=1` oder `--mock` nimmt das gui Binary `MemoryPreferences`, die Datei des Nutzers bleibt unberührt.

## Folgen

* `model` und `protocol` sind unverändert. `ImportReport` hat das neue Feld `file_names`.
* Weitere Einstellungen der Oberfläche kommen als weitere Methoden in `Preferences` und weitere Schlüssel in `ui.conf`.
* Mehrere Dateien bekommen eine gemeinsame Frage. Wie die Erkennung bei mehreren Dateien ein Tempo wählt, klärt der Detektor.

## Nachtrag: Preferences und Favoriten

* **Eigenes Modul.** Das Trait `Preferences` und `MemoryPreferences` stehen jetzt in `ui::prefs` statt in `bpm_ask`, weil der Speicher nicht mehr nur die BPM Antwort hält. Das Verhalten ist gleich geblieben.
* **Favoriten.** `Preferences` hat zusätzlich `favorites` und `set_favorites` für die Favoriten des Browsers (ADR 0015, Nachtrag). `ui.conf` bekommt dafür je Favorit eine Zeile `favorite=<Pfad>` nach `bpm_answer`. Beim Lesen gilt: leere Werte entfallen, relative Pfade ergeben eine Warnung, Doppelte fallen weg. Beim Schreiben entfallen Pfade, die eine Zeile nicht hält (Zeilenumbruch, relativ, nicht UTF-8, Leerraum am Rand).
* **Lesen, ändern, schreiben.** `FilePreferences` ändert bei jedem Schreiben eine Kopie der ganzen `UiConf` und schreibt sie, die BPM Antwort und die Favoriten überschreiben sich also nie. Unbekannte Schlüssel gehen weiter beim Schreiben verloren (geändert in ADR 0020: sie bleiben jetzt erhalten).


## Nachtrag: Tempo Erkennung

* **Umgesetzt.** "Erkennen" (im Fenster oder als gemerkte Antwort) setzt jetzt das Projekttempo. Die Meldung "Tempo Erkennung folgt noch" entfällt.
* **Analyse.** `analysis::detect_tempo(samples, sample_rate)` arbeitet auf Mono Samples: Spektralfluss aus einer FFT mit Hann Fenster (`realfft`, Fenster 1024, Schritt 256), Autokorrelation der Hüllkurve, Kandidaten von 60 bis 200 BPM in Schritten von 0,1, bewertet mit einem Kammfilter über die ersten vier Vielfachen des Schlagabstands (fallende Gewichte, damit der Schlag vor seiner halben Geschwindigkeit gewinnt). Das Ergebnis wird durch Verdoppeln oder Halbieren in 70 bis 180 BPM gefaltet und auf 0,1 gerundet. Stille und Eingaben unter vier Sekunden ergeben `None`. Bekannte Grenze: bei schnellen Tempi über etwa 140 BPM kann die Analyse die halbe Geschwindigkeit wählen.
* **Anbindung.** Das Trait `tempo_detect::TempoDetector` (`detect(&Path) -> Result<f64, String>`, `Send + Sync`) setzt die app um, `ui` liest weiter keine Dateien. `app::tempo_decode::AnalysisDetector` dekodiert die ersten 60 Sekunden (WAV mit `hound`, alles andere mit `symphonia`), mittelt die Kanäle und ruft die Analyse. `run_with_detector` nimmt es entgegen, die älteren Einstiege nehmen `NoDetector` (findet nie ein Tempo). Mit `RUSTDAW_MOCK=1` antwortet `FixedDetector` mit 128 BPM.
* **Ablauf.** Die Shell erkennt auf dem Hintergrund Executor, die Oberfläche bleibt frei. Bei mehreren Dateien gilt die erste mit Tempo. Das Tempo geht über `ShellState::set_bpm` als ein `SetTempoEdit`, ist also mit Undo rückgängig zu machen. Die Titelleiste meldet "Tempo erkannt: 128 BPM (kick.wav)" oder "Kein Tempo erkannt: kick.wav". `ImportReport` hat dafür das neue Feld `file_paths`, `SongEvent::AudioImported` trägt Pfade statt Namen.
* **Unverändert.** `model` und `protocol`.

## Nachtrag: Eigenes Tempo

* **Eintippen.** Ein Klick auf das Tempo der Transportleiste macht die Zahl zum Eingabefeld (20 bis 400 BPM, Punkt oder Komma). Enter oder ein Klick daneben übernimmt, Escape bricht ab. Eine unpassende Zahl lässt das Feld offen, die Statusleiste nennt die Spanne. Das Mausrad geht wie bisher.
* **Es gilt vor Auto BPM.** Wer das Tempo tippt oder am Mausrad stellt, hat es selbst gewählt, auch wenn es das angezeigte ist. Der nächste Import ins leere Projekt fragt und erkennt dann nicht, Tempo und Audio bleiben unverändert, die Statusleiste sagt es. Der Merker steht nur in der Shell: nach Undo, in einem anderen Projekt und nach dem Befehl "Tempo erkennen" entscheidet wieder Auto BPM.
* **Hinter einem Tempo Wechsel** ändert die Eingabe den Wechsel, der an der Spielposition gilt, denn dessen Zahl steht in der Leiste. Das Mausrad ändert weiter den Anfang des Songs.
* **Unverändert.** `model` und `protocol`.
