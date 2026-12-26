//! Spur Einstellungsfenster: schwebende, verschiebbare Fenster wie "Channel Settings" in
//! FL Studio. Pro Spur eines, mehrere dürfen gleichzeitig offen sein.
//!
//! Die Ansicht zu [`crate::popup::track_settings_logic`]. Die Shell besitzt eine
//! [`TrackSettingsLayer`] und zeichnet sie über der Oberfläche, wie die Effektfenster
//! ([`crate::popup::effect`], ADR 0017). Ein Fenster hält keine eigenen Werte: es liest bei
//! jedem Zeichnen aus dem Projekt der Song Seite. Jede Bedienung geht als
//! [`MixerEvent`] an `Shell::apply_mixer` und wird dort zu
//! demselben Edit mit Undo wie im Mixer. Die Regler sind Ansichten, die vor dem Zeichnen auf den
//! Stand des Projekts gestellt werden (ihre Ereignisse sind nur Bedienung, nie Quelle).

use std::collections::HashMap;

use gpui::prelude::FluentBuilder;
use gpui::{
    Anchor, AnyElement, AppContext as _, Context, Div, Entity, FocusHandle, FontWeight, Hsla,
    InteractiveElement, IntoElement, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, ParentElement, Stateful, StatefulInteractiveElement, Styled, Subscription,
    TextOverflow, Window, anchored, deferred, div, point, px,
};
use rustdaw_model::{Project, SEND_SLOTS, TrackId};

use crate::assets::{Icon, icon};
use crate::design::{CHIP_RADIUS, FONT_CHIP, FONT_RULER, FONT_SMALL, POPUP_RADIUS};
use crate::history::TrackFlag;
use crate::layer;
use crate::link::InputPorts;
use crate::midi_learn::ControlTarget;
use crate::mixer::view::MixerEvent;
use crate::mixer::{InsertChoice, clamp_db};
use crate::palette::OpenCommandPalette;
use crate::popup::track_settings_logic::{
    InsertRow, SETTINGS_TITLE_H, SETTINGS_W, SendRow, TrackSettingsInfo, TrackSettingsWindows,
    add_send_event, color_event, flag_event, info, insert_event, output_event, pan_event, title,
    volume_event,
};
use crate::shell::midi_learn::with_midi_menu;
use crate::shell::{Redo, Shell, ShowMixer, ToggleMixerFull, TogglePage, Undo};
use crate::song::colors::swatches;
use crate::song::effect_menu::EffectMenu;
use crate::song::sends::send_targets;
use crate::song::track_input::{input_label, input_missing};
use crate::song::track_list::rgb_hsla;
use crate::song::track_manage_view::RenameTrack;
use crate::song::track_ops::{NameInput, normalize_name};
use crate::theme::Theme;
use crate::transport::TogglePlay;
use crate::widgets::caret::typed;
use crate::widgets::dropdown::{Dropdown, DropdownEvent};
use crate::widgets::input_meter::InputShow;
use crate::widgets::slider::{Scale, Slider, SliderEvent};
use crate::widgets::value_field::{format_db, format_pan};

/// Innenabstand des Rumpfes in Pixeln.
const PAD: f32 = 12.0;
/// Breite der Beschriftung links der Regler.
const LABEL_W: f32 = 84.0;
/// Länge der Bahn der Regler.
const SLIDER_W: f32 = 150.0;
/// Höhe einer Zeile.
const ROW_H: f32 = 26.0;
/// Seitenlänge eines Farbfelds.
const SWATCH: f32 = 18.0;

/// Ein laufendes Verschieben: das Fenster und wo in ihm gegriffen wurde.
#[derive(Clone, Copy, Debug)]
struct Drag {
    track: TrackId,
    grab: (f32, f32),
}

/// Die Bedienelemente eines Fensters, die eigene Ansichten sind.
struct Panel {
    theme: Theme,
    volume: Entity<Slider>,
    pan: Entity<Slider>,
    sends: Vec<Entity<Slider>>,
    output: Entity<Dropdown>,
    output_items: Vec<String>,
    add_send: Entity<Dropdown>,
    add_send_items: Vec<String>,
    _subscriptions: Vec<Subscription>,
}

impl Panel {
    fn new(info: &TrackSettingsInfo, theme: Theme, cx: &mut Context<Shell>) -> Self {
        let track = info.track;
        let volume =
            cx.new(|_| Slider::new(Scale::Level, info.volume_db, theme).with_width(SLIDER_W));
        let pan = cx.new(|_| Slider::new(Scale::Pan, info.pan, theme).with_width(SLIDER_W));
        let sends: Vec<Entity<Slider>> = (0..SEND_SLOTS)
            .map(|_| cx.new(|_| Slider::new(Scale::Level, 0.0, theme).with_width(110.0)))
            .collect();
        let output = cx.new(|_| {
            Dropdown::new(Vec::new(), None, theme)
                .with_width(SLIDER_W)
                .on_layer(layer::EFFECT_WINDOW)
        });
        let add_send = cx.new(|_| {
            Dropdown::new(Vec::new(), None, theme)
                .with_width(SLIDER_W)
                .on_layer(layer::EFFECT_WINDOW)
        });
        let mut subscriptions = vec![
            cx.subscribe(&volume, move |shell, _, e: &SliderEvent, cx| {
                let SliderEvent::Changed(db) = *e;
                shell.settings_emit(cx, |p| volume_event(p, track, db));
            }),
            cx.subscribe(&pan, move |shell, _, e: &SliderEvent, cx| {
                let SliderEvent::Changed(v) = *e;
                shell.settings_emit(cx, |p| pan_event(p, track, v));
            }),
            cx.subscribe(&output, move |shell, _, e: &DropdownEvent, cx| {
                let DropdownEvent::Selected(ix) = *e;
                shell.settings_emit(cx, |p| {
                    let outputs = info_of(p, track)?.outputs;
                    output_event(p, track, &outputs, ix)
                });
            }),
            cx.subscribe(&add_send, move |shell, _, e: &DropdownEvent, cx| {
                let DropdownEvent::Selected(ix) = *e;
                shell.settings_emit(cx, |p| add_send_event(p, track, ix));
            }),
        ];
        for (slot, slider) in sends.iter().enumerate() {
            subscriptions.push(cx.subscribe(slider, move |shell, _, e: &SliderEvent, cx| {
                let SliderEvent::Changed(db) = *e;
                shell.settings_emit(cx, |p| {
                    let t = p.track(track)?;
                    let send = t.sends.get(slot)?;
                    send.target?;
                    let to = clamp_db(db);
                    (send.level_db != to).then_some(MixerEvent::SendLevel { track, slot, to })
                });
            }));
        }
        Self {
            theme,
            volume,
            pan,
            sends,
            output,
            output_items: Vec::new(),
            add_send,
            add_send_items: Vec::new(),
            _subscriptions: subscriptions,
        }
    }

    /// Stellt die Regler auf den Stand des Projekts. Nur bei Abweichung, damit nichts neu
    /// zeichnet, was schon stimmt.
    fn sync(
        &mut self,
        info: &TrackSettingsInfo,
        targets: &[String],
        theme: Theme,
        cx: &mut Context<Shell>,
    ) {
        if self.theme != theme {
            self.theme = theme;
            for s in std::iter::once(&self.volume)
                .chain(std::iter::once(&self.pan))
                .chain(self.sends.iter())
            {
                s.update(cx, |s, cx| s.set_theme(theme, cx));
            }
            for d in [&self.output, &self.add_send] {
                d.update(cx, |d, cx| d.set_theme(theme, cx));
            }
        }
        if self.volume.read(cx).value() != info.volume_db {
            self.volume
                .update(cx, |s, cx| s.set_value(info.volume_db, cx));
        }
        if self.pan.read(cx).value() != info.pan {
            self.pan.update(cx, |s, cx| s.set_value(info.pan, cx));
        }
        for send in &info.sends {
            if let Some(slider) = self.sends.get(send.slot)
                && slider.read(cx).value() != send.level_db
            {
                slider.update(cx, |s, cx| s.set_value(send.level_db, cx));
            }
        }
        let outputs: Vec<String> = info.outputs.iter().map(|o| o.label.clone()).collect();
        if self.output_items != outputs {
            self.output_items.clone_from(&outputs);
            self.output.update(cx, |d, cx| d.set_items(outputs, cx));
        }
        if self.output.read(cx).state().selected() != info.output_selected {
            self.output
                .update(cx, |d, cx| d.set_selected(info.output_selected, cx));
        }
        if self.add_send_items != targets {
            self.add_send_items = targets.to_vec();
            let items = targets.to_vec();
            self.add_send.update(cx, |d, cx| d.set_items(items, cx));
        }
        // Die Wahl im "Send hinzufügen" Feld ist nur ein Auslöser, sie bleibt nicht stehen.
        if self.add_send.read(cx).state().selected().is_some() {
            self.add_send.update(cx, |d, cx| d.set_selected(None, cx));
        }
    }
}

/// Wie [`info`], ohne Zustand der Shell (für Ereignisse, die nur Ziele brauchen).
fn info_of(project: &Project, track: TrackId) -> Option<TrackSettingsInfo> {
    info(project, track, false, false)
}

/// Alle offenen Spur Einstellungsfenster samt Fokus, Namenseingabe und Verschieben, Teil der
/// Shell.
#[derive(Default)]
pub struct TrackSettingsLayer {
    windows: TrackSettingsWindows,
    focus: HashMap<TrackId, FocusHandle>,
    panels: HashMap<TrackId, Panel>,
    drag: Option<Drag>,
    /// Öffnen, das die Shell beim nächsten Zeichnen ausführt (dort gibt es das Fenster).
    pending: Vec<TrackId>,
    /// Die Spur, deren Name gerade getippt wird, mit dem Text.
    rename: Option<(TrackId, NameInput)>,
    /// Der freie Insert Platz, dessen Effektliste aufgeklappt ist.
    insert_menu: Option<(TrackId, usize)>,
    /// Eingänge des Geräts, von der Shell gesetzt.
    inputs: InputShow,
}

impl TrackSettingsLayer {
    /// Merkt vor, dass das Fenster der Spur geöffnet (oder nach vorn geholt) werden soll.
    pub fn request(&mut self, track: TrackId) {
        self.pending.push(track);
    }

    /// Übernimmt die Eingänge des Geräts.
    pub(crate) fn set_inputs(&mut self, inputs: InputShow) {
        self.inputs = inputs;
    }

    /// Die vorgemerkten Spuren, leert die Liste.
    pub fn take_requests(&mut self) -> Vec<TrackId> {
        std::mem::take(&mut self.pending)
    }

    /// Öffnet das Fenster oder holt es nach vorn, und gibt ihm den Fokus.
    pub fn open(&mut self, track: TrackId, window: &mut Window, cx: &mut Context<Shell>) {
        self.windows.open(track, size_of(window));
        let focus = self
            .focus
            .entry(track)
            .or_insert_with(|| cx.focus_handle())
            .clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    /// Die offenen Spuren von hinten nach vorn.
    pub fn tracks(&self) -> &[TrackId] {
        self.windows.tracks()
    }

    /// Ob das Fenster der Spur offen ist.
    pub fn is_open(&self, track: TrackId) -> bool {
        self.windows.is_open(track)
    }

    fn raise(&mut self, track: TrackId, window: &mut Window, cx: &mut Context<Shell>) {
        if self.windows.focus(track) {
            if let Some(focus) = self.focus.get(&track) {
                window.focus(focus, cx);
            }
            cx.notify();
        }
    }

    /// Schließt das Fenster. Der Fokus geht an das nächste Fenster, sonst an `fallback`.
    pub fn close(
        &mut self,
        track: TrackId,
        fallback: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        if self.windows.close(track) {
            self.after_close(&[track], fallback, window, cx);
        }
    }

    /// Räumt nach geschlossenen Fenstern auf und gibt den Fokus weiter.
    pub fn after_close(
        &mut self,
        closed: &[TrackId],
        fallback: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) {
        for track in closed {
            self.focus.remove(track);
            self.panels.remove(track);
        }
        if self.drag.is_some_and(|d| closed.contains(&d.track)) {
            self.drag = None;
        }
        if self
            .rename
            .as_ref()
            .is_some_and(|(t, _)| closed.contains(t))
        {
            self.rename = None;
        }
        if self.insert_menu.is_some_and(|(t, _)| closed.contains(&t)) {
            self.insert_menu = None;
        }
        let next = self.windows.top().and_then(|t| self.focus.get(&t));
        window.focus(next.unwrap_or(fallback), cx);
        cx.notify();
    }

    /// Schließt Fenster, deren Spur weg ist, und gibt sie zurück. Danach gehört
    /// [`TrackSettingsLayer::after_close`] aufgerufen.
    pub fn close_stale(&mut self, project: &Project) -> Vec<TrackId> {
        self.windows.sync(project)
    }

    /// Legt die Regler der offenen Fenster an und stellt sie auf den Stand des Projekts.
    pub fn prepare(
        &mut self,
        infos: &[TrackSettingsInfo],
        project: &Project,
        theme: &Theme,
        cx: &mut Context<Shell>,
    ) {
        let targets: Vec<String> = send_targets(project).into_iter().map(|t| t.name).collect();
        for info in infos {
            let panel = self
                .panels
                .entry(info.track)
                .or_insert_with(|| Panel::new(info, *theme, cx));
            panel.sync(info, &targets, *theme, cx);
        }
    }

    /// Die Fenster als Elemente, von hinten nach vorn, und beim Verschieben eine unsichtbare
    /// Fläche über allem. `infos` sind die Angaben je offenem Fenster in Reihenfolge von
    /// [`TrackSettingsLayer::tracks`].
    pub fn render(
        &self,
        infos: &[TrackSettingsInfo],
        project: &Project,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<Shell>,
    ) -> Vec<AnyElement> {
        let view = size_of(window);
        let mut out = Vec::with_capacity(infos.len() + 1);
        for info in infos {
            let (Some(pos), Some(focus), Some(panel)) = (
                self.windows.position(info.track, view),
                self.focus.get(&info.track),
                self.panels.get(&info.track),
            ) else {
                continue;
            };
            let renaming = self
                .rename
                .as_ref()
                .filter(|(t, _)| *t == info.track)
                .map(|(_, input)| input.text().to_string());
            let menu = self
                .insert_menu
                .filter(|(t, _)| *t == info.track)
                .map(|(_, slot)| slot);
            out.push(settings_window(
                info,
                project,
                Layout {
                    pos,
                    max_h: (view.1 - pos.1 - 8.0).max(SETTINGS_TITLE_H),
                    renaming,
                    menu,
                    ports: self.inputs.ports.clone(),
                },
                focus,
                panel,
                theme,
                cx,
            ));
        }
        if self.drag.is_some() {
            out.push(drag_surface(window, cx));
        }
        out
    }

    fn start_drag(&mut self, track: TrackId, mouse: (f32, f32), window: &Window) {
        if let Some(pos) = self.windows.position(track, size_of(window)) {
            self.drag = Some(Drag {
                track,
                grab: (mouse.0 - pos.0, mouse.1 - pos.1),
            });
        }
    }

    fn drag_to(&mut self, mouse: (f32, f32), window: &Window) {
        if let Some(d) = self.drag {
            let pos = (mouse.0 - d.grab.0, mouse.1 - d.grab.1);
            self.windows.move_to(d.track, pos, size_of(window));
        }
    }

    /// Taste im Fenster der Spur: beim Tippen des Namens Eingabe, sonst schließt Escape.
    fn key(
        &mut self,
        track: TrackId,
        event: &KeyDownEvent,
        fallback: &FocusHandle,
        window: &mut Window,
        cx: &mut Context<Shell>,
    ) -> Option<MixerEvent> {
        let k = &event.keystroke;
        let Some((_, input)) = self.rename.as_mut().filter(|(t, _)| *t == track) else {
            if k.key == "escape" {
                if self.insert_menu.take().is_none() {
                    self.close(track, fallback, window, cx);
                }
                cx.notify();
            }
            return None;
        };
        let mut done = None;
        match k.key.as_str() {
            "enter" => {
                let name = input.text().to_string();
                self.rename = None;
                done = normalize_name(&name).map(|name| MixerEvent::Rename { track, name });
            }
            "escape" => self.rename = None,
            "backspace" => input.backspace(),
            _ => {
                let m = &k.modifiers;
                if !(m.control || m.alt || m.platform)
                    && let Some(text) = &k.key_char
                {
                    input.push_text(text);
                }
            }
        }
        cx.notify();
        done
    }
}

/// Größe des Hauptfensters als Paar.
fn size_of(window: &Window) -> (f32, f32) {
    let v = window.viewport_size();
    (f32::from(v.width), f32::from(v.height))
}

fn mouse(p: gpui::Point<gpui::Pixels>) -> (f32, f32) {
    (f32::from(p.x), f32::from(p.y))
}

impl Shell {
    /// Baut aus dem Projekt der Song Seite ein Ereignis und wendet es wie im Mixer an.
    fn settings_emit(
        &mut self,
        cx: &mut Context<Self>,
        build: impl FnOnce(&Project) -> Option<MixerEvent>,
    ) {
        let event = build(self.song_page.read(cx).project());
        if let Some(event) = event {
            self.apply_mixer(&event, cx);
        }
    }
}

/// Unsichtbare Fläche über dem ganzen Fenster, solange ein Fenster gezogen wird.
fn drag_surface(window: &Window, cx: &mut Context<Shell>) -> AnyElement {
    let view = window.viewport_size();
    deferred(
        anchored()
            .position(point(px(0.0), px(0.0)))
            .anchor(Anchor::TopLeft)
            .child(
                div()
                    .id("track-settings-drag-surface")
                    .occlude()
                    .w(view.width)
                    .h(view.height)
                    .cursor_grabbing()
                    .on_mouse_move(cx.listener(|shell, e: &MouseMoveEvent, window, cx| {
                        if e.pressed_button == Some(MouseButton::Left) {
                            shell.track_settings.drag_to(mouse(e.position), window);
                        } else {
                            shell.track_settings.drag = None;
                        }
                        cx.notify();
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|shell, _: &MouseUpEvent, _, cx| {
                            shell.track_settings.drag = None;
                            cx.notify();
                        }),
                    ),
            ),
    )
    .with_priority(layer::EFFECT_DRAG)
    .into_any_element()
}

/// Wo und wie ein Fenster steht.
struct Layout {
    pos: (f32, f32),
    max_h: f32,
    renaming: Option<String>,
    menu: Option<usize>,
    ports: Option<std::rc::Rc<InputPorts>>,
}

/// Ein Knopf, der beim Drücken `f` ausführt.
fn button(
    id: String,
    label: impl Into<gpui::SharedString>,
    on: bool,
    t: &Theme,
    cx: &mut Context<Shell>,
    f: impl Fn(&mut Shell, &mut Window, &mut Context<Shell>) + 'static,
) -> Stateful<Div> {
    let t = *t;
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(22.0))
        .min_w(px(26.0))
        .px(px(8.0))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(if on { t.accent } else { t.border }))
        .bg(Hsla::from(if on { t.accent } else { t.control }))
        .text_size(px(FONT_CHIP))
        .font_weight(FontWeight::MEDIUM)
        .text_color(Hsla::from(if on { t.background } else { t.text }))
        .cursor_pointer()
        .hover(move |s| s.border_color(Hsla::from(t.border_strong)))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _: &MouseDownEvent, window, cx| f(shell, window, cx)),
        )
        .child(label.into())
}

/// Beschriftung links einer Zeile.
fn row(label: &'static str, content: impl IntoElement, t: &Theme) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(8.0))
        .h(px(ROW_H))
        .child(
            div()
                .flex_none()
                .w(px(LABEL_W))
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text_muted))
                .child(label),
        )
        .child(content)
}

fn section(text: &'static str, t: &Theme) -> Div {
    div()
        .flex_none()
        .pt(px(8.0))
        .pb(px(2.0))
        .text_size(px(FONT_CHIP))
        .font_weight(FontWeight::MEDIUM)
        .text_color(Hsla::from(t.text_muted))
        .child(text)
}

fn value_text(text: String, t: &Theme) -> Div {
    div()
        .flex_none()
        .w(px(64.0))
        .text_size(px(FONT_SMALL))
        .text_color(Hsla::from(t.text_dim))
        .child(text)
}

/// Namensfeld: Text mit Klick zum Ändern, beim Tippen mit Schreibmarke.
fn name_field(
    info: &TrackSettingsInfo,
    renaming: Option<&str>,
    t: &Theme,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let track = info.track;
    let field = div()
        .id(format!("ts-name-{}", track.0))
        .flex()
        .flex_1()
        .items_center()
        .h(px(ROW_H))
        .px(px(8.0))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(if renaming.is_some() {
            t.accent
        } else {
            t.border
        }))
        .bg(Hsla::from(t.control))
        .text_size(px(FONT_RULER))
        .overflow_hidden()
        .whitespace_nowrap();
    match renaming {
        Some(text) => field.child(typed(text.to_owned())),
        None => field.cursor_text().child(info.name.clone()).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _: &MouseDownEvent, window, cx| {
                let name = shell
                    .song_page
                    .read(cx)
                    .project()
                    .track(track)
                    .map(|t| t.name.clone());
                if let Some(name) = name {
                    shell.track_settings.rename = Some((track, NameInput::new(&name)));
                    if let Some(focus) = shell.track_settings.focus.get(&track) {
                        window.focus(focus, cx);
                    }
                    cx.notify();
                }
            }),
        ),
    }
}

/// Die Palette: ein Feld je Farbe, das aktuelle mit Ring, benutzte mit Punkt.
fn color_grid(
    info: &TrackSettingsInfo,
    project: &Project,
    t: &Theme,
    cx: &mut Context<Shell>,
) -> Div {
    let track = info.track;
    let mut grid = div()
        .flex()
        .flex_wrap()
        .gap(px(5.0))
        .max_w(px(SETTINGS_W - 2.0 * PAD));
    for (i, sw) in swatches(project, &t.track_palette, track)
        .into_iter()
        .enumerate()
    {
        let color = sw.color;
        grid = grid.child(
            div()
                .id(format!("ts-color-{}-{i}", track.0))
                .flex()
                .items_center()
                .justify_center()
                .size(px(SWATCH))
                .rounded(px(CHIP_RADIUS))
                .bg(rgb_hsla(color))
                .cursor_pointer()
                .when(sw.current, |d| {
                    d.border_2().border_color(Hsla::from(t.text))
                })
                .when(sw.used_by.is_some() && !sw.current, |d| {
                    d.child(
                        div()
                            .size(px(4.0))
                            .rounded_full()
                            .bg(Hsla::from(t.background)),
                    )
                })
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _: &MouseDownEvent, _, cx| {
                        shell.settings_emit(cx, |p| color_event(p, track, color));
                    }),
                ),
        );
    }
    grid
}

/// Das Feld "Eingang": ein Klick öffnet die Wahl der Shell.
fn input_field(
    info: &TrackSettingsInfo,
    ports: Option<&InputPorts>,
    t: &Theme,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let (track, tc) = (info.track, *t);
    let missing = input_missing(info.input, ports);
    div()
        .id(format!("ts-input-{}", track.0))
        .flex()
        .flex_1()
        .min_w_0()
        .items_center()
        .h(px(22.0))
        .px(px(8.0))
        .rounded(px(CHIP_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border))
        .bg(Hsla::from(t.control))
        .text_size(px(FONT_CHIP))
        .text_color(Hsla::from(if missing { t.meter_warn } else { t.text }))
        .cursor_pointer()
        .hover(move |s| s.border_color(Hsla::from(tc.border_strong)))
        .on_click(cx.listener(move |shell, e: &gpui::ClickEvent, _, cx| {
            shell.open_input_menu(track, e.position(), cx);
        }))
        .child(
            div()
                .min_w_0()
                .truncate()
                .child(input_label(info.input, ports)),
        )
}

fn insert_rows(
    info: &TrackSettingsInfo,
    menu: Option<usize>,
    t: &Theme,
    cx: &mut Context<Shell>,
) -> Vec<AnyElement> {
    let track = info.track;
    let mut out = Vec::new();
    for InsertRow {
        slot,
        letter,
        name,
        bypass,
    } in info.inserts.clone()
    {
        let tc = *t;
        let letter_el = div()
            .flex_none()
            .w(px(16.0))
            .text_size(px(FONT_SMALL))
            .text_color(Hsla::from(t.text_dim))
            .child(letter.to_string());
        let line = match name {
            Some(name) => div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.0))
                .h(px(24.0))
                .child(letter_el)
                .child(
                    div()
                        .id(format!("ts-insert-{}-{slot}", track.0))
                        .flex()
                        .flex_1()
                        .items_center()
                        .h(px(22.0))
                        .px(px(8.0))
                        .rounded(px(CHIP_RADIUS))
                        .border_1()
                        .border_color(Hsla::from(t.border))
                        .bg(Hsla::from(t.control))
                        .text_size(px(FONT_CHIP))
                        .text_color(Hsla::from(if bypass { t.text_dim } else { t.text }))
                        .cursor_pointer()
                        .hover(move |s| s.border_color(Hsla::from(tc.border_strong)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |shell, _: &MouseDownEvent, _, cx| {
                                shell.apply_mixer(&MixerEvent::OpenEffect { track, slot }, cx);
                            }),
                        )
                        .child(name),
                )
                .child(button(
                    format!("ts-bypass-{}-{slot}", track.0),
                    "Bypass",
                    bypass,
                    t,
                    cx,
                    move |shell, _, cx| shell.apply_mixer(&MixerEvent::Bypass { track, slot }, cx),
                ))
                .child(button(
                    format!("ts-remove-{}-{slot}", track.0),
                    "\u{d7}",
                    false,
                    t,
                    cx,
                    move |shell, _, cx| {
                        shell.apply_mixer(
                            &MixerEvent::Insert {
                                track,
                                slot,
                                choice: InsertChoice::Remove,
                            },
                            cx,
                        );
                    },
                )),
            None => div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.0))
                .h(px(24.0))
                .child(letter_el)
                .child(
                    div()
                        .id(format!("ts-insert-{}-{slot}", track.0))
                        .flex()
                        .flex_1()
                        .items_center()
                        .h(px(22.0))
                        .px(px(8.0))
                        .rounded(px(CHIP_RADIUS))
                        .border_1()
                        .border_color(Hsla::from(t.border))
                        .text_size(px(FONT_CHIP))
                        .text_color(Hsla::from(t.text_dim))
                        .cursor_pointer()
                        .hover(move |s| s.border_color(Hsla::from(tc.border_strong)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |shell, _: &MouseDownEvent, _, cx| {
                                let open = shell.track_settings.insert_menu == Some((track, slot));
                                shell.track_settings.insert_menu =
                                    if open { None } else { Some((track, slot)) };
                                cx.notify();
                            }),
                        )
                        .child("+ Effekt"),
                ),
        };
        out.push(line.into_any_element());
        if menu == Some(slot) {
            let list = EffectMenu::new(
                format!("ts-effects-{}-{slot}", track.0),
                info.kind == rustdaw_model::TrackKind::Midi,
                t,
                cx.listener(move |shell, index: &usize, _, cx| {
                    let index = *index;
                    shell.track_settings.insert_menu = None;
                    shell.settings_emit(cx, |p| insert_event(p, track, slot, index));
                    cx.notify();
                }),
                cx.listener(|shell, _: &(), _, cx| {
                    shell.track_settings.insert_menu = None;
                    cx.notify();
                }),
            )
            .inline();
            let list = div().flex_none().ml(px(22.0)).mb(px(2.0)).child(list);
            out.push(list.into_any_element());
        }
    }
    out
}

fn send_row(
    info: &TrackSettingsInfo,
    send: &SendRow,
    slider: &Entity<Slider>,
    t: &Theme,
    cx: &mut Context<Shell>,
) -> Div {
    let track = info.track;
    let slot = send.slot;
    let pre = send.pre_fader;
    let mute = send.mute;
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.0))
        .h(px(26.0))
        .child(
            div()
                .flex_none()
                .w(px(16.0))
                .text_size(px(FONT_SMALL))
                .text_color(Hsla::from(t.text_dim))
                .child(send.letter.to_string()),
        )
        .child(
            div()
                .flex_none()
                .w(px(64.0))
                .overflow_hidden()
                .whitespace_nowrap()
                .text_overflow(TextOverflow::Truncate("\u{2026}".into()))
                .text_size(px(FONT_CHIP))
                .child(send.target.clone()),
        )
        .child(slider.clone())
        .child(
            div()
                .flex_none()
                .w(px(34.0))
                .text_size(px(FONT_SMALL))
                .text_color(Hsla::from(t.text_dim))
                .child(format!("{:.0}", send.level_db)),
        )
        .child(button(
            format!("ts-send-pre-{}-{slot}", track.0),
            if pre { "PRE" } else { "POST" },
            false,
            t,
            cx,
            move |shell, _, cx| {
                shell.apply_mixer(
                    &MixerEvent::SendPrePost {
                        track,
                        slot,
                        pre: !pre,
                    },
                    cx,
                );
            },
        ))
        .child(button(
            format!("ts-send-mute-{}-{slot}", track.0),
            "M",
            mute,
            t,
            cx,
            move |shell, _, cx| {
                shell.apply_mixer(
                    &MixerEvent::SendMute {
                        track,
                        slot,
                        mute: !mute,
                    },
                    cx,
                );
            },
        ))
        .child(button(
            format!("ts-send-remove-{}-{slot}", track.0),
            "\u{d7}",
            false,
            t,
            cx,
            move |shell, _, cx| shell.apply_mixer(&MixerEvent::RemoveSend { track, slot }, cx),
        ))
}

/// Ein Fenster an der Stelle `layout.pos`: Titelleiste in Spurfarbe, darunter der Rumpf.
fn settings_window(
    info: &TrackSettingsInfo,
    project: &Project,
    layout: Layout,
    focus: &FocusHandle,
    panel: &Panel,
    theme: &Theme,
    cx: &mut Context<Shell>,
) -> AnyElement {
    let t = *theme;
    let track = info.track;
    let text = Hsla::from(t.text);
    let renaming = layout.renaming.is_some();
    let close = move |shell: &mut Shell, window: &mut Window, cx: &mut Context<Shell>| {
        let fallback = shell.focus_handle().clone();
        shell.track_settings.close(track, &fallback, window, cx);
    };
    let swatch = rgb_hsla(info.color);
    let title_bar = div()
        .id(format!("ts-title-{}", track.0))
        .flex()
        .items_center()
        .flex_none()
        .h(px(SETTINGS_TITLE_H))
        .pl(px(PAD))
        .pr(px(6.0))
        .gap(px(8.0))
        .border_b_1()
        .border_color(Hsla::from(t.border))
        .bg(swatch.opacity(0.28))
        .cursor_grab()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, e: &MouseDownEvent, window, cx| {
                shell.track_settings.raise(track, window, cx);
                shell
                    .track_settings
                    .start_drag(track, mouse(e.position), window);
                cx.notify();
            }),
        )
        .child(div().flex_none().size(px(12.0)).rounded(px(3.0)).bg(swatch))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_overflow(TextOverflow::Truncate("\u{2026}".into()))
                .text_size(px(FONT_RULER))
                .font_weight(FontWeight::MEDIUM)
                .child(title(&info.name)),
        )
        .child(
            div()
                .id(format!("ts-close-{}", track.0))
                .flex_none()
                .size(px(20.0))
                .cursor_pointer()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |shell, _: &MouseDownEvent, window, cx| {
                        // Kein Ziehen aus dem Kreuz heraus.
                        cx.stop_propagation();
                        close(shell, window, cx);
                    }),
                )
                .child(icon(Icon::Close).w(px(20.0)).h(px(20.0)).text_color(text)),
        );

    let mut body = div()
        .id(format!("ts-body-{}", track.0))
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .overflow_y_scroll()
        .p(px(PAD))
        .child(row(
            "Name",
            name_field(info, layout.renaming.as_deref(), &t, cx),
            &t,
        ))
        .child(row("Farbe", div(), &t))
        .child(color_grid(info, project, &t, cx))
        .child(row(
            "Lautstärke",
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(with_midi_menu(
                    div().child(panel.volume.clone()),
                    ControlTarget::TrackVolume(track),
                    cx,
                ))
                .child(value_text(format_db(info.volume_db), &t)),
            &t,
        ))
        .child(row(
            "Pan",
            div()
                .flex()
                .items_center()
                .gap(px(8.0))
                .child(with_midi_menu(
                    div().child(panel.pan.clone()),
                    ControlTarget::TrackPan(track),
                    cx,
                ))
                .child(value_text(format_pan(info.pan), &t)),
            &t,
        ));
    let mut flags = div().flex().items_center().gap(px(6.0));
    flags = flags
        .child(button(
            format!("ts-mute-{}", track.0),
            "Mute",
            info.mute,
            &t,
            cx,
            move |shell, _, cx| {
                shell.settings_emit(cx, |p| flag_event(p, track, TrackFlag::Mute));
            },
        ))
        .child(button(
            format!("ts-solo-{}", track.0),
            "Solo",
            info.solo,
            &t,
            cx,
            move |shell, _, cx| {
                shell.settings_emit(cx, |p| flag_event(p, track, TrackFlag::Solo));
            },
        ));
    if info.has_rec {
        flags = flags.child(button(
            format!("ts-rec-{}", track.0),
            "Rec",
            info.rec_arm,
            &t,
            cx,
            move |shell, _, cx| {
                shell.settings_emit(cx, |p| flag_event(p, track, TrackFlag::RecArm));
            },
        ));
    }
    if info.has_monitor {
        flags = flags.child(button(
            format!("ts-monitor-{}", track.0),
            "Monitor",
            info.monitor,
            &t,
            cx,
            move |shell, _, cx| shell.toggle_monitor(track, cx),
        ));
    }
    body = body
        .child(row("Schalter", flags, &t))
        .children(info.has_monitor.then(|| {
            row(
                "Eingang",
                input_field(info, layout.ports.as_deref(), &t, cx),
                &t,
            )
        }))
        .child(row("Ausgang", panel.output.clone(), &t))
        .child(section("Inserts", &t))
        .children(insert_rows(info, layout.menu, &t, cx));
    if info.can_send {
        body = body.child(section("Sends", &t));
        for send in &info.sends {
            if let Some(slider) = panel.sends.get(send.slot) {
                body = body.child(send_row(info, send, slider, &t, cx));
            }
        }
        if info.sends.len() < SEND_SLOTS {
            body = body.child(row("Send hinzufügen", panel.add_send.clone(), &t));
        }
    }
    let frozen = info.frozen;
    body = body
        .child(section("Freeze", &t))
        .child(div().flex().child(button(
            format!("ts-freeze-{}", track.0),
            if frozen {
                "Auftauen"
            } else {
                "Spur einfrieren"
            },
            frozen,
            &t,
            cx,
            move |shell, _, cx| shell.settings_freeze(track, frozen, cx),
        )));

    let panel_el = div()
        .id(format!("ts-window-{}", track.0))
        .key_context("TrackSettingsWindow")
        .track_focus(focus)
        .occlude()
        .flex()
        .flex_col()
        .w(px(SETTINGS_W))
        .max_h(px(layout.max_h))
        .rounded(px(POPUP_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .bg(Hsla::from(t.panel))
        .shadow_lg()
        .text_color(text)
        .on_key_down(cx.listener(move |shell, e: &KeyDownEvent, window, cx| {
            let fallback = shell.focus_handle().clone();
            let event = shell.track_settings.key(track, e, &fallback, window, cx);
            if let Some(event) = event {
                shell.apply_mixer(&event, cx);
            }
        }))
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |shell, _: &MouseDownEvent, window, cx| {
                shell.track_settings.raise(track, window, cx);
            }),
        )
        // Beim Tippen des Namens gehören Leertaste, Undo und die Palette dem Feld.
        .when(renaming, |d| {
            d.on_action(cx.listener(move |shell, _: &TogglePlay, _, cx| {
                if let Some((_, input)) = shell.track_settings.rename.as_mut() {
                    input.push_text(" ");
                }
                cx.notify();
            }))
            .on_action(cx.listener(|_, _: &TogglePage, _, _| {}))
            .on_action(cx.listener(|_, _: &ShowMixer, _, _| {}))
            .on_action(cx.listener(|_, _: &ToggleMixerFull, _, _| {}))
            .on_action(cx.listener(|_, _: &Undo, _, _| {}))
            .on_action(cx.listener(|_, _: &Redo, _, _| {}))
            .on_action(cx.listener(|_, _: &OpenCommandPalette, _, _| {}))
            .on_action(cx.listener(|_, _: &RenameTrack, _, _| {}))
        })
        .child(title_bar)
        .child(body);
    deferred(
        anchored()
            .position(point(px(layout.pos.0), px(layout.pos.1)))
            .anchor(Anchor::TopLeft)
            .child(panel_el),
    )
    .with_priority(layer::EFFECT_WINDOW)
    .into_any_element()
}
