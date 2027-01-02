# 0092 Alle zehn Insert und Send Plätze in der Spurliste

Die Spurliste zeigte A bis E oder F bis J. Wer beide Hälften braucht, musste umschalten. Berührt weder `model` noch `protocol`, keine neuen Abhängigkeiten.

## Entscheidung

* Der Umschalter in INSERTS und SENDS hat eine dritte Wahl "A-J", je Spalte getrennt.
* Mit "A-J" stehen zehn Plätze untereinander. Alle großen Zeilen samt Master werden dann 243 statt 128 px hoch, auch wenn nur eine der beiden Spalten "A-J" zeigt. Die Höhe kommt wie bisher aus `Collapsed`, so bleiben Spurliste und Zeitleiste bündig. Name, Knöpfe, Regler, I/O und fünf Plätze bleiben oben, der Pegel nutzt die ganze Höhe.
* A-E oder A-J ist eine Einstellung (`TrackView`, in `ui.conf` `track_inserts_all` und `track_sends_all`), im Einstellungsfenster und am Umschalter derselbe Wert. F-J gilt nur für die Sitzung. Standard bleibt A-E.
* Die niedrige Zeile zeigt fünf Plätze nebeneinander und bleibt bei "A-J" auf A bis E. Ohne die Spalte (abgeschaltet oder Seitenleiste) bleibt die Zeile normal hoch.
* Eine Spalte, die nur aus Platzmangel zu ist, zählt für die Höhe mit. Sonst spränge die Höhe beim Ändern der Fensterbreite.

## Folgen

* Mit "A-J" passen etwa halb so viele Spuren auf den Schirm.
* Der dritte Eintrag braucht Platz im Kopf: schmale Spalten titeln "INS" und "SND", unter 110 px entfällt der Titel.
* Der Mixer behält seinen Umschalter A-E und F-J.

## Ergänzung: Wahl je Spur

Die Wahl galt für alle Spuren zugleich. Jede Spur und der Master wählen jetzt für sich.

* Der Kopf gibt das Fenster für alle vor. Eine Zeile kann davon abweichen, getrennt für Inserts und Sends. Ein Klick im Kopf setzt alle Zeilen und räumt die Abweichungen weg.
* In der Zeile erscheint beim Überfahren der Spalte oben rechts eine kleine Wahl. Sie liegt über den Plätzen und nimmt ihnen keine Höhe. Sonst nennt eine kleine Marke das Fenster, wenn es vom Kopf abweicht. Zeilen unter 72 px haben beides nicht. Dieselbe Wahl steht im Menü der Spur und des Masters.
* Zeigen nicht alle Zeilen dasselbe, markiert der Kopf nichts und zeigt einen Punkt ("gemischt").
* "A-J" macht nur die Zeile dieser Spur höher, und nur ohne eigene gezogene Höhe (ADR 0094).
* Das "+N" am letzten Platz zählt jetzt alle belegten Plätze, die nicht zu sehen sind, auch die außerhalb des Fensters.
* Neue Spuren folgen dem Kopf, Kopien übernehmen die Wahl ihrer Vorlage.
* Die Wahl ist Ansicht: kein Undo Schritt. Sie steht je Projekt in `ui.conf` in derselben Zeile wie die Höhen (`row_heights`), etwa `i3:aj,s3:fj,im:aj`. Eine ältere Version übergeht eine Zeile mit solchen Einträgen samt ihren Höhen.

## Ergänzung: Insert Plätze heißen 1 bis 10

Inserts und Sends trugen beide die Buchstaben A bis J und ließen sich in Titeln, Menüs und Automation leicht verwechseln.

* Insert Plätze heißen überall 1 bis 10, Send Plätze weiter A bis J. Die Wahl heißt damit bei den Inserts "1-5", "6-10" und "1-10".
* Nur die Beschriftung ändert sich. Gespeichert ist die Nummer des Platzes, Projekte, `ui.conf` und Kennungen bleiben, wie sie sind.
* Eine Funktion (`slot_label` in `rustdaw-ui`) benennt jeden Platz.
* Insert Nummern stehen rechtsbündig in fester Breite, damit die Namen untereinander stehen.

## Ergänzung: Leiste neben den Plätzen

Die schwebende Wahl lag beim Überfahren über dem obersten Platz. Sie ist durch eine Leiste rechts neben den Plätzen ersetzt. Die Aussagen oben zur Wahl beim Überfahren und zur Marke gelten damit nicht mehr.

* Die Leiste ist 13 px breit, steht 3 px neben den Plätzen und ist immer zu sehen. Drei Knöpfe untereinander wählen "1" (erste fünf), "2" (zweite fünf) und drei Striche (alle zehn). Der gewählte ist in Akzentfarbe hinterlegt, ein Tooltip nennt die Plätze.
* Sie beginnt an der Oberkante des obersten Platzes und ist höchstens so hoch wie fünf Plätze. Wächst die Zeile mit allen zehn, bleiben die Knöpfe unter der Maus.
* Alle großen Spurzeilen haben sie bei den Inserts, auch der Master. Bei den Sends nur Spuren, die Sends haben können. Unterspuren haben keine.
* Zeilen unter 72 px und Spalten unter 110 px haben keine, dort bleiben Kopf und Spurmenü. Die Marke einer abweichenden Zeile gibt es nur noch in solchen schmalen Spalten.
* Beim Ziehen eines Plugins bleibt sie stehen und ist selbst kein Platz.
* Beide Spalten sind in der Vorgabe 16 px breiter (134 px), die Plätze behalten also ihre Breite. Ein langer Send Name wird neben dem Pegel gekürzt. Erst in schmaleren Spalten fällt der Pegeltext weg, der Tooltip des Sends nennt Ziel und Pegel immer.
