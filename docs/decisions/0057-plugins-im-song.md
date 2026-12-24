# 0057 Plugins im Song

Status: Umgesetzt für CLAP. Setzt Stufe 3 aus [0023](0023-plugin-process-model.md) um. Der Nutzer hat die Umsetzung am 24.12.2026 beauftragt. Sie ändert `model`, die Zustimmung der zweiten Person ist nicht festgehalten und mit dem Pull Request einzuholen. `protocol` bleibt unverändert.

## Kontext

Arpeo fand installierte Plugins, konnte sie aber nicht in Songs benutzen. Es fehlten der Platz in der Engine, Noten für Instrumente, das Fenster des Plugins und sein Zustand in der Projektdatei.

## Entscheidung

* **Referenz im Platz.** `Slot::Plugin` trägt `external: Option<PluginRef>` mit CLAP Kennung, Pfad, Art und einer Instanz Nummer. Die Nummer ist zufällig, weil Rückgängig alte Instanzen zurückbringt und Zähler sie dann doppelt vergäben. Eine Kopie (Ziehen, Spur duplizieren) bekommt eine neue Nummer und den Zustand des Originals.
* **Zustand neben dem Projekt.** `ProjectDocument::plugins` hält je Instanz den Zustand aus `clap.state` als Base64. Er liegt nicht im Platz, sonst kopierte jeder Undo Schritt und jeder Stand für die Engine womöglich Megabytes. Undo kennt deshalb Einsetzen, Entfernen und Bypass, aber keine Reglerbewegung in einem Plugin.
* **Das Rack führt die Instanzen.** `rustdaw_app::plugin_rack` folgt jedem Stand des Songs: je Instanz ein Thread, der den Host Prozess startet, bedient und seinen Zustand sichert. Was das Projekt nicht mehr braucht (auch eine eingefrorene Spur), endet, sein Zustand bleibt für Rückgängig. Fehlt die Datei am gespeicherten Ort, sucht der Katalog die Kennung.
* **Die Engine kennt nur ein Trait.** `InsertKind::External(Kennung)` und `ExternalFx`: die Engine weiß nichts von Prozessen. Fertige Instanzen kommen über dieselbe Warteschlange wie Befehle in die Kette, alte gehen über den Rückweg hinaus. Im Audio Thread entsteht und vergeht nichts.
* **Feste Stücke von 256 Frames.** Ein Plugin rechnet synchron im Block, höchstens 0,8 der Dauer des Stücks. Danach kommt für dieses Stück das trockene Signal, um die Latenz des Plugins verzögert, damit nichts springt. Hängt oder stirbt es, läuft die Spur trocken weiter.
* **Instrumente.** Ein Instrument in einem Platz einer MIDI Spur bekommt die Noten statt des eingebauten Synthesizers. Solange es lädt oder nach einem Absturz ist die Spur still, der eingebaute Klang springt nicht ein.
* **Fenster.** Das Plugin zeichnet in ein eigenes X11 Fenster im Host Prozess (`clap.gui`), unter Wayland über XWayland. Den nötigen Teil des X11 Protokolls spricht der Host selbst, ohne neue Abhängigkeit. Ohne Fenster gibt es im Effektfenster Regler für alle Parameter.
* **Export und Einfrieren** starten eigene Instanzen mit dem gesicherten Zustand, ohne die Frist des Audio Threads. Stürzt eine ab oder hängt sie, bricht der Export mit Grund ab, statt eine falsche Datei zu schreiben.
* **Auswahl.** Die Oberfläche kennt Effekte und Plugins als einen Index (`rustdaw_ui::song::plugin_choice`), so zeigen alle Menüs, der Browser und das Ziehen dieselbe Liste. Beim Start läuft der Scan im Hintergrund, bis dahin gilt der Cache.

## Folgen

* Ein Projekt mit Plugins öffnet auch ohne sie. Der Platz meldet dann, was fehlt, und behält Referenz und Zustand.
* Jede Instanz kostet einen Prozess und zwei Kontextwechsel je Stück.
* Parameter lassen sich automatisieren, siehe Schritt 6 in [0040](0040-automation.md).
* LV2 folgt mit [0058](0058-lv2.md), VST3 mit [0059](0059-vst3.md). Sidechain und mehrere Ausgänge: siehe [0063](0063-sidechain-und-ausgaenge.md).
