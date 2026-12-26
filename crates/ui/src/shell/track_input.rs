//! Eingang je Spur in der Shell (ADR 0027, Nachtrag "Eingang je Spur"): sagt der Engine, welche
//! Eingänge gebraucht werden, verteilt ihre Pegel an die Ansichten, zeigt die Wahl des Eingangs
//! und bietet nach einer einseitigen Stereo Aufnahme "Als Mono" an.

use std::collections::HashMap;
use std::rc::Rc;

use gpui::{AnyElement, Point, anchored};

use super::*;
use crate::design::{FIELD_RADIUS, FONT_CHIP, INSERT_MENU_ITEM_H, INSERT_MENU_PAD_X, MENU_MAX_H};
use crate::link::InputRoute;
use crate::pages::song::{TakeFiles, TakeJob};
use crate::song::record_status::{OneSided, one_sided_text};
use crate::song::track_input::{
    input_label, input_missing, input_options, input_routes, record_tracks,
};
use crate::widgets::input_meter::{InputMeter, InputShow};

/// Breite der Liste der Eingänge.
const MENU_W: f32 = 270.0;

/// Der Stand der Eingänge.
#[derive(Default)]
pub(super) struct InputHost {
    /// Zuletzt gemeldete Spuren.
    routes: Vec<InputRoute>,
    /// Was die Ansichten zeigen.
    show: InputShow,
    /// Spuren, deren fehlender Eingang schon gemeldet ist, damit es nur einmal in der Leiste
    /// steht.
    told: Vec<InputRoute>,
    /// Die offene Wahl: Spur und Stelle im Fenster.
    menu: Option<(TrackId, Point<Pixels>)>,
    /// Fängt Escape ab, solange die Wahl offen ist.
    keys: Option<Subscription>,
    /// Aufnahmen, für die "Als Mono" angeboten wird.
    offer: Vec<OneSided>,
}

impl Shell {
    /// Meldet der Engine die scharfen und mitgehörten Spuren samt ihrer Eingänge, nur bei einer
    /// Änderung. Ohne solche Spuren schließt sie das Gerät.
    pub(super) fn sync_inputs(&mut self, cx: &mut Context<Self>) {
        let project = self.song_page.read(cx).project();
        let routes = input_routes(project, self.monitor.on_set());
        if routes == self.inputs.routes {
            return;
        }
        self.state.set_inputs(&routes);
        if !routes.is_empty() {
            // Seit dem letzten Mal kann ein anderes Gerät da sein.
            self.state.request_input_ports();
        }
        let theme = self.theme;
        let old = &self.inputs.show.meters;
        let meters: HashMap<_, _> = routes
            .iter()
            .map(|r| {
                let known = old.get(&r.track).cloned();
                let meter = known.unwrap_or_else(|| cx.new(|_| InputMeter::new(theme)));
                (r.track, meter)
            })
            .collect();
        let same = meters.len() == old.len() && meters.keys().all(|id| old.contains_key(id));
        self.inputs.routes = routes;
        if !same {
            self.inputs.show.meters = Rc::new(meters);
            self.show_inputs(cx);
        }
        self.tell_missing_inputs(cx);
    }

    /// Gibt den Stand an alle Ansichten.
    fn show_inputs(&mut self, cx: &mut Context<Self>) {
        let show = &self.inputs.show;
        self.track_settings.set_inputs(show.clone());
        self.song_page
            .update(cx, |page, cx| page.set_inputs(show.clone(), cx));
        self.mixer
            .update(cx, |mixer, cx| mixer.set_inputs(show.clone(), cx));
        self.full_mixer
            .update(cx, |mixer, cx| mixer.set_inputs(show.clone(), cx));
        cx.notify();
    }

    /// Ein Takt: Pegel und Eingänge des Geräts.
    pub(super) fn tick_inputs(&mut self, dt: f32, cx: &mut Context<Self>) {
        let ports = self.state.input_ports();
        if ports.as_ref() != self.inputs.show.ports.as_deref() {
            self.inputs.show.ports = ports.map(Rc::new);
            self.show_inputs(cx);
            self.tell_missing_inputs(cx);
        }
        let peaks = self.state.take_input_peaks();
        let theme = self.theme;
        for (track, meter) in self.inputs.show.meters.iter() {
            let peak = peaks
                .iter()
                .filter(|p| p.track == *track)
                .fold(0.0f32, |max, p| max.max(p.left).max(p.right));
            meter.update(cx, |meter, cx| meter.tick(dt, peak, theme, cx));
        }
    }

    /// Sagt einmal, wenn eine Spur einen Eingang will, den das Gerät nicht hat.
    fn tell_missing_inputs(&mut self, cx: &mut Context<Self>) {
        let host = &mut self.inputs;
        let ports = host.show.ports.as_deref();
        let missing: Vec<InputRoute> = host
            .routes
            .iter()
            .filter(|r| input_missing(r.input, ports))
            .copied()
            .collect();
        let told = |r: &InputRoute| {
            let mut told = host.told.iter();
            told.any(|t| (t.track, t.input) == (r.track, r.input))
        };
        let text = missing.iter().find(|r| !told(r)).and_then(|r| {
            let track = self.song_page.read(cx).project().track(r.track)?;
            Some(format!("{}: {}", track.name, input_label(r.input, ports)))
        });
        host.told = missing;
        if let Some(text) = text {
            self.status = Some((text.into(), Instant::now()));
            cx.notify();
        }
    }

    /// Beginnt die Aufnahme aller scharfen Spuren, jede von ihrem Eingang.
    pub(super) fn start_inputs(&mut self, cx: &mut Context<Self>) {
        // Die Frage zur letzten Aufnahme ist mit einer neuen erledigt.
        self.inputs.offer.clear();
        for meter in self.inputs.show.meters.values() {
            meter.update(cx, |meter, cx| meter.reset_clip(cx));
        }
        let tracks = record_tracks(self.song_page.read(cx).project());
        self.state.record_start(tracks);
    }

    /// Reicht eine fertige Aufnahme an die Song Seite.
    pub(super) fn land_take(
        &mut self,
        files: TakeFiles,
        timing: TakeTiming,
        note: Option<String>,
        cx: &mut Context<Self>,
    ) {
        let job = TakeJob {
            files,
            timing,
            punch: self.punch_take.take(),
            looped: self.loop_take.take(),
            note,
        };
        self.song_page
            .update(cx, |page, cx| page.import_recording(job, cx));
    }

    /// Öffnet die Wahl des Eingangs der Spur an der Stelle `at`.
    pub(crate) fn open_input_menu(
        &mut self,
        track: TrackId,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.state.request_input_ports();
        self.inputs.menu = Some((track, at));
        let shell = cx.weak_entity();
        self.inputs.keys = Some(cx.intercept_keystrokes(move |event, _, cx| {
            if event.keystroke.key == "escape" {
                cx.stop_propagation();
                // Schlägt das fehl, ist die Shell weg und mit ihr die Wahl.
                shell
                    .update(cx, |shell, cx| shell.close_input_menu(cx))
                    .ok();
            }
        }));
        cx.notify();
    }

    fn close_input_menu(&mut self, cx: &mut Context<Self>) {
        self.inputs.menu = None;
        self.inputs.keys = None;
        cx.notify();
    }

    /// Die offene Wahl des Eingangs.
    pub(super) fn input_menu(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme;
        let (id, at) = self.inputs.menu?;
        let track = self.song_page.read(cx).project().track(id)?;
        let ports = self.inputs.show.ports.as_deref();
        let row = || {
            div()
                .flex()
                .flex_none()
                .items_center()
                .h(px(INSERT_MENU_ITEM_H))
                .px(px(INSERT_MENU_PAD_X))
        };
        let head = row().text_color(Hsla::from(t.text_muted)).child(
            div()
                .truncate()
                .child(format!("Eingang von {}", track.name)),
        );
        let wait = ports.is_none().then(|| {
            row()
                .text_color(Hsla::from(t.text_dim))
                .child("Eingänge des Geräts noch nicht bekannt")
        });
        let options = input_options(track.input, ports);
        let options = options.into_iter().enumerate().map(|(i, option)| {
            let input = option.input;
            let color = if option.missing {
                t.meter_warn
            } else if option.current {
                t.accent
            } else {
                t.text
            };
            row()
                .id(("input-option", i))
                .debug_selector(move || format!("input-option-{i}"))
                .cursor_pointer()
                .text_color(Hsla::from(color))
                .hover(|s| s.bg(Hsla::from(t.control)))
                .child(div().truncate().child(option.label))
                .on_click(cx.listener(move |shell, _, _, cx| {
                    shell.close_input_menu(cx);
                    shell.apply_mixer(&MixerEvent::Input { track: id, input }, cx);
                }))
        });
        let panel = div()
            .id("input-menu")
            .debug_selector(|| "input-menu".into())
            .flex()
            .flex_col()
            .w(px(MENU_W))
            .max_h(px(MENU_MAX_H))
            .overflow_y_scroll()
            .py_1()
            .occlude()
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .text_size(px(FONT_CHIP))
            .on_mouse_down_out(cx.listener(|shell, _: &MouseDownEvent, _, cx| {
                shell.close_input_menu(cx);
            }))
            .child(head)
            .children(options)
            .children(wait);
        Some(
            deferred(
                anchored()
                    .position(at)
                    .anchor(gpui::Anchor::TopLeft)
                    .snap_to_window_with_margin(px(8.0))
                    .child(panel),
            )
            .with_priority(layer::MENU)
            .into_any_element(),
        )
    }

    /// Merkt sich einseitige Aufnahmen und bietet "Als Mono" an. Geändert wird nur auf den Klick.
    pub(super) fn offer_mono(&mut self, found: &[OneSided], cx: &mut Context<Self>) {
        self.inputs.offer = found.to_vec();
        cx.notify();
    }

    /// Das Angebot "Als Mono" unten in der Mitte der Seite.
    pub(super) fn mono_offer(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.inputs.offer.is_empty() {
            return None;
        }
        let t = self.theme;
        let button = |id: &'static str, label: &'static str, strong: bool| {
            let (bg, text) = if strong {
                (t.accent, t.background)
            } else {
                (t.control, t.text)
            };
            div()
                .id(id)
                .debug_selector(move || id.into())
                .flex_none()
                .px(px(10.0))
                .py(px(4.0))
                .rounded(px(FIELD_RADIUS))
                .bg(Hsla::from(bg))
                .text_color(Hsla::from(text))
                .cursor_pointer()
                .child(label)
        };
        let bar = div()
            .debug_selector(|| "mono-offer".into())
            .flex()
            .items_center()
            .gap(px(12.0))
            .px(px(14.0))
            .py(px(8.0))
            .occlude()
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .child(one_sided_text(&self.inputs.offer))
            .child(button("mono-take", "Als Mono", true).on_click(cx.listener(
                |shell, _, _, cx| {
                    let found = std::mem::take(&mut shell.inputs.offer);
                    shell
                        .song_page
                        .update(cx, |page, cx| page.record_as_mono(found, cx));
                    cx.notify();
                },
            )))
            .child(
                button("mono-keep", "So lassen", false).on_click(cx.listener(|shell, _, _, cx| {
                    shell.inputs.offer.clear();
                    cx.notify();
                })),
            );
        Some(
            div()
                .absolute()
                .bottom(px(28.0))
                .left_0()
                .w_full()
                .flex()
                .justify_center()
                .child(bar)
                .into_any_element(),
        )
    }
}
