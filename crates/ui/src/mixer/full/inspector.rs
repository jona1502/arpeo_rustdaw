//! Kanal Inspektor rechts im Vollbild Mixer (Entwurf `docs/design/mixeridee1.png`: "Lead Vocal"
//! mit Input, Output, Insert Stack, Sends und EQ Kurve).
//!
//! [`view`] wird bei jedem Bild des Mixers aufgerufen und zeigt die gewählte Spur, dieselbe wie
//! in der Spurliste. Der Mixer zeichnet das Element rechts neben dem Master in einer Spalte der
//! Breite [`column_width`]: aufgeklappt [`INSPECTOR_W`], eingeklappt [`COLLAPSED_W`] mit nur dem
//! Knopf zum Aufklappen.
//!
//! Lesen geht über die öffentlichen Methoden von [`FullMixerView`], ändern nur über
//! [`FullMixerView::emit_mixer`] mit einem [`MixerEvent`]: die Shell macht daraus dieselben Edits
//! wie im unteren Mixer, mit Undo. Neu für den Inspektor sind `MoveInsert` (Ziehen im Insert
//! Stack), `SendPrePost`, `SendPan` und `SendMute`. Die Regler im Effekt Reiter schreiben wie
//! das Effektfenster in die Effektwerte der Sitzung ([`FullMixerEvent::FxParam`], kein Undo),
//! die Shell gibt dem Mixer eine Kopie der Werte der gewählten Spur zurück
//! ([`FullMixerView::set_inspector_fx`]). Die Logik ohne gpui steht in
//! [`crate::mixer::full::inspector_state`], [`crate::mixer::full::eq_plot`] und
//! [`crate::mixer::full::insert_move`].
//!
//! Leistung: der Mixer zeichnet bei jedem Meter Takt neu. Die EQ Kurve liegt deshalb in einem
//! Puffer fester Größe und wird nur neu gerechnet, wenn sich die Bänder ändern. Die Regler sind
//! eigene Ansichten und entstehen nur beim Wechsel von Spur, Reiter oder Theme.

use gpui::prelude::FluentBuilder;
use gpui::{
    AnyElement, AppContext as _, Bounds, ClickEvent, Context, Div, Entity, Hsla,
    InteractiveElement, IntoElement, MouseButton, MouseDownEvent, ParentElement, Pixels, Point,
    Render, ScrollEvent, SharedString, StatefulInteractiveElement, Styled, Subscription, Window,
    canvas, div, fill, point, px, size,
};
use rustdaw_model::{SEND_SLOTS, Slot, Track, TrackId, TrackKind};

use crate::assets::{Icon, icon};
use crate::design::{CHIP_RADIUS, FIELD_RADIUS, FONT_CHIP, FONT_LABEL, FONT_SMALL, ICON_S};
use crate::fx_params::{Control, FxKind};
use crate::fx_values::defaults;
use crate::fxdrop::{FxDrag, FxOwner, FxTarget};
use crate::mixer::InsertChoice;
use crate::mixer::full::eq_plot::{DB_TICKS, EqPlot, FREQ_TICKS, PLOT_POINTS, x_frac, y_frac};
use crate::mixer::full::insert_move::reorder_edit;
use crate::mixer::full::inspector_state::{FxSnapshot, InspectorNav, effect_tabs, main_params};
use crate::mixer::full::rows::{db_label, pan_label};
use crate::mixer::full::view::{FullMixerEvent, FullMixerView};
use crate::mixer::output::output_label;
use crate::mixer::view::MixerEvent;
use crate::mixer::{clamp_pan, full::rows::first_free_send};
use crate::monitor::has_monitor_button;
use crate::popup::effect_logic::{InsertOwner, Key};
use crate::song::inserts::ChipAction;
use crate::song::sends::{can_have_sends, send_targets};
use crate::song::slot_widgets::{SlotHost, insert_slot_row};
use crate::song::track_input::input_label;
use crate::song::track_list::rgb_hsla;
use crate::song::track_view::insert_rows;
use crate::theme::Theme;
use crate::widgets::field_bg;
use crate::widgets::floating::Floating;
use crate::widgets::knob::{Knob, KnobEvent};

/// Breite der Inspektor Spalte, wie im Entwurf.
pub const INSPECTOR_W: f32 = 370.0;
/// Breite der eingeklappten Spalte, nur mit dem Knopf zum Aufklappen.
pub const COLLAPSED_W: f32 = 34.0;
/// Innenabstand der Spalte.
const PAD: f32 = 12.0;
/// Höhe der Kopfzeile.
const HEAD_H: f32 = 40.0;
/// Höhe einer Zeile Input und Output.
const IO_ROW_H: f32 = 30.0;
/// Breite der Beschriftung Input und Output.
const IO_LABEL_W: f32 = 80.0;
/// Höhe einer Abschnittsüberschrift.
const SECTION_H: f32 = 26.0;
/// Breite des Griffs zum Ziehen eines Inserts.
const HANDLE_W: f32 = 16.0;
/// Höhe einer Send Zeile.
const SEND_H: f32 = 28.0;
/// Größe der Knöpfe Pre und Post.
const PREPOST_W: f32 = 40.0;
/// Durchmesser des Rings (Mute eines Sends).
const RING: f32 = 11.0;
/// Höhe eines Effekt Reiters.
const TAB_H: f32 = 28.0;
/// Breite der dB Achse links der EQ Kurve.
const AXIS_W: f32 = 30.0;
/// Fläche der EQ Kurve.
const PLOT_W: f32 = INSPECTOR_W - 2.0 * PAD - AXIS_W - 8.0;
const PLOT_H: f32 = 130.0;
/// Höhe der Frequenzbeschriftung unter der Kurve.
const FREQ_LABEL_H: f32 = 16.0;
/// Seitenlänge eines Bandpunkts auf der Kurve.
const MARKER: f32 = 8.0;
/// Panorama Schritt eines Mausrad Rasts an einem Send.
const SEND_PAN_STEP: f32 = 0.05;
/// Pixel eines Mausrad Schritts bei genauem Weg (Touchpad).
const WHEEL_PIXELS: f32 = 20.0;
/// Kurze Beschriftungen der EQ Gains, die Bandnamen sind für einen Regler zu lang.
const EQ_GAIN_LABELS: [&str; 5] = ["Low", "Peak 1", "Peak 2", "Peak 3", "High"];

/// Die Regler des offenen Effekt Reiters.
struct TabKnobs {
    key: Key,
    kind: FxKind,
    theme: Theme,
    /// Engine Index und Regler.
    knobs: Vec<(usize, Entity<Knob>)>,
    _subscriptions: Vec<Subscription>,
}

/// Zustand des Inspektors, den der Mixer über Bilder hinweg hält.
#[derive(Default)]
pub struct InspectorState {
    /// Auf oder eingeklappt, gefolgte Spur, offener Reiter.
    pub nav: InspectorNav,
    /// Kopie der Effektwerte der gewählten Spur (von der Shell).
    pub fx: FxSnapshot,
    /// Zwischengespeicherte EQ Kurve des offenen Reiters.
    eq: EqPlot,
    knobs: Option<TabKnobs>,
}

/// Was beim Ziehen eines Inserts im Insert Stack mitgeht.
#[derive(Clone, Debug)]
struct InsertDrag {
    track: TrackId,
    slot: usize,
    name: SharedString,
}

/// Vorschau unter dem Zeiger beim Ziehen eines Inserts.
struct InsertDragPreview {
    label: SharedString,
    theme: Theme,
}

impl Render for InsertDragPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let t = self.theme;
        div()
            .px(px(10.0))
            .py(px(4.0))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.accent))
            .bg(Hsla::from(t.panel))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .child(self.label.clone())
    }
}

/// Breite der Spalte, die der Mixer für den Inspektor freihält.
pub fn column_width(state: &InspectorState) -> f32 {
    if state.nav.open {
        INSPECTOR_W
    } else {
        COLLAPSED_W
    }
}

/// Beschriftung der Spurart in der Kopfzeile.
fn kind_label(kind: TrackKind) -> &'static str {
    match kind {
        TrackKind::Audio => "Audio",
        TrackKind::Midi => "MIDI",
        TrackKind::Bus => "Bus",
    }
}

impl FullMixerView {
    /// Klappt den Inspektor auf oder ein (gemerkte Einstellung beim Start). Meldet nichts.
    pub fn set_inspector_open(&mut self, open: bool, cx: &mut Context<Self>) {
        if self.inspector.nav.open != open {
            self.inspector.nav.open = open;
            cx.notify();
        }
    }

    /// Übernimmt die Effektwerte der gewählten Spur und stellt die Regler des offenen Reiters
    /// darauf.
    pub fn set_inspector_fx(&mut self, fx: FxSnapshot, cx: &mut Context<Self>) {
        if self.inspector.fx == fx {
            return;
        }
        self.inspector.fx = fx;
        if let Some(tab) = &self.inspector.knobs
            && let Some(values) = self.inspector.fx.values(tab.key.1, tab.kind)
            && self.inspector.fx.track == tab.key.0.track()
        {
            for (index, knob) in &tab.knobs {
                if let Some(&value) = values.get(*index) {
                    knob.update(cx, |k, cx| k.set_value(value, cx));
                }
            }
        }
        cx.notify();
    }

    fn toggle_inspector(&mut self, cx: &mut Context<Self>) {
        let open = self.inspector.nav.toggle();
        cx.emit(FullMixerEvent::InspectorOpen(open));
        cx.notify();
    }

    fn select_effect_tab(&mut self, slot: usize, cx: &mut Context<Self>) {
        let project = self.project_rc();
        if let Some(track) = self.selected().and_then(|id| project.track(id))
            && self.inspector.nav.select_tab(track, slot)
        {
            cx.notify();
        }
    }

    /// Meldet das Ziehen eines Inserts von `from` nach `to`, der offene Reiter wandert mit.
    fn move_insert(&mut self, track: TrackId, from: usize, to: usize, cx: &mut Context<Self>) {
        // Nur ein möglicher Zug verschiebt den Reiter, sonst zeigte er auf den falschen Effekt.
        if reorder_edit(self.project(), InsertOwner::Track(track), from, to).is_none() {
            return;
        }
        if self.inspector.nav.track() == Some(track) {
            self.inspector.nav.moved(from, to);
        }
        let owner = FxOwner::Track(track);
        self.emit_mixer(MixerEvent::MoveInsert { owner, from, to }, cx);
        cx.notify();
    }

    fn wheel_send_pan(
        &mut self,
        track: TrackId,
        slot: usize,
        notches: f32,
        cx: &mut Context<Self>,
    ) {
        let Some(send) = self.project().track(track).and_then(|t| t.sends.get(slot)) else {
            return;
        };
        if send.target.is_none() || notches == 0.0 || !notches.is_finite() {
            return;
        }
        let to = clamp_pan(send.pan + SEND_PAN_STEP * notches.signum());
        if to != send.pan {
            self.emit_mixer(MixerEvent::SendPan { track, slot, to }, cx);
        }
    }

    /// Legt die Regler des Reiters `key` an, wenn sie fehlen oder zu einem anderen Platz, einer
    /// anderen Art oder einem anderen Theme gehören.
    fn ensure_tab_knobs(&mut self, key: Key, kind: FxKind, cx: &mut Context<Self>) {
        let theme = self.theme();
        if self
            .inspector
            .knobs
            .as_ref()
            .is_some_and(|k| k.key == key && k.kind == kind && k.theme == theme)
        {
            return;
        }
        let fallback;
        let values = match self.inspector.fx.values(key.1, kind) {
            Some(v) if self.inspector.fx.track == key.0.track() => v,
            _ => {
                fallback = defaults(kind);
                &fallback
            }
        };
        let mut knobs = Vec::new();
        let mut subscriptions = Vec::new();
        for (n, index) in main_params(kind).enumerate() {
            let Some(param) = kind.param(index) else {
                continue;
            };
            let Control::Knob(spec) = param.control else {
                continue;
            };
            let label = if kind == FxKind::Eq {
                EQ_GAIN_LABELS.get(n).copied().unwrap_or(param.name)
            } else {
                param.name
            };
            let start = values.get(index).copied().unwrap_or(spec.default);
            let knob = cx.new(|cx| {
                let mut k = Knob::new(spec, label, theme);
                k.set_value(start, cx);
                k
            });
            subscriptions.push(cx.subscribe(
                &knob,
                move |this: &mut FullMixerView, _, event: &KnobEvent, cx| {
                    let KnobEvent::Changed(value) = *event;
                    this.inspector.fx.set(key, index, value);
                    cx.emit(FullMixerEvent::FxParam {
                        key,
                        kind,
                        index,
                        value,
                    });
                    cx.notify();
                },
            ));
            knobs.push((index, knob));
        }
        self.inspector.knobs = Some(TabKnobs {
            key,
            kind,
            theme,
            knobs,
            _subscriptions: subscriptions,
        });
    }
}

impl SlotHost for FullMixerView {
    fn drop_fx(&mut self, target: FxTarget, drag: &FxDrag, ctrl: bool, cx: &mut Context<Self>) {
        self.emit_mixer(
            MixerEvent::FxDrop {
                target,
                drag: drag.clone(),
                ctrl,
            },
            cx,
        );
    }

    fn open_insert_effect(
        &mut self,
        track: TrackId,
        slot: usize,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.select_effect_tab(slot, cx);
        self.emit_mixer(MixerEvent::OpenEffect { track, slot }, cx);
    }

    fn open_insert_menu_at(
        &mut self,
        track: TrackId,
        slot: usize,
        at: Point<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_insert_menu(track, slot, at, cx);
    }

    fn insert_slot_action(
        &mut self,
        track: TrackId,
        slot: usize,
        action: ChipAction,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match action {
            ChipAction::ToggleBypass => self.emit_mixer(MixerEvent::Bypass { track, slot }, cx),
            ChipAction::Remove => self.emit_mixer(
                MixerEvent::Insert {
                    track,
                    slot,
                    choice: InsertChoice::Remove,
                },
                cx,
            ),
            ChipAction::MoveLeft => {
                if let Some(to) = slot.checked_sub(1) {
                    self.move_insert(track, slot, to, cx);
                }
            }
            ChipAction::MoveRight => self.move_insert(track, slot, slot + 1, cx),
        }
    }

    /// Der Inspektor zeigt Pegel, Pan, Mute und Pre/Post direkt in der Zeile, ein Send Fenster
    /// gibt es im Vollbild Mixer nicht.
    fn open_send_window(
        &mut self,
        _track: TrackId,
        _slot: usize,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }

    fn open_send_menu_at(
        &mut self,
        track: TrackId,
        slot: usize,
        at: Point<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_send_menu(track, slot, at, cx);
    }

    /// Das "+" der Sends im Inspektor öffnet die Auswahl selbst an der Klickstelle
    /// (`FullMixerView::open_add_send_menu`), dieser Weg ohne Stelle bleibt ungenutzt.
    fn open_send_add(
        &mut self,
        _track: TrackId,
        _slot: usize,
        _at: Point<Pixels>,
        _window: &mut Window,
        _cx: &mut Context<Self>,
    ) {
    }

    fn remove_send(&mut self, track: TrackId, slot: usize, cx: &mut Context<Self>) {
        self.emit_mixer(MixerEvent::RemoveSend { track, slot }, cx);
    }
}

/// Der Inspektor für den Mixer `mixer`. Aufgeklappt mit der gewählten Spur oder einem Hinweis,
/// eingeklappt nur der Knopf zum Aufklappen.
pub fn view(mixer: &mut FullMixerView, cx: &mut Context<FullMixerView>) -> Option<AnyElement> {
    let t = mixer.theme();
    if !mixer.inspector.nav.open {
        return Some(collapsed(&t, cx));
    }
    let project = mixer.project_rc();
    let track = mixer.selected().and_then(|id| project.track(id));
    mixer.inspector.nav.follow(track);
    let mut column = div()
        .id("inspector")
        .flex()
        .flex_col()
        .size_full()
        .px(px(PAD))
        .overflow_y_scroll()
        .bg(Hsla::from(t.surface))
        .text_color(Hsla::from(t.text));
    let Some(track) = track else {
        mixer.inspector.knobs = None;
        return Some(
            column
                .child(head(None, &t, cx))
                .child(hint("Keine Spur gewählt", &t))
                .into_any_element(),
        );
    };
    column = column
        .child(head(Some(track), &t, cx))
        .child(io_section(mixer, track, &t, cx))
        .child(section_title("Insert Stack", &t))
        .child(insert_stack(track, &t, cx));
    if can_have_sends(track) {
        column = column
            .child(section_title("Sends", &t))
            .child(send_list(mixer, track, &t, cx));
    }
    column = column.child(effect_tabs_row(mixer, track, &t, cx));
    column = column.child(effect_panel(mixer, track, &t, cx));
    Some(column.into_any_element())
}

/// Die eingeklappte Spalte: ein Knopf zum Aufklappen.
fn collapsed(t: &Theme, cx: &mut Context<FullMixerView>) -> AnyElement {
    let tc = *t;
    div()
        .flex()
        .flex_col()
        .items_center()
        .size_full()
        .pt(px(8.0))
        .bg(Hsla::from(t.surface))
        .child(
            div()
                .id("inspector-expand")
                .flex()
                .items_center()
                .justify_center()
                .size(px(24.0))
                .rounded(px(CHIP_RADIUS))
                .cursor_pointer()
                .hover(move |s| s.bg(Hsla::from(tc.control)))
                .child(
                    icon(Icon::Sliders)
                        .size(px(ICON_S))
                        .text_color(Hsla::from(t.text_muted)),
                )
                .on_click(cx.listener(|this, _, _, cx| this.toggle_inspector(cx))),
        )
        .into_any_element()
}

/// Kopfzeile: Farbe, Name und Art der Spur, rechts der Knopf zum Einklappen.
fn head(track: Option<&Track>, t: &Theme, cx: &mut Context<FullMixerView>) -> impl IntoElement {
    let tc = *t;
    let mut row = div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.0))
        .h(px(HEAD_H))
        .border_b_1()
        .border_color(Hsla::from(t.border));
    if let Some(track) = track {
        row = row
            .child(
                div()
                    .flex_none()
                    .size(px(14.0))
                    .rounded(px(3.0))
                    .bg(rgb_hsla(track.color)),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .text_size(px(FONT_LABEL + 2.0))
                    .child(SharedString::from(track.name.clone())),
            )
            .child(
                div()
                    .flex_none()
                    .text_size(px(FONT_SMALL))
                    .text_color(Hsla::from(t.text_muted))
                    .child(kind_label(track.kind)),
            );
    } else {
        row = row.child(div().flex_1());
    }
    row.child(
        div()
            .id("inspector-collapse")
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(22.0))
            .rounded(px(CHIP_RADIUS))
            .cursor_pointer()
            .hover(move |s| s.bg(Hsla::from(tc.control)))
            .child(
                icon(Icon::Close)
                    .size(px(ICON_S))
                    .text_color(Hsla::from(t.text_muted)),
            )
            .on_click(cx.listener(|this, _, _, cx| this.toggle_inspector(cx))),
    )
}

/// Ein gedämpfter Hinweis in der Spalte.
fn hint(text: &'static str, t: &Theme) -> impl IntoElement {
    div()
        .py(px(12.0))
        .text_size(px(FONT_SMALL))
        .text_color(Hsla::from(t.text_dim))
        .child(text)
}

/// Überschrift eines Abschnitts.
fn section_title(text: &'static str, t: &Theme) -> impl IntoElement {
    div()
        .flex()
        .flex_none()
        .items_end()
        .h(px(SECTION_H))
        .pb(px(4.0))
        .text_size(px(FONT_LABEL))
        .text_color(Hsla::from(t.text))
        .child(text)
}

/// Feld mit gedämpftem Text und Pfeil.
fn io_field(text: String, t: &Theme) -> Div {
    div()
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .justify_between()
        .h(px(IO_ROW_H - 4.0))
        .px(px(10.0))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border))
        .text_size(px(FONT_CHIP))
        .text_color(Hsla::from(t.text_muted))
        .child(div().min_w_0().truncate().child(text))
}

/// Input und Output. Input zeigt den Eingang der Audio Spur, ein Klick öffnet die Wahl. Output
/// zeigt den Ausgang, gewählt wird er im Kanalzug.
fn io_section(
    mixer: &FullMixerView,
    track: &Track,
    t: &Theme,
    cx: &mut Context<FullMixerView>,
) -> impl IntoElement {
    let row = |label: &'static str, field: AnyElement| {
        div()
            .flex()
            .flex_none()
            .items_center()
            .h(px(IO_ROW_H))
            .child(
                div()
                    .flex_none()
                    .w(px(IO_LABEL_W))
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text_muted))
                    .child(label),
            )
            .child(field)
    };
    let input = if has_monitor_button(track) {
        let (id, tc) = (track.id, *t);
        let ports = mixer.inputs().ports.clone();
        let missing = mixer.inputs().missing(track);
        io_field(input_label(track.input, ports.as_deref()), t)
            .id("inspector-input")
            .debug_selector(|| "inspector-input".into())
            .text_color(Hsla::from(if missing { t.meter_warn } else { t.text }))
            .cursor_pointer()
            .hover(move |s| s.border_color(Hsla::from(tc.border_strong)))
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                let at = e.position();
                this.emit_mixer(MixerEvent::InputMenu { track: id, at }, cx);
            }))
            .into_any_element()
    } else {
        io_field("\u{2014}".to_owned(), t).into_any_element()
    };
    let output = output_label(&mixer.project_rc(), track.id);
    div()
        .flex()
        .flex_col()
        .flex_none()
        .pt(px(6.0))
        .child(row("Input", input))
        .child(row("Output", io_field(output, t).into_any_element()))
}

/// Alle zehn Insert Plätze: Griff zum Ziehen, dann die Zeile aus den Slot Bausteinen
/// (Chip oder "+", Bypass, Entfernen). Jede Zeile nimmt ein gezogenes Insert an.
fn insert_stack(track: &Track, t: &Theme, cx: &mut Context<FullMixerView>) -> impl IntoElement {
    let id = track.id;
    let accent = Hsla::from(t.accent);
    let rows = insert_rows(track).into_iter().map(|row| {
        let slot = row.slot;
        let handle = match row.name {
            Some(name) => {
                let payload = InsertDrag {
                    track: id,
                    slot,
                    name: SharedString::from(name.to_string()),
                };
                let theme = *t;
                div()
                    .id(("inspector-handle", slot))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .w(px(HANDLE_W))
                    .cursor_grab()
                    .text_size(px(FONT_CHIP))
                    .text_color(Hsla::from(t.text_dim))
                    .child(grip(Hsla::from(t.text_dim)))
                    .drag_image(payload, move |drag| InsertDragPreview {
                        label: drag.name.clone(),
                        theme,
                    })
                    .into_any_element()
            }
            None => div().flex_none().w(px(HANDLE_W)).into_any_element(),
        };
        div()
            .id(("inspector-insert", slot))
            .flex()
            .items_center()
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .border_color(gpui::transparent_black())
            .drag_over::<InsertDrag>(move |s, _, _, _| s.border_color(accent))
            .on_drop(cx.listener(move |this, drag: &InsertDrag, _, cx| {
                if drag.track == id {
                    this.move_insert(id, drag.slot, slot, cx);
                }
            }))
            .child(handle)
            .child(insert_slot_row(id, &row, t, cx).flex_1())
    });
    div().flex().flex_col().flex_none().children(rows)
}

/// Die Sends der Spur: Mute Ring, Ziel, Pegel (Mausrad), Pan (Mausrad), Pre und Post. Darunter
/// ein "+" für einen neuen Send, solange ein Platz frei ist und es Send Spuren gibt.
fn send_list(
    mixer: &FullMixerView,
    track: &Track,
    t: &Theme,
    cx: &mut Context<FullMixerView>,
) -> impl IntoElement {
    let id = track.id;
    let tc = *t;
    let project = mixer.project();
    let rows = (0..SEND_SLOTS).filter_map(|slot| {
        let send = track.sends.get(slot)?;
        let target = project.track(send.target?)?;
        let name = SharedString::from(target.name.clone());
        let (pre, mute) = (send.pre_fader, send.mute);
        let toggle = |label: &'static str, on: bool, value: bool| {
            div()
                .id((label, slot))
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(PREPOST_W))
                .h(px(SEND_H - 6.0))
                .rounded(px(CHIP_RADIUS))
                .cursor_pointer()
                .text_size(px(FONT_SMALL))
                .when(on, |d| {
                    d.bg(Hsla::from(tc.accent))
                        .text_color(Hsla::from(tc.on_accent))
                })
                .when(!on, |d| {
                    d.text_color(Hsla::from(tc.text_muted))
                        .hover(|s| s.bg(Hsla::from(tc.control)))
                })
                .child(label)
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.emit_mixer(
                        MixerEvent::SendPrePost {
                            track: id,
                            slot,
                            pre: value,
                        },
                        cx,
                    );
                }))
        };
        let ring = div()
            .id(("inspector-send-mute", slot))
            .flex_none()
            .size(px(RING))
            .rounded_full()
            .border_2()
            .border_color(Hsla::from(if mute { tc.text_dim } else { tc.accent }))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| {
                this.emit_mixer(
                    MixerEvent::SendMute {
                        track: id,
                        slot,
                        mute: !mute,
                    },
                    cx,
                );
            }));
        let level = div()
            .id(("inspector-send-level", slot))
            .flex_none()
            .w(px(62.0))
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(tc.text_muted))
            .child(db_label(send.level_db))
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                let dy = f32::from(e.delta.pixel_delta(px(WHEEL_PIXELS)).y);
                if dy != 0.0 && dy.is_finite() {
                    this.wheel_send(id, slot, dy > 0.0, cx);
                }
            }));
        let pan = div()
            .id(("inspector-send-pan", slot))
            .flex_none()
            .w(px(34.0))
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(tc.text_muted))
            .child(pan_label(send.pan))
            .on_scroll(cx.listener(move |this, e: &ScrollEvent, _, cx| {
                cx.stop_propagation();
                let dy = f32::from(e.delta.pixel_delta(px(WHEEL_PIXELS)).y);
                this.wheel_send_pan(id, slot, dy, cx);
            }));
        Some(
            div()
                .id(("inspector-send", slot))
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.0))
                .h(px(SEND_H))
                .px(px(6.0))
                .mb(px(4.0))
                .rounded(px(CHIP_RADIUS))
                .bg(Hsla::from(tc.control))
                .child(ring)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(FONT_CHIP))
                        .text_color(Hsla::from(if mute { tc.text_dim } else { tc.text }))
                        .child(name),
                )
                .child(level)
                .child(pan)
                .child(toggle("PRE", pre, true))
                .child(toggle("POST", !pre, false))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.open_send_menu_at(id, slot, e.position, window, cx);
                    }),
                ),
        )
    });
    let can_add = first_free_send(track).is_some() && !send_targets(project).is_empty();
    div()
        .flex()
        .flex_col()
        .flex_none()
        .children(rows)
        .when(can_add, |d| {
            d.child(
                div()
                    .id("inspector-send-add")
                    .flex()
                    .items_center()
                    .justify_center()
                    .h(px(SEND_H - 4.0))
                    .rounded(px(CHIP_RADIUS))
                    .border_1()
                    .border_color(Hsla::from(tc.border))
                    .cursor_pointer()
                    .hover(move |s| s.bg(Hsla::from(tc.control)))
                    .child(
                        icon(Icon::Plus)
                            .size(px(ICON_S))
                            .text_color(Hsla::from(tc.text_muted)),
                    )
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        this.open_add_send_menu(id, e.position(), cx);
                    })),
            )
        })
}

/// Ein Reiter je belegtem Insert Platz, der offene im Akzent gerahmt.
fn effect_tabs_row(
    mixer: &FullMixerView,
    track: &Track,
    t: &Theme,
    cx: &mut Context<FullMixerView>,
) -> impl IntoElement {
    let tc = *t;
    let active = mixer.inspector.nav.tab();
    let tabs = effect_tabs(track).map(|(slot, name)| {
        let on = active == Some(slot);
        div()
            .id(("inspector-tab", slot))
            .flex()
            .flex_none()
            .items_center()
            .h(px(TAB_H))
            .px(px(12.0))
            .rounded(px(CHIP_RADIUS))
            .border_1()
            .border_color(Hsla::from(if on { tc.accent } else { tc.border }))
            .cursor_pointer()
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(if on { tc.accent } else { tc.text }))
            .hover(move |s| s.bg(Hsla::from(tc.control)))
            .child(SharedString::from(name.to_string()))
            .on_click(cx.listener(move |this, _, _, cx| this.select_effect_tab(slot, cx)))
    });
    div()
        .flex()
        .flex_none()
        .flex_wrap()
        .gap(px(6.0))
        .pt(px(14.0))
        .pb(px(8.0))
        .mt(px(8.0))
        .border_t_1()
        .border_color(Hsla::from(t.border))
        .children(tabs)
}

/// Inhalt des offenen Reiters: beim EQ Kurve und Gains, sonst die ersten Regler, bei
/// unbekannten Effekten ein Hinweis. Ein Knopf öffnet das Effektfenster mit allen Reglern.
fn effect_panel(
    mixer: &mut FullMixerView,
    track: &Track,
    t: &Theme,
    cx: &mut Context<FullMixerView>,
) -> AnyElement {
    let tc = *t;
    let Some(slot) = mixer.inspector.nav.tab() else {
        mixer.inspector.knobs = None;
        return hint("Keine Effekte", t).into_any_element();
    };
    let Some(Slot::Plugin { name, .. }) = track.inserts.get(slot) else {
        mixer.inspector.knobs = None;
        return hint("Keine Effekte", t).into_any_element();
    };
    let id = track.id;
    let open_button = div()
        .id("inspector-open-effect")
        .flex()
        .flex_none()
        .items_center()
        .h(px(24.0))
        .px(px(10.0))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(tc.border))
        .cursor_pointer()
        .text_size(px(FONT_SMALL))
        .text_color(Hsla::from(tc.text_muted))
        .hover(move |s| s.bg(Hsla::from(tc.control)))
        .child("Fenster öffnen")
        .on_click(cx.listener(move |this, _, _, cx| {
            this.emit_mixer(MixerEvent::OpenEffect { track: id, slot }, cx);
        }));
    let Some(kind) = FxKind::from_name(name) else {
        mixer.inspector.knobs = None;
        return div()
            .flex()
            .flex_col()
            .gap(px(8.0))
            .child(hint("Keine Regler für diesen Effekt", t))
            .child(open_button)
            .into_any_element();
    };
    let key = (InsertOwner::Track(id), slot);
    if kind == FxKind::Eq {
        let fallback;
        let values = match mixer.inspector.fx.values(slot, kind) {
            Some(v) if mixer.inspector.fx.track == Some(id) => v,
            _ => {
                fallback = defaults(kind);
                &fallback
            }
        };
        mixer.inspector.eq.update(values);
    }
    mixer.ensure_tab_knobs(key, kind, cx);
    let knobs = mixer
        .inspector
        .knobs
        .as_ref()
        .map(|k| k.knobs.iter().map(|(_, e)| e.clone()).collect::<Vec<_>>())
        .unwrap_or_default();
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(10.0))
        .pb(px(PAD))
        .when(kind == FxKind::Eq, |d| {
            d.child(eq_view(&mixer.inspector.eq, t))
        })
        .child(div().flex().flex_none().justify_between().children(knobs))
        .child(open_button)
        .into_any_element()
}

/// Die EQ Kurve mit dB Achse, Frequenzen und Bandpunkten. Gezeichnet wird aus dem Puffer der
/// [`EqPlot`], ohne Rechnung und ohne Allokation beim Malen.
fn eq_view(plot: &EqPlot, t: &Theme) -> impl IntoElement {
    let points: [(f32, f32); PLOT_POINTS] = *plot.points();
    let markers = *plot.markers();
    let bg = field_bg(t);
    let grid = Hsla::from(t.border);
    let line = Hsla::from(t.accent);
    let dot_fill = Hsla::from(t.surface);
    let dot_ring = Hsla::from(t.text);
    let label = |text: &'static str| {
        div()
            .absolute()
            .text_size(px(FONT_SMALL - 1.0))
            .text_color(Hsla::from(t.text_muted))
            .child(text)
    };
    let db_labels = DB_TICKS
        .iter()
        .map(|&(db, text)| label(text).left(px(0.0)).top(px(y_frac(db) * PLOT_H - 6.0)));
    let freq_labels = FREQ_TICKS.iter().map(|&(hz, text)| {
        label(text)
            .left(px(AXIS_W + x_frac(hz) * PLOT_W - 8.0))
            .top(px(PLOT_H + 2.0))
    });
    let plot_canvas = canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window: &mut Window, _| {
            window.paint_quad(fill(bounds, bg));
            let (x0, y0) = (f32::from(bounds.origin.x), f32::from(bounds.origin.y));
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            for &(hz, _) in &FREQ_TICKS {
                let r = Bounds::new(point(px(x0 + x_frac(hz) * w), px(y0)), size(px(1.0), px(h)));
                window.paint_quad(fill(r, grid));
            }
            for &(db, _) in &DB_TICKS {
                let r = Bounds::new(point(px(x0), px(y0 + y_frac(db) * h)), size(px(w), px(1.0)));
                window.paint_quad(fill(r, grid));
            }
            let mut path = gpui::PathBuilder::stroke(px(2.0));
            for (i, &(hz, db)) in points.iter().enumerate() {
                let p = point(px(x0 + x_frac(hz) * w), px(y0 + y_frac(db) * h));
                if i == 0 {
                    path.move_to(p);
                } else {
                    path.line_to(p);
                }
            }
            if let Ok(path) = path.build() {
                window.paint_path(path, line);
            }
            for &(hz, db) in markers.iter().flatten() {
                let c = point(px(x0 + x_frac(hz) * w), px(y0 + y_frac(db) * h));
                let r = Bounds::new(
                    point(c.x - px(MARKER / 2.0), c.y - px(MARKER / 2.0)),
                    size(px(MARKER), px(MARKER)),
                );
                window.paint_quad(
                    fill(r, dot_fill)
                        .corner_radii(px(MARKER / 2.0))
                        .border_widths(px(1.5))
                        .border_color(dot_ring),
                );
            }
        },
    )
    .absolute()
    .left(px(AXIS_W))
    .top(px(0.0))
    .w(px(PLOT_W))
    .h(px(PLOT_H));
    div()
        .relative()
        .flex_none()
        .w(px(AXIS_W + PLOT_W))
        .h(px(PLOT_H + FREQ_LABEL_H))
        .rounded(px(FIELD_RADIUS))
        .child(plot_canvas)
        .children(db_labels)
        .children(freq_labels)
}

/// Griff zum Ziehen: vier Punkte untereinander.
fn grip(color: Hsla) -> gpui::Div {
    let dot = |_| div().size(px(2.0)).rounded_full().bg(color);
    div()
        .flex()
        .flex_col()
        .gap(px(2.0))
        .children((0..4).map(dot))
}
