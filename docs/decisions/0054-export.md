# 0054 Song exportieren

Der Song muss als Datei herauskommen, so wie er klingt. Der Eintrag "Exportieren …" war grau.

## Entscheidung

### Rechnung

* Der Export rendert offline in einer eigenen Engine, nie in der laufenden und nie im Audio Thread. Er läuft in einem Hintergrund Task, schneller als Echtzeit, mit Fortschritt und Abbruch.
* Die Engine bekommt den Plan des Plan Bauers aus demselben Song Stand wie die Wiedergabe (eingefrorene Spuren eingeschlossen), die Inserts mit den Reglerwerten der Oberfläche, die Automation und die Master Inserts.
* Die Master Stufe der Engine bleibt wie live bei 0,8, die Master Lautstärke der Oberfläche wirkt danach als Faktor. Eine Master Lautstärke Lane ersetzt ihn.
* Alle Dateien liegen beim Rendern ganz im Speicher, auf der Rate des Exports. Metronom, Vorzähler, Monitoring und ein laufender Lane Override gehen nicht in die Datei.
* Der Plan liegt um 512 Frames später, der Vorlauf wird verworfen: die Einblendung beim Play landet so nicht in der Datei.
* Plugins (CLAP, LV2, VST3) werden mitgerechnet, in eigenen Instanzen mit dem Zustand des Projekts. Scheitert eines, scheitert der Export mit seinem Namen. Nur ein Platz mit einem Namen, den Arpeo nicht kennt und zu dem kein Plugin gehört, hält ihn vorab auf.

### Bereich und Ausklang

* Ganzer Song (bis zum Ende des letzten Clips) oder Loop Bereich. Der Loop Bereich wird vom Songanfang an gerendert und vorn abgeschnitten, Effekte und Automation stehen so wie beim Abspielen.
* Hinter dem Bereich liegende Inhalte entfallen, ein Clip über das Ende wird dort mit 64 Frames ausgeblendet.
* Mit Ausklang läuft die Datei, bis die Effekte 2,5 Sekunden still sind, höchstens 20 Sekunden über das Ende.

### Formate

* WAV in 16 oder 24 Bit Ganzzahl oder 32 Bit Float, bei 44,1, 48 oder 96 kHz. TPDF Dither bei 16 Bit, abschaltbar.
* FLAC in 16 oder 24 Bit, mit denselben Samples (samt Dither) wie das WAV gleicher Auflösung.
* Der FLAC Encoder ist ein eigener, kleiner in `rustdaw-io`, ohne neue Abhängigkeit (TECHSTACK.md lässt die Wahl offen): feste Vorhersager, Rice Codes, Stereo Aufteilung, MD5 und Prüfsummen nach RFC 9639. Geprüft wird bit für bit mit symphonia.

### MP3

* Die Encoder stehen unter der LGPL, Arpeo linkt keinen und liefert keinen mit. Ein Programm aus `PATH` packt: `lame`, sonst `ffmpeg`. Im Paket für Arch steht `lame` unter `optdepends`.
* Es läuft als eigener Prozess und bekommt den Ton über seine Standardeingabe, 24 Bit und auf den Bereich begrenzt wie beim WAV. Der Name der Zieldatei geht als ein Argument hinein, nie über eine Shell.
* Feste Bitrate von 320 (Vorgabe), 256, 192 oder 128 kbit/s bei 44,1 oder 48 kHz. Der Name der Datei nennt die Bitrate statt der Auflösung.
* Fehlt das Programm, ist MP3 im Fenster zu sehen, aber gesperrt, mit dem Hinweis, welches Paket fehlt. Geprüft wird beim Öffnen des Fensters.
* Abbrechen beendet den Prozess und wartet auf sein Ende, erst dann verschwinden die Zwischendateien. Meldet das Programm Erfolg, muss die Datei trotzdem die Länge haben, die die Bitrate verlangt.
* Fehler nennen das Programm und seine letzten Worte. Eine volle Platte erkennt Arpeo selbst, `lame` nennt sie nicht.

### Stems

* Das Fenster fragt "Was": Song, Song und Stems oder nur Stems. "Stems exportieren …" im Menü Datei öffnet es mit nur Stems.
* Eine Liste zeigt alle Spuren. Gewählt sind die hörbaren (Mute und Solo gelten). Stumme stehen ohne Haken da, wer sie anhakt, bekommt sie so, wie sie ohne Mute klängen. Leere Spuren gehen nicht, ein Bus außerhalb eines Solos ist nicht leer. Klingt eine Spur nicht im Loop Bereich oder im gewählten Scratch Pad, ist sie nicht vorgewählt und trägt den Hinweis "im Bereich leer". Wählen lässt sie sich, denn ihr Hall kann hineinklingen.
* **Mit Effekten** trägt jede Datei das Signal der Spur nach ihrem Fader, mit Master Lautstärke, ohne Master Inserts, ohne ihren Ausgang und ihre Sends. Ein Bus trägt alles, was in ihn läuft. Die Summe der Spuren, die auf den Master gehen (Spuren in einen Bus nicht), ist der Mix ohne Master Inserts, solange der Begrenzer nicht greift und die Stems nicht abgesenkt sind.
* **Ohne Effekte** trägt sie nur den eigenen Inhalt der Spur, vor Inserts, Fader, Pan und Automation, ohne Master Lautstärke. Ein Instrument bleibt mit seiner Automation, seine weiteren Ausgänge zählen zu der Spur, auf der sie spielen. Verstärkung und Blenden eines Clips bleiben. Ein Bus hat nichts Eigenes und geht nur mit Effekten. In einer eingefrorenen Spur stecken die Effekte schon, das Fenster sagt es.
* Alle Dateien beginnen an derselben Stelle und sind gleich lang. Mit Ausklang richtet sich die Länge nach der Datei, die am längsten klingt, auch die des Songs. Bis Länge und lauteste Spitze feststehen, liegen die fertigen als rohe Samples in einem versteckten Ordner im Ziel.
* Übersteuert ein Stem, werden alle Stems des Exports um denselben Betrag leiser geschrieben: die lauteste Spitze liegt dann bei -0,1 dBFS, die Verhältnisse bleiben. Die Meldung danach nennt den Betrag. 32 Bit Float trägt Werte über 0 dBFS, dort bleibt der Pegel. Der Song daneben behält seinen immer.
* Jeder Stem ist ein eigener Durchlauf, die übrigen Spuren gehen in einen stummen Bus. Die Engine braucht dafür keinen Abgriff je Spur.

### Ablage

* Die Stems liegen im Ordner `<Name> Stems` neben dem Song und heißen `01 Kick.wav`, gezählt in der Reihenfolge der Spuren. Zeichen, die Linux oder Windows in Namen nicht erlauben, werden `_`.
* Vorschlag ist `Bounced Files` der Sitzung (ADR 0051), der Name trägt Projektname und Datum (UTC), dazu Rate und Auflösung.
* Geschrieben wird unter Zwischennamen, am Ende bekommen alle Dateien ihre Namen. Abbruch und Fehler hinterlassen nichts, auch keinen Ordner, den der Export angelegt hat. Wer Arpeo während eines Exports schließt, wird gefragt, und das Fenster geht erst zu, wenn aufgeräumt ist.
* Nie wird überschrieben: ist ein Name belegt, bekommt der ganze Satz `(2)`, `(3)`, Song und Ordner dieselbe Nummer.
* Das Aufräumen beim Start löscht Sitzungen mit Exporten nicht.

## Folgen

* MP3 verändert die Spitzen. Ein lautes Testsignal mit -0,3 dBFS lag danach bei bis zu +1,6 dBFS, ein Player kann dort übersteuern. Der Export senkt dafür nichts ab, wer sicher gehen will, lässt am Master mehr Platz.
* `lame` macht 192 kbit/s um 0,3 dB und 128 kbit/s um 0,4 dB leiser, damit weniger übersteuert. Das bleibt so.
* MP3 trägt keine Angaben wie Titel und Interpret, das Projekt hat dafür keine Felder.
* Ein Export mit Stems rechnet den Song je Spur einmal, bei vielen Spuren dauert das entsprechend.
* Stems mit Ausklang oder in einem anderen Format als 32 Bit Float brauchen während des Exports zusätzlich Platz auf der Platte: je Sekunde und Datei rund 0,4 MB bis 48 kHz und 0,77 MB bei 96 kHz.
* MP3 fügt vorn etwas Stille an, zum Weiterarbeiten taugen WAV und FLAC. Das Fenster weist darauf hin.
* Ein einzelner Stem mit Effekten über -0,3 dBFS läuft in den Begrenzer, die Summe weicht dann vom Mix ab.
* Lange Songs brauchen den Platz aller Dateien und des Ergebnisses im Speicher.
* Ohne LPC und ohne Behandlung ungenutzter Bits sind die FLAC Dateien größer als mit dem Referenz Encoder, aber gleich im Inhalt.
