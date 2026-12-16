# 0007 Dock Layout

## Kontext

M1 Spur B, V28 Ein Fenster: linke und rechte Seitenleiste und ein unterer Bereich als Docks um den Hauptbereich, ein und ausblendbar und per Maus in der Größe ziehbar. Freies Umhängen von Panels ist nicht Teil davon.

## Entscheidung

* **Logik ohne gpui in `ui::dock`.** `DockLayout` hält drei `DockState` (sichtbar, gewünschte Größe). `toggle`, `resize`, `reset_size`, `visible_size` und `main_area` sind reine Funktionen und testbar. Die Grenzen stehen als Konstanten in `layout.rs`: Mindestgröße 160 px, höchstens 45 Prozent von Breite bzw. Höhe, Hauptbereich mindestens 320 x 200 px, Griff 4 px.
* **Fläche ist das Fenster ohne obere Leiste und Statusleiste.** Der untere Dock liegt nur unter dem Hauptbereich, zwischen den Seitenleisten.
* **Kleine Fenster: erst verkleinern, dann wegblenden.** Passen die Docks nicht neben den Hauptbereich, schrumpfen sie anteilig (auf ganze Pixel abgerundet). Würde ein Dock dabei unter 160 px fallen, entfällt zuerst der rechte, dann der linke, der untere entfällt, wenn sein Höchstwert unter 160 px liegt. Ein schmaler Streifen ist unbrauchbar. Die gespeicherte Größe bleibt, das Dock kehrt im größeren Fenster zurück. Die Berechnung wirkt nur beim Zeichnen, der Zustand wird nicht verändert.
* **Ungültige Eingaben ändern nichts.** NaN oder unendliches `delta`, ausgeblendete Docks und Fenster ohne Platz sind No Ops. NaN und negative Fenstermaße zählen als 0, eine nicht endliche gespeicherte Größe als Mindestgröße.
* **Ziehen über das Wurzelelement.** Der Griff (`dock::handle`) meldet nur den Mausdruck und setzt den Cursor (`cursor_col_resize`, `cursor_row_resize`). `on_mouse_move` feuert in gpui 0.3 nur über dem gehoverten Element, deshalb hört die Shell Bewegung und Loslassen am Wurzelelement ab, und das Ziehen läuft auch außerhalb des 4 px Griffs weiter. Die Drag Mechanik `on_drag` ist für Inhalte gedacht, nicht für Größenänderung. `DockDrag` rechnet jede Position vom Beginn aus, damit das Dock nach einer Grenze nicht davonläuft. Wird die Taste außerhalb des Fensters losgelassen, endet das Ziehen bei der nächsten Bewegung.
* **Doppelklick auf den Griff** setzt die Standardgröße zurück.
* **Kürzel:** `ctrl-b` links, `ctrl-j` unten (Kontext "Shell"). Rechts nur über die Logik, das Kürzel kommt mit der Befehlspalette.

## Folgen

* Größen werden nicht gespeichert, das kommt mit der Projekt oder Fenster Persistenz.
* Die Docks zeigen Platzhalter (Browser, Inspektor, Editor), die Inhalte kommen mit späteren Aufgaben.
* Die Griffe liegen innerhalb der Dock Größe, die Hauptfläche rechnet ohne zusätzliche Breite.
