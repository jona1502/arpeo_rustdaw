# 0062 LV2 Fenster aus GTK

Status: Umgesetzt. Ergänzt [0058](0058-lv2.md). Der Nutzer hat die Umsetzung am 24.12.2026 beauftragt. `model` und `protocol` bleiben unverändert.

## Kontext

Manche LV2 Plugins bieten ihre Oberfläche nur als Bedienelement aus GTK an, darunter Calf und EQ10Q. Der Host muss dafür selbst mit GTK laufen. Bisher zeigte Arpeo nur ihre Regler im Effektfenster.

## Entscheidung

* **GTK zur Laufzeit.** Der Host Prozess lädt `libgtk-3.so.0` oder `libgtk-x11-2.0.so.0` über `libloading`, nur für ein Plugin, das es braucht. Arpeo selbst hängt nicht von GTK ab. Fehlt es, bleiben die Regler im Effektfenster.
* **XEmbed.** Das Bedienelement steckt in einem `GtkPlug` im vorhandenen X11 Fenster. Hat ein Plugin auch eine Oberfläche für X11, geht diese vor.
* **Eigener Thread.** Ein Dialog von GTK kehrt erst zurück, wenn er zu ist. Im Haupt Thread hielte die DAW das Plugin so lange für abgestürzt. Ist beim Schließen noch ein Dialog offen, wird das Fenster nur versteckt. Die Oberfläche räumt sich danach auf, bis dahin lässt sie sich nicht neu öffnen.
* **Zugriff auf das Plugin.** Die Oberfläche bekommt neben `instance-access` auch `data-access`, Calf verlangt es.

## Folgen

* Qt bleibt offen: dessen Schnittstelle ist C++ und bräuchte eine eigene Brücke je Version. Verbreitete Plugins mit Qt bringen meist auch eine Oberfläche für X11 mit.
* Speichern im Haupt Thread und Bedienung im Thread von GTK können zugleich laufen. LV2 verbietet es nicht.
* Tasten kommen nur an, solange der Zeiger über dem Fenster steht, XEmbed ist nicht ganz umgesetzt.
* Getestet mit allen 51 Plugins von Calf und allen 17 von EQ10Q.
