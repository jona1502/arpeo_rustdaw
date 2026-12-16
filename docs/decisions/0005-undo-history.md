# 0005 Undo Verlauf

## Kontext

M1 Spur B braucht Undo und Redo als Gerüst. Heute rückgängig machbar sind das Umschalten eines Steps und das Tempo. Die Oberfläche hat lokale Spiegelzustände (Step Grid, Transport), die Engine kennt kein Undo. Der Verlauf als Liste (V31) ist nicht Teil dieser Entscheidung.

## Entscheidung

* **Command Muster in `ui::history`, ohne gpui.** Ein `Edit` weiß, welche `Command` ihn anwenden (`apply`) und zurücknehmen (`revert`), und hat einen deutschen `label`. `History` hält zwei Stapel und führt nichts selbst aus, sie liefert nur die Befehle.
* **`apply` und `revert` schreiben in einen Puffer des Aufrufers** (`&mut Vec<Command>`) statt eine `Vec` zu liefern. Ein Edit darf mehrere Befehle erzeugen (später etwa Löschen mehrerer Noten), ein zusammengesetzter Edit hängt die Befehle seiner Teile in denselben Puffer, und die Edits selbst allozieren nicht. Nur `History::undo` und `redo` legen einmal pro Nutzeraktion eine `Vec` an, im UI Thread, nie im Audio Thread.
* **Edits sind die Absicht des Nutzers, nicht der Zustand.** `ToggleStepEdit` schaltet beim Anwenden und beim Zurücknehmen mit demselben Befehl um, `SetTempoEdit { from, to }` setzt `to` bzw. `from`. Das hält sie klein und ohne Snapshot. Das gilt, solange die Engine `ToggleStep` als echten Wechsel behandelt und kein Befehl verloren geht (Ringpuffer voll).
* **Zusammenfassen über `Edit::merge`.** Tempo Edits, die einander fortsetzen (`next.from == self.to`) und höchstens 500 ms nach dem letzten Aufzeichnen kommen, werden ein Schritt. Die Zeit läuft vom letzten Aufzeichnen, nicht vom ersten, und ist Parameter (`push_at`), damit Tests sie vorgeben. Undo und Redo setzen den Zeitgeber zurück, ein neuer Edit verschmilzt nie mit einem älteren Schritt. Steps werden nie zusammengefasst, zwei Klicks sind zwei Schritte. Zum Zugriff auf den konkreten Typ hat `Edit` die optionale Methode `as_any`.
* **Obergrenze 500 Schritte**, die ältesten fallen heraus. `push` leert den Redo Stapel. `clear` leert beides.
* **Aufzeichnen in `ShellState`, nicht in den Ansichten.** `send_command` zeichnet ein `ToggleStep` des Step Grids auf, `nudge_bpm` zeichnet `SetTempoEdit` mit dem zuletzt bestätigten Tempo als `from` auf (bleibt das Tempo am Rand gleich, entsteht kein Edit). Step Grid und Transport mussten dafür nicht geändert werden. Play und Stop sind keine Edits.

## Datenfluss

Aufzeichnen:

1. Klick auf eine Zelle: das Grid schaltet lokal um und meldet `Command::ToggleStep` an die Shell.
2. `ShellState::send_command` legt einen `ToggleStepEdit` in die History und schickt den Befehl an den `EngineLink`.
3. Tempo Knopf: `ShellState::nudge_bpm` legt einen `SetTempoEdit` in die History und schickt `SetTempo`.

Undo und Redo (Strg+Z, Strg+Umschalt+Z, Strg+Y im Kontext `Shell`):

1. `ShellState::undo` holt die Befehle aus der History, schickt jeden an den `EngineLink` und gibt sie zurück. Aufgezeichnet wird nichts, Undo und Redo sind selbst keine Edits.
2. `Shell::mirror` wendet dieselben Befehle auf das Step Grid an (`StepGridState::apply_command`, Spur über die Kennung, andere Befehle ignoriert). Das Protokoll hat noch kein Ereignis für Step Änderungen, die Anzeige kann also nicht auf die Engine warten.
3. Das Tempo braucht keinen lokalen Spiegel: die Bridge bestätigt `SetTempo` als `Event::Transport`, `TransportState` übernimmt es wie bei jedem Klick.

Die Statusleiste zeigt „Rückgängig: <label>“, solange es etwas zurückzunehmen gibt.

## Folgen

* Neue Edits (Notizen, Parameter) brauchen nur einen `Edit` und die Stelle, die ihn aufzeichnet. Hat ein neuer Spiegelzustand keine Bestätigung per Ereignis, muss `Shell::mirror` ihn mit nachziehen.
* Ändert die Engine das Muster selbst oder verliert einen Befehl, ist ein Step Undo gegenüber der Anzeige verdreht. Dafür fehlt weiterhin ein Ereignis im Protokoll (siehe 0004).
* Zusammengefasste Tempo Edits können auf ihr Ausgangstempo zurücklaufen (120 auf 121 auf 120). Der Schritt bleibt als wirkungsloser Eintrag in der Historie.
* Die Historie liegt in der Shell, nicht im Projekt, und wird nicht gespeichert. Der Verlauf als Liste (V31) nutzt `label`, `undo_len` und kann auf den Stapeln aufbauen.
