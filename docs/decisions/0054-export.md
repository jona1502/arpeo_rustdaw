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

* Ein Export mit Stems rechnet den Song je Spur einmal, bei vielen Spuren dauert das entsprechend.
* Ein einzelner Stem über -0,3 dBFS läuft in den Begrenzer, die Summe weicht dann vom Mix ab.
* Lange Songs brauchen den Platz aller Dateien und des Ergebnisses im Speicher.
* Ohne LPC und ohne Behandlung ungenutzter Bits sind die FLAC Dateien größer als mit dem Referenz Encoder, aber gleich im Inhalt.
