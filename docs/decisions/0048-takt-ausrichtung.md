# 0048 Takt Ausrichtung (Vorschlag)

Status: Vorschlag. Betrifft `analysis` (Spur A, neues Modul, keine Änderung an Bestehendem), `ui` und die Verdrahtung in `app`. `model` und `protocol` bleiben unberührt, keine neue Abhängigkeit. Baut auf [0029-transients.md](0029-transients.md) (Spektralfluss, Transienten, Tempo) und [0025-time-stretch.md](0025-time-stretch.md) auf.

## Problem

Die Tempo Erkennung findet das Tempo einer importierten Datei, aber nicht, wo der Takt beginnt. Hat die Datei einen Vorspann (Stille, ein Auftakt, ein angeschnittener Anfang), liegen ihre Schläge trotz richtigem Tempo neben den Taktlinien der Zeitleiste: Das Tempo stimmt, die Datei liegt nicht "on beat".

## Entscheidung

### Beat Tracking mit Phase (`analysis::track_beats`)

`track_beats(samples, sample_rate, bpm, beats_per_bar) -> Option<BeatGrid>` arbeitet offline (allokiert frei, nie im Audio Thread) bei bekanntem Tempo:

1. **Hüllkurve:** Spektralfluss wie bei der Tempo Erkennung (Fenster 1024, Schritt 256).
2. **Schlagfolge nach Ellis:** dynamische Programmierung über die Hüllkurve. Jeder Schlag wählt den besten Vorgänger im Abstand von 0,5 bis 2 Schlaglängen, Abweichung von der Schlaglänge kostet `100 * ln(Abstand / Schlaglänge)^2`. Der Rücklauf beginnt am besten Frame im letzten Zweier Abstand.
3. **Verfeinern:** jeder Schlag rastet auf den nächsten Einsatz (`detect_transients`, Beginn des Anstiegs, Sample genau) bis 50 ms (höchstens 20 % der Schlaglänge) ein, ebenso auf das erste hörbare Sample (Einsatz im ersten Fenster, den der Spektralfluss nicht sieht). Fehlen vorn Schläge, weil das erste Fenster keinen Fluss hat, werden sie im mittleren Abstand angefügt, solange sie im hörbaren Bereich liegen.
4. **Zuschnitt:** Schläge vor dem ersten hörbaren Sample (-40 dB zum Spitzenwert, 40 ms Spielraum) und stille Schläge hinten (unter 5 % des stärksten) fallen weg.
5. **Phase (Zählzeit 1):** je Schlag eine Stärke aus Spitzenbetrag kurz nach dem Schlag (Gewicht 0,4) und Anstieg der Energie hinter einem Tiefpass bei 150 Hz (Gewicht 0,6, Bassdrum und Bass tragen die Eins). Je Platz im Takt (`beats_per_bar` Plätze) der Mittelwert, der stärkste Platz gewinnt. Die erste Phase behält den Vorrang, wenn ein anderer sie nicht um mehr als 5 % übertrifft: bei gleich starken Schlägen ist der erste Schlag der Taktanfang.

Das Ergebnis `BeatGrid` hat die Zeit des ersten Taktanfangs (`first_downbeat`), des ersten hörbaren Signals (`first_audible`), die Schlaglänge, alle Schläge und zwei Maße: `confidence` (Anteil der Schläge mit Einsatz in Reichweite) und `downbeat_confidence` (wie klar die Phase gewählt ist). Stille, zu kurze Eingabe und Tempi außerhalb 30 bis 300 BPM geben `None`. Die Schläge je Takt kommen aus der Taktart des Projekts (Viertel je Takt, mindestens 1).

### Rechnung im Clip (`ui::song::align`)

`align_edit` macht aus dem Ergebnis einen `ReplaceClipEdit` (neue Art `ClipEditKind::Align`) und ändert nur `start`, `offset` und `length` des Clips:

* **Einheiten:** `offset` in Ticks verhält sich zu `nominal_ticks` des Assets wie Sekunden zur Dauer der Datei (so rechnet auch der Plan Bauer). Die Tempo Karte des Projekts pflegt die Oberfläche nicht mit, die Rechnung nimmt eine Kopie mit dem Tempo der Transportleiste.
* **Taktanfang des Clips:** der erste der Datei; bei einem angeschnittenen Clip (`offset > 0`) der erste ab dem Beginn des Clips (die Takte folgen im Abstand einer Taktlänge).
* **Taktlinie:** beginnt der Clip am Anfang der Datei auf einer Taktlinie, bleibt er in seinem Takt, sonst gilt die Taktlinie, die der Lage des Taktanfangs auf der Zeitleiste am nächsten liegt.
* **Material davor:** Stille wird abgeschnitten (der Offset wächst auf den Taktanfang). Hörbares Material, mehr als 30 ms vor dem Taktanfang, ist ein Auftakt: er bleibt, der Clip beginnt entsprechend früher, der Taktanfang liegt auf der Taktlinie. Reicht dafür der Platz vor Tick 0 nicht, wird der Rest des Auftakts abgeschnitten.
* **Länge:** das Ende des Materials bleibt, die Länge folgt.
* **Nichts tun:** liegt der Taktanfang weniger als 5 ms neben der Taktlinie (auch nach einer ersten Ausrichtung, also idempotent), liegt hinter dem Ende des Clips oder ist der Clip MIDI, entsteht kein Edit. Die Beat Erkennung gilt ab `confidence` 0,5 als sicher, darunter bleibt der Clip und die Statusleiste sagt es.

### Ablauf in der Oberfläche

* **Nach der Tempo Erkennung** (Import mit Auto BPM, "Tempo aus Clip erkennen", Befehl "Tempo erkennen"): im selben Hintergrund Task folgen die Schläge der Datei bei dem erkannten Tempo (`TempoDetector::beats`, Vorgabe "nicht angeschlossen", die app setzt es mit `track_beats` um). Die Ausrichtung der betroffenen Clips (beim Import die gerade angelegten) und das neue Tempo sind **ein** Schritt der Historie (`TempoAlignEdit`, Label "Tempo auf 128 BPM, Clip ... auf Takt ausrichten"). Ändert sich nur das Tempo oder nur die Lage, ist es der jeweils einzelne Edit.
* **Befehl und Clip Menü "Auf Takt ausrichten"** (`edit.align_to_beat`, Menü Bearbeiten): richtet die gewählten Audio Clips mit dem Tempo der Transportleiste aus (Beat Tracking bei diesem Tempo), ein Schritt für alle. Nützlich nach "Clip an Projekt Tempo anpassen" (die gedehnte Datei hat ihren Vorspann mitgedehnt) und für Clips, die vom Tempo her schon passen.
* **Hinweis:** hat eine ausgerichtete Datei ein anderes eigenes Tempo als das Projekt (über 2 %, halbes und doppeltes Tempo zählen als gleich), nennt die Statusleiste beide Tempi und "Clip an Projekt Tempo anpassen". Ohne Dehnung liegen nur die ersten Taktanfänge auf den Linien, danach läuft die Datei auseinander.

## Offen

* Die Parameter sind an synthetischen Klick, Kick und Hi Hat Mustern abgestimmt, echtes Material (Schwung, Rubato, Live Schlagzeug) fehlt. Bei Material ohne tiefe Anteile entscheidet die Lautstärke der Schläge, bei gleich lauten Schlägen die erste Phase.
* Nur der erste Taktanfang wird ausgerichtet, nicht jeder Schlag (kein Warping). Dateien mit schwankendem Tempo laufen von den Linien weg, das ist Sache von Tempo Karte und Dehnung.
* Nur die ersten 60 Sekunden der Datei gehen in die Analyse (wie bei der Tempo Erkennung). Ein Vorspann länger als das findet keinen Takt.
* Taktarten außer 4/4 sind nur über die Zahl der Viertel je Takt abgedeckt (6/8 zählt als 3 Viertel).
* Die Ausrichtung ändert nur das Projekt: die Engine bekommt wie bei jedem Clip Edit den neuen Stand über den Plan.

## Folgen

* Ein importierter Loop oder Song liegt nach "BPM erkennen" auf den Taktlinien, ohne dass man von Hand schneidet oder den Inhalt verschiebt.
* `TempoDetector` bekommt eine Methode mit Vorgabe: bestehende Umsetzungen (Mock, Tests) bleiben gültig und richten nicht aus.
* Ein neuer Edit Typ in der Historie (`TempoAlignEdit`), eine neue Clip Edit Art (`Align`), ein neuer Befehl.

## Nachtrag: Loops beim Import ans Projekt Tempo anpassen

Bisher bekam nur die erste Datei einer Ablage ihren Takt, jede weitere behielt ihr eigenes Tempo und lief von den Taktlinien weg. Mit mehreren Loops wurde so nichts mehr synchron. Jetzt passt der Import jeden Loop ans Projekt Tempo an (Einstellung "Loops beim Import ans Projekt Tempo anpassen", Vorgabe an, `warp_import` in `ui.conf`, Fenster Einstellungen, Abschnitt Allgemein). Rechnung und Entscheidung stehen in `ui::song::warp`, `model` und `protocol` bleiben unberührt.

* **Projekt Tempo:** ist das Projekt leer (kein Audio außer der Ablage), setzt die erste Datei mit Tempo es wie bisher (Auto BPM und gemerkte Antwort gelten). Hat das Projekt schon Audio, bleibt sein Tempo, es gibt keine Frage, und alle neuen Dateien werden daran angepasst.
* **Tempo je Datei:** zuerst der Dateiname ("_120bpm", "120 BPM"), sonst die Schätzung. Eine Schätzung zählt nur, wenn die Schläge bei diesem Tempo sicher sitzen (`confidence` ab 0,5, siehe oben), ein Tempo aus dem Namen ist immer sicher.
* **Halbes und doppeltes Tempo:** aus Tempo, halbem und doppeltem Tempo gilt das, dessen Verhältnis zum Projekt 1 am nächsten liegt (70 gegen 140 bleibt ungedehnt, 70 gegen 130 wird als 140 gedehnt).
* **Dehnen:** weicht das Tempo um mehr als 0,5 % ab, wird die Datei mit der vorhandenen Dehnung (`start_stretch`, Verfahren "Beats", WSOLA) in eine neue Datei geschrieben, danach liegt der erste Taktanfang wie in diesem ADR auf der Taktlinie. Die Schläge der Original Datei (beim eigenen Tempo bestimmt) werden mit dem Verhältnis auf die gedehnte Datei umgerechnet, es braucht keine zweite Analyse. Sind sie unsicher (nur bei Tempo aus dem Namen möglich), wird gedehnt, aber nicht ausgerichtet.
* **Unberührt bleiben** Dateien ohne Tempo, mit unsicherer Schätzung, über 60 Sekunden ohne Tempo im Namen oder mit einem Verhältnis außerhalb 0,25 bis 4. Sie werden wie bisher am Takt ausgerichtet.
* **Undo:** Tempo und Ausrichtung der nicht gedehnten Clips sind ein Schritt (`TempoAlignEdit`). Jeder gedehnte Loop ist ein eigener Schritt (Dehnung und Ausrichtung zusammen, Art `Stretch`), weil die Dehnungen im Hintergrund laufen und nacheinander fertig werden. Eine Ablage mit n gedehnten Loops hat also bis zu n + 1 Schritte. Während der Dehnung läuft die Statusleiste "wird gedehnt…", die Oberfläche bleibt frei, der Clip spielt bis dahin die Original Datei.
* **Grenzen:** das Verfahren ist immer "Beats". Tonales Material (Flächen, Akkorde) klingt damit gedehnt unsauberer, "Clip an Projekt Tempo anpassen" lässt das Verfahren wählen. Dateien mit schwankendem Tempo bleiben ein Fall für die Tempo Karte.

## Nachtrag: Der Nutzer gewinnt

Erkennung und Dehnung laufen im Hintergrund und brauchen bei langen Dateien Sekunden. Beim Start hält die Shell fest, wo die Clips liegen und welches Tempo gilt. Hat der Nutzer einen Clip seitdem verschoben, bleibt er dort: das erkannte Tempo gilt, ausgerichtet wird er nicht, eine Dehnung lässt seinen Beginn stehen. Hat er das Tempo selbst gestellt, bleibt es, und es wird nichts ausgerichtet. Die Statusleiste sagt es.

## Nachtrag: Stems

Wer alle Spuren eines Songs auf einmal ablegt, will sie genau so zueinander, wie sie exportiert sind. Bisher richtete der Import jeden Clip nach seinen eigenen Schlägen aus oder dehnte ihn einzeln, sie rutschten auseinander. Die Regeln stehen in `ui::song::stems`.

* **Ganze Songs.** Mindestens zwei Dateien über 60 Sekunden, die auf 1 ms gleich lang sind, kommen aus demselben Export und sind immer Stems. Was die Erkennung an ihnen findet, schließt keine aus, nur ein anderes Tempo im Namen. Dann gehört auch jede kürzere Datei der Ablage dazu (eine am Ende gekürzte Spur, ein Effekt), außer sie füllt ganze Takte oder ihr Name nennt ein anderes Tempo. Alle beginnen bei 0. Der Preis: ein One-Shot, der zusammen mit einem ganzen Song abgelegt wird, landet auch bei 0.
* **Ungefähr gleich lange Dateien.** Sonst zählen mindestens zwei Dateien ab 30 Sekunden, deren Längen höchstens 0,1 Sekunden oder 1 % auseinanderliegen, deren Namen kein verschiedenes Tempo nennen und die am selben Ort beginnen (alle über oder alle unter 60 Sekunden). Wer sicher ein anderes Tempo hat (im Namen oder mit mindestens 80 % von mindestens 16 Schlägen auf Einsätzen), gehört nicht dazu. Halbes und doppeltes Tempo zählen als gleich, bei fast genau gleicher Länge auch ein in Dreiern oder Vierern verzähltes (100 gegen 133). Eine andere Datei derselben Größe gehört dazu, wenn ihr Tempo passt oder nicht zu erkennen ist und sie nicht genau ganze Takte füllt. Kürzere Dateien bleiben einzeln, an der Maus.
* **Eine Entscheidung für alle.** Tempo und Taktanfang kommen aus der Datei mit den meisten sicheren Schlägen, ein Tempo im Namen geht vor. Unter 16 Schlägen (`BeatInfo::beat_count`) sagt eine Datei nichts über das Tempo, auch wenn sie sicher sitzen.
* **Ausrichten.** Alle bekommen denselben Beginn und denselben Offset. Am Anfang des Songs bleibt der Beginn bei 0 und nur gemeinsame Stille fällt weg. Hörbares geht nie verloren: ist vor dem ersten Takt schon etwas zu hören, bleibt alles liegen. Füllen alle genau ganze Takte (Flächen über 16 Takte), ist ihr Anfang die Eins. Wo ein Stem hörbar wird, sagen seine Spitzenwerte (über -60 dB).
* **Dehnen** in ein Projekt mit Audio nur, wenn das Tempo im Namen steht oder die Dateien höchstens 60 Sekunden lang und die Schläge sicher sind. Alle mit demselben Verhältnis, als ein Undo Schritt samt Ausrichtung. Misslingt eine Datei oder ändert sich währenddessen das Tempo, bleiben alle unverändert.
* **Im Zweifel nichts.** Unsichere Schläge, ein fremdes Tempo, bei ganzen Songs ein selbst gewähltes Tempo oder ein Stem, den der Nutzer inzwischen verschoben, gekürzt oder geteilt hat: alle bleiben, wo sie sind, die Statusleiste nennt den Grund.
* **Grenzen.** Das Verfahren "Beats" dehnt jede Datei für sich, feine Unterschiede von wenigen Millisekunden zwischen den Stems sind möglich. Der Befehl "Auf Takt ausrichten" für mehrere gewählte Clips richtet weiter jeden einzeln aus.

## Nachtrag: Loops über ganze Takte

Ein Loop, der bei seinem Tempo eine ganze Zahl von Takten lang ist (auf 30 ms genau, höchstens 60 Sekunden), ist auf Takte geschnitten. Sein Anfang ist die Eins, egal welcher Schlag darin der stärkste ist oder ob vorn eine Pause steht. Er wird nicht mehr auf seinen stärksten Schlag geschoben, nichts fällt vorn weg, und sein Beginn liegt genau auf der nächsten Taktlinie. Das gilt beim Import, nach einer Dehnung und für "Auf Takt ausrichten". Es braucht sicher erkannte Schläge: ein One-Shot oder ein Stück Gesang bleibt, wo es abgelegt wurde. Vorher sprang ein Bass Loop, der die Drei betont, um zwei Schläge.
