# 0054 Song exportieren

Der Song muss als Datei herauskommen, so wie er klingt. Der Eintrag "Exportieren …" war grau.

## Entscheidung

### Rechnung

* Der Export rendert offline in einer eigenen Engine, nie in der laufenden und nie im Audio Thread. Er läuft in einem Hintergrund Task, schneller als Echtzeit, mit Fortschritt und Abbruch.
* Die Engine bekommt den Plan des Plan Bauers aus demselben Song Stand wie die Wiedergabe (eingefrorene Spuren eingeschlossen), die Inserts mit den Reglerwerten der Oberfläche, die Automation und die Master Inserts.
* Die Master Stufe der Engine bleibt wie live bei 0,8, die Master Lautstärke der Oberfläche wirkt danach als Faktor. Eine Master Lautstärke Lane ersetzt ihn.
* Alle Dateien liegen beim Rendern ganz im Speicher, auf der Rate des Exports. Metronom, Vorzähler, Monitoring und ein laufender Lane Override gehen nicht in die Datei.
* Der Plan liegt um 512 Frames später, der Vorlauf wird verworfen: die Einblendung beim Play landet so nicht in der Datei.
* Fremde Plugins werden offline nicht gerendert. Belegt eines einen nicht umgangenen Platz, startet der Export nicht und nennt Spur und Plugin.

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

* Zusätzlich eine Datei je hörbarer Spur (Mute und Solo gelten), alle so lang wie der Mix.
* Jede trägt das Signal der Spur nach ihrem Fader, mit Master Lautstärke, ohne Master Inserts, ohne ihren Ausgang und ihre Sends. Ein Bus trägt alles, was in ihn läuft.
* Die Summe der Spuren, die auf den Master gehen (Spuren in einen Bus nicht), ist der Mix ohne Master Inserts, solange der Begrenzer nicht greift.
* Jeder Stem ist ein eigener Durchlauf, die übrigen Spuren gehen in einen stummen Bus. Die Engine braucht dafür keinen Abgriff je Spur.

### Ablage

* Vorschlag ist `Bounced Files` der Sitzung (ADR 0051), der Name trägt Projektname und Datum (UTC), dazu Rate und Auflösung.
* Geschrieben wird unter Zwischennamen, am Ende bekommen alle Dateien ihre Namen. Abbruch und Fehler hinterlassen nichts.
* Nie wird überschrieben: ist ein Name belegt, bekommt der ganze Satz `(2)`, `(3)`.
* Das Aufräumen beim Start löscht Sitzungen mit Exporten nicht.

## Folgen

* MP3 verändert die Spitzen. Ein lautes Testsignal mit -0,3 dBFS lag danach bei bis zu +1,6 dBFS, ein Player kann dort übersteuern. Der Export senkt nichts ab, wer sicher gehen will, lässt am Master mehr Platz.
* `lame` macht 192 kbit/s um 0,3 dB und 128 kbit/s um 0,4 dB leiser, damit weniger übersteuert. Das bleibt so.
* MP3 trägt keine Angaben wie Titel und Interpret, das Projekt hat dafür keine Felder.
* Ein Export mit Stems rechnet den Song je Spur einmal, bei vielen Spuren dauert das entsprechend.
* Ein einzelner Stem über -0,3 dBFS läuft in den Begrenzer, die Summe weicht dann vom Mix ab.
* Lange Songs brauchen den Platz aller Dateien und des Ergebnisses im Speicher.
* Ohne LPC und ohne Behandlung ungenutzter Bits sind die FLAC Dateien größer als mit dem Referenz Encoder, aber gleich im Inhalt.
