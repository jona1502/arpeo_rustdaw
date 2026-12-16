# 0023 Plugin Prozess Modell

Status: Vorschlag. Beantwortet die offene Entscheidung 7 in [TECHSTACK.md](../project/TECHSTACK.md) (Prozess Modell, ohne die Frage der Fenster). Umgesetzt ist nur Stufe 1, also Suche und Scan. Alles, was `model` oder `protocol` berührt, braucht die Zustimmung beider Personen.

## Kontext

M6 verlangt fremde Plugins, und ein Absturz eines Plugins darf die DAW nicht mitreißen ([ROADMAP.md](../project/ROADMAP.md), "Fertig, wenn"). Ein CLAP, VST3 oder LV2 Plugin ist eine geteilte Bibliothek, die beim Laden beliebigen Code in unserem Prozess ausführt. clack sagt das selbst: sobald ein Plugin geladen ist, ist undefiniertes Verhalten möglich, egal wie sauber der Host ist, und empfiehlt Prozess Isolation. Schon das reine Auslesen der Beschreibungen kann hängen oder abstürzen, viele Hosts kennen das als "Plugin Scan hat die DAW gekillt".

## Entscheidung

* **Ein Prozess pro Plugin Instanz.** Jede Instanz läuft in einem eigenen Host Prozess. Stürzt sie ab, fällt nur ihr Insert aus, die Spur läuft trocken weiter und die Oberfläche meldet den Ausfall. Eine Gruppierung mehrerer Instanzen in einem Prozess (pro Spur oder pro Hersteller, wie "Plugin Sandboxing" in Bitwig) bleibt als spätere Option, falls Speicher oder Kontextwechsel messbar stören.
* **Audio über geteilten Speicher, Steuerung über einen eigenen Kanal.** Je Instanz ein Speicherblock mit festen Puffern für Ein und Ausgänge in der höchsten Blockgröße und einem Ring für Ereignisse (Noten, Parameter). Der Audio Thread schreibt den Block hinein, weckt den Plugin Prozess und wartet mit einer harten Frist auf das Ergebnis. Verpasst der Prozess die Frist, gibt der Audio Thread für diesen Block Stille oder das trockene Signal aus und zählt einen Aussetzer über ein Atomic, er wartet nie unbegrenzt. Laden, Zustand, Parameter Liste, Fenster und Fehler laufen über einen normalen Kanal (Unix Socket oder Pipe) außerhalb des Audio Threads.
* **Primitive für den geteilten Speicher.** `std` hat weder `memfd_create` noch `mmap`. Vorschlag ist rustix 1.1.6 (Apache 2.0 mit LLVM Ausnahme oder Apache 2.0 oder MIT, steht schon als indirekte Abhängigkeit im Lockfile) mit `memfd_create`, `mmap` und `futex` zum Wecken. Alternative ist memmap2 0.9.12 (MIT oder Apache 2.0), das aber kein Wecken mitbringt. rustix steht noch nicht in TECHSTACK und wird deshalb hier nur vorgeschlagen, nicht eingebaut.
* **Scan in einem eigenen Prozess mit Frist.** Für jede Plugin Datei startet die DAW den kleinen Scanner `rustdaw-plugin-scan` (Binary in `crates/plugins`). Er lädt genau eine Datei, liest die Beschreibungen, schreibt sie als Text nach stdout und endet. Der Eltern Prozess wartet höchstens eine Frist (Standard 15 Sekunden). Absturz, Signal, Exit Code ungleich 0, Fristüberschreitung oder unlesbare Ausgabe gelten als fehlgeschlagen.
* **Sperrliste.** Eine fehlgeschlagene Datei kommt mit Grund auf die Sperrliste und wird nicht mehr geladen, bis sie sich ändert (neue mtime oder Größe) oder der Nutzer sie freigibt.
* **Cache der Scan Ergebnisse.** Ergebnisse und Sperrliste liegen in `$XDG_CONFIG_HOME/rustdaw/plugins.cache`, sonst `~/.config/rustdaw/plugins.cache`, je Datei mit Pfad, mtime und Größe als Schlüssel. Ein unveränderter Eintrag wird ohne neuen Scan übernommen. Die Datei liegt bei den Einstellungen und nicht im Cache Ordner, weil die Sperrliste eine Entscheidung ist, die ein Aufräumen des Caches nicht löschen soll.
* **Textformat ohne neue Abhängigkeit.** Scanner Ausgabe und Cache sind zeilenweise `schlüssel=wert` mit Escapes, wie `ui.conf` und `audio.conf`. Die Scanner Ausgabe beginnt mit einer Kopfzeile und endet mit `done`, damit eine abgebrochene Ausgabe auffällt. serde steht zwar in TECHSTACK, wird dafür aber nicht gebraucht.
* **CLAP zuerst.** Hosting über clack-host 0.2.0 (MIT oder Apache 2.0, mit `cargo info` am 17.12.2026 geprüft, zieht clack-common und clap-sys mit derselben Lizenz und libloading mit ISC). Suchpfade nach der CLAP Spezifikation für Linux: jeder Eintrag in `$CLAP_PATH`, dann `~/.clap`, `/usr/lib/clap` und `/usr/local/lib/clap`, darin rekursiv alle Dateien `*.clap`.
* **Später.** VST3 über vst3 0.3.0 (MIT oder Apache 2.0, Lizenz des SDK vor Einsatz lesen) und LV2 über livi 0.9.0 (MIT). Windows Plugins über yabridge, das als eigenes Programm Linux Plugin Dateien erzeugt, die wir wie normale CLAP oder VST3 Dateien laden. yabridge wird nie gelinkt, seine GPL betrifft uns damit nicht.
* **Schnittstelle zur Oberfläche.** Die app bietet den Port `PluginCatalog` (`crates/app/src/plugin_catalog.rs`), über den die Oberfläche später die Effekt Plugins für das Insert Fenster auflistet. Wenn die Oberfläche ihn nutzt, zieht er wie `AudioDevices` mit eigenen Typen nach `ui` um, weil `ui` die Crate `plugins` nicht kennen darf.

## Stufen

1. Suche, Scanner Prozess, Sperrliste, Cache und `PluginCatalog` (diese Entscheidung, umgesetzt)
2. Host Prozess pro Instanz mit geteiltem Speicher und Steuerkanal, braucht die Freigabe von rustix
3. Insert Platz in der Engine für ein Plugin, Latenz Meldung an den Graphen, Plugin Fenster
4. VST3, LV2 und yabridge

## Folgen

* Ein abstürzendes Plugin kostet beim Scan höchstens eine Frist und danach nichts mehr, beim Abspielen nur sein eigenes Insert.
* Jede Instanz kostet einen Prozess und einen Kontextwechsel je Block. Bei sehr kleinen Blöcken und vielen Instanzen kann das messbar werden, dann hilft die Gruppierung.
* Der Audio Thread wartet über die Prozessgrenze. Das ist die heikelste Stelle, sie braucht in Stufe 2 einen Dauertest und die zweite Prüfung für Audio Thread Code.
* Die Anzahl der Audio Ports steht schon im Datentyp `PluginInfo`, bleibt in Stufe 1 aber leer. Auslesen geht nur über die Erweiterung `clap.audio-ports` an einer Instanz, und die bequemen Hüllen dafür liegen in clack-extensions 0.2.0 (MIT oder Apache 2.0), das noch nicht in TECHSTACK steht. Vorschlag ist, es mit Stufe 2 aufzunehmen.
* Plugin Zustand speichern und laden braucht eine Änderung an `model` (Zustand je Insert, Plugin ID, Format) und damit beide Personen. Das ist nicht Teil von Stufe 1.
* Plugins ohne UTF-8 Pfad werden gescannt, aber nicht im Cache abgelegt, und deshalb bei jeder Suche neu gescannt.
