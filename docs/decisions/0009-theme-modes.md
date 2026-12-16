# 0009 Theme Modi

## Kontext

Bisher gab es nur das dunkle Theme (siehe 0003). M1 Spur B verlangt ein helles Theme und Umschalten ohne Neustart.

## Entscheidung

* `ThemeMode { Dark, Light }` (Standard `Dark`) mit `toggled()`. `Theme::light()` hat dieselben Felder wie `Theme::dark()`, `Theme::for_mode(mode)` wählt aus.
* Es kamen keine neuen Theme Felder hinzu: Playhead, Taktschlag Rand, Meter Balken und Hover leiten ihre Farben aus `text`, `text_muted`, `border` und `accent` ab.
* Kontrast nach WCAG 2 in beiden Themes getestet: `text` gegen `background` mindestens 7.0, `text_muted` mindestens 4.5, `accent` mindestens 3.0. `background`, `surface` und `border` sind paarweise verschieden.
* Die Shell hält den Modus und reicht das Theme an Kinder weiter. Das Step Grid bekommt es über `set_theme(theme, cx)`.
* Umschalten per gpui Action `ToggleTheme` (`ctrl-shift-t`, Kontext `Shell`) und per Knopf rechts in der Statusleiste. Der Knopf zeigt den Modus, zu dem er wechselt: im dunklen Modus "Hell", im hellen "Dunkel".
* Der Start ist immer dunkel. `app` liest keine Umgebungsvariable.

## Folgen

* Die Wahl geht beim Beenden verloren. Persistenz kommt mit den Einstellungen in einem späteren Meilenstein.
* Neue Ansichten müssen alle Farben aus dem `Theme` lesen, nie fest verdrahten.
