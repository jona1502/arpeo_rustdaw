//! Titelleiste: Logo, Projektname, Menüs, Audio Status und Fensterknöpfe.
//!
//! Zeile 1 des Entwurfs. Die Positionen stammen aus `docs/design/songidee1.png` (Pixel des
//! Bildes), die Abstände zwischen den Gruppen sind dehnbar und gelten bei 1672 Pixel Breite.

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Decorations, Div, FontWeight, Hsla, InteractiveElement, IntoElement, MouseButton,
    MouseDownEvent, ParentElement, SharedString, Stateful, StatefulInteractiveElement, Styled,
    Subscription, Window, deferred, div, px,
};

use super::audio_info::AudioInfo;
use super::dropdown::{self, HistoryLabels};
use super::menu::Menu;
use super::parts::divider;
use super::state::{ChromeState, LevelZone, level_zone};
use crate::assets::{Icon, icon};
use crate::commands::{AUDIO_SETTINGS, default_registry};
use crate::design::{
    CPU_BAR_H, CPU_BAR_W, FONT_LOAD, FONT_LOGO, FONT_STATUS, FONT_TITLE, ICON_WINDOW, LOAD_LINE_H,
    MASTER_METER_H, MASTER_METER_W, STATUS_DOT, TITLEBAR_H, WINDOW_BUTTON_W,
};
use crate::meter::MeterState;
use crate::shell::{FileCommand, Shell};
use crate::system_load::LoadView;
use crate::theme::{Color, Theme};

/// Was die Titelleiste pro Bild braucht, aus der Shell zusammengestellt.
pub struct TitleBarProps<'a> {
    /// Zustand der Leisten.
    pub chrome: &'a ChromeState,
    /// Farben.
    pub theme: &'a Theme,
    /// Kurzzeitige Meldung, etwa nach einem Drop.
    pub status: Option<SharedString>,
    /// Master Pegel für die kleine Anzeige neben dem CPU Balken.
    pub meter: &'a MeterState,
    /// CPU und RAM des Prozesses.
    pub load: LoadView,
    /// Beschriftungen für Undo und Redo im Menü Edit.
    pub history: HistoryLabels,
}

/// Ob das Fenster seine Dekoration selbst zeichnet. Nur dann gibt es eigene Fensterknöpfe und
/// das Ziehen an der Leiste. Verweigert der Compositor es, bleibt die Systemdekoration.
pub fn client_decorated(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

/// Zeichnet die Titelleiste.
pub fn view(
    props: TitleBarProps<'_>,
    window: &Window,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let t = *props.theme;
    let csd = client_decorated(window);
    let open = props.chrome.open_menu;
    let registry = default_registry();
    let menus = Menu::ALL.map(|menu| {
        let is_open = open == Some(menu);
        let dropdown = is_open.then(|| {
            deferred(dropdown::view(
                menu,
                &registry,
                &props.history,
                &props.chrome.recent,
                window.viewport_size().height,
                &t,
                cx,
            ))
            .with_priority(4)
        });
        div()
            .id(menu.label())
            .debug_selector(|| format!("title-menu-{}", menu.label()))
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h_full()
            .px(px(15.0))
            .text_size(px(FONT_TITLE))
            .text_color(Hsla::from(t.text))
            .cursor_pointer()
            .when(is_open, |d| d.bg(Hsla::from(t.control)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |shell, _: &MouseDownEvent, _window, cx| {
                    shell.chrome.toggle_menu(menu);
                    cx.notify();
                }),
            )
            .on_hover(cx.listener(move |shell, hovered: &bool, _window, cx| {
                if *hovered && shell.chrome.open_menu.is_some_and(|m| m != menu) {
                    shell.chrome.hover_menu(menu);
                    cx.notify();
                }
            }))
            .child(menu.label())
            .children(dropdown)
    });
    let status = props.status.map(|text| {
        div()
            .truncate()
            .text_size(px(FONT_STATUS))
            .text_color(Hsla::from(t.text_muted))
            .child(text)
    });

    // Alles außer den Fensterknöpfen liegt in einem Bereich, der bei schmalem Fenster
    // abschneidet. So schieben Logo, Menüs und Audiostatus die Knöpfe nie aus dem Bild.
    let content = div()
        .flex()
        .flex_1()
        .min_w(px(0.0))
        .overflow_hidden()
        .items_center()
        .h_full()
        .child(
            drag_area(csd, cx).child(
                div()
                    .text_size(px(FONT_LOGO))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(Hsla::from(t.accent))
                    .child("Arpeo"),
            ),
        )
        .child(drag_area(csd, cx).mx(px(28.0)).child(divider(&t, 21.0)))
        .child(
            drag_area(csd, cx)
                .mr(px(19.0))
                .text_size(px(FONT_TITLE))
                .font_weight(FontWeight::MEDIUM)
                // Ein nie gespeichertes Projekt heißt "Unbenannt" und steht gedämpft da.
                .when(props.chrome.is_untitled(), |d| {
                    d.text_color(Hsla::from(t.text_muted))
                })
                .child(SharedString::from(if props.chrome.unsaved {
                    format!("{} •", props.chrome.project_name)
                } else {
                    props.chrome.project_name.clone()
                })),
        )
        .children(menus)
        // Der freie Raum zieht das Fenster und trägt die kurzzeitige Meldung.
        .child(
            drag_area(csd, cx)
                .flex_1()
                .min_w(px(0.0))
                .h_full()
                .px(px(20.0))
                .children(status),
        )
        .child(audio_status(
            &props.chrome.audio,
            props.meter,
            props.load,
            &t,
            cx,
        ));

    div()
        .flex()
        .flex_none()
        .items_center()
        .h(px(TITLEBAR_H))
        .w_full()
        .pl(px(20.0))
        .pr(px(if csd { 6.5 } else { 20.0 }))
        .bg(Hsla::from(t.surface))
        .border_b_1()
        .border_color(Hsla::from(t.border))
        .text_color(Hsla::from(t.text))
        .child(content)
        .when(csd, |bar| bar.child(window_buttons(&t, cx)))
}

/// Escape schließt das offene Menü, egal wo der Fokus liegt. Es kommt vor allen Kürzeln dran, sonst
/// höbe etwa die Zeitleiste ihre Auswahl auf und das Menü bliebe stehen.
pub fn close_on_escape(cx: &mut Context<Shell>) -> Subscription {
    let shell = cx.weak_entity();
    cx.intercept_keystrokes(move |event, _window, cx| {
        if event.keystroke.key != "escape" {
            return;
        }
        shell
            .update(cx, |shell, cx| {
                if shell.chrome.open_menu.is_some() {
                    shell.chrome.close_menu();
                    cx.stop_propagation();
                    cx.notify();
                }
            })
            .ok();
    })
}

/// Fläche, an der sich das Fenster ziehen lässt (Doppelklick maximiert). Ohne eigene
/// Dekoration tut sie nichts, außer ein offenes Menü zu schließen.
fn drag_area(csd: bool, cx: &mut Context<Shell>) -> Div {
    div().flex().flex_none().items_center().on_mouse_down(
        MouseButton::Left,
        cx.listener(move |shell, event: &MouseDownEvent, window, cx| {
            if shell.chrome.open_menu.is_some() {
                shell.chrome.close_menu();
                cx.notify();
            }
            if csd {
                if event.click_count >= 2 {
                    window.zoom_window();
                } else {
                    window.start_window_move();
                }
            }
        }),
    )
}

/// Punkt, Host, Rate, Puffer, kleine Pegelanzeige und CPU. Ein Klick darauf öffnet die Audio
/// Einstellungen.
///
/// CPU und RAM stehen als zwei kleine Zeilen übereinander (Messung der app über `/proc`, siehe
/// [`crate::system_load`]), daneben der CPU Balken.
fn audio_status(
    audio: &AudioInfo,
    meter: &MeterState,
    load: LoadView,
    t: &Theme,
    cx: &mut Context<Shell>,
) -> impl IntoElement + use<> {
    let dot = if audio.is_running() {
        t.status_ok
    } else {
        t.text_dim
    };
    let text = |s: String| {
        div()
            .flex_none()
            .text_size(px(FONT_STATUS))
            .text_color(Hsla::from(t.text))
            .child(s)
    };
    let mut row = div()
        .id("audio-status")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(13.0))
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|shell, _: &MouseDownEvent, _window, cx| {
                shell.chrome.close_menu();
                shell.run_command(AUDIO_SETTINGS, cx);
            }),
        )
        .child(
            div()
                .flex_none()
                .size(px(STATUS_DOT))
                .rounded_full()
                .bg(Hsla::from(dot)),
        );
    for (ix, part) in audio.parts().into_iter().enumerate() {
        if ix > 0 {
            row = row.child(divider(t, 11.0));
        }
        row = row.child(text(part));
    }
    row.child(divider(t, 11.0))
        .child(master_meter(meter, t))
        .child(divider(t, 11.0))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_none()
                .child(load_line(load.cpu_text(), t))
                .child(load_line(load.ram_text(), t)),
        )
        .child(cpu_bar(load.cpu_fraction(), t))
        .mr(px(22.0))
}

/// Zwei dünne Balken für links und rechts, Farbe nach Pegelklasse.
fn master_meter(meter: &MeterState, t: &Theme) -> impl IntoElement + use<> {
    let bar = |fraction: f32, db: f32| {
        let fill: Color = match level_zone(db) {
            LevelZone::Ok => t.meter_ok,
            LevelZone::Warn => t.meter_warn,
            LevelZone::Clip => t.meter_clip,
        };
        div()
            .flex_none()
            .w(px(MASTER_METER_W))
            .h(px(MASTER_METER_H))
            .rounded_full()
            .bg(Hsla::from(t.meter_bg))
            .child(
                div()
                    .h_full()
                    .w(px(MASTER_METER_W * fraction.clamp(0.0, 1.0)))
                    .rounded_full()
                    .bg(Hsla::from(fill)),
            )
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .gap(px(3.0))
        .child(bar(meter.left_bar(), meter.left_db()))
        .child(bar(meter.right_bar(), meter.right_db()))
}

/// Eine kleine Zeile der Last Anzeige.
fn load_line(s: String, t: &Theme) -> impl IntoElement + use<> {
    div()
        .flex_none()
        .h(px(LOAD_LINE_H))
        .line_height(px(LOAD_LINE_H))
        .text_size(px(FONT_LOAD))
        .text_color(Hsla::from(t.text))
        .child(s)
}

/// CPU Balken, gefüllt nach der Auslastung des Prozesses.
fn cpu_bar(fraction: f32, t: &Theme) -> impl IntoElement + use<> {
    div()
        .flex_none()
        .w(px(CPU_BAR_W))
        .h(px(CPU_BAR_H))
        .rounded_full()
        .bg(Hsla::from(t.control))
        .border_1()
        .border_color(Hsla::from(t.border))
        .child(
            div()
                .h_full()
                .w(px(CPU_BAR_W * fraction.clamp(0.0, 1.0)))
                .rounded_full()
                .bg(Hsla::from(t.accent)),
        )
}

/// Minimieren, Maximieren und Schließen für ein Fenster mit eigener Dekoration.
fn window_buttons(t: &Theme, cx: &mut Context<Shell>) -> impl IntoElement + use<> {
    div()
        .flex()
        .flex_none()
        .items_center()
        .h_full()
        .child(
            window_button("win-min", Icon::Minus, t).on_click(|_, window, _| {
                window.minimize_window();
            }),
        )
        .child(
            window_button("win-max", Icon::Square, t).on_click(|_, window, _| {
                window.zoom_window();
            }),
        )
        .child(
            // Über die Shell: ungespeicherte Änderungen werden erst erfragt.
            window_button("win-close", Icon::Close, t).on_click(
                cx.listener(|shell, _, _window, cx| shell.file_command(FileCommand::Close, cx)),
            ),
        )
}

/// Ein Fensterknopf, Icon in gedämpfter Farbe, beim Überfahren hell hinterlegt.
fn window_button(id: &'static str, glyph: Icon, t: &Theme) -> Stateful<Div> {
    let hover = Hsla::from(t.control);
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(WINDOW_BUTTON_W))
        .h(px(TITLEBAR_H - 1.0))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .child(
            icon(glyph)
                .size(px(ICON_WINDOW))
                .text_color(Hsla::from(t.text_muted)),
        )
}
