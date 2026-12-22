# 0046 Sends in der Engine (Vorschlag)

Status: Vorschlag. Ändert die Engine (Spur A, `engine`) und die app, aber weder `model` noch `protocol`. Die Engine Änderung braucht wie der Monitoring Ring (ADR 0027) und die Live Noten (ADR 0045) die Zustimmung von Spur A. Baut auf [0019-clip-playback.md](0019-clip-playback.md) (Plan Spuren, Ausgang je Spur), [0021-audio-graph.md](0021-audio-graph.md) (Reihenfolge aus dem Graphen) und [0024-graph-in-callback.md](0024-graph-in-callback.md) (Knoten `Send`, "später") auf.

## Problem

Sends gibt es nur im Modell (`Track::sends`) und in der Oberfläche (Send Spur anlegen, Send Fenster, Chips). Der Plan Bauer kennt sie nicht, `PlanTrack` hat kein Feld dafür: ein Send ändert nichts am Klang. Wer eine Send Spur mit Hall anlegt und eine Spur darauf sendet, hört keinen Hall.

## Entscheidung

### Plan

`PlanTrack::sends` ist ein Feld fester Größe, `[Option<PlanSend>; MAX_SENDS]` mit `MAX_SENDS = 10` (wie `SEND_SLOTS`), Platz für Platz wie im Modell. `PlanSend` hat das Ziel (Index der Plan Spur), den Pegel linear, `pre_fader` und das Panorama `pan` (-1 bis 1). `PlanTrack` bleibt `Copy`, kein Heap.

Der Plan Bauer (`plan_build::plan_sends`) übernimmt einen Send nur, wenn die sendende Spur Audio oder MIDI ist (ein Bus sendet nie), das Ziel eine andere, vorhandene Spur der Art Bus ist und der Send ein Ziel hat. Alles andere fällt weg. Ein stummer Send bleibt mit Pegel 0 im Plan, damit Mute ein Live Wert ist und keinen neuen Plan braucht. Das Panorama des Sends (`Send::pan`) geht unverändert in den Plan, siehe unten.

### Kreise und Reihenfolge

Ohne Sends von Bussen kann ein Send keinen Kreis schließen: Quellen sind keine Busse, und Busse haben nur Ausgänge, die `Plan::normalize` ohnehin entkreist. Die Engine kennt die Art der Spur nicht und verlässt sich nicht darauf. `Plan::normalize` begrenzt den Pegel (`0..=MAX_TRACK_GAIN`, nicht endlich wird 0), verwirft Ziele, die es nicht gibt, die Spur selbst und alles ab `PLAN_MIX_TRACKS`, und nimmt jeden Send als Kante `Quelle -> Ziel` in den Graphen für `Plan::mix_order` auf, nach den Ausgangs Kanten. `Graph::add_edge` lehnt eine Kante ab, die einen Kreis schließt: dieser Send fällt weg. Eine doppelte Kante (zweiter Send auf dasselbe Ziel oder ein Send auf den Ausgang) ist kein Fehler. So steht jede Quelle vor jedem ihrer Send Ziele, ohne einen Block Verzögerung, auch wenn der Bus im Index vor der Quelle liegt.

### Mischung

In `PlanMixer::finish` läuft jede Spur in `mix_order`: Insert Kette, dann der Abgriff vor dem Fader, dann der Fader (jetzt an Ort und Stelle auf dem Bus der Spur, bitgleich zu vorher), Summe oder Ausgang, dann der Abgriff nach dem Fader. Ein Send addiert das Signal mal seinem Pegel in den Bus des Ziels, bevor dieser an der Reihe ist.

* **Pre Fader:** nach den Inserts der Spur, vor Pegel, Pan, Mute und Solo.
* **Post Fader:** nach Pegel, Pan, Mute und Solo: Quelle mal Fader mal Sendepegel.
* Alles in vorab angelegten Puffern (die Busse der Spuren, eine Rampe je Send Platz), keine Allokation, keine Sperre, kein Datei Zugriff, keine Ausgabe, kein Panic Pfad.
* Pegel Änderungen fahren eine Rampe (`PARAM_RAMP_MS`), wie die Fader.

**Mute und Solo.** Ein stummer Quell Spur sendet nichts, weder vor noch hinter dem Fader. Pre Fader heißt "unabhängig vom Pegel Regler", nicht "unabhängig von Mute": wer eine Spur stumm schaltet, will auch ihren Hall nicht hören (Standard in Mischpulten und DAWs, anders als ein reiner Aux Pre mit eigenem Mute). Dasselbe gilt für Solo anderswo: eine Spur, die wegen eines fremden Solos schweigt, sendet nichts. Ein Solo auf der Quelle hält die Ziele ihrer Sends hörbar (wie ihren Ausgang), ein Solo auf einem Bus hält die Quellen hörbar, die in ihn senden. Der Send Pegel ist 0 an einer stummen Quelle als Rampe, ohne Knack.

Eine Spur, deren Fader auf 0 steht, gilt nicht als still, solange einer ihrer Sends noch Pegel hat: ein Pre Fader Send bleibt auch bei Fader 0 hörbar.

### Panorama je Send

`Send::pan` wirkt als **Stereo Balance** auf den Abgriff, nicht als Pan mit gleicher Leistung:

* links `level * min(1, 1 - pan)`, rechts `level * min(1, 1 + pan)`.
* In der Mitte sind beide Faktoren genau `level`: ein Send ohne Panorama klingt bitgleich wie ohne diese Funktion, alle Goldens bleiben.
* Ein Ausschlag dämpft nur die Gegenseite, linear bis 0 bei vollem Ausschlag. Die eigene Seite wird nicht lauter.
* Ein Pan mit gleicher Leistung hätte in der Mitte -3 dB bedeutet und ein Stereo Signal nicht sinnvoll verschoben, der Abgriff hat schon ein Stereobild (Pan der Spur oder die Inserts).
* Pre wie Post Fader: bei einem Post Fader Send kommt die Balance zum Pan der Spur dazu.
* Die Pegel Lane eines Sends ersetzt nur den Pegel, die Balance gilt weiter. Eine Lane für das Send Panorama gibt es nicht.

Jeder Send Platz hat dafür zwei Rampen (links und rechts), eine Änderung knackt nicht.

### Live Werte

Der Pegel (und Mute) eines Sends ändert sich beim Ziehen des Reglers oft. Ein neuer Plan beendet gehaltene Noten, deshalb gibt es einen Live Wert: `PlanTrackValue::SendLevel(slot, level)` und für das Panorama `PlanTrackValue::SendPan(slot, pan)` über den bestehenden Befehl `Command::SetPlanTrack`, derselbe Weg wie Pegel, Pan, Mute und Solo (`plan_live::mix_changes`). `mix_changes` vergleicht die Plan Sends zweier Projekte: unterscheiden sie sich nur in Pegel oder Panorama, ergibt das Werte, bei Ziel, Abgriff, Anlegen oder Entfernen einen neuen Plan (`None`).

Die leeren `apply` und `revert` von `SetSendEdit` und `AddSendTrackEdit` stehen dem nicht im Weg: die Oberfläche meldet jeden Stand des Projekts (`apply_project`), der Song Thread vergleicht ihn mit dem letzten (`SongOwner::next_update`) und baut daraus Plan oder Live Werte, wie bei jedem Mixer Edit.

### Oberfläche

`open_send_menu` kehrte still zurück, wenn die Bounds des Platzes fehlten, das Menü hinter dem "+" ging dann nicht auf. Es fällt jetzt auf die Klickstelle zurück (`sends::menu_anchor`).

## Folgen

* Sends klingen. Der Hall auf einer Send Spur hört, was die Spuren hineinsenden.
* `Plan` wächst um 10 Plätze je Spur (rund 200 Byte bei 64 Spuren mehr im Plan Kopf, nur auf der Sendeseite relevant).
* Die Mischung je Stück kostet je aktivem Send einen Durchlauf über den Block. Sends mit Pegel 0 (Rampe fertig) rechnen nicht.
* Ein neues Golden `plan_sends_into_a_reverb_bus.wav` und Tests in `tests/plan_sends.rs` und `tests/no_alloc.rs` sichern Pegel, Reihenfolge und Echtzeit Verhalten. Alle bestehenden Goldens bleiben bitgleich.

## Offen

1. Panorama je Send (`Send::pan`): erledigt, als Balance (siehe oben).
2. Sends von Bussen (Gruppen mit Hall) sind im Modell und in der Oberfläche in v1 ausgeschlossen. Die Engine könnte sie dank der Kreisprüfung, der Plan Bauer lässt sie nicht durch.
3. Eine Pre Fader Quelle, die stumm ist, sendet nichts (siehe oben). Soll es ein "Pre mit eigenem Mute" geben, braucht es ein weiteres Feld im Modell (Zustimmung beider).
4. Meter der Send Pegel gibt es nicht, nur den Meter des Ziel Busses.
5. Zustimmung von Spur A für die Engine Änderung.
