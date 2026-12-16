# 0003 gpui Shell

## Kontext

Spur B braucht ein Fenster als Grundlage für die Oberfläche. `gpui` 0.3.0 allein öffnet kein Fenster, die Plattform Anbindung liegt in `gpui_platform`.

## Entscheidung

* `rustdaw-ui` nutzt `gpui` 0.3.0 und `gpui_platform` 0.3.0 (beide Apache-2.0, gleiches Projekt) mit den Features `wayland` und `x11`. Versionen stehen in `[workspace.dependencies]`.
* Einstieg ist `rustdaw_ui::run()`. Das Binary `gui` in `rustdaw-app` ruft nur diese Funktion auf.
* Das Feature `gui` in `rustdaw-app` ist nicht in `default`, damit `main` ohne Oberfläche baut und startet. Start: `cargo run -p rustdaw-app --features gui --bin gui`.
* Wayland oder X11 wählt gpui über die Umgebung: `WAYLAND_DISPLAY` gesetzt bedeutet Wayland, sonst X11 über `DISPLAY`. Ohne beide läuft gpui still ohne Fenster.
* Schließen des Fensters beendet das Programm über `QuitMode::LastWindowClosed`, ausdrücklich gesetzt.
* `Theme` enthält einen eigenen Typ `Color` (RGB, 8 Bit). gpui Typen tauchen in keinem öffentlichen Theme Feld auf, die Umwandlung nach `gpui::Hsla` ist eine `From` Implementierung. Das Theme lässt sich so ohne gpui testen und gpui bleibt austauschbar.
* Vorerst nur das dunkle Theme. Kontrast wird nach WCAG 2 getestet.

## Folgen

* gpui ist vor Version 1.0 und kann sich zwischen Releases ändern. Die Version ist auf 0.3 festgelegt, Updates werden bewusst und einzeln gemacht.
* Ein Rauchtest für das Rendern fehlt, weil dafür das gpui Feature `test-support` mit zusätzlichen Abhängigkeiten nötig wäre.
* `ui` nutzt `model` und `protocol` noch nicht.
