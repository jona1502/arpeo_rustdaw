//! Die Piano Roll als gpui Ansicht: links die Klaviatur, rechts das Notenraster, unten die
//! Velocity Spur.
//!
//! Die Ansicht kennt weder Historie noch Engine. Sie zeigt die Noten eines MIDI Clips, bearbeitet
//! sie lokal und meldet jede abgeschlossene Änderung als [`PianoRollEvent::Notes`]. Der Besitzer
//! macht daraus ein [`super::NotesEdit`], wendet es an und gibt den Clip mit
//! [`PianoRollView::set_clip`] zurück, das die lokale Kopie überschreibt. Beim Ziehen (Verschieben,
//! Länge, Velocity) ändert sich nur die lokale Vorschau, gemeldet wird einmal beim Loslassen.
//!
//! Bedienung: Doppelklick auf eine leere Stelle setzt eine Note, bei gewähltem Akkord einen
//! ganzen Akkord. Die Kopfleiste schaltet Grundton, Skala und Akkord per Klick weiter. Ghost
//! Notes anderer Clips ([`PianoRollView::set_ghost_notes`]) liegen blass unter den Noten. Klick wählt (Umschalt fügt zur
//! Auswahl hinzu), Ziehen am Körper verschiebt, Ziehen am rechten Rand ändert die Länge. Entf und
//! Rücktaste löschen die Auswahl, `q` quantisiert sie, Escape bricht ein Ziehen ab. In der
//! Velocity Spur setzt senkrechtes Ziehen die Velocity. Das Mausrad scrollt senkrecht, Umschalt
//! mit Rad waagerecht, Strg mit Rad zoomt waagerecht.
//!
//! Der Knopf "Eingabe" schaltet die Schritteingabe ein: die Tasten des Tastaturklaviers setzen
//! Noten an den Schrittcursor (siehe [`super::step_input`]), Pfeil hoch und runter wechseln die
//! Oktave, Pfeil links, rechts und Rücktaste bewegen den Cursor, ein Klick auf eine leere Stelle
//! setzt ihn. `q` ist dann eine Note und quantisiert nicht. Es klingt nichts, die Noten landen
//! nur im Clip.
//!
//! # Leistung
//!
//! Pro Bild klont die Ansicht die Notenliste und die Auswahl für den Zeichner. Gezeichnet werden
//! nur sichtbare Zeilen, Linien und Noten.

mod paint;

use std::cell::Cell;
use std::rc::Rc;

use gpui::prelude::FluentBuilder;
use gpui::{
    Bounds, Context, EventEmitter, FocusHandle, Hsla, InteractiveElement, IntoElement,
    KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent,
    ParentElement, Pixels, Point, Render, ScrollEvent, SharedString, Styled, Subscription, Window,
    canvas, div, px,
};
use rustdaw_model::{Clip, ClipContent, ClipId, Note, Rgb, Tick, TimeSig, TrackId};

use super::NotesEdit;
use super::chords::Chord;
use super::geometry::{
    KEYS_W, ROW_H, clamp_scroll_y, edge_zone_ticks, indices_of, initial_scroll_y, split_heights,
    velocity_hit, y_to_pitch, y_to_pitch_clamped, y_to_velocity,
};
use super::notes::{
    Grid, NotePart, delete_notes, hit_test, move_notes, pitch_name, place_chord, place_note,
    quantize, resize_note, set_velocity, sort_notes,
};
use super::scale::ScaleSetting;
use super::step_input::StepInput;
use crate::design::{FONT_LABEL, FONT_SMALL};
use crate::theme::{Color, Theme};
use crate::timeline::input::{WHEEL_LINE_PX, Wheel, wheel_action};
use crate::timeline::viewport::{Snap, Viewport};

/// Hinweis, solange kein MIDI Clip gezeigt wird.
const HINT: &str = "MIDI Clip wählen";
/// Name des Tastaturkontexts der Piano Roll.
pub const KEY_CONTEXT: &str = "PianoRoll";
/// Stärke in Prozent beim Quantisieren mit `q`.
const QUANTIZE_PERCENT: u8 = 100;
/// Anfangsmaßstab, bis die Breite bekannt ist (Pixel pro Tick).
const INITIAL_PX_PER_TICK: f64 = 0.05;
/// Höhe der Kopfleiste mit den Auswahlknöpfen.
const HEADER_H: f32 = 26.0;

/// Ereignis der Piano Roll an ihren Besitzer.
#[derive(Clone, Debug, PartialEq)]
pub enum PianoRollEvent {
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
        /// Deutsches Label, eine der Konstanten von [`NotesEdit`].
        label: &'static str,
    },
}

/// Der geöffnete MIDI Clip.
struct Open {
    track: TrackId,
    clip: ClipId,
    length: Tick,
    color: Option<Rgb>,
    /// Aktuelle Noten, sortiert. Während eines Zugs die Vorschau.
    notes: Vec<Note>,
}

/// Was gezogen wird.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragKind {
    Move,
    Resize,
    Velocity,
}

impl DragKind {
    fn label(self) -> &'static str {
        match self {
            DragKind::Move => NotesEdit::MOVE,
            DragKind::Resize => NotesEdit::RESIZE,
            DragKind::Velocity => NotesEdit::VELOCITY,
        }
    }
}

/// Zeigerstand eines Zugs in Noten Einheiten.
#[derive(Clone, Copy, Debug)]
struct Pointer {
    /// Tick unter dem Zeiger, ungerundet.
    tick: f64,
    /// Tonhöhe der Zeile unter dem Zeiger, am Rand geklemmt.
    pitch: u8,
    /// Velocity zur Höhe in der Velocity Spur.
    velocity: u8,
}

/// Ein laufender Zug. Rechnet die Vorschau aus dem Stand beim Anfassen, ohne Zustand zu ändern.
struct Drag {
    kind: DragKind,
    /// Noten beim Anfassen.
    base: Vec<Note>,
    /// Gezogene Noten als Indizes in `base`, aufsteigend.
    sel_idx: Vec<usize>,
    /// Die gezogenen Noten als Werte, um sie nach dem Sortieren wiederzufinden.
    sel_vals: Vec<Note>,
    /// Zeiger beim Anfassen.
    anchor: Pointer,
}

impl Drag {
    fn begin(kind: DragKind, base: &[Note], sel_idx: Vec<usize>, anchor: Pointer) -> Self {
        let sel_vals = sel_idx
            .iter()
            .filter_map(|i| base.get(*i).copied())
            .collect();
        Self {
            kind,
            base: base.to_vec(),
            sel_idx,
            sel_vals,
            anchor,
        }
    }

    /// Notenliste und Auswahl (Indizes in der neuen Liste) beim Zeigerstand `p`.
    fn preview(&self, p: Pointer, grid: Grid) -> (Vec<Note>, Vec<usize>) {
        match self.kind {
            DragKind::Move => {
                let dt = (p.tick - self.anchor.tick).round() as i64;
                let dp = i32::from(p.pitch) - i32::from(self.anchor.pitch);
                let after = move_notes(&self.base, &self.sel_idx, dt, dp, grid);
                // Dieselbe Verschiebung allein auf den gewählten Noten gibt ihre neuen Werte.
                let all: Vec<usize> = (0..self.sel_vals.len()).collect();
                let moved = move_notes(&self.sel_vals, &all, dt, dp, grid);
                let sel = indices_of(&after, &moved);
                (after, sel)
            }
            DragKind::Resize => {
                let end = Tick(p.tick.max(0.0).round() as u64);
                let after = self.sel_idx.first().map_or_else(
                    || self.base.clone(),
                    |i| resize_note(&self.base, *i, end, grid),
                );
                (after, self.sel_idx.clone())
            }
            DragKind::Velocity => (
                set_velocity(&self.base, &self.sel_idx, p.velocity),
                self.sel_idx.clone(),
            ),
        }
    }
}

/// Aufteilung der Fläche der Ansicht.
#[derive(Clone, Copy, Debug)]
struct Layout {
    grid_w: f32,
    grid_h: f32,
    lane_h: f32,
}

/// Die Piano Roll als gpui Ansicht.
pub struct PianoRollView {
    open: Option<Open>,
    /// Gewählte Noten als Indizes in `open.notes`, aufsteigend.
    selected: Vec<usize>,
    viewport: Viewport,
    scroll_y: f32,
    /// Ob Zoom und Scroll beim nächsten bekannten Maß auf den Clip gesetzt werden.
    pending_fit: bool,
    theme: Theme,
    grid: Grid,
    /// Grundton und Skala für die Zeilen Hervorhebung.
    scale: ScaleSetting,
    /// Noten anderer Clips, blass hinter den echten Noten, nicht anklickbar.
    ghosts: Vec<Note>,
    /// Akkord Stempel: ist er nicht aus, setzt der Doppelklick den Akkord.
    chord: Chord,
    track_color: Option<Rgb>,
    /// Länge, mit der eine neue Note entsteht: die zuletzt eingestellte.
    last_length: Option<Tick>,
    drag: Option<Drag>,
    hover_edge: bool,
    /// Fokus der Ansicht, legt die erste Darstellung an (`new` hat kein `cx`).
    focus: Option<FocusHandle>,
    /// Hört auf den Fokusverlust der Ansicht, lässt dann alle Tasten der Schritteingabe los.
    blur: Option<Subscription>,
    /// Ob die Schritteingabe mit der Computer Tastatur an ist.
    step_mode: bool,
    /// Cursor und gehaltene Tasten der Schritteingabe.
    step: StepInput,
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
            pending_fit: false,
            theme,
            grid: Grid {
                snap: Snap::Div(16),
                meter: TimeSig::COMMON,
            },
            scale: ScaleSetting::default(),
            chord: Chord::Off,
            ghosts: Vec::new(),
            track_color: None,
            last_length: None,
            drag: None,
            hover_edge: false,
            focus: None,
            blur: None,
            step_mode: false,
            step: StepInput::new(),
            bounds: Rc::new(Cell::new(Bounds::default())),
        }
    }

    /// Zeigt den Clip, `None` und Audio Clips zeigen den Hinweis. Die lokalen Noten werden
    /// überschrieben, ein laufender Zug bricht ab. Bleibt der Clip derselbe (nach einem Edit oder
    /// Undo), bleiben Ausschnitt und Auswahl, sonst fügt sich die Ansicht auf den Clip ein und
    /// scrollt auf die Noten (ohne Noten auf C4). Meldet kein Ereignis.
    pub fn set_clip(&mut self, clip: Option<(TrackId, Clip)>, cx: &mut Context<Self>) {
        self.drag = None;
        let midi = clip.and_then(|(track, clip)| match clip.content {
            ClipContent::Midi { mut notes } => {
                sort_notes(&mut notes);
                Some(Open {
                    track,
                    clip: clip.id,
                    length: clip.length,
                    color: clip.color,
                    notes,
                })
            }
            ClipContent::Audio { .. } => None,
        });
        let same = matches!((&self.open, &midi), (Some(a), Some(b)) if a.track == b.track && a.clip == b.clip);
        if same {
            let len = midi.as_ref().map_or(0, |o| o.notes.len());
            self.selected.retain(|i| *i < len);
        } else {
            self.selected.clear();
            self.pending_fit = midi.is_some();
            // Anderer oder geschlossener Clip: Tasten loslassen, Cursor an den Clipanfang.
            self.step.reset();
        }
        self.open = midi;
        cx.notify();
    }

    /// Setzt die Ghost Notes: Noten anderer Clips mit Anfängen relativ zum Clipanfang, wie sie
    /// [`super::wiring::ghost_notes`] liefert. Sie erscheinen als blasse Umrisse unter den echten
    /// Noten und reagieren auf keine Maus. [`PianoRollView::set_clip`] lässt sie stehen, der
    /// Besitzer setzt sie bei jedem Clipwechsel neu (leer löscht sie).
    pub fn set_ghost_notes(&mut self, ghosts: Vec<Note>, cx: &mut Context<Self>) {
        self.ghosts = ghosts;
        cx.notify();
    }

    /// Farbe der Spur für die Noten. Hat der Clip eine eigene Farbe, gilt diese, ohne beide der
    /// Akzent des Themes.
    pub fn set_track_color(&mut self, color: Option<Rgb>, cx: &mut Context<Self>) {
        self.track_color = color;
        cx.notify();
    }

    /// Setzt das Raster: Stufe zum Einrasten und Taktart für die Linien.
    pub fn set_grid(&mut self, snap: Snap, meter: TimeSig, cx: &mut Context<Self>) {
        self.grid = Grid { snap, meter };
        cx.notify();
    }

    /// Wechselt das Theme und zeichnet neu.
    pub fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        self.theme = theme;
        cx.notify();
    }

    fn focus_handle(&mut self, window: &mut Window, cx: &mut Context<Self>) -> FocusHandle {
        if let Some(handle) = &self.focus {
            return handle.clone();
        }
        let handle = cx.focus_handle();
        // Fokusverlust: gehaltene Tasten loslassen, sonst blieben sie hängen.
        self.blur = Some(cx.on_blur(&handle, window, |this, _, _| {
            this.step.release_keys();
        }));
        self.focus = Some(handle.clone());
        handle
    }

    /// Aufteilung nach der Fläche des letzten Bilds, `None` solange sie unbekannt ist.
    fn layout(&self) -> Option<Layout> {
        let b = self.bounds.get();
        let (w, h) = (b.size.width.as_f32(), b.size.height.as_f32());
        let (grid_h, lane_h) = split_heights(h);
        let grid_w = (w - KEYS_W).max(0.0);
        (grid_w > 0.0 && grid_h > 0.0).then_some(Layout {
            grid_w,
            grid_h,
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
            self.scroll_y = initial_scroll_y(&open.notes, ROW_H, layout.grid_h);
        }
        self.scroll_y = clamp_scroll_y(self.scroll_y, ROW_H, layout.grid_h);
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
            pitch: y_to_pitch_clamped(y, ROW_H, self.scroll_y),
            velocity: y_to_velocity(y - layout.grid_h, layout.lane_h),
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
        let Some(open) = self.open.as_mut() else {
            return;
        };
        open.notes = after.clone();
        self.selected = selected;
        if before != after {
            cx.emit(PianoRollEvent::Notes {
                track: open.track,
                clip: open.clip,
                before,
                after,
                label,
            });
        }
        cx.notify();
    }

    fn on_scroll(&mut self, event: &ScrollEvent, cx: &mut Context<Self>) {
        self.sync();
        let Some(layout) = self.layout() else {
            return;
        };
        let delta = event.delta.pixel_delta(px(WHEEL_LINE_PX));
        let (x, _) = self.local(event.position);
        let action = wheel_action(Wheel {
            dx: delta.x.as_f32(),
            dy: delta.y.as_f32(),
            ctrl: event.modifiers.control,
            shift: event.modifiers.shift,
            x: x - KEYS_W,
        });
        if let Some((factor, anchor)) = action.zoom {
            self.viewport.zoom_at(factor, f64::from(anchor));
        }
        self.viewport.scroll_by_px(f64::from(action.scroll_x));
        self.scroll_y = clamp_scroll_y(self.scroll_y + action.scroll_y, ROW_H, layout.grid_h);
        cx.notify();
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let focus = self.focus_handle(window, cx);
        window.focus(&focus, cx);
        self.sync();
        let Some(layout) = self.layout() else {
            return;
        };
        let (x, y) = self.local(event.position);
        if x < KEYS_W || y < 0.0 || self.open.is_none() {
            return;
        }
        if y < layout.grid_h {
            self.grid_down(event, x - KEYS_W, y, cx);
        } else {
            self.lane_down(event, x - KEYS_W, y - layout.grid_h, layout, cx);
        }
    }

    /// Klick im Notenraster. `x` ab dem linken Rand des Rasters, `y` ab dem oberen.
    fn grid_down(&mut self, event: &MouseDownEvent, x: f32, y: f32, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let tick = Tick(self.viewport.x_to_tick_f64(f64::from(x)).max(0.0) as u64);
        let pitch = y_to_pitch(y, ROW_H, self.scroll_y);
        let edge = edge_zone_ticks(&self.viewport);
        let hit = pitch.and_then(|p| hit_test(&open.notes, tick, p, edge));
        let shift = event.modifiers.shift;
        let Some((hit, pitch)) = hit.zip(pitch) else {
            if self.step_mode {
                self.step.set_cursor(tick, self.grid, open.length);
            }
            if event.click_count >= 2 {
                self.place(tick, pitch, cx);
            } else if !shift {
                self.selected.clear();
            }
            cx.notify();
            return;
        };
        if !self.selected.contains(&hit.index) {
            if !shift {
                self.selected.clear();
            }
            self.selected.push(hit.index);
            self.selected.sort_unstable();
        }
        let anchor = Pointer {
            tick: self.viewport.x_to_tick_f64(f64::from(x)),
            pitch,
            velocity: 0,
        };
        self.drag = Some(match hit.part {
            NotePart::Body => {
                Drag::begin(DragKind::Move, &open.notes, self.selected.clone(), anchor)
            }
            NotePart::RightEdge => {
                Drag::begin(DragKind::Resize, &open.notes, vec![hit.index], anchor)
            }
        });
        cx.notify();
    }

    /// Setzt eine Note an der Stelle des Doppelklicks, innerhalb des Clips.
    fn place(&mut self, tick: Tick, pitch: Option<u8>, cx: &mut Context<Self>) {
        let (Some(open), Some(pitch)) = (self.open.as_ref(), pitch) else {
            return;
        };
        if self.grid.snap(tick) >= open.length {
            return;
        }
        let before = open.notes.clone();
        let (after, label) = if self.chord == Chord::Off {
            let after = place_note(&before, tick, pitch, self.grid, self.last_length);
            (after, NotesEdit::PLACE)
        } else {
            let intervals = self.chord.intervals();
            let after = place_chord(&before, tick, pitch, intervals, self.grid, self.last_length);
            (after, NotesEdit::PLACE_CHORD)
        };
        // Die neuen Noten sind die Auswahl.
        let sel = after
            .iter()
            .enumerate()
            .filter(|(_, n)| !before.contains(n))
            .map(|(i, _)| i)
            .collect();
        self.commit(before, after, sel, label, cx);
    }

    /// Klick in der Velocity Spur. `x` ab dem linken Rand des Rasters, `y` ab der Spur.
    fn lane_down(
        &mut self,
        event: &MouseDownEvent,
        x: f32,
        y: f32,
        layout: Layout,
        cx: &mut Context<Self>,
    ) {
        let Some(open) = self.open.as_ref() else {
            return;
        };
        let Some(index) = velocity_hit(&open.notes, &self.viewport, x, y, layout.lane_h) else {
            if !event.modifiers.shift {
                self.selected.clear();
            }
            cx.notify();
            return;
        };
        if !self.selected.contains(&index) {
            self.selected = vec![index];
        }
        let anchor = Pointer {
            tick: 0.0,
            pitch: 0,
            velocity: y_to_velocity(y, layout.lane_h),
        };
        let drag = Drag::begin(
            DragKind::Velocity,
            &open.notes,
            self.selected.clone(),
            anchor,
        );
        self.drag = Some(drag);
        self.drag_to(anchor, cx);
    }

    /// Führt die Vorschau des laufenden Zugs auf `pointer` nach.
    fn drag_to(&mut self, pointer: Pointer, cx: &mut Context<Self>) {
        let (Some(drag), Some(open)) = (self.drag.as_ref(), self.open.as_mut()) else {
            return;
        };
        let (after, sel) = drag.preview(pointer, self.grid);
        open.notes = after;
        self.selected = sel;
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        self.sync();
        let Some(layout) = self.layout() else {
            return;
        };
        if self.drag.is_some() {
            if event.pressed_button == Some(MouseButton::Left) {
                let pointer = self.pointer(event.position, layout);
                self.drag_to(pointer, cx);
            } else {
                // Die Taste wurde außerhalb losgelassen, ohne dass wir es erfuhren.
                self.finish_drag(cx);
            }
            return;
        }
        let (x, y) = self.local(event.position);
        let edge = self.open.as_ref().is_some_and(|open| {
            let tick = Tick(self.viewport.x_to_tick_f64(f64::from(x - KEYS_W)).max(0.0) as u64);
            x >= KEYS_W
                && y < layout.grid_h
                && y_to_pitch(y, ROW_H, self.scroll_y)
                    .and_then(|p| hit_test(&open.notes, tick, p, edge_zone_ticks(&self.viewport)))
                    .is_some_and(|h| h.part == NotePart::RightEdge)
        });
        if edge != self.hover_edge {
            self.hover_edge = edge;
            cx.notify();
        }
    }

    /// Beendet den Zug und meldet die Änderung, falls es eine gibt.
    fn finish_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.drag.take() else {
            return;
        };
        let Some(open) = self.open.as_ref() else {
            return;
        };
        if drag.kind == DragKind::Resize
            && let Some(note) = drag.sel_idx.first().and_then(|i| open.notes.get(*i))
        {
            self.last_length = Some(note.length);
        }
        let (after, sel) = (open.notes.clone(), self.selected.clone());
        self.commit(drag.base, after, sel, drag.kind.label(), cx);
    }

    /// Bricht den Zug ab und stellt die Noten vom Anfassen wieder her.
    fn cancel_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let (Some(drag), Some(open)) = (self.drag.take(), self.open.as_mut()) else {
            return false;
        };
        self.selected = indices_of(&drag.base, &drag.sel_vals);
        open.notes = drag.base;
        cx.notify();
        true
    }

    /// Schaltet die Schritteingabe um. Aus: Tasten loslassen und den Cursor zurücksetzen.
    fn toggle_step_mode(&mut self) {
        self.step_mode = !self.step_mode;
        self.step.reset();
    }

    /// Taste der Schritteingabe. `true`, wenn sie verbraucht wurde.
    fn step_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let Some(open) = self.open.as_ref() else {
            return false;
        };
        let len = open.length;
        match key {
            "up" => self.step.octave_up(),
            "down" => self.step.octave_down(),
            "right" => self.step.step_forward(self.grid, len),
            "left" | "backspace" => self.step.step_back(self.grid),
            _ => {
                let before = open.notes.clone();
                let placed = self.step.key_down(key, &before, len, self.grid);
                // Gehaltene Taste: auch Wiederholungen und ein Cursor am Clipende verbrauchen sie.
                let Some(after) = placed else {
                    return self.step.is_held(key);
                };
                let sel = after
                    .iter()
                    .enumerate()
                    .filter(|(_, n)| !before.contains(n))
                    .map(|(i, _)| i)
                    .collect();
                self.commit(before, after, sel, NotesEdit::STEP_INPUT, cx);
                return true;
            }
        }
        cx.notify();
        true
    }

    fn on_key_up(&mut self, event: &KeyUpEvent, cx: &mut Context<Self>) {
        let Some(open) = self.open.as_ref().filter(|_| self.step_mode) else {
            return;
        };
        if self
            .step
            .key_up(event.keystroke.key.as_str(), self.grid, open.length)
        {
            cx.notify();
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let m = &event.keystroke.modifiers;
        let key = event.keystroke.key.as_str();
        if key == "escape" {
            if self.cancel_drag(cx) {
                cx.stop_propagation();
            }
            return;
        }
        if m.control || m.alt || m.platform || self.drag.is_some() {
            return;
        }
        if self.step_mode && self.step_key(key, cx) {
            cx.stop_propagation();
            return;
        }
        if m.shift {
            return;
        }
        let Some(open) = self.open.as_ref().filter(|_| !self.selected.is_empty()) else {
            return;
        };
        let before = open.notes.clone();
        match key {
            "delete" | "backspace" => {
                let after = delete_notes(&before, &self.selected);
                self.commit(before, after, Vec::new(), NotesEdit::DELETE, cx);
            }
            "q" => {
                let after = quantize(&before, &self.selected, self.grid, QUANTIZE_PERCENT);
                let chosen: Vec<Note> = self
                    .selected
                    .iter()
                    .filter_map(|i| before.get(*i).copied())
                    .collect();
                let all: Vec<usize> = (0..chosen.len()).collect();
                let moved = quantize(&chosen, &all, self.grid, QUANTIZE_PERCENT);
                let sel = indices_of(&after, &moved);
                self.commit(before, after, sel, NotesEdit::QUANTIZE, cx);
            }
            _ => return,
        }
        cx.stop_propagation();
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
            ghosts: self.ghosts.clone(),
            selected: self.selected.clone(),
            viewport: self.viewport,
            theme: t,
            grid: self.grid,
            scale: self.scale,
            scroll_y: self.scroll_y,
            color: open.color.or(self.track_color).map_or(t.accent, |c| Color {
                r: c.0,
                g: c.1,
                b: c.2,
            }),
            clip_len: open.length,
            step_cursor: self.step_mode.then(|| self.step.cursor()),
        };
        let header = self.header(cx);
        let bounds = self.bounds.clone();
        let resizing = self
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
            .child(header)
            .child(
                canvas(
                    move |b, _, _| bounds.set(b),
                    move |b, (), window, cx| paint::paint_roll(&input, b, window, cx),
                )
                .w_full()
                .flex_1(),
            )
    }
}

impl PianoRollView {
    /// Kopfleiste mit den Auswahlknöpfen. Jeder Klick schaltet den Wert weiter.
    fn header(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let t = self.theme;
        let root = format!("Grundton {}", self.scale.root_name());
        let scale = format!("Skala {}", self.scale.scale.label());
        let chord = format!("Akkord {}", self.chord.label());
        div()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(6.0))
            .px(px(8.0))
            .h(px(HEADER_H))
            .flex_none()
            .bg(Hsla::from(t.panel))
            .border_b_1()
            .border_color(Hsla::from(t.border_strong))
            .child(self.header_button(root, cx, |v| v.scale = v.scale.next_root()))
            .child(self.header_button(scale, cx, |v| v.scale = v.scale.next_scale()))
            .child(self.header_button(chord, cx, |v| v.chord = v.chord.next()))
            .child(self.step_button(cx))
            .when(self.step_mode, |d| d.child(self.octave_label()))
    }

    /// Schalter der Schritteingabe, gefärbt solange sie an ist.
    fn step_button(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        self.styled_button(
            "Eingabe".to_owned(),
            self.step_mode,
            cx,
            Self::toggle_step_mode,
        )
    }

    /// Aktuelle Oktave der Schritteingabe als Name des tiefsten C, zum Beispiel "C4".
    fn octave_label(&self) -> impl IntoElement + use<> {
        let midi = (i16::from(self.step.octave()) + 1) * 12;
        let name = pitch_name(u8::try_from(midi).unwrap_or(0));
        div()
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(self.theme.text_muted))
            .child(SharedString::from(name))
    }

    /// Ein Knopf der Kopfleiste, `step` schaltet die Einstellung weiter.
    fn header_button(
        &self,
        label: String,
        cx: &Context<Self>,
        step: fn(&mut Self),
    ) -> impl IntoElement + use<> {
        self.styled_button(label, false, cx, step)
    }

    /// Knopf der Kopfleiste, `active` färbt ihn zum Akzent hin.
    fn styled_button(
        &self,
        label: String,
        active: bool,
        cx: &Context<Self>,
        step: fn(&mut Self),
    ) -> impl IntoElement + use<> {
        let t = self.theme;
        let bg = if active {
            t.control.mix(t.accent, 45)
        } else {
            t.control
        };
        div()
            .flex()
            .items_center()
            .px(px(8.0))
            .h(px(HEADER_H - 6.0))
            .rounded(px(4.0))
            .bg(Hsla::from(bg))
            .border_1()
            .border_color(Hsla::from(t.border))
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(t.text))
            .cursor_pointer()
            .child(SharedString::from(label))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                    step(this);
                    // Die Tasten der Schritteingabe brauchen den Fokus der Ansicht.
                    if let Some(focus) = &this.focus {
                        window.focus(focus, cx);
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(start: u64, length: u64, pitch: u8) -> Note {
        Note {
            start: Tick(start),
            length: Tick(length),
            pitch,
            velocity: 80,
        }
    }

    fn grid() -> Grid {
        Grid {
            snap: Snap::Div(4),
            meter: TimeSig::COMMON,
        }
    }

    fn at(tick: f64, pitch: u8, velocity: u8) -> Pointer {
        Pointer {
            tick,
            pitch,
            velocity,
        }
    }

    #[test]
    fn moving_follows_the_pointer_and_keeps_the_selection() {
        let base = vec![n(0, 480, 60), n(960, 480, 64)];
        let drag = Drag::begin(DragKind::Move, &base, vec![0], at(100.0, 60, 0));
        let (after, sel) = drag.preview(at(1060.0, 62, 0), grid());
        assert_eq!(after, vec![n(960, 480, 62), n(960, 480, 64)]);
        assert_eq!(sel, vec![0]);
        // Nach dem Sortieren steht die gezogene Note woanders, die Auswahl folgt ihr.
        let (after, sel) = drag.preview(at(100.0 + 1920.0, 70, 0), grid());
        assert_eq!(after, vec![n(960, 480, 64), n(1920, 480, 70)]);
        assert_eq!(sel, vec![1]);
    }

    #[test]
    fn moving_back_to_the_start_changes_nothing() {
        let base = vec![n(0, 480, 60), n(960, 480, 64)];
        let drag = Drag::begin(DragKind::Move, &base, vec![1], at(1000.0, 64, 0));
        let (after, sel) = drag.preview(at(1000.0, 64, 0), grid());
        assert_eq!(after, base);
        assert_eq!(sel, vec![1]);
    }

    #[test]
    fn resizing_moves_the_end_to_the_pointer() {
        let base = vec![n(0, 480, 60), n(960, 480, 64)];
        let drag = Drag::begin(DragKind::Resize, &base, vec![0], at(480.0, 60, 0));
        let (after, sel) = drag.preview(at(1900.0, 60, 0), grid());
        assert_eq!(after[0].length, Tick(1920));
        assert_eq!(after[1], base[1]);
        assert_eq!(sel, vec![0]);
        // Nie kürzer als ein Rasterschritt.
        let (after, _) = drag.preview(at(-50.0, 60, 0), grid());
        assert_eq!(after[0].length, Tick(960));
    }

    #[test]
    fn velocity_drag_sets_all_selected_notes() {
        let base = vec![n(0, 480, 60), n(960, 480, 64), n(1920, 480, 67)];
        let drag = Drag::begin(DragKind::Velocity, &base, vec![0, 2], at(0.0, 0, 90));
        let (after, sel) = drag.preview(at(0.0, 0, 33), grid());
        let vel: Vec<u8> = after.iter().map(|x| x.velocity).collect();
        assert_eq!(vel, vec![33, 80, 33]);
        assert_eq!(sel, vec![0, 2]);
    }

    #[test]
    fn drag_labels_match_the_edit_labels() {
        assert_eq!(DragKind::Move.label(), NotesEdit::MOVE);
        assert_eq!(DragKind::Resize.label(), NotesEdit::RESIZE);
        assert_eq!(DragKind::Velocity.label(), NotesEdit::VELOCITY);
    }
}
