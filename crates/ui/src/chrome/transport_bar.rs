//! Transportleiste: Zum Anfang, Play, Pause, Stop, Aufnahme, Schleife, Metronom, Zeit, Tempo,
//! Taktart, Umschalter SONG und BEAT und die Dock Knöpfe.
//!
//! Zeile 2 des Entwurfs. Die Abstände stehen als dehnbare Lücken mit den Werten des Bildes
//! (Pixel bei 1672 Breite) als Obergrenze.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    ParentElement, Render, ScrollEvent, Stateful, StatefulInteractiveElement, Styled, Window, div,
    px,
};
use rustdaw_model::Tick;

use super::parts::{divider, gap, spacer, tabular_nums};
use super::popup::{TransportPopup, grid_label};
use super::popup_view::{
    anchored_below, auto_bpm_panel, click_panel, count_in_panel, grid_panel, panel_if,
};
use super::state::ChromeState;
use super::time_display::{bpm_text, format_time, sig_text};
use super::volume_slider::{self, VolumeProps};
use crate::assets::{Icon, icon};
use crate::bpm_ask::BpmAnswer;
use crate::design::{
    CHIP_RADIUS, FONT_CHIP, FONT_SMALL, FONT_TIME, FONT_TITLE, FONT_TRACK, ICON_XL,
    TRANSPORT_BUTTON, TRANSPORT_H,
};
use crate::dock::{DockLayout, DockSide};
use crate::pages::{Page, switcher};
use crate::palette::OpenCommandPalette;
use crate::shell::bpm_entry::BpmEntry;
use crate::shell::{Redo, Shell, Undo};
use crate::theme::{Color, Theme};
use crate::timeline::viewport::Snap;
use crate::transport::{BPM_STEP, BPM_STEP_FAST, TransportState};
use crate::widgets::caret::typed;
use crate::widgets::floating::Floating;

/// Beschriftung unter Play, solange es auf ladende Audio Quellen wartet.
pub const PLAY_WAITING_LABEL: &str = "Lädt…";
/// Mindestbreite des Felds zum Eintippen des Tempos, damit die Leiste beim Tippen kaum springt.
const BPM_INPUT_W: f32 = 72.0;

/// Was die Transportleiste pro Bild braucht, aus der Shell zusammengestellt.
pub struct TransportBarProps<'a> {
    /// Zustand der Leisten (Taktart, Knöpfe ohne Engine Wirkung).
    pub chrome: &'a ChromeState,
    /// Farben.
    pub theme: &'a Theme,
    /// Play und Tempo, wie die Engine sie bestätigt hat.
    pub transport: &'a TransportState,
    /// Play wartet auf ladende Audio Quellen, der Knopf zeigt "Lädt…".
    pub play_waiting: bool,
    /// Die Wiedergabe ist angehalten, der Pause Knopf leuchtet.
    pub paused: bool,
    /// Position des Abspielkopfs, derselbe Tick, den die Zeitleiste zeichnet.
    pub playhead: Tick,
    /// Tempo der Tempo Karte an der Abspielposition (ADR 0041), siehe [`shown_bpm`].
    pub bpm_at_playhead: f32,
    /// Aktive Seite für den Umschalter.
    pub page: Page,
    /// Welche Docks sichtbar sind.
    pub docks: DockLayout,
    /// Raster der Song Seite, für Anzeige und Popup.
    pub snap: Snap,
    /// Gemerkte Antwort auf "BPM automatisch erkennen?", für das Auto BPM Popup.
    pub bpm_answer: Option<BpmAnswer>,
    /// Das Tempo wird gerade eingetippt.
    pub(crate) bpm_entry: Option<&'a BpmEntry>,
    /// Schmale Fenster: Dock Knöpfe nur mit Icon, kürzerer Lautstärkeregler.
    pub compact: bool,
    /// Ob der Vollbild Mixer offen ist, der Knopf Mixer leuchtet dann im Akzent.
    pub full_mixer: bool,
}

/// Das Tempo der Anzeige: das der Karte an der Abspielposition, wenn es endlich ist, sonst das
/// bestätigte Tempo der Engine. Am Songanfang gilt immer das Tempo der Engine, es ist der Punkt bei
/// Tick 0.
pub fn shown_bpm(engine: f32, at_playhead: f32, playhead: Tick) -> f32 {
    if playhead == Tick::ZERO || !at_playhead.is_finite() {
        engine
    } else {
        at_playhead
    }
}

/// Das Eingabefeld für das Tempo, in gleicher Schrift und Größe wie die Zahl. Vor dem ersten
/// Tippen ist der Text markiert.
fn bpm_input(entry: &BpmEntry, t: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let text = if entry.fresh {
        div()
            .bg(Hsla::from(t.accent))
            .text_color(Hsla::from(t.on_accent))
            .child(entry.text.clone())
    } else {
        typed(entry.text.clone())
    };
    div()
        .id("tr-bpm-input")
        .debug_selector(|| "tr-bpm-input".into())
        // Leertaste und Tab gehören der Eingabe, siehe `global_key_bindings`.
        .key_context("ArrangeInput")
        .track_focus(&entry.focus)
        .flex()
        .items_center()
        .min_w(px(BPM_INPUT_W))
        .px(px(4.0))
        .rounded(px(CHIP_RADIUS))
        .bg(Hsla::from(t.control))
        .text_size(px(FONT_TITLE))
        .font_features(tabular_nums())
        .child(text)
        .on_key_down(cx.listener(|shell, event, window, cx| shell.on_bpm_key(event, window, cx)))
        .on_action(cx.listener(|_, _: &Undo, _, _| {}))
        .on_action(cx.listener(|_, _: &Redo, _, _| {}))
        .on_action(cx.listener(|_, _: &OpenCommandPalette, _, _| {}))
        .on_mouse_down_out(cx.listener(|shell, _, window, cx| shell.leave_bpm_entry(window, cx)))
}

/// Zeichnet die Transportleiste.
pub fn view(props: TransportBarProps<'_>, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    let t = *props.theme;
    let chrome = props.chrome;
    let position = format_time(props.playhead, &chrome.tempo_map, chrome.time_format);
    let playing = props.transport.playing;

    let skip = icon_button("tr-start", Icon::SkipBack, t.text, false, &t).on_click(
        // Zum Anfang: ein Sprung auf Tick 0 (`Command::Seek`), die Wiedergabe läuft weiter.
        cx.listener(|shell, _, _window, cx| shell.go_to_start(cx)),
    );
    let waiting = props.play_waiting;
    let play = icon_button(
        "tr-play",
        Icon::PlayFilled,
        t.accent,
        playing || waiting,
        &t,
    )
    .relative()
    .when(waiting, |b| {
        b.child(
            div()
                .absolute()
                .left(px(-8.0))
                .w(px(TRANSPORT_BUTTON + 16.0))
                .top(px(TRANSPORT_BUTTON - 4.0))
                .flex()
                .justify_center()
                .text_size(px(FONT_SMALL))
                .text_color(Hsla::from(t.accent))
                .child(PLAY_WAITING_LABEL),
        )
    })
    .on_click(cx.listener(|shell, _, _window, cx| shell.play(cx)));
    let pause = icon_button("tr-pause", Icon::Pause, t.text, props.paused, &t)
        .hint(move || Tip("Pause", t))
        .on_click(cx.listener(|shell, _, _window, cx| shell.pause(cx)));
    let stop = icon_button("tr-stop", Icon::Square, t.text, false, &t)
        .on_click(cx.listener(|shell, _, _window, cx| shell.stop(cx)));
    let record = icon_button("tr-rec", Icon::Circle, t.rec, chrome.recording, &t)
        .debug_selector(|| "tr-rec".into())
        .relative()
        .when(chrome.recording, |b| {
            b.child(
                div()
                    .absolute()
                    .top(px((TRANSPORT_BUTTON - 14.0) / 2.0))
                    .left(px((TRANSPORT_BUTTON - 14.0) / 2.0))
                    .size(px(14.0))
                    .rounded_full()
                    .bg(Hsla::from(t.rec)),
            )
        })
        .on_click(cx.listener(|shell, _, _window, cx| {
            shell.toggle_recording(cx);
        }))
        // Rechtsklick: was vor der Aufnahme gezählt wird.
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|shell, _: &MouseDownEvent, window, cx| {
                shell.open_popup(TransportPopup::CountIn, window, cx);
            }),
        )
        // Über dem offenen Popup stünde der Hinweis nur im Weg.
        .when(chrome.popup != Some(TransportPopup::CountIn), |b| {
            b.hint(move || Tip("Aufnahme, Rechtsklick zum Vorzählen", t))
        });
    let record = anchored_below(
        record,
        panel_if(chrome.popup, TransportPopup::CountIn, || {
            count_in_panel(chrome.click, &t, cx)
        }),
    );
    let punch = text_button("tr-punch", "Punch", chrome.punch, &t)
        .on_click(cx.listener(|shell, _, _window, cx| shell.toggle_punch(cx)));
    let looping = icon_button(
        "tr-loop",
        Icon::Repeat,
        if chrome.looping { t.accent } else { t.text },
        chrome.looping,
        &t,
    )
    .on_click(cx.listener(|shell, _, _window, cx| {
        shell.toggle_looping(cx);
    }));
    let metronome = icon_button(
        "tr-metronome",
        Icon::Metronome,
        if chrome.metronome { t.accent } else { t.text },
        chrome.metronome,
        &t,
    )
    .on_click(cx.listener(|shell, _, _window, cx| {
        shell.chrome.metronome = !shell.chrome.metronome;
        cx.notify();
    }))
    // Rechtsklick: Lautstärke und Akzent.
    .on_mouse_down(
        MouseButton::Right,
        cx.listener(|shell, _: &MouseDownEvent, window, cx| {
            shell.open_popup(TransportPopup::Click, window, cx);
        }),
    );
    let metronome = anchored_below(
        metronome,
        panel_if(chrome.popup, TransportPopup::Click, || {
            click_panel(chrome.click, &t, cx)
        }),
    );

    // Ein Klick schaltet zwischen Takt und Minuten, Sekunden, Millisekunden um.
    let time = div()
        .id("tr-time")
        .flex_none()
        .text_size(px(FONT_TIME))
        .font_features(tabular_nums())
        .cursor_pointer()
        .on_click(cx.listener(|shell, _, _window, cx| {
            shell.chrome.time_format = shell.chrome.time_format.next();
            cx.notify();
        }))
        .child(position);

    // Ein Klick macht das Tempo zum Eingabefeld, das Mausrad ändert es in Schritten. Beides ist
    // ein Edit, also rückgängig zu machen.
    let tempo = div()
        .id("tr-bpm")
        .debug_selector(|| "tr-bpm".into())
        .cursor_text()
        .on_click(cx.listener(|shell, _, window, cx| shell.open_bpm_entry(window, cx)))
        .flex()
        .flex_none()
        .items_center()
        .gap(px(15.0))
        .on_scroll(cx.listener(|shell, event: &ScrollEvent, _window, cx| {
            let dy = f32::from(event.delta.pixel_delta(px(20.0)).y);
            if dy == 0.0 || !dy.is_finite() {
                return;
            }
            let step = if event.modifiers.shift {
                BPM_STEP_FAST
            } else {
                BPM_STEP
            };
            shell.nudge_bpm(if dy > 0.0 { step } else { -step }, cx);
        }))
        // Rechtsklick auf das Tempo öffnet das Popup mit dem Schalter Auto BPM.
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|shell, _: &MouseDownEvent, window, cx| {
                shell.open_popup(TransportPopup::AutoBpm, window, cx);
            }),
        )
        .child(
            div()
                .text_size(px(FONT_TRACK))
                .text_color(Hsla::from(t.text))
                .child("BPM"),
        )
        .child(match props.bpm_entry {
            Some(entry) => bpm_input(entry, &t, cx).into_any_element(),
            None => div()
                .text_size(px(FONT_TITLE))
                .font_features(tabular_nums())
                .child(bpm_text(shown_bpm(
                    props.transport.bpm,
                    props.bpm_at_playhead,
                    props.playhead,
                )))
                .into_any_element(),
        });
    let tempo = anchored_below(
        tempo,
        panel_if(chrome.popup, TransportPopup::AutoBpm, || {
            auto_bpm_panel(chrome.auto_bpm, props.bpm_answer, &t, cx)
        }),
    );

    // Rechtsklick auf die Taktart öffnet das Raster Popup. Daneben steht das Raster klein.
    let signature = div()
        .id("tr-signature")
        .flex()
        .flex_none()
        .items_baseline()
        .gap(px(8.0))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(|shell, _: &MouseDownEvent, window, cx| {
                shell.open_popup(TransportPopup::Grid, window, cx);
            }),
        )
        .child(
            div()
                .text_size(px(FONT_TITLE))
                .child(sig_text(chrome.time_sig())),
        )
        .child(
            div()
                .text_size(px(FONT_CHIP))
                .text_color(Hsla::from(t.text_muted))
                .child(grid_label(props.snap)),
        );
    let signature = anchored_below(
        signature,
        panel_if(chrome.popup, TransportPopup::Grid, || {
            grid_panel(chrome.time_sig(), props.snap, chrome.last_grid, &t, cx)
        }),
    );

    // Master Lautstärke: wie Tempo und Zeit eine Bedienung des Mixes, daher zwischen Taktart
    // und dem Umschalter der Seiten, vor dessen Trennlinie.
    let volume = volume_slider::view(
        VolumeProps {
            db: chrome.master_db,
            dragging: chrome.volume_dragging,
            track: chrome.volume_track.clone(),
            theme: &t,
            compact: props.compact,
        },
        cx,
    );

    let compact = props.compact;
    let browser = dock_button(
        "dock-left",
        Icon::Folder,
        "Browser",
        compact,
        props.docks.state(DockSide::Left).visible,
        false,
        &t,
    )
    .on_click(cx.listener(|shell, _, _window, cx| shell.toggle_dock(DockSide::Left, cx)));
    let editor = dock_button(
        "dock-right",
        Icon::Activity,
        "Editor",
        compact,
        props.docks.state(DockSide::Right).visible,
        false,
        &t,
    )
    .on_click(cx.listener(|shell, _, _window, cx| shell.toggle_dock(DockSide::Right, cx)));
    // Wie im Entwurf öffnet der Knopf den Mixer im Vollbild (wie Tab). Das untere Dock
    // bleibt über F9 und Strg+J erreichbar.
    let mixer = dock_button(
        "full-mixer",
        Icon::Sliders,
        "Mixer",
        compact,
        false,
        props.full_mixer,
        &t,
    )
    .on_click(cx.listener(|shell, _, _window, cx| shell.toggle_full_mixer(cx)));

    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(TRANSPORT_H))
        .w_full()
        .pl(px(20.0))
        .pr(px(17.0))
        .bg(Hsla::from(t.surface))
        .border_b_1()
        .border_color(Hsla::from(t.border))
        .text_color(Hsla::from(t.text))
        .child(skip)
        .child(gap(19.4))
        .child(play)
        .child(gap(19.4))
        .child(pause)
        .child(stop)
        .child(gap(19.4))
        .child(record)
        .child(gap(8.0))
        .child(punch)
        .child(gap(19.4))
        .child(looping)
        .child(gap(19.4))
        .child(metronome)
        .child(gap(46.0))
        .child(divider(&t, 28.0))
        .child(gap(41.0))
        .child(time)
        .child(gap(37.0))
        .child(divider(&t, 28.0))
        .child(gap(36.0))
        .child(tempo)
        .child(gap(35.0))
        .child(signature)
        .child(gap(34.0))
        .child(volume)
        .child(gap(40.0))
        .child(divider(&t, 28.0))
        .child(gap(35.0))
        .child(switcher::view(props.page, &t, cx))
        .child(spacer())
        .child(divider(&t, 28.0))
        .child(gap(31.5))
        .child(browser)
        .child(gap(24.5))
        .child(editor)
        .child(gap(24.5))
        .child(mixer)
}

/// Hinweis beim Überfahren eines Knopfs.
struct Tip(&'static str, Theme);

impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let t = self.1;
        div()
            .px(px(6.0))
            .py(px(2.0))
            .rounded(px(6.0))
            .border_1()
            .border_color(Hsla::from(t.border))
            .bg(Hsla::from(t.surface))
            .text_size(px(FONT_CHIP))
            .text_color(Hsla::from(t.text))
            .child(self.0)
    }
}

/// Ein Transportknopf mit Icon. `active` hinterlegt ihn mit der Bedienelement Farbe.
fn icon_button(
    id: &'static str,
    glyph: Icon,
    color: Color,
    active: bool,
    t: &Theme,
) -> Stateful<Div> {
    let hover = Hsla::from(t.control);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .size(px(TRANSPORT_BUTTON))
        .rounded(px(8.0))
        .cursor_pointer()
        .when(active, |d| d.bg(hover))
        .hover(move |s| s.bg(hover))
        .child(icon(glyph).size(px(ICON_XL)).text_color(Hsla::from(color)))
}

/// Ein Transportknopf mit Text, in der Farbe der Aufnahme, solange `active`.
fn text_button(id: &'static str, label: &'static str, active: bool, t: &Theme) -> Stateful<Div> {
    let hover = Hsla::from(t.control);
    let color = Hsla::from(if active { t.rec } else { t.text });
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .h(px(TRANSPORT_BUTTON))
        .px(px(10.0))
        .rounded(px(8.0))
        .cursor_pointer()
        .text_size(px(FONT_CHIP))
        .text_color(color)
        .when(active, |d| d.bg(hover))
        .hover(move |s| s.bg(hover))
        .child(label)
}

/// Knopf mit Icon und Beschriftung rechts in der Leiste. Sichtbares Dock hinterlegt ihn,
/// `accent` rahmt ihn und färbt Icon und Text im Akzent (offener Vollbild Mixer).
fn dock_button(
    id: &'static str,
    glyph: Icon,
    label: &'static str,
    compact: bool,
    active: bool,
    accent: bool,
    t: &Theme,
) -> Stateful<Div> {
    let hover = Hsla::from(t.control);
    let color = Hsla::from(if accent { t.accent } else { t.text });
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap(px(10.0))
        .h(px(TRANSPORT_BUTTON))
        .px(px(6.0))
        .rounded(px(8.0))
        .cursor_pointer()
        .border_1()
        .border_color(if accent {
            color
        } else {
            gpui::transparent_black()
        })
        .when(active, |d| d.bg(hover))
        .hover(move |s| s.bg(hover))
        .child(icon(glyph).size(px(ICON_XL)).text_color(color))
        .when(!compact, |b| {
            b.child(
                div()
                    .text_size(px(FONT_TRACK))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(color)
                    .child(label),
            )
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_display_follows_the_tempo_map_away_from_the_start() {
        assert_eq!(shown_bpm(120.0, 90.0, Tick(3840)), 90.0);
        assert_eq!(shown_bpm(120.0, 90.0, Tick::ZERO), 120.0, "Anfang: Engine");
        assert_eq!(shown_bpm(120.0, f32::NAN, Tick(3840)), 120.0);
    }
}
