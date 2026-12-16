# 0008 Drag and Drop

Status: angenommen

## Entscheidung

* Regelwerk ohne gpui in `ui::dnd`: `DragPayload` (Dateien, Effekt, Clip), `DropZone` (Browser, Arrangement, Spur) und `accepts`. Browser nimmt Dateien, Arrangement Dateien und Clips, eine Spur Effekte und Dateien.
* `EffectRef` und `ClipRef` sind Platzhalter über `u32` in `ui`, bis `model` passende Kennungen hat. `model` bleibt unberührt, es ist ein Vertrag.
* Nur Endungen wav, flac, mp3, ogg, aiff, aif gelten als Audio, ohne Beachtung der Groß und Kleinschreibung. Andere Dateien werden beim Drop verworfen und gezählt, die Statusleiste meldet etwa „2 Dateien abgelegt, 1 ignoriert“.
* Externe Dateien kommen über gpui `ExternalPaths` (`on_drop`, Hervorhebung mit `drag_over`), interne Drags über `on_drag` mit `DragPayload` als Wert und einem kleinen Vorschau Element.
* Der Browser (`ui::browser`) listet abgelegte Audio Dateien nur nach Namen, doppelte Pfade nur einmal. Nichts wird geladen, dekodiert oder abgespielt, das gehört zu M3.

## Plattform

gpui 0.3.0 sendet `FileDropEvent` sowohl im Wayland als auch im X11 Backend (`gpui_platform_linux`). Ein Test im echten Dateimanager steht noch aus.

## Folgen

* Neue Ziele und Nutzlasten erweitern nur `accepts` und seine Tabelle im Test.
* Wenn `model` echte Effekt und Clip Kennungen bekommt, ersetzen sie die Platzhalter.
