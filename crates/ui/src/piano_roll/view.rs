//! Die Piano Roll als gpui Ansicht: links die Klaviatur, rechts das Notenraster, unten die
//! Velocity Spur.
//!
//! Die Ansicht kennt weder Historie noch Engine. Sie zeigt die Noten eines MIDI Clips, bearbeitet
//! sie lokal und meldet jede abgeschlossene Änderung als [`PianoRollEvent::Notes`]. Der Besitzer
//! macht daraus ein [`super::NotesEdit`], wendet es an und gibt den Clip mit
//! [`PianoRollView::set_clip`] zurück, das die lokale Kopie überschreibt. Beim Ziehen (Verschieben,
//! Länge, Velocity) ändert sich nur die lokale Vorschau, gemeldet wird einmal beim Loslassen.
//!
//! Bedienung: Doppelklick auf eine leere Stelle setzt eine Note, bei gewähltem Stempel einen
//! ganzen Akkord (alle Akkordarten der Theorie oder der leitereigene Akkord der angeklickten
//! Stufe, [`super::stamp`]). Ziehen im leeren Raster spannt ein Gummiband auf, Umschalt fügt die
//! Treffer zur Auswahl hinzu, Umschalt+Klick auf eine Note schaltet sie um, ein Doppelklick auf
//! eine Taste der Klaviatur wählt alle Noten dieser Tonhöhe ([`super::selection`]). Der Längenzug
//! am Rand einer gewählten Note ändert alle gewählten Noten um dieselbe Differenz. Die Skalen
//! Sperre (Knopf "Sperre", Logik in [`super::lock`]) rastet neu gesetzte, verschobene und mit den
//! Pfeilen transponierte Noten auf die Skala ein, Noten außerhalb tragen einen Streifen, und
//! "An Skala anpassen" (Knopf und Befehl) rastet die Auswahl ein. Die Kopfleiste schaltet
//! Grundton, Skala und Stempel per Klick weiter. Ghost
//! Notes anderer Clips ([`PianoRollView::set_ghost_notes`]) liegen blass unter den Noten und
//! lassen sich nicht bearbeiten. Der Knopf "Ghost" (und der Befehl Strg+Umschalt+G) schaltet
//! sie ein oder aus, der Knopf daneben wählt die Quelle, alle Spuren oder nur die eigene (Logik
//! in [`super::ghosts`]). Strg+Klick auf eine Ghost Note meldet [`PianoRollEvent::OpenClip`],
//! der Besitzer öffnet dann ihren Clip. Klick wählt (Umschalt fügt zur
//! Auswahl hinzu), Ziehen am Körper verschiebt, Ziehen am rechten Rand ändert die Länge, beides
//! gerastet. Alt beim Ziehen schaltet das Raster aus (Tick genau, [`super::notes::Grid::for_drag`]). Der Griff oben am Clipende (Streifen im Raster) ändert
//! die Länge des Clips, gerastet, mindestens ein Rasterschritt ([`super::cliplen`], Meldung
//! [`PianoRollEvent::ClipLength`]). Entf und
//! Rücktaste löschen die Auswahl, `q` quantisiert sie, Escape bricht ein Ziehen ab.
//! Strg+Q (oder Umschalt+Q, nicht bei Schritteingabe und Tastaturklavier) und der Knopf
//! "Quantisieren…" öffnen den Quantisier Dialog (Raster, Stärke, Swing, Anfänge, Enden), der
//! Knopf "Humanisieren…" den zum Humanisieren, Strg+L und "Legato…" den für Legato und Längen
//! auf Rasterlänge. "Arp…" macht aus Akkorden ein Arpeggio (Muster, Rate, Gate, Oktaven),
//! "Strum…" fächert Akkorde auf (Richtung, Versatz in ms über die Tempo Karte oder in Ticks,
//! Velocity pro Note). Ein Rechtsklick auf eine Note öffnet das Menü zum Zerteilen in 2, 3, 4, 6
//! oder 8 gleiche Teile (Alt mit der Ziffer, Logik in [`super::tools::split`]). Jeder Dialog gilt für die Auswahl, ohne Auswahl für alle Noten, und ist
//! ein Undo Schritt (Logik in [`super::tools`], Verdrahtung in `tools`). In der Velocity Spur
//! zieht Alt eine Linie, die Noten darunter folgen ihr, und ein Rechtsklick öffnet das Menü
//! mit Skalieren, Festsetzen, Crescendo und Decrescendo. Mit Fokus
//! gilt außerdem (Logik in [`super::clipboard`]): Strg+A wählt alle Noten, Strg+C kopiert die
//! Auswahl in eine interne Zwischenablage, Strg+X schneidet sie aus, Strg+V fügt sie ein
//! (bei der Schritteingabe am Cursor, sonst hinter dem zuletzt kopierten oder eingefügten Block,
//! aufs Raster gerastet), Strg+D dupliziert die Auswahl
//! direkt hinter sich. Reichen gesetzte, eingefügte, duplizierte oder gezogene Noten über das
//! Clipende, wächst der Clip bis zum Ende ihres Takts mit, höchstens bis zum nächsten Clip der Spur
//! (Logik in [`super::cliplen`]). Was dort nicht passt, meldet [`PianoRollEvent::Hint`]. Ohne Schritteingabe verschieben die Pfeile die Auswahl: hoch und runter
//! um einen Halbton (mit Umschalt eine Oktave), links und rechts um einen Rasterschritt. Jede
//! dieser Änderungen ist ein Undo Schritt. Strg+Z und Strg+Y behandelt die Ansicht nicht, sie
//! erreichen den globalen Undo. In der
//! Velocity Spur setzt senkrechtes Ziehen die Velocity. Das Mausrad scrollt senkrecht, Umschalt
//! mit Rad waagerecht, Strg mit Rad zoomt waagerecht, Alt mit Rad (oder Strg+Umschalt mit Rad) zoomt senkrecht
//! ([`super::geometry::ROW_H_MIN`] bis [`super::geometry::ROW_H_MAX`] Pixel pro Taste) und hält
//! die Taste unter dem Zeiger fest. Die Taste `f` zoomt auf die Noten des Clips (ohne Noten
//! auf den ganzen Clip um C4), nur außerhalb der Schritteingabe, `f` ist keine Klaviertaste.
//!
//! Über dem Raster liegt das Lineal mit den Takten des Songs ([`super::ruler`]), ein Klick setzt den
//! Abspielkopf aufs Raster (mit Alt genau). Der Kopf steht in Lineal, Raster und Velocity Spur, mit
//! "Mitlaufen" folgt ihm der Ausschnitt wie in der Zeitleiste.
//!
//! "Noten anhören" (Vorgabe an) spielt die Tasten der Klaviatur links sowie gesetzte und
//! verschobene Noten kurz über das Instrument der Spur, auch im Stillstand
//! ([`super::audition`]).
//!
//! Lesbarkeit: In jeder Note, die breit und hoch genug ist, steht ihr Name (Knopf "Namen" in
//! der Kopfleiste, Anfang an, nur Sitzungszustand). Lautere Noten sind kräftiger gefärbt, leise
//! blasser ([`super::look::velocity_strength`]). Über einer Note zeigt die rechte Seite der
//! Zeile über der Velocity Spur Name und Velocity, zum Beispiel "C4 · Velocity 100". Die Logik steht in [`super::look`].
//!
//! Der Knopf "Eingabe" schaltet die Schritteingabe ein: die Tasten des Tastaturklaviers setzen
//! Noten an den Schrittcursor (siehe [`super::step_input`]), Pfeil hoch und runter wechseln die
//! Oktave, Pfeil links, rechts und Rücktaste bewegen den Cursor, ein Klick auf eine leere Stelle
//! setzt ihn. `q` ist dann eine Note und quantisiert nicht.
//!
//! Der Knopf "Tastatur" (Strg+K) schaltet das Tastaturklavier ein: die Tasten der Schritteingabe
//! (gleiche Belegung, QWERTZ) leuchten auf der Klaviatur links auf, solange sie gehalten werden.
//! Pfeil hoch und runter wechseln die Oktave, Bild hoch und runter die Velocity. Es klingt
//! über das Instrument der Spur (ADR 0045). Läuft die Wiedergabe und ist der
//! Aufnahmeknopf der Transportleiste scharf, schreiben Tastendruck und Loslassen Noten an die
//! Position des Abspielkopfs in den offenen Clip (optional mit gerastetem Beginn, Knopf
//! "Quantisieren"). Noten außerhalb des Clips fallen weg, die Zeile über der Velocity Spur weist darauf hin. Ein
//! Durchlauf bis Stop oder Ausschalten ist ein Undo Schritt (siehe [`super::typing`]). Das
//! Tastaturklavier und die Schritteingabe schließen sich aus.
//!
//! # Aufbau
//!
//! Diese Datei hält den Zustand, die öffentliche Schnittstelle und `Render`. Die Untermodule
//! trennen die Zuständigkeiten: `mouse` (Klicken, Ziehen, Rad), `keys` (Tastatur und
//! Schritteingabe), `drag` (Zustand eines Zugs), `audition` (Noten anhören), `playhead` (Lineal, Abspielkopf, Mitlaufen), `header` (Kopfleiste), `tools` (Dialoge und
//! Menü der Werkzeuge), `paint` (Zeichnen).
//!
//! # Leistung
//!
//! Pro Bild klont die Ansicht die Notenliste und die Auswahl für den Zeichner. Gezeichnet werden
//! nur sichtbare Zeilen, Linien und Noten.

mod audition;
mod drag;
mod header;
mod keys;
mod lanes;
mod mouse;
mod paint;
mod playhead;
mod scale_lock;
mod tools;
mod typing;
#[cfg(test)]
mod typing_tests;

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    Bounds, Context, EventEmitter, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, ScrollEvent, SharedString, Styled, Subscription, Window,
    canvas, div, px,
};
use rustdaw_model::{Clip, ClipContent, ClipId, Note, Rgb, TempoMap, Tick, TimeSig, TrackId};

use self::drag::{Drag, DragKind, Pointer};
use super::NotesEdit;
use super::audition::{Audition, Tone};
use super::clipboard::Board;
use super::cliplen::{grown_length, over_limit, pushed_back, room_hint};
use super::geometry::{
    KEYS_W, ROW_H, clamp_scroll_y, fit_to_notes, indices_of, initial_scroll_y, split_rows,
    y_to_pitch_clamped, y_to_velocity,
};
use super::ghosts::{Ghost, GhostSettings, visible};
use super::notes::{Grid, sort_notes};
use super::ruler::{RULER_H, bar_phase, clip_position};
use super::scale::ScaleSetting;
use super::selection::{Band, NoteRect};
use super::stamp::Stamp;
use super::step_input::StepInput;
use super::tools::dialog::{ToolKind, ToolSettings};
use super::typing::RecordSession;
use crate::design::FONT_LABEL;
use crate::keys_piano::KeysPiano;
use crate::theme::{Color, Theme};
use crate::timeline::follow::Follow;
use crate::timeline::viewport::{Snap, Viewport};

/// Hinweis, solange kein MIDI Clip gezeigt wird.
const HINT: &str = "MIDI Clip wählen";
/// Name des Tastaturkontexts der Piano Roll.
pub const KEY_CONTEXT: &str = "PianoRoll";
/// Anfangsmaßstab, bis die Breite bekannt ist (Pixel pro Tick).
const INITIAL_PX_PER_TICK: f64 = 0.05;

/// Ereignis der Piano Roll an ihren Besitzer.
#[derive(Clone, Debug, PartialEq)]
pub enum PianoRollEvent {
    /// Eine Taste des Tastaturklaviers wurde gedrückt (`velocity` > 0) oder losgelassen (0).
    /// Der Besitzer führt damit den Ring für "MIDI erfassen" (ADR 0044).
    LiveNote {
        /// MIDI Tonhöhe.
        pitch: u8,
        /// Anschlagstärke, 0 beim Loslassen.
        velocity: u8,
    },
    /// Das Tastaturklavier hat aufgehört (aus, Fokus weg, anderer Clip): alle Stimmen der Spur
    /// sollen ausklingen, auch wenn ein Loslassen unterwegs verloren ging (ADR 0045).
    LiveStop,
    /// Die Noten eines Clips haben sich geändert. Die Ansicht zeigt `after` schon. Der Besitzer
    /// legt ein [`NotesEdit`] mit diesen Feldern in die Historie.
    Notes {
        /// Spur des Clips.
        track: TrackId,
        /// Der Clip.
        clip: ClipId,
        /// Noten vor der Änderung.
        before: Vec<Note>,
        /// Noten nach der Änderung.
        after: Vec<Note>,
        /// Alte und neue Länge des Clips, wenn er für die Noten gewachsen ist.
        lengths: Option<(Tick, Tick)>,
        /// Deutsches Label, eine der Konstanten von [`NotesEdit`].
        label: &'static str,
    },
    /// Der Clip soll eine andere Länge haben (Zug am Griff am Clipende). Die Ansicht zeigt die
    /// neue Länge schon. Der Besitzer macht daraus denselben Edit wie die Zeitleiste beim Ziehen
    /// des rechten Clip Rands. Die Noten bleiben unverändert.
    ClipLength {
        /// Spur des Clips.
        track: TrackId,
        /// Der Clip.
        clip: ClipId,
        /// Neue Länge, aufs Raster gerastet.
        length: Tick,
    },
    /// Töne zum Anhören einer Note (Klaviatur, gesetzte und gezogene Noten), nur für das
    /// Instrument der Spur, nicht für "MIDI erfassen".
    Audition(Vec<Tone>),
    /// Der Schalter "Noten anhören" steht nun so.
    AuditionChanged(bool),
    /// Klick ins Lineal: der Abspielkopf soll an diese Stelle des Songs.
    Seek(Tick),
    /// Der Schalter "Mitlaufen": er gilt auch für die Zeitleiste.
    ToggleFollow,
    /// Ein Hinweis für die Statusleiste.
    Hint(String),
    /// Strg+Klick auf eine Ghost Note: die Piano Roll soll ihren Clip zeigen. Der Besitzer
    /// wählt ihn wie die Zeitleiste und gibt ihn mit [`PianoRollView::set_clip`] zurück.
    OpenClip {
        /// Spur des Clips der Ghost Note.
        track: TrackId,
        /// Der Clip der Ghost Note.
        clip: ClipId,
    },
}

/// Der geöffnete MIDI Clip.
struct Open {
    track: TrackId,
    clip: ClipId,
    /// Beginn des Clips im Song, daraus folgen die Ticks im Clip bei der Aufnahme.
    start: Tick,
    length: Tick,
    /// Beginn des nächsten Clips der Spur ab dem Clipanfang, so weit kann der Clip wachsen.
    limit: Option<Tick>,
    color: Option<Rgb>,
    /// Aktuelle Noten, sortiert. Während eines Zugs die Vorschau.
    notes: Vec<Note>,
}

impl Open {
    /// Bis hierhin kann der Clip wachsen.
    fn room(&self) -> Tick {
        self.limit.unwrap_or(Tick(u64::MAX)).max(self.length)
    }
}

/// Ein laufendes Gummiband mit dem letzten Zeigerstand und der Auswahl davor.
struct BandDrag {
    band: Band,
    at: (Tick, u8),
    previous: Vec<usize>,
}

impl BandDrag {
    /// Das Rechteck des Bands bis zum letzten Zeigerstand.
    fn rect(&self) -> NoteRect {
        self.band.rect(self.at)
    }
}

/// Aufteilung der Fläche der Ansicht.
#[derive(Clone, Copy, Debug)]
struct Layout {
    grid_w: f32,
    grid_h: f32,
    /// Oberkante der Velocity Spur, unter der Titelzeile.
    lane_top: f32,
    lane_h: f32,
}

/// Stand des Transports, wie ihn der Besitzer meldet ([`PianoRollView::set_transport`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct TransportInfo {
    playing: bool,
    armed: bool,
    playhead: Tick,
}

/// Die Piano Roll als gpui Ansicht.
pub struct PianoRollView {
    open: Option<Open>,
    /// Gewählte Noten als Indizes in `open.notes`, aufsteigend.
    selected: Vec<usize>,
    viewport: Viewport,
    scroll_y: f32,
    /// Höhe einer Tastenzeile in Pixel, per Alt+Rad oder Strg+Umschalt+Rad zoombar.
    row_h: f32,
    /// Ob Zoom und Scroll beim nächsten bekannten Maß auf den Clip gesetzt werden.
    pending_fit: bool,
    theme: Theme,
    grid: Grid,
    /// Grundton und Skala für die Zeilen Hervorhebung.
    scale: ScaleSetting,
    /// Noten anderer Clips mit Herkunft, blass hinter den echten Noten, nicht bearbeitbar.
    ghosts: Vec<Ghost>,
    /// Schalter und Quelle der Ghost Notes. Nur Sitzungszustand, Anfang: an, alle Spuren.
    ghost: GhostSettings,
    /// Akkord Stempel: ist er nicht aus, setzt der Doppelklick den Akkord.
    stamp: Stamp,
    /// Skalen Sperre: neue, verschobene und angepasste Noten rasten auf die Skala der
    /// Hervorhebung ein, Noten außerhalb tragen eine Markierung. Nur Sitzungszustand.
    scale_lock: bool,
    track_color: Option<Rgb>,
    /// Name der Spur und ihres Instruments, stehen links in der Kopfleiste.
    title: Option<(SharedString, SharedString)>,
    /// Länge, mit der eine neue Note entsteht: die zuletzt eingestellte.
    last_length: Option<Tick>,
    drag: Option<Drag>,
    /// Laufendes Gummiband im leeren Raster: das Band, der letzte Zeigerstand und die Auswahl
    /// davor (für Escape).
    band: Option<BandDrag>,
    /// Letzter Zeigerstand des laufenden Zugs, für die Vorschaulinie der Alt Velocity Linie.
    drag_pointer: Option<Pointer>,
    /// Zug am Griff am Clipende: die Länge beim Anfassen. Die Vorschau steht in `open.length`.
    clip_drag: Option<Tick>,
    hover_edge: bool,
    /// Index der Note unter dem Zeiger, für den Hover Text der Kopfleiste.
    hover_note: Option<usize>,
    /// Ob die Notennamen auf den Noten stehen. Nur Sitzungszustand, Anfang: an.
    show_names: bool,
    /// Fokus der Ansicht, legt die erste Darstellung an (`new` hat kein `cx`).
    focus: Option<FocusHandle>,
    /// Die Ansicht soll beim nächsten Zeichnen den Fokus nehmen.
    focus_pending: bool,
    /// Hört auf den Fokusverlust der Ansicht, lässt dann alle Tasten der Schritteingabe los.
    blur: Option<Subscription>,
    /// Ob die Schritteingabe mit der Computer Tastatur an ist.
    step_mode: bool,
    /// Cursor und gehaltene Tasten der Schritteingabe.
    step: StepInput,
    /// Ob das Tastaturklavier an ist: Tasten zeigen sich auf der Klaviatur und werden bei
    /// laufender Aufnahme in den Clip geschrieben. Schließt die Schritteingabe aus.
    typing_mode: bool,
    /// Belegung, Oktave, Velocity und gehaltene Tasten des Tastaturklaviers.
    typing: KeysPiano,
    /// Ob beim Aufnehmen nur der Beginn der Noten aufs Raster gerastet wird.
    typing_quantize: bool,
    /// Der laufende Aufnahmedurchlauf, ein Undo Schritt.
    record: Option<RecordSession>,
    /// Die Position steht trotz Play (Vorzähler), und ob sie seit dem letzten Takt losging.
    position_held: bool,
    held_into_start: bool,
    /// Letzte Position im Clip während des Durchlaufs, Ende für gehaltene Noten bei Stop.
    record_at: Tick,
    /// Transportstand vom Besitzer.
    transport: TransportInfo,
    /// Interne Zwischenablage von Strg+C und Strg+X, bleibt über Clipwechsel erhalten.
    board: Option<Board>,
    /// Wo Strg+V ohne Schritteingabe einfügt: hinter dem zuletzt kopierten oder eingefügten Block.
    paste_at: Tick,
    /// Einstellungen der Werkzeug Dialoge, bleiben über das Schließen hinaus stehen.
    tools: ToolSettings,
    /// Der offene Werkzeug Dialog.
    tool_open: Option<ToolKind>,
    /// Fensterposition des offenen Kontextmenüs der Velocity Spur.
    lane_menu: Option<Point<Pixels>>,
    /// Fensterposition des offenen Kontextmenüs der gewählten Noten.
    note_menu: Option<Point<Pixels>>,
    /// Schalter "Noten anhören", der Besitzer merkt ihn sich.
    audition_on: bool,
    /// Was gerade zum Anhören klingt.
    audition: Audition,
    /// Die Maus wurde auf der Klaviatur gedrückt und streicht über ihre Tasten.
    key_drag: bool,
    /// Mitlaufen mit dem Abspielkopf nach den Regeln der Zeitleiste.
    follow: Follow,
    /// Tempo Karte des Projekts, für das Lineal, das Raster und Strum.
    tempo: TempoMap,
    bounds: Rc<Cell<Bounds<Pixels>>>,
}

impl EventEmitter<PianoRollEvent> for PianoRollView {}

impl PianoRollView {
    /// Legt eine leere Ansicht an, sie zeigt den Hinweis, bis [`PianoRollView::set_clip`] einen
    /// MIDI Clip bekommt. Raster 1/16 in 4/4.
    pub fn new(theme: Theme) -> Self {
        Self {
            open: None,
            selected: Vec::new(),
            viewport: Viewport::new(0.0, INITIAL_PX_PER_TICK),
            scroll_y: 0.0,
            row_h: ROW_H,
            pending_fit: false,
            theme,
            grid: Grid {
                snap: Snap::Div(16),
                meter: TimeSig::COMMON,
                phase: Tick::ZERO,
            },
            scale: ScaleSetting::default(),
            stamp: Stamp::Off,
            scale_lock: false,
            ghosts: Vec::new(),
            ghost: GhostSettings::default(),
            track_color: None,
            title: None,
            last_length: None,
            drag: None,
            band: None,
            drag_pointer: None,
            clip_drag: None,
            hover_edge: false,
            hover_note: None,
            show_names: true,
            focus: None,
            focus_pending: false,
            blur: None,
            step_mode: false,
            step: StepInput::new(),
            typing_mode: false,
            typing: KeysPiano::new(),
            typing_quantize: false,
            record: None,
            position_held: false,
            held_into_start: false,
            record_at: Tick::ZERO,
            transport: TransportInfo::default(),
            board: None,
            paste_at: Tick::ZERO,
            tools: ToolSettings::default(),
            tool_open: None,
            lane_menu: None,
            note_menu: None,
            audition_on: true,
            audition: Audition::default(),
            key_drag: false,
            follow: Follow::new(),
            tempo: TempoMap::default(),
            bounds: Rc::new(Cell::new(Bounds::default())),
        }
    }

    /// Zeigt den Clip, `None` und Audio Clips zeigen den Hinweis. Die lokalen Noten werden
    /// überschrieben, ein laufender Zug bricht ab, nur eine gerade gesetzte Note bleibt. Bleibt der Clip derselbe (nach einem Edit oder
    /// Undo), bleiben Ausschnitt und Auswahl, sonst fügt sich die Ansicht auf den Clip ein und
    /// scrollt auf die Noten (ohne Noten auf C4). Meldet kein Ereignis.
    pub fn set_clip(&mut self, clip: Option<(TrackId, Clip)>, cx: &mut Context<Self>) {
        self.band = None;
        self.clip_drag = None;
        self.hover_note = None;
        let mut midi = clip.and_then(|(track, clip)| match clip.content {
            ClipContent::Midi { mut notes } => {
                sort_notes(&mut notes);
                Some(Open {
                    track,
                    clip: clip.id,
                    start: clip.start,
                    length: clip.length,
                    limit: None,
                    color: clip.color,
                    notes,
                })
            }
            ClipContent::Audio { .. } => None,
        });
        let same = matches!((&self.open, &midi), (Some(a), Some(b)) if a.track == b.track && a.clip == b.clip);
        // Eine gerade gesetzte Note ist noch nicht gemeldet: im selben Clip bleibt sie in der Hand,
        // sonst kommt sie jetzt in ihren alten Clip.
        let creating = self.drag.as_ref().is_some_and(|d| d.created.is_some());
        let held = if creating && same {
            self.drag.take()
        } else {
            if creating {
                self.finish_drag(cx);
            }
            self.drag = None;
            None
        };
        let shown = self.open.as_ref().map_or_else(Vec::new, |open| {
            let chosen = self.selected.iter();
            chosen.filter_map(|i| open.notes.get(*i).copied()).collect()
        });
        if !same {
            // Der Durchlauf gehört zum alten Clip und endet mit ihm.
            self.finish_recording(cx);
        }
        if same {
            // Während der Aufnahme zeigt die Ansicht die Vorschau, nicht den Stand des Projekts.
            if let (Some(old), Some(new), true) = (&self.open, midi.as_mut(), self.record.is_some())
            {
                new.notes = old.notes.clone();
            }
            let len = midi.as_ref().map_or(0, |o| o.notes.len());
            self.selected.retain(|i| *i < len);
        } else {
            self.selected.clear();
            self.pending_fit = midi.is_some();
            // Anderer oder geschlossener Clip: Tasten loslassen, Cursor an den Clipanfang.
            self.step.reset();
            self.release_typing(cx);
            self.stop_audition(cx);
        }
        if let Some((drag, open)) = held.zip(midi.as_mut()) {
            self.drag = Some(drag.rebased(&open.notes));
            open.notes.extend_from_slice(&shown);
            sort_notes(&mut open.notes);
            self.selected = indices_of(&open.notes, &shown);
        }
        self.open = midi;
        if let Some(open) = &self.open {
            self.grid.phase = bar_phase(&self.tempo, open.start);
        }
        cx.notify();
    }

    /// Wie lang der offene Clip höchstens werden kann, siehe [`super::wiring::clip_limit`]. Gilt bis
    /// zum nächsten [`PianoRollView::set_clip`].
    pub fn set_limit(&mut self, limit: Option<Tick>) {
        if let Some(open) = self.open.as_mut() {
            open.limit = limit;
        }
    }

    /// Setzt die Ghost Notes: Noten anderer Clips mit Anfängen relativ zum Clipanfang und ihrer
    /// Herkunft, wie sie [`super::ghosts::collect`] liefert. Sie erscheinen als blasse Umrisse
    /// unter den echten Noten, gefiltert nach Schalter und Quelle der Kopfleiste, und lassen
    /// sich nicht bearbeiten. [`PianoRollView::set_clip`] lässt sie stehen, der Besitzer setzt
    /// sie bei jedem Clipwechsel neu (leer löscht sie).
    pub fn set_ghost_notes(&mut self, ghosts: Vec<Ghost>, cx: &mut Context<Self>) {
        self.ghosts = ghosts;
        cx.notify();
    }

    /// Schaltet die Ghost Notes ein oder aus (Knopf "Ghost", Befehl Strg+Umschalt+G).
    pub fn toggle_ghosts(&mut self, cx: &mut Context<Self>) {
        self.ghost = self.ghost.toggled();
        cx.notify();
    }

    /// Die Ghost Notes, die nach Schalter und Quelle zu sehen sind.
    fn visible_ghosts(&self) -> Vec<Ghost> {
        self.open.as_ref().map_or_else(Vec::new, |open| {
            visible(&self.ghosts, self.ghost, open.track)
        })
    }

    /// Spur und Instrument für die Kopfleiste, siehe [`super::wiring::track_title`].
    pub fn set_title(&mut self, title: Option<(String, String)>) {
        self.title = title.map(|(track, instrument)| (track.into(), instrument.into()));
    }

    /// Farbe der Spur für die Noten. Hat der Clip eine eigene Farbe, gilt diese, ohne beide der
    /// Akzent des Themes.
    pub fn set_track_color(&mut self, color: Option<Rgb>, cx: &mut Context<Self>) {
        self.track_color = color;
        cx.notify();
    }

    /// Setzt das Raster: Stufe zum Einrasten und Taktart für die Linien.
    pub fn set_grid(&mut self, snap: Snap, meter: TimeSig, cx: &mut Context<Self>) {
        self.grid = Grid {
            snap,
            meter,
            phase: self.grid.phase,
        };
        cx.notify();
    }

    /// Setzt die Tempo Karte des Projekts: ihre Takte zeigt das Lineal, und Strum rechnet mit ihr
    /// Millisekunden in Ticks um. Vor [`PianoRollView::set_clip`] aufrufen.
    pub fn set_tempo_map(&mut self, tempo: &TempoMap) {
        if self.tempo != *tempo {
            self.tempo = tempo.clone();
        }
    }

    /// Wechselt das Theme und zeichnet neu.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    /// Die Spur des geöffneten Clips, das Ziel der Live Noten des Tastaturklaviers (ADR 0045).
    pub fn open_track(&self) -> Option<TrackId> {
        self.open.as_ref().map(|open| open.track)
    }

    /// Nimmt beim nächsten Zeichnen den Tastaturfokus, auch wenn die Ansicht erst dann sichtbar wird.
    pub fn request_focus(&mut self, cx: &mut Context<Self>) {
        self.focus_pending = true;
        cx.notify();
    }

    /// Ob der Fokus in der Piano Roll liegt.
    pub fn has_focus(&self, window: &Window, cx: &gpui::App) -> bool {
        self.focus
            .as_ref()
            .is_some_and(|focus| focus.contains_focused(window, cx))
    }

    fn focus_handle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> FocusHandle {
        if let Some(handle) = &self.focus {
            return handle.clone();
        }
        let handle = cx.focus_handle();
        // Fokusverlust: gehaltene Tasten loslassen, sonst blieben sie hängen.
        self.blur = Some(cx.on_blur(&handle, window, |this, _, cx| {
            this.step.release_keys();
            this.release_typing(cx);
            this.stop_audition(cx);
        }));
        self.focus = Some(handle.clone());
        handle
    }

    /// Aufteilung nach der Fläche des letzten Bilds, `None` solange sie unbekannt ist.
    fn layout(&self) -> Option<Layout> {
        let b = self.bounds.get();
        let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
        let (grid_h, tabs_h, lane_h) = split_rows(h);
        let grid_w = (w - KEYS_W).max(0.0);
        (grid_w > 0.0 && grid_h > 0.0).then_some(Layout {
            grid_w,
            grid_h,
            lane_top: grid_h + tabs_h,
            lane_h,
        })
    }

    /// Übernimmt Breite und Höhe des letzten Bilds: Viewport Breite, Scroll Grenzen und, einmal
    /// nach dem Öffnen, Zoom und Scroll auf den Clip.
    fn sync(&mut self) {
        let Some(layout) = self.layout() else {
            return;
        };
        self.viewport.set_width_px(f64::from(layout.grid_w));
        if let (true, Some(open)) = (self.pending_fit, &self.open) {
            self.pending_fit = false;
            self.viewport.zoom_to_fit(Tick::ZERO..open.length);
            self.scroll_y = initial_scroll_y(&open.notes, self.row_h, layout.grid_h);
        }
        self.scroll_y = clamp_scroll_y(self.scroll_y, self.row_h, layout.grid_h);
    }

    /// "Auf Noten zoomen": passt Zoom und Ausschnitt waagerecht und senkrecht an die Noten des
    /// offenen Clips an, ohne Noten an den ganzen Clip um C4.
    fn fit_to_notes(&mut self) {
        let Some(layout) = self.layout() else {
            return;
        };
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let fit = fit_to_notes(&open.notes, open.length, layout.grid_h);
        self.viewport.zoom_to_fit(fit.range);
        self.row_h = fit.row_h;
        self.scroll_y = fit.scroll_y;
    }

    /// War das alte Ende des Clips im Bild, zeigt die Ansicht nach dem Wachsen auch das neue.
    fn show_growth(&mut self, old: Tick, new: Tick) {
        let width = self.viewport.width_px();
        let from = self.viewport.visible_range().start;
        if self.viewport.tick_to_x(old) <= width + 1.0 && self.viewport.tick_to_x(new) > width {
            self.viewport.zoom_to_fit(from.min(new)..new);
        }
    }

    /// Zoomt so, dass die Ansicht vom Clipanfang bis `end` reicht.
    #[cfg(test)]
    pub(crate) fn show_ticks(&mut self, end: Tick, cx: &mut Context<Self>) {
        self.sync();
        self.viewport.zoom_to_fit(Tick::ZERO..end);
        cx.notify();
    }

    /// Wählt alle Noten, auch die hinter dem Clipende.
    #[cfg(test)]
    pub(crate) fn select_every_note(&mut self) {
        self.selected = (0..self.open.as_ref().map_or(0, |o| o.notes.len())).collect();
    }

    /// Fensterpunkt einer Stelle im Notenraster: Tick im Clip und Mitte der Zeile von `pitch`.
    #[cfg(test)]
    pub(crate) fn spot(&self, tick: Tick, pitch: u8) -> Point<Pixels> {
        let origin = self.bounds.get().origin;
        let y = super::geometry::pitch_top(pitch, self.row_h, self.scroll_y) + self.row_h / 2.0;
        let x = self.viewport.tick_to_x(tick) as f32;
        gpui::point(origin.x + px(KEYS_W + x), origin.y + px(y))
    }

    /// Position eines Fensterpunkts in der Ansicht.
    fn local(&self, position: Point<Pixels>) -> (f32, f32) {
        let origin = self.bounds.get().origin;
        (
            (position.x - origin.x).as_f32(),
            (position.y - origin.y).as_f32(),
        )
    }

    fn pointer(&self, position: Point<Pixels>, layout: Layout) -> Pointer {
        let (x, y) = self.local(position);
        Pointer {
            tick: self.viewport.x_to_tick_f64(f64::from(x - KEYS_W)),
            pitch: y_to_pitch_clamped(y, self.row_h, self.scroll_y),
            velocity: y_to_velocity(y - layout.lane_top, layout.lane_h),
        }
    }

    /// Wie [`PianoRollView::commit`], und der Clip wächst, bis die neuen und die nach hinten
    /// gerückten Noten hineinpassen (siehe [`pushed_back`] und [`grown_length`]). Reichen sie in den nächsten Clip, sagt es ein Hinweis.
    fn commit_growing(
        &mut self,
        before: Vec<Note>,
        after: Vec<Note>,
        selected: Vec<usize>,
        label: &'static str,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.open.as_ref().filter(|_| before != after) else {
            return self.commit(before, after, selected, label, cx);
        };
        let fresh = pushed_back(&before, &after);
        let end = fresh.iter().map(|n| n.start.saturating_add(n.length)).max();
        let old = open.length;
        let new = end.map_or(old, |end| {
            grown_length(old, end, open.limit, self.grid.phase, self.grid.meter)
        });
        self.hint_over_limit(&fresh, cx);
        let lengths = (new != old).then_some((old, new));
        self.commit_with(before, after, selected, lengths, label, cx);
    }

    /// Meldet, wenn `notes` in den nächsten Clip reichen.
    fn hint_over_limit(&self, notes: &[Note], cx: &mut Context<Self>) {
        let open = self.open.as_ref();
        let limit = open.and_then(|open| open.limit.map(|limit| limit.max(open.length)));
        let over = over_limit(notes, limit);
        if over > 0 {
            cx.emit(PianoRollEvent::Hint(room_hint(over)));
        }
    }

    /// Setzt `after` als neue Liste und Auswahl und meldet den Unterschied zu `before`.
    fn commit(
        &mut self,
        before: Vec<Note>,
        after: Vec<Note>,
        selected: Vec<usize>,
        label: &'static str,
        cx: &mut Context<Self>,
    ) {
        self.commit_with(before, after, selected, None, label, cx);
    }

    /// Wie [`PianoRollView::commit`], mit der neuen Länge des Clips.
    fn commit_with(
        &mut self,
        before: Vec<Note>,
        after: Vec<Note>,
        selected: Vec<usize>,
        lengths: Option<(Tick, Tick)>,
        label: &'static str,
        cx: &mut Context<Self>,
    ) {
        if let Some((old, new)) = lengths {
            self.show_growth(old, new);
        }
        let Some(open) = self.open.as_mut() else {
            return;
        };
        if let Some((_, new)) = lengths {
            open.length = new;
        }
        open.notes = after.clone();
        self.selected = selected;
        if before != after {
            cx.emit(PianoRollEvent::Notes {
                track: open.track,
                clip: open.clip,
                before,
                after,
                lengths,
                label,
            });
        }
        cx.notify();
    }
}

impl Render for PianoRollView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync();
        // Solange die Fläche unbekannt ist, kommt ein weiteres Bild, in dem sie bekannt ist.
        if self.pending_fit {
            window.request_animation_frame();
        }
        let t = self.theme;
        let focus = self.focus_handle(window, cx);
        if std::mem::take(&mut self.focus_pending) {
            window.focus(&focus, cx);
        }
        let root = div()
            .relative()
            .size_full()
            .overflow_hidden()
            .bg(Hsla::from(t.background))
            .key_context(KEY_CONTEXT)
            .track_focus(&focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| this.on_key(event, cx)))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, cx| this.on_key_up(event, cx)));
        let Some(open) = &self.open else {
            return root
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(FONT_LABEL))
                .text_color(Hsla::from(t.text_muted))
                .child(HINT);
        };
        let input = paint::PaintInput {
            notes: open.notes.clone(),
            ghosts: self.visible_ghosts().into_iter().map(|g| g.note).collect(),
            selected: self.selected.clone(),
            viewport: self.viewport,
            theme: t,
            grid: self.grid,
            scale: self.scale,
            scroll_y: self.scroll_y,
            row_h: self.row_h,
            color: open.color.or(self.track_color).map_or(t.accent, |c| Color {
                r: c.0,
                g: c.1,
                b: c.2,
            }),
            clip_len: open.length,
            clip_start: open.start,
            tempo: self.tempo.clone(),
            playhead: clip_position(self.transport.playhead, open.start),
            handle_active: self.hover_edge || self.clip_drag.is_some(),
            step_cursor: self.step_mode.then(|| self.step.cursor()),
            pressed: {
                let mut pressed = self.typing.held_pitches();
                pressed.extend_from_slice(self.audition.pitches());
                pressed
            },
            show_names: self.show_names,
            band: self.band.as_ref().map(BandDrag::rect),
            out_of_scale: self.marked_out_of_scale(),
            velocity_line: self
                .drag
                .as_ref()
                .zip(self.drag_pointer)
                .and_then(|(drag, p)| drag.line(p)),
        };
        let input = Rc::new(input);
        let ruler_input = input.clone();
        let header = self.header(cx);
        let dialog = self.tool_dialog(cx);
        let menu = self.menu_view(cx);
        let lane_title = self.lane_title();
        let bounds = self.bounds.clone();
        let resizing = self.clip_drag.is_some()
            || self
                .drag
                .as_ref()
                .is_some_and(|d| d.kind == DragKind::Resize);
        root.flex()
            .flex_col()
            .when(self.hover_edge || resizing, |d| d.cursor_ew_resize())
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, cx| this.on_scroll(event, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.on_mouse_down(event, window, cx);
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.on_mouse_move(event, cx);
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.finish_drag(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| this.finish_drag(cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if let Some(focus) = &this.focus {
                        window.focus(focus, cx);
                    }
                    this.on_right_down(event, cx);
                }),
            )
            .child(header)
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, (), window, cx| paint::paint_ruler(&ruler_input, b, window, cx),
                )
                .w_full()
                .h(px(RULER_H))
                .flex_none(),
            )
            .child(
                canvas(
                    move |b, _, _| bounds.set(b),
                    move |b, (), window, cx| paint::paint_roll(&input, b, window, cx),
                )
                .w_full()
                .flex_1(),
            )
            .children(lane_title)
            .children(dialog)
            .children(menu)
    }
}
