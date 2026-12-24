# 0063 Sidechain und weitere Ausgänge der Plugins

Status: Umgesetzt in Engine und Host. Ergänzt [0057](0057-plugins-im-song.md). Der Nutzer hat die Umsetzung am 24.12.2026 beauftragt. `model` und `protocol` bleiben unverändert.

## Kontext

Ein Kompressor Plugin soll auf eine andere Spur hören können, ein Drum Plugin seine Teile auf eigene Spuren geben. Bisher blieben Sidechain Eingänge still, und weitere Ausgänge gingen verloren.

## Entscheidung

* Der Plan der Engine nennt beides: `Plan::keys` sagt, auf welche Spur ein Insert Platz hört, `Plan::taps`, auf welcher Spur ein weiterer Ausgang spielt. Die Reihenfolge der Spuren richtet sich danach, was einen Kreis ergäbe, fällt weg.
* Der Schlüssel ist das Signal der Quelle nach ihren Inserts und vor Pegel, Pan, Mute und Solo, aus demselben Block. Nach den Inserts, weil dort auch ein Instrument sitzt. Vor Mute, damit eine stumme Spur den Bass wegdrücken kann.
* Ein weiterer Ausgang landet vor den Inserts der Zielspur und nimmt am Latenzausgleich teil. Der Schlüssel nicht: er kommt so früh oder spät, wie seine Spur es ist.
* Die eingebauten Kompressoren und Gates im Song nehmen denselben Weg.
* Der geteilte Speicher bekommt einen Stereo Eingang für den Sidechain und 15 weitere Stereo Ausgänge.
* VST3 schaltet diese Anschlüsse erst auf Wunsch ein, mit `connect` am Steuerkanal. Manches Plugin hört mit eingeschaltetem Sidechain nur noch auf ihn. Dafür startet es kurz neu.
* Bedient wird der erste Eingang neben dem Haupt Eingang. LV2 kennt keine Anschlüsse aus mehreren Kanälen, je zwei Ausgänge gelten deshalb als einer.

## Folgen

* Fällt ein Block aus, schweigen die weiteren Ausgänge, nur der Haupt Ausgang bekommt das Signal vom Eingang.
* Eine Spur, an der ein Kabel hängt, rechnet auch bei Pegel 0.
* Offen: die Wahl von Quelle und Zielspur im Projekt und in der Oberfläche. Sie braucht neue Felder in `model`.
