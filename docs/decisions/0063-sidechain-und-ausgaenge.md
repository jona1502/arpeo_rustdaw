# 0063 Sidechain und weitere Ausgänge der Plugins

Status: Umgesetzt in Engine und Host. Ergänzt [0057](0057-plugins-im-song.md). Der Nutzer hat die Umsetzung am 24.12.2026 beauftragt. `model` und `protocol` bleiben unverändert.

## Kontext

Ein Kompressor Plugin soll auf eine andere Spur hören können, ein Drum Plugin seine Teile auf eigene Spuren geben. Bisher blieben Sidechain Eingänge still, und weitere Ausgänge gingen verloren.

## Entscheidung

* Der Plan der Engine nennt beides: `Plan::keys` sagt, auf welche Spur ein Insert Platz hört, `Plan::taps`, auf welcher Spur ein weiterer Ausgang spielt. Die Reihenfolge der Spuren richtet sich danach, was einen Kreis ergäbe, fällt weg.
* Der Schlüssel ist das Signal der Quelle nach ihren Inserts und vor Pegel, Pan, Mute und Solo, aus demselben Block. Nach den Inserts, weil dort auch ein Instrument sitzt. Vor Mute, damit eine stumme Spur den Bass wegdrücken kann.
* Ein weiterer Ausgang landet vor den Inserts der Zielspur und nimmt mit einer eigenen Leitung am Latenzausgleich teil. Es zählt die Latenz bis zu seinem Platz, nicht die der Effekte dahinter. Der Schlüssel auch: im Effekt trifft er auf dieselbe Stelle des Songs. Kommt die Quelle später, wartet die Spur, sonst der Schlüssel. Nur wer sich mit "Live" selbst hört, wartet nicht, dort kommt der Schlüssel entsprechend später.
* Hängt ein Kabel an einer Spur, bekommt ihr Instrument auch stumm seine Noten. Solo auf der Spur eines Plugins gilt auch für die Ziele seiner weiteren Ausgänge, Solo auf einem Ziel macht den Haupt Ausgang nicht hörbar.
* Die eingebauten Kompressoren und Gates im Song nehmen denselben Weg.
* Der geteilte Speicher bekommt einen Stereo Eingang für den Sidechain und 15 weitere Stereo Ausgänge.
* VST3 schaltet diese Anschlüsse erst auf Wunsch ein, mit `connect` am Steuerkanal. Manches Plugin hört mit eingeschaltetem Sidechain nur noch auf ihn. Dafür startet es kurz neu, lehnt es ab, bleibt alles beim Alten.
* Bei LV2 gilt ein Eingang als Sidechain, wenn es die Eigenschaft `isSideChain`, die Gruppe (`sideChainOf`, etwa LSP) oder nur der Name sagt (Calf).
* Bedient wird der erste Eingang neben dem Haupt Eingang. LV2 kennt keine Anschlüsse aus mehreren Kanälen, je zwei Ausgänge gelten deshalb als einer.

## Folgen

* Fällt ein Block aus, schweigen die weiteren Ausgänge, nur der Haupt Ausgang bekommt das Signal vom Eingang.
* Eine Spur, an der ein Kabel hängt, rechnet auch bei Pegel 0.
* Die Wahl von Quelle und Zielspur im Projekt und in der Oberfläche: siehe [0064](0064-kabel-der-plugins-im-projekt.md).
