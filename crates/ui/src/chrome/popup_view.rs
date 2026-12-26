//! Zeichnet die kleinen Popups der Transportleiste: unter dem angeklickten Element, geschlossen
//! mit Klick daneben oder Escape. Aussehen wie das Menü der Titelleiste (siehe `dropdown`).

use gpui::prelude::FluentBuilder;
use gpui::{
    Context, Div, Hsla, InteractiveElement, IntoElement, MouseDownEvent, ParentElement, Stateful,
    StatefulInteractiveElement, Styled, anchored, deferred, div, px,
};

use super::popup::{
    TransportPopup, click_volume_label, count_in_label, grid_choices, signature_header,
};
use crate::bpm_ask::{BpmAnswer, remembered_label};
use crate::design::{FIELD_RADIUS, FONT_CHIP, FONT_STATUS};
use crate::shell::Shell;
use crate::song::publish::{ClickSettings, CountIn};
use crate::theme::Theme;
use crate::timeline::viewport::Snap;
use rustdaw_model::TimeSig;

/// Höhe einer Zeile im Popup.
const ROW_H: f32 = 28.0;
/// Mindestbreite des Popups.
const MIN_W: f32 = 230.0;

/// Legt `trigger` und, wenn `panel` da ist, das Popup darunter in einen gemeinsamen Rahmen. Das
/// Popup hängt linksbündig an der Unterkante des Auslösers und bleibt im Fenster.
pub fn anchored_below(trigger: impl IntoElement, panel: Option<Stateful<Div>>) -> Div {
    div()
        .relative()
        .flex_none()
        .child(trigger)
        .when_some(panel, |wrap, panel| {
            wrap.child(
                div().absolute().top_full().left(px(0.0)).mt(px(6.0)).child(
                    deferred(
                        anchored()
                            .anchor(gpui::Anchor::TopLeft)
                            .snap_to_window_with_margin(px(8.0))
                            .child(panel),
                    )
                    .with_priority(2),
                ),
            )
        })
}

/// Rahmen des Popups. Ein Klick daneben schließt es, wenn es noch das offene ist.
fn frame(
    id: &'static str,
    kind: TransportPopup,
    t: &Theme,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_col()
        .min_w(px(MIN_W))
        .py(px(4.0))
        .rounded(px(FIELD_RADIUS))
        .bg(Hsla::from(t.panel))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .shadow_lg()
        .occlude()
        .text_size(px(FONT_STATUS))
        .text_color(Hsla::from(t.text))
        .on_mouse_down_out(cx.listener(move |shell, _: &MouseDownEvent, _window, cx| {
            if shell.chrome.popup == Some(kind) {
                shell.chrome.close_popup();
                cx.notify();
            }
        }))
}

/// Kleine graue Zeile ohne Bedienung (Überschrift oder Hinweis).
fn note(text: String, t: &Theme) -> Div {
    div()
        .px(px(16.0))
        .py(px(3.0))
        .text_size(px(FONT_CHIP))
        .text_color(Hsla::from(t.text_muted))
        .child(text)
}

fn separator(t: &Theme) -> Div {
    div()
        .h(px(1.0))
        .my(px(4.0))
        .mx(px(8.0))
        .bg(Hsla::from(t.border))
}

/// Zeile mit Kästchen und Beschriftung, `on` füllt das Kästchen.
pub(crate) fn check_row(id: &'static str, label: &str, on: bool, t: &Theme) -> Stateful<Div> {
    row(id, t)
        .gap(px(10.0))
        .child(
            div()
                .debug_selector(|| format!("{id}-box"))
                .flex_none()
                .size(px(14.0))
                .rounded(px(3.0))
                .border_1()
                .border_color(Hsla::from(if on { t.accent } else { t.border_strong }))
                .bg(Hsla::from(if on { t.accent } else { t.control })),
        )
        .child(
            div()
                .debug_selector(|| format!("{id}-label"))
                .child(label.to_owned()),
        )
}

fn row(id: impl Into<gpui::ElementId>, t: &Theme) -> Stateful<Div> {
    let id = id.into();
    div()
        .debug_selector(|| id.to_string())
        .id(id)
        .flex()
        .items_center()
        .h(px(ROW_H))
        .px(px(12.0))
        .mx(px(4.0))
        .rounded(px(4.0))
        .cursor_pointer()
        .hover(|s| s.bg(Hsla::from(t.control)))
}

/// Popup zu Auto BPM: der Schalter, die gemerkte Antwort auf "BPM automatisch erkennen?" (falls
/// es eine gibt) mit einem Knopf zum Zurücksetzen.
pub fn auto_bpm_panel(
    on: bool,
    remembered: Option<BpmAnswer>,
    t: &Theme,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let mut panel = frame("popup-auto-bpm", TransportPopup::AutoBpm, t, cx)
        .child(
            check_row("popup-auto-bpm-toggle", "Auto BPM", on, t).on_click(cx.listener(
                |shell, _, _window, cx| {
                    shell.chrome.toggle_auto_bpm();
                    cx.notify();
                },
            )),
        )
        .child(note(
            "Erkennt das Tempo beim Import. Dein eigenes gilt immer.".to_owned(),
            t,
        ));
    if let Some(label) = remembered_label(remembered) {
        panel = panel
            .child(separator(t))
            .child(note(label.to_owned(), t))
            .child(
                row("popup-auto-bpm-reset", t)
                    .child("Gemerkte Antwort zurücksetzen")
                    .on_click(cx.listener(|shell, _, _window, cx| {
                        shell.reset_bpm_answer(cx);
                    })),
            );
    }
    panel
}

/// Popup zum Raster: Taktart als Kopfzeile, Rasterwerte, Schalter "Einrasten". `snap` ist das
/// Raster der Song Seite, `last` das gemerkte, falls Einrasten aus ist.
pub fn grid_panel(
    sig: TimeSig,
    snap: Snap,
    last: Snap,
    t: &Theme,
    cx: &mut Context<Shell>,
) -> Stateful<Div> {
    let on = snap != Snap::Off;
    let shown = if on { snap } else { last };
    let mut panel = frame("popup-grid", TransportPopup::Grid, t, cx)
        .child(note(signature_header(sig), t))
        .child(separator(t))
        .child(note("Raster".to_owned(), t));
    for (ix, choice) in grid_choices().into_iter().enumerate() {
        let selected = choice == shown;
        panel = panel.child(
            row(("popup-grid-item", ix), t)
                .justify_between()
                .when(!on, |r| r.text_color(Hsla::from(t.text_muted)))
                .when(selected, |r| r.text_color(Hsla::from(t.accent)))
                .child(choice.label())
                .child(if selected { "●" } else { "" })
                .on_click(cx.listener(move |shell, _, _window, cx| {
                    shell.pick_grid(choice, cx);
                })),
        );
    }
    panel
        .child(separator(t))
        .child(
            check_row("popup-grid-snap", "Einrasten", on, t).on_click(cx.listener(
                |shell, _, _window, cx| {
                    shell.toggle_snap(cx);
                },
            )),
        )
        .child(note(
            if on {
                "Clips und Noten rasten am Raster ein.".to_owned()
            } else {
                "Frei: kein Einrasten.".to_owned()
            },
            t,
        ))
}

/// Popup zum Metronom: Lautstärke in Stufen und der Schalter für den Akzent.
pub fn click_panel(click: ClickSettings, t: &Theme, cx: &mut Context<Shell>) -> Stateful<Div> {
    let mut panel =
        frame("popup-click", TransportPopup::Click, t, cx).child(note("Lautstärke".to_owned(), t));
    for (ix, db) in ClickSettings::VOLUMES.into_iter().enumerate() {
        let selected = db == click.volume_db;
        panel = panel.child(
            row(("popup-click-volume", ix), t)
                .justify_between()
                .when(selected, |r| r.text_color(Hsla::from(t.accent)))
                .child(click_volume_label(db))
                .child(if selected { "●" } else { "" })
                .on_click(cx.listener(move |shell, _, _window, cx| {
                    shell.pick_click_volume(db, cx);
                })),
        );
    }
    panel
        .child(separator(t))
        .child(
            check_row("popup-click-accent", "Akzent auf der Eins", click.accent, t).on_click(
                cx.listener(|shell, _, _window, cx| {
                    shell.toggle_click_accent(cx);
                }),
            ),
        )
        // Der Vorzähler hat nur einen Ort, hier steht, welcher es ist.
        .child(note(
            "Vorzählen: Rechtsklick auf den Aufnahme Knopf".to_owned(),
            t,
        ))
}

/// Popup zum Aufnahme Knopf: was vor der Aufnahme gezählt wird.
pub fn count_in_panel(click: ClickSettings, t: &Theme, cx: &mut Context<Shell>) -> Stateful<Div> {
    let mut panel = frame("popup-count-in", TransportPopup::CountIn, t, cx)
        .child(note("Vor der Aufnahme zählen?".to_owned(), t));
    for (ix, choice) in CountIn::ALL.into_iter().enumerate() {
        let selected = choice == click.count_in;
        panel = panel.child(
            row(("popup-count-in-item", ix), t)
                .justify_between()
                .when(selected, |r| r.text_color(Hsla::from(t.accent)))
                .child(count_in_label(choice))
                .child(if selected { "●" } else { "" })
                .on_click(cx.listener(move |shell, _, _window, cx| {
                    shell.pick_count_in(choice, cx);
                })),
        );
    }
    panel.child(separator(t)).child(
        check_row(
            "popup-count-in-play",
            "Auch beim Abspielen",
            click.count_in_play,
            t,
        )
        .on_click(cx.listener(|shell, _, _window, cx| {
            shell.toggle_count_in_play(cx);
        })),
    )
}

/// Das zum offenen Popup passende Element, `None` wenn ein anderes oder keines offen ist.
pub fn panel_if(
    open: Option<TransportPopup>,
    kind: TransportPopup,
    build: impl FnOnce() -> Stateful<Div>,
) -> Option<Stateful<Div>> {
    (open == Some(kind)).then(build)
}
