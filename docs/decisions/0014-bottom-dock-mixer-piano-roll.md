# 0014 Unteres Dock mit Mixer und Piano Roll

## Kontext

M2 Spur B verlangt Mixer v1 und Piano Roll v1. Die Song Seite besitzt das Projekt (ADR 0010), die Shell die gemeinsame Historie (ADR 0005). Das untere Dock (ADR 0007) zeigte bisher nur einen Platzhalter. Beide Werkzeuge brauchen Platz unter der Zeitleiste, sind aber selten gleichzeitig nötig.

## Entscheidung

* **Reiter im unteren Dock.** `bottom_panel::BottomTab` mit den Reitern Mixer und Piano Roll. Tab oder F9 zeigt den Mixer (Tab seit dem Nachtrag Tab für den Mixer in ADR 0011), F7 die Piano Roll, beide auch über die Palette. Drückt man die Taste des sichtbaren Reiters, blendet sich das Dock aus. Strg+J schaltet das Dock wie bisher. Gezeichnet wird nur der sichtbare Reiter, ein ausgeblendetes Dock zeichnet nichts.
* **Logik und Ansicht getrennt.** `mixer/strip.rs`, `mixer/mod.rs`, `piano_roll/notes.rs` und `piano_roll/geometry.rs` enthalten reine Logik ohne gpui, mit Tests. `MixerView` und `PianoRollView` sind eigenständige gpui Komponenten ohne Historie. Sie wenden eine Änderung lokal sofort an und melden sie als Ereignis (`MixerEvent`, `PianoRollEvent`).
* **Die Shell verdrahtet.** Sie macht aus jedem Ereignis einen Edit (`mixer::wiring::MixerEdit`, `piano_roll::NotesEdit`), wendet ihn über `SongPage::edit_project` an und legt ihn in die Historie. Undo und Redo gehen damit wie bei allen anderen Projektänderungen über die Song Seite.
* **Revisionszähler.** `SongPage::revision` zählt jede Projektänderung. Die Shell beobachtet die Song Seite und gibt dem Mixer nur dann eine Kopie des Projekts, wenn sich die Revision geändert hat, der Piano Roll nur dann, wenn sich Revision, gewählter Clip oder Raster geändert haben. Die Song Seite zeichnet für den Abspielkopf sehr oft neu, eine Kopie bei jedem Bild wäre zu teuer.
* **Mixer Edits.** Fader und Pan melden jede Bewegung. `SetVolumeEdit` und `SetPanEdit` fassen aufeinanderfolgende Schritte derselben Spur über `Edit::merge` zu einem Undo Schritt zusammen. Die Fader Kennlinie ist die vorhandene `Scale::Level` (−inf bis +6 dB, 0 dB bei 0,75). Der Lautstärke Edit klemmt seinen Wert, NaN wird stumm.
* **Piano Roll Edits.** Die Piano Roll zeigt beim Ziehen nur eine lokale Vorschau und meldet beim Loslassen genau einen `NotesEdit`, der die ganze Notenliste des Clips ersetzt. Sie zeigt den in der Zeitleiste gewählten Clip, rastet mit dem Snap der Zeitleiste und der Taktart am Clipanfang. Velocity liegt immer in 1 bis 127, 0 wäre in MIDI Note Off.
* **Keine Änderung an `model` und `protocol`.** Die Edits ändern nur vorhandene Felder (`volume_db`, `pan`, `mute`, `solo`, `ClipContent::Midi::notes`) und erzeugen keine Engine Befehle, wie `TrackFlagEdit`.

## Abgrenzung zu Spur A

* Pegel pro Spur gibt es von der Engine noch nicht. `MixerView::set_levels` erwartet lineare Spitzenwerte (1,0 = 0 dB), die Meter bleiben bis dahin leer.
* Noten erklingen erst, wenn die Engine MIDI Clips spielt. Die Computer Tastatur als Klavier (`keys_piano`) ist deshalb nur Zustand ohne Ausgabe.
* Der Doc Kommentar „nur zur Anzeige“ an `rustdaw_model::Note` bleibt, bis beide Personen über die Änderung an `model` entschieden haben.

## Folgen

* Das untere Dock startet 320 statt 200 Pixel hoch. Der Mixer scrollt senkrecht, wenn das Dock niedriger als ein Kanalzug ist.
* Auswahl und Snap Wechsel lassen die Song Seite neu zeichnen, damit die Shell sie bemerkt.
* Die Auswahl in der Piano Roll läuft über Indizes in die sortierte Notenliste. Ändert sich die Liste von außen (Undo), kann die Auswahl auf andere Noten zeigen.
* Mixer und Piano Roll sind nicht per Screenshot geprüft.

## Nachtrag: Insert Plätze im Mixer

* Jeder Kanalzug zeigt ein Fenster der Insert Plätze, A bis E oder F bis J, mit demselben Umschalter wie die Spurliste (`SlotWindow`). Das Fenster gilt für alle Kanalzüge gemeinsam. Zehn Zeilen machten den Kanalzug im 320 Pixel hohen Dock um rund 110 Pixel höher, deshalb fünf Zeilen mit 16 Pixeln.
* Freie Plätze zeigen ein gedämpftes "+", belegte den Namen des Plugins (gedämpft bei Bypass). Ein Klick öffnet ein kleines Menü an der Klickstelle: bei freiem Platz die eingebauten Effekte (`EFFECTS`), bei belegtem nur "Entfernen". Bypass und Verschieben bleiben der Spurliste vorbehalten. Der Master hat im Modell keine Inserts und bekommt keine Spalte.
* `MixerEvent::Insert { track, slot, choice }` wird in `mixer::wiring` mit `inserts::insert_edit` und `inserts::remove_edit` zum selben `SetSlotEdit` wie auf der Song Seite. Undo und Redo laufen damit gleich. Die Ansicht ändert nichts lokal, die Shell gibt den neuen Stand über die Revision zurück.
* Ab ADR 0017 öffnet ein Linksklick auf einen belegten Platz das Effektfenster, das Menü mit "Entfernen" kommt dann mit Rechtsklick (freie Plätze: beides das Effektmenü). Klang und Parameter gibt es weiter nicht (Spur A).

## Nachtrag: Doppelklick öffnet die Piano Roll

* Ein Doppelklick auf einen MIDI Clip in der Zeitleiste wählt ihn und zeigt die Piano Roll im unteren Dock (`TimelineEvent::OpenClip`, dann `SongEvent::OpenPianoRoll`). `bottom_panel::ensure_tab` blendet das Dock ein und wechselt den Reiter, blendet aber nie aus, anders als `show_tab` bei F7. Die Piano Roll bekommt dabei den Tastaturfokus (`PianoRollView::request_focus`, beim nächsten Zeichnen).
* Ein Doppelklick auf einen Audio Clip bleibt ohne Wirkung. Ein Doppelklick auf freie Fläche einer MIDI Spur legt wie bisher einen Clip an und wählt ihn, öffnet das Dock aber nicht.
* Ist der gewählte Clip gelöscht oder nach Undo verschwunden, liefert `selected_clip` `None` und die Piano Roll zeigt ihren Hinweis für „kein Clip“.

## Nachtrag: Clip Länge in der Piano Roll

* Am Clipende sitzt ein Griff: eine Linie über das ganze Raster und oben ein Streifen (`cliplen::HANDLE_H`) als Anfasser. Ziehen ändert die Länge des offenen Clips, die Vorschau zeigt die neue Länge sofort (das Abdunkeln hinter dem Ende wandert mit). Escape bricht ab und stellt die alte Länge her.
* Die neue Länge rastet relativ zum Clipanfang auf das Raster, wie die Noten. Mindestlänge ist ein Rasterschritt, ohne Raster eine Viertel, nie mehr als die Länge beim Anfassen (`cliplen::min_clip_length`). Die Zeitleiste rastet dagegen absolut und erlaubt ohne Raster einen Tick.
* Beim Loslassen meldet die Ansicht `PianoRollEvent::ClipLength { track, clip, length }`. Die Shell macht daraus mit `timeline::edit::resize_edit` denselben `ReplaceClipEdit` mit `ClipEditKind::Resize` wie beim Ziehen des rechten Clip Rands ("Clip X in der Länge ändern"), ein Undo Schritt.
* Noten hinter dem neuen Ende bleiben erhalten, wie bei der Zeitleiste (Beginn, Offset und Inhalt ändern sich nicht). Sie liegen im abgedunkelten Bereich und zählen nicht, bis der Clip wieder länger wird. "Clip an Noten anpassen" gibt es noch nicht.
* Keine Änderung an `model` und `protocol`. Nicht von Hand geprüft: Zug mit der Maus, Griff bei starkem Zoom.

## Nachtrag: Alt zieht frei

* Alt beim Ziehen schaltet das Raster aus, für Verschieben und Länge einer Note und für den Griff am Clipende. `Grid::for_drag(alt)` liefert dasselbe Raster mit `Snap::Off`, die Taktart bleibt. Die Ansicht liest Alt bei jeder Mausbewegung neu. Noten sind dann Tick genau, die Mindestlänge einer Note ein Tick. Die Clip Länge behält ohne Raster die Mindestlänge einer Viertel (`cliplen::min_clip_length`). Umschalt (Auswahl erweitern) und das Mausrad mit Alt (senkrechter Zoom) bleiben unverändert, Alt war im Zug noch frei. Siehe ADR 0010 zu Strg (Kopieren) und den Fenstermanagern.

## Nachtrag: Kanalzug mit Farbbalken, Umbenennen und Menü

* Der Kanalzug zeigt die Spurfarbe als Balken am oberen Rand (`COLOR_BAR_H`) und darunter den Namen in Textfarbe. Ein langer Name endet mit einer Ellipse und steht beim Überfahren voll in einem Tooltip. Der Master heißt fest "Master" (`menu::strip_title`), hat weder Menü noch Umbenennen noch Farbe.
* Doppelklick auf den Namen öffnet ein Eingabefeld am Ort (`NameInput` der Spurliste). Eingabe übernimmt, Escape bricht ab, ein Klick daneben übernimmt. Wie in der Spurliste gehören dem Feld Leertaste, Undo, Redo, Seitenwechsel, Mixer Kürzel und Palette, solange es läuft, und der Fokus geht danach zurück.
* Rechtsklick auf einen Kanalzug außerhalb der Insert Plätze (die behalten ihr Menü, es entsteht nie beides) öffnet ein Menü: Umbenennen, Farbe (Raster der Palette, Ring an der eigenen Farbe, Punkt an Farben anderer Spuren), Stumm, Solo (mit Häkchen, solange an), Fader zurücksetzen (0 dB), Pan zurücksetzen (Mitte). Einträge, Beschriftung und Ereignisse liegen ohne gpui in `mixer/menu.rs`. Ein Zurücksetzen auf den schon gültigen Wert meldet nichts.
* Alles läuft über die vorhandenen Edits: `MixerEvent::Rename` wird zum `RenameTrackEdit` (`track_ops::rename_edit`, der Shell Eintrag ist `TrackManageEdit::Rename` wie auf der Song Seite), `MixerEvent::Color` zum `SetTrackColorEdit` (`colors::set_color_edit`, eine vergebene Farbe tauscht mit der anderen Spur), Mute, Solo, Fader und Pan zu den bisherigen Edits. `MixerEvent` ist dafür nicht mehr `Copy`.
* Ein Klick auf einen Kanalzug wählt die Spur auf der Song Seite (`MixerEvent::Select`, `SongPage::select_track`), kein Edit.
* Keine Änderung an `model` und `protocol`. Nicht von Hand geprüft: Fokus und Tastatur im Namensfeld, Tooltip, Menü Lage am Fensterrand.

## Nachtrag: Ghost Notes mit Schalter, Quelle und Strg+Klick

* Skalen Hervorhebung, Akkord Stempel und Ghost Notes gab es schon (PR 50). Es fehlten ein Schalter, eine Wahl der Quelle und der Weg von der Ghost Note zu ihrem Clip. Die Logik steht ohne gpui in `piano_roll/ghosts.rs`: `collect` sammelt die Noten der anderen MIDI Clips, die zeitlich mit dem offenen Clip überlappen, mit Spur und Clip ihrer Herkunft (`Ghost`). `to_local` und `to_song` rechnen zwischen Song Ticks und Ticks im Clip, `visible` filtert nach `GhostSettings`, `ghost_at` findet die Ghost Note unter dem Zeiger. Die Regeln zum Beschneiden sind die von PR 50, `wiring::ghost_notes` reicht nur noch an `collect` weiter. `Clip::offset` bleibt wie in der ganzen Piano Roll unbeachtet.
* Die Shell gibt immer alle Ghost Notes an die Ansicht, gefiltert wird dort beim Zeichnen. Schalter und Quelle sind Sitzungszustand der Piano Roll wie die Notennamen, nicht im Projekt. Anfang: an, alle Spuren. So muss die Shell beim Umschalten nichts neu rechnen und `model` bleibt unverändert.
* Der Knopf "Ghost" in der Kopfleiste schaltet ein und aus, solange er an ist, wechselt der Knopf daneben zwischen "Alle Spuren" und "Diese Spur". Dazu kommt der Befehl `view.toggle_ghosts` ("Ghost Notes ein oder aus", Kategorie Ansicht) in Palette und View Menü, mit Strg+Umschalt+G im Shell Kontext wie das Theme. Er wirkt also auch ohne Fokus in der Piano Roll. Die Piano Roll lässt Strg+Umschalt Kombinationen durch, es gibt keinen Zusammenstoß.
* Strg+Klick auf eine sichtbare Ghost Note, wo keine eigene Note liegt, meldet `PianoRollEvent::OpenClip { track, clip }`. Die Shell wählt den Clip mit `SongPage::select_clip` wie ein Klick in der Zeitleiste, die Piano Roll folgt der Auswahl über `sync_piano`. Klick und Doppelklick bleiben unverändert, damit man weiter Noten auf Ghost Notes setzen kann. Strg war beim Klick ins leere Raster noch frei.
* Ghost Notes tragen die Farbe des offenen Clips, nicht die ihrer Spur. Keine Änderung an `model`, `protocol` und `engine`. Nicht von Hand geprüft: Knöpfe in einer schmalen Kopfleiste, Strg+Umschalt+G bei Fokus in Textfeldern, Strg+Klick mit der Maus.

## Nachtrag: Lautstärke Regler im Spurkopf

* Jeder aufgeklappte Spurkopf der Song Seite trägt unter dem Namen einen waagrechten Lautstärke Regler. Er ist der Fader des Mixers quer gelegt: dieselbe Kennlinie (`Scale::Level`, 0 dB bei drei Vierteln der Bahn, -72 dB und darunter stumm), dieselbe Rasterung auf 0,1 dB und derselbe `SetVolumeEdit`. Die Kennlinie des Master Reglers (`chrome::volume`, -60 bis +6 dB) wurde bewusst nicht genommen, sonst stünde derselbe Pegel in Spurkopf und Fader an verschiedenen Stellen.
* Einzige Quelle ist `Track::volume_db` im Projekt der Song Seite. Der Regler liest den Wert bei jedem Zeichnen von dort und hält keinen eigenen, die Seite merkt sich nur den Bezugspunkt eines laufenden Zugs (`SliderState`). Ein Zug am Spurkopf wendet den Edit sofort an, meldet ihn als `SongEvent::Volume` und erhöht die Revision, der Mixer holt den Stand wie bisher über `sync_mixer`. Ein Zug am Fader läuft über `apply_mixer` in dasselbe Projekt, der Spurkopf zeigt ihn beim nächsten Zeichnen. Zur Engine geht der Pegel auf beiden Wegen gleich, über den Song Stand der app (ADR 0019).
* Die Schritte eines Zugs fassen sich in der Historie zu einem Undo Schritt zusammen (`SetVolumeEdit::merge`), auch wenn Spurkopf und Fader sich abwechseln. Ziehen mit Umschalt ist fein wie am Fader, das Mausrad geht in 0,5 dB Schritten und springt zwischen -60 dB und stumm (das Rad gehört über dem Regler ihm, die Liste scrollt dort nicht), Doppelklick setzt auf 0 dB. Beim Überfahren und Ziehen steht der Pegel klein neben dem Namen.
* Eingeklappte Zeilen zeigen keinen Regler. Die Breite folgt der Spalte TRACK (`track_volume::slider_width`), unter 40 Pixeln Bahn verschwindet er, M, S und Rec bleiben unberührt. Bei der kleinsten Spaltenbreite ist das der Fall. Der Regler nimmt keinen Fokus, ein Klick wählt die Spur wie jeder Klick in die Zeile.
* Logik ohne gpui in `song/track_volume.rs`, Ansicht in `song/track_volume_view.rs`. Keine Änderung an `model`, `protocol`, `engine` und `app`. Nicht von Hand geprüft: Lage im Spurkopf, Zug und Feinmodus mit der Maus, Mausrad über dem Regler, Gleichlauf mit dem offenen Mixer.

## Nachtrag: Mixer im Vollbild

* Nach dem Entwurf `docs/design/mixeridee1.png` gibt es einen zweiten Mixer, der den Hauptbereich samt unterem Dock ersetzt. Titel- und Transportleiste bleiben, ebenso linkes und rechtes Dock, falls sie offen sind. Tab öffnet und schließt ihn (`view.mixer_full`, Aktion `ToggleMixerFull`), ebenso der Knopf Mixer rechts neben Browser und Editor, der dann im Akzent gerahmt ist. Bisher schaltete dieser Knopf das untere Dock, das bleibt über F9 (nur noch F9, `view.mixer`) und Strg+J erreichbar. Escape schließt erst ein offenes Menü im Mixer, dann den Mixer. Die Seite darunter bleibt gewählt, Schließen kehrt zu ihr zurück, ein Seitenwechsel schließt den Mixer.
* Oben eine Leiste mit den Reitern Channels, Inserts, Sends und Routing, dem Filter "Output" und der Wahl "Bus". Channels zeigt alles kompakt wie im Entwurf (vier Inserts und "+", zwei Sends und "+", der Rest als "+n"). Inserts zeigt alle zehn Plätze ohne Sends, Sends alle Sends ohne Inserts und hebt die Sends auf den gewählten Bus hervor, Routing zeigt die Sends als Pfeile zu ihrem Ziel. Das ist eine einfache erste Fassung.
* Das Modell kennt keinen Ausgang je Spur, alles geht auf den Master. Das Feld Ausgang im Kanalzug zeigt deshalb fest "Main" und öffnet nichts, der Filter "Output" zeigt für einen Bus die Spuren mit einem Send auf ihn und den Bus selbst. Ein echter Ausgang braucht eine Änderung an `model` und damit beide Personen.
* Je Spur und Bus ein Kanalzug fester Breite (`full::layout::STRIP_W`), die Kanalzüge scrollen waagrecht. Der Master steht fest rechts daneben, damit er bei vielen Spuren sichtbar bleibt. Die Fader Bahn wächst mit der Fensterhöhe (`fader_height`, 120 bis 420 Pixel), darunter scrollt der Bereich senkrecht. Die dB Skala (6 bis -48 und -∞) sitzt auf der Kennlinie des Faders, nicht gleichmäßig verteilt wie im Bild, damit Marke und Griff zusammenpassen. Zu dicht stehende Marken fallen weg.
* Einzige Quelle bleibt das Projekt der Song Seite. Der Vollbild Mixer meldet dieselben `MixerEvent`s wie der untere Mixer, die Shell macht daraus dieselben Edits (Lautstärke und Pan mit Zusammenfassen je Zug, Flags, Inserts). Neu sind `Bypass` (Ring am Insert, `inserts::bypass_edit`), `AddSend` (erster freier Platz, `sends::add_send_edit`), `SendLevel` (Mausrad, nur der Pegel ändert sich, `SetSendEdit::merge` fasst die Geste zusammen) und `RemoveSend`. Spurkopf, unterer Mixer und Vollbild Mixer laufen so gleich, Undo geht über die Song Seite.
* Der Master Fader ist die Master Lautstärke der Transportleiste (`Shell::set_master_db`), kein Projekt Edit. Der Master hat im Modell keine Inserts, kein Mute, Solo oder Aufnahme: der Platz der Inserts zeigt "Keine Inserts", M, S und R stehen gedämpft und ohne Wirkung da. LUFS (I) und True Peak zeigen "—", bis die Engine Lautheit in Echtzeit meldet (`crates/analysis` misst bisher nur offline).
* Logik ohne gpui in `mixer/full/filter.rs`, `layout.rs` und `rows.rs`, Ansicht in `mixer/full/view.rs`. Rechts ist ein Platz für den Kanal Inspektor vorbereitet: `mixer/full/inspector.rs` mit `view` (liefert heute `None`, dann gehört die Breite den Kanalzügen), `INSPECTOR_W` und `InspectorState`. Der Inspektor liest über die öffentlichen Methoden der Ansicht und ändert über `FullMixerView::emit_mixer`.
* Pegel bekommt der Vollbild Mixer nur, solange er offen ist, verdeckte Seiten zeichnen nicht. Liegt der Fokus beim Öffnen in einer verdeckten Seite oder im unteren Dock, geht er an die Shell.
* Nicht umgesetzt: Umbenennen, Farbe und Kontextmenü am Kanalzug (gibt es im unteren Mixer), Clip Anzeige und Peak Zahl, Pre und Post der Sends. Keine Änderung an `model`, `protocol`, `engine` und `app`. Nicht von Hand geprüft: Aussehen gegen den Entwurf, Ziehen von Fader und Pan, Mausrad über Sends und Pan, waagrechtes Scrollen mit dem Mausrad, Fokus und Escape, Gleichlauf mit Spurkopf und unterem Mixer.
