//! Umbenennen, Farbe und Kontextmenü am Kanalzug des Vollbild Mixers.
//!
//! Dieselben Ereignisse wie im unteren Mixer: Name und Farbe laufen als [`MixerEvent`] in die
//! Edits der Song Seite, Duplizieren und Löschen in deren Befehle. Der Master hat kein Menü.

use gpui::{
    AnyElement, Context, FocusHandle, Hsla, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, ParentElement, Pixels, Point, SharedString,
    StatefulInteractiveElement, Styled, Window, anchored, deferred, div, px,
};
use rustdaw_model::{Rgb, Track, TrackId};

use super::view::FullMixerView;
use crate::design::{
    CHIP_RADIUS, FIELD_RADIUS, FONT_CHIP, FONT_LABEL, INSERT_MENU_ITEM_H, INSERT_MENU_PAD_X,
};
use crate::mixer::menu::{
    StripAction, StripKind, action_event, action_label, color_event, full_strip_menu,
};
use crate::mixer::view::{MixerEvent, NameTip};
use crate::palette::OpenCommandPalette;
use crate::shell::{Redo, ShowMixer, ToggleMixerFull, TogglePage, Undo};
use crate::song::colors::swatches;
use crate::song::track_list::rgb_hsla;
use crate::song::track_manage_view::RenameTrack;
use crate::song::track_ops::NameInput;
use crate::transport::TogglePlay;
use crate::widgets::caret::typed;
use crate::widgets::floating::Floating;

const MENU_W: f32 = 160.0;
const SWATCH_SIZE: f32 = 16.0;
const SWATCH_GAP: f32 = 4.0;
const SWATCH_COLUMNS: usize = 8;

/// Das offene Kontextmenü eines Kanalzugs.
#[derive(Clone, Copy, Debug, PartialEq)]
struct OpenStripMenu {
    track: TrackId,
    at: Point<Pixels>,
    /// Ob statt der Einträge die Farbauswahl gezeigt wird.
    colors: bool,
}

/// Zustand von Kontextmenü und Namenseingabe der Kanalzüge.
#[derive(Default)]
pub struct StripUi {
    menu: Option<OpenStripMenu>,
    rename: Option<(TrackId, NameInput)>,
    focus: Option<FocusHandle>,
    /// Das Feld nimmt beim nächsten Zeichnen den Fokus.
    pub(super) focus_pending: bool,
    /// Der Fokus vor der Eingabe, dorthin geht er danach zurück.
    pub(super) restore: Option<FocusHandle>,
    pub(super) release: bool,
}

impl StripUi {
    /// Ob ein Menü offen ist.
    pub fn menu_open(&self) -> bool {
        self.menu.is_some()
    }

    /// Schließt das Menü, `true` wenn eins offen war.
    pub fn close_menu(&mut self) -> bool {
        self.menu.take().is_some()
    }

    /// Das Eingabefeld, solange es existiert.
    pub(super) fn focus(&self) -> Option<&FocusHandle> {
        self.focus.as_ref()
    }
}

impl FullMixerView {
    /// Liegt der Fokus in der Namenseingabe eines Kanalzugs.
    pub fn has_focus(&self, window: &Window, cx: &gpui::App) -> bool {
        self.strip
            .focus()
            .is_some_and(|f| f.contains_focused(window, cx))
    }

    /// Übernimmt eine offene Namenseingabe, weil der Mixer verschwindet.
    pub fn finish_rename(&mut self, cx: &mut Context<Self>) {
        self.commit_rename(cx);
        self.strip.focus_pending = false;
        self.strip.release = false;
        self.strip.restore = None;
    }

    /// Fokus in das Feld geben oder zurückgeben, am Anfang von `render`.
    pub(super) fn sync_rename_focus(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.strip.focus_pending {
            self.strip.focus_pending = false;
            if let Some(focus) = self.strip.focus.clone() {
                if self.strip.restore.is_none() {
                    self.strip.restore = window.focused(cx);
                }
                window.focus(&focus, cx);
            }
        } else if self.strip.release {
            self.strip.release = false;
            if let Some(back) = self.strip.restore.take() {
                window.focus(&back, cx);
            }
        }
    }

    /// Öffnet das Kontextmenü eines Spurzugs.
    pub(super) fn open_strip_menu(
        &mut self,
        track: TrackId,
        at: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.close_menu(cx);
        self.strip.menu = Some(OpenStripMenu {
            track,
            at,
            colors: false,
        });
        cx.notify();
    }

    fn pick_strip_action(&mut self, action: StripAction, cx: &mut Context<Self>) {
        let Some(menu) = self.strip.menu else { return };
        match action {
            StripAction::Colors => {
                self.strip.menu = Some(OpenStripMenu {
                    colors: true,
                    ..menu
                });
                cx.notify();
                return;
            }
            StripAction::Rename => self.begin_rename(menu.track, cx),
            _ => {
                let event = self
                    .project()
                    .track(menu.track)
                    .and_then(|t| action_event(t, action));
                if let Some(event) = event {
                    self.emit_mixer(event, cx);
                }
            }
        }
        self.strip.menu = None;
        cx.notify();
    }

    fn pick_color(&mut self, color: Rgb, cx: &mut Context<Self>) {
        let Some(menu) = self.strip.menu.take() else {
            return;
        };
        if let Some(event) = color_event(self.project(), menu.track, color) {
            self.emit_mixer(event, cx);
        }
        cx.notify();
    }

    fn begin_rename(&mut self, track: TrackId, cx: &mut Context<Self>) {
        let Some(t) = self.project().track(track) else {
            return;
        };
        self.strip.rename = Some((track, NameInput::new(&t.name)));
        self.strip.menu = None;
        if self.strip.focus.is_none() {
            self.strip.focus = Some(cx.focus_handle());
        }
        self.strip.focus_pending = true;
        cx.notify();
    }

    fn commit_rename(&mut self, cx: &mut Context<Self>) {
        let Some((track, input)) = self.strip.rename.take() else {
            return;
        };
        self.strip.release = true;
        self.emit_mixer(
            MixerEvent::Rename {
                track,
                name: input.text().to_string(),
            },
            cx,
        );
        cx.notify();
    }

    fn cancel_rename(&mut self, cx: &mut Context<Self>) {
        if self.strip.rename.take().is_some() {
            self.strip.release = true;
            cx.notify();
        }
    }

    fn type_text(&mut self, text: &str, cx: &mut Context<Self>) {
        if let Some((_, input)) = &mut self.strip.rename {
            input.push_text(text);
            cx.notify();
        }
    }

    fn on_rename_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let m = &k.modifiers;
        match k.key.as_str() {
            "enter" => self.commit_rename(cx),
            "escape" => self.cancel_rename(cx),
            "backspace" => {
                if let Some((_, input)) = &mut self.strip.rename {
                    input.backspace();
                }
                cx.notify();
            }
            _ => {
                if !(m.control || m.alt || m.platform)
                    && let Some(text) = &k.key_char
                {
                    self.type_text(text, cx);
                }
            }
        }
    }

    /// Name im Kopf eines Kanalzugs: Text (Doppelklick benennt um) oder Eingabefeld.
    pub(super) fn strip_name(&self, track: &Track, cx: &mut Context<Self>) -> AnyElement {
        let t = self.theme();
        let id = track.id;
        let base = div()
            .flex_1()
            .min_w_0()
            .text_size(px(FONT_LABEL))
            .text_color(Hsla::from(t.text));
        match (&self.strip.rename, self.strip.focus()) {
            (Some((rename_id, input)), Some(focus)) if *rename_id == id => base
                .id(format!("full-mixer-name-input-{}", id.0))
                .key_context("MixerRename")
                .track_focus(focus)
                .flex()
                .justify_end()
                .overflow_hidden()
                .whitespace_nowrap()
                .rounded(px(CHIP_RADIUS))
                .bg(Hsla::from(t.control))
                .child(typed(input.text().to_owned()))
                .on_key_down(cx.listener(|this, event, _, cx| {
                    this.on_rename_key(event, cx);
                    cx.stop_propagation();
                }))
                // Der Eingabe gehören Leertaste, Tab, Undo und die Palette, solange sie läuft.
                .on_action(cx.listener(|this, _: &TogglePlay, _, cx| this.type_text(" ", cx)))
                .on_action(cx.listener(|_, _: &TogglePage, _, _| {}))
                .on_action(cx.listener(|_, _: &ShowMixer, _, _| {}))
                .on_action(cx.listener(|_, _: &ToggleMixerFull, _, _| {}))
                .on_action(cx.listener(|_, _: &Undo, _, _| {}))
                .on_action(cx.listener(|_, _: &Redo, _, _| {}))
                .on_action(cx.listener(|_, _: &OpenCommandPalette, _, _| {}))
                .on_action(cx.listener(|_, _: &RenameTrack, _, _| {}))
                .on_mouse_down_out(cx.listener(|this, _, _, cx| this.commit_rename(cx)))
                .into_any_element(),
            _ => {
                let full = SharedString::from(track.name.clone());
                let theme = t;
                base.id(format!("full-mixer-name-{}", id.0))
                    .debug_selector(|| format!("full-mixer-name-{}", id.0))
                    .truncate()
                    .child(full.clone())
                    .hint(move || NameTip(full.clone(), theme))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                            if event.click_count >= 2 {
                                this.begin_rename(id, cx);
                            }
                        }),
                    )
                    .into_any_element()
            }
        }
    }

    /// Das Kontextmenü, `None` ohne offenes Menü oder ohne die Spur.
    pub(super) fn strip_menu_element(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let t = self.theme();
        let menu = self.strip.menu?;
        let track = self.project().track(menu.track)?;
        let mut panel = div()
            .flex()
            .flex_col()
            .w(px(MENU_W))
            .py_1()
            .occlude()
            .rounded(px(FIELD_RADIUS))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .bg(Hsla::from(t.panel))
            .on_mouse_down_out(cx.listener(|this, _: &MouseDownEvent, _, cx| {
                this.close_menu(cx);
            }));
        if menu.colors {
            let mut grid = div()
                .flex()
                .flex_wrap()
                .gap(px(SWATCH_GAP))
                .p(px(INSERT_MENU_PAD_X))
                .w(px(
                    SWATCH_COLUMNS as f32 * (SWATCH_SIZE + SWATCH_GAP) + 2.0 * INSERT_MENU_PAD_X
                ));
            for (i, cell) in swatches(self.project(), &t.track_palette, menu.track)
                .into_iter()
                .enumerate()
            {
                let color = cell.color;
                let mut el = div()
                    .id(format!("full-mixer-color-{i}"))
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(SWATCH_SIZE))
                    .rounded(px(CHIP_RADIUS))
                    .border_2()
                    .border_color(if cell.current {
                        Hsla::from(t.text)
                    } else {
                        rgb_hsla(color)
                    })
                    .bg(rgb_hsla(color))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.pick_color(color, cx)));
                if cell.used_by.is_some() {
                    // Der Punkt zeigt: die Farbe trägt schon eine andere Spur, beide tauschen.
                    el = el.child(
                        div()
                            .size(px(4.0))
                            .rounded_full()
                            .bg(Hsla::from(t.background)),
                    );
                }
                grid = grid.child(el);
            }
            panel = panel.child(grid);
        } else {
            for (i, action) in full_strip_menu(StripKind::Track)
                .iter()
                .copied()
                .enumerate()
            {
                panel = panel.child(
                    div()
                        .id(format!("full-mixer-strip-menu-{i}"))
                        .flex()
                        .items_center()
                        .h(px(INSERT_MENU_ITEM_H))
                        .px(px(INSERT_MENU_PAD_X))
                        .text_size(px(FONT_CHIP))
                        .text_color(Hsla::from(t.text))
                        .cursor_pointer()
                        .hover(|s| s.bg(Hsla::from(t.control)))
                        .child(action_label(action, track))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.pick_strip_action(action, cx);
                        })),
                );
            }
        }
        Some(
            deferred(
                anchored()
                    .position(menu.at)
                    .anchor(gpui::Anchor::TopLeft)
                    .snap_to_window_with_margin(px(8.0))
                    .child(panel),
            )
            .with_priority(4)
            .into_any_element(),
        )
    }
}
