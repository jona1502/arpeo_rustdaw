//! Send Menü und Send Fenster als Overlay der Song Seite.
//!
//! Die Ansicht zu [`crate::song::sends`]: Sie merkt sich, welches Overlay offen ist (das
//! Menü hinter einem "+", das Menü eines Chips oder das Send Fenster), zeichnet es über der
//! ganzen Oberfläche und übersetzt Klicks in Edits. Die Edits wendet sie sofort am Projekt
//! der Seite an und meldet sie als [`SongEvent`], die Shell legt sie in ihre Historie.
//!
//! Geschlossen wird mit dem Kreuz des Fensters, mit Escape und mit einem Klick daneben. Der
//! Klick daneben trifft eine unsichtbare Fläche über dem ganzen Fenster und tut sonst nichts:
//! wer ein anderes Feld bedienen will, klickt zweimal.

use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;

use gpui::{
    Anchor, AnyElement, AppContext, Bounds, Context, Entity, FocusHandle, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, MouseButton, ParentElement, Pixels, Styled, Subscription, Window,
    anchored, canvas, deferred, div, point, px,
};
use rustdaw_model::{Project, Send, TrackId};

use crate::design::FIELD_RADIUS;
use crate::history::Edit;
use crate::pages::song::{SongEvent, SongPage};
use crate::popup::send::{SendPopup, SendPopupEvent, SendTarget};
use crate::song::sends::{
    AddSendTrackEdit, MenuEntry, OverlayKind, Rect, SetSendEdit, add_menu_entries, add_send_edit,
    add_send_with_new_track_edit, change_send_edit, chip_menu_entries, menu_anchor,
    overlays_to_close, popup_position, remove_send_edit, send_targets,
};
use crate::theme::Theme;

/// Breite der kleinen Menüs in Pixeln.
const MENU_W: f32 = 168.0;
/// Höhe eines Menüeintrags in Pixeln.
const MENU_ROW_H: f32 = 28.0;
/// Innenabstand oben und unten im Menü in Pixeln.
const MENU_PAD_Y: f32 = 4.0;
/// Schriftgröße der Menüeinträge.
const MENU_FONT: f32 = 12.0;

/// Wo die Spurliste ihre Send Felder zuletzt gezeichnet hat, nach Spur und Platz. Das Send
/// Fenster und die Menüs stehen unter diesen Rechtecken.
#[derive(Clone, Default)]
pub struct ChipBounds(Rc<RefCell<HashMap<(TrackId, usize), Rect>>>);

impl ChipBounds {
    /// Das Rechteck des Feldes, `None` wenn es noch nicht gezeichnet wurde.
    pub fn get(&self, track: TrackId, slot: usize) -> Option<Rect> {
        self.0.borrow().get(&(track, slot)).copied()
    }

    fn set(&self, track: TrackId, slot: usize, bounds: Bounds<Pixels>) {
        let rect = Rect {
            x: f32::from(bounds.origin.x),
            y: f32::from(bounds.origin.y),
            w: f32::from(bounds.size.width),
            h: f32::from(bounds.size.height),
        };
        self.0.borrow_mut().insert((track, slot), rect);
    }

    /// Ein unsichtbares Element, das die Fläche seines Elternelements misst und unter
    /// Spur und Platz ablegt. Das Elternelement muss `relative` sein.
    pub fn measure(&self, track: TrackId, slot: usize) -> impl IntoElement {
        let store = self.clone();
        canvas(
            move |bounds, _, _| store.set(track, slot, bounds),
            |_, (), _, _| {},
        )
        .absolute()
        .size_full()
    }
}

/// Was die Spurliste vom Overlay wissen muss: welcher Send gerade das Fenster offen hat
/// (sein Chip bekommt den Akzentrahmen) und wohin die Felder ihre Maße schreiben.
#[derive(Clone, Default)]
pub struct SendUi {
    /// Spur und Platz des Sends, dessen Fenster offen ist.
    pub open: Option<(TrackId, usize)>,
    /// Ablage der Maße der Felder.
    pub bounds: ChipBounds,
}

/// Welches der kleinen Menüs offen ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum MenuKind {
    /// Hinter einem "+": Send Spuren zur Auswahl.
    Add,
    /// An einem Chip: Entfernen.
    Chip,
}

impl MenuKind {
    fn entries(self, project: &Project, track: TrackId) -> Vec<MenuEntry> {
        match self {
            Self::Add => add_menu_entries(project, track),
            Self::Chip => chip_menu_entries(),
        }
    }
}

enum Kind {
    Menu(MenuKind),
    Popup {
        view: Entity<SendPopup>,
        targets: Vec<SendTarget>,
        _sub: Subscription,
    },
}

struct Overlay {
    track: TrackId,
    slot: usize,
    anchor: Rect,
    kind: Kind,
    focus: FocusHandle,
    /// Was vor dem Öffnen den Fokus hatte, damit die Kürzel der Shell danach weitergehen.
    restore: Option<FocusHandle>,
}

/// Der Zustand der Send Bedienung einer Song Seite.
#[derive(Default)]
pub struct SendsView {
    bounds: ChipBounds,
    overlay: Option<Overlay>,
}

impl SendsView {
    /// Die Angaben für die Spurliste.
    pub fn ui(&self) -> SendUi {
        SendUi {
            open: self.overlay.as_ref().and_then(|o| match o.kind {
                Kind::Popup { .. } => Some((o.track, o.slot)),
                Kind::Menu(_) => None,
            }),
            bounds: self.bounds.clone(),
        }
    }

    fn open(
        &mut self,
        track: TrackId,
        slot: usize,
        anchor: Rect,
        kind: Kind,
        window: &mut Window,
        cx: &mut Context<SongPage>,
    ) {
        // Ein zweites Overlay ersetzt das erste, der Fokus davor bleibt der ursprüngliche.
        let restore = self
            .overlay
            .take()
            .map_or_else(|| window.focused(cx), |old| old.restore);
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        self.overlay = Some(Overlay {
            track,
            slot,
            anchor,
            kind,
            focus,
            restore,
        });
        cx.notify();
    }

    /// Schließt das Overlay und gibt den Fokus zurück. `notify` ist falsch, wenn gerade
    /// gezeichnet wird.
    fn close(&mut self, window: &mut Window, cx: &mut Context<SongPage>, notify: bool) {
        if let Some(old) = self.overlay.take() {
            if let Some(restore) = old.restore {
                window.focus(&restore, cx);
            }
            if notify {
                cx.notify();
            }
        }
    }

    /// Gleicht das Overlay mit dem Projekt ab, vor jedem Zeichnen. Nach Undo und Redo kann
    /// die Spur, der Send oder die Liste der Ziele anders sein: dann schließt das Overlay,
    /// und nur ein anderer Wert des Sends geht ins offene Fenster.
    fn sync(
        &mut self,
        project: &Project,
        menu_open: bool,
        window: &mut Window,
        cx: &mut Context<SongPage>,
    ) {
        // Ein Menü der Seite (Spur oder Insert) ist das neuere Overlay: das Send Overlay macht ihm Platz.
        let (_, close_send) =
            overlays_to_close(OverlayKind::Menu, menu_open, self.overlay.is_some());
        if close_send {
            self.close(window, cx, false);
            return;
        }
        let Some(o) = &self.overlay else {
            return;
        };
        let send = project.track(o.track).and_then(|t| t.sends.get(o.slot));
        let stale = match (&o.kind, send) {
            (_, None) => true,
            (Kind::Popup { targets, .. }, Some(send)) => {
                send.target.is_none() || send_targets(project) != *targets
            }
            (Kind::Menu(MenuKind::Add), Some(_)) => {
                MenuKind::Add.entries(project, o.track).is_empty()
            }
            (Kind::Menu(MenuKind::Chip), Some(send)) => send.target.is_none(),
        };
        if stale {
            self.close(window, cx, false);
            return;
        }
        if let (Kind::Popup { view, .. }, Some(send)) = (&o.kind, send)
            && view.read(cx).send() != *send
        {
            let send = *send;
            view.update(cx, |p, cx| p.set_send(send, cx));
        }
    }

    /// Das Overlay als Element, `None` wenn keins offen ist.
    fn render(
        &self,
        project: &Project,
        theme: &Theme,
        window: &Window,
        cx: &mut Context<SongPage>,
    ) -> Option<AnyElement> {
        let o = self.overlay.as_ref()?;
        let t = *theme;
        let view = window.viewport_size();
        let window_size = (f32::from(view.width), f32::from(view.height));
        let (size, content) = match &o.kind {
            Kind::Popup { view, .. } => (
                (crate::design::POPUP_W, crate::design::POPUP_H),
                view.clone().into_any_element(),
            ),
            Kind::Menu(kind) => {
                let entries = kind.entries(project, o.track);
                let h = MENU_ROW_H * entries.len() as f32 + 2.0 * MENU_PAD_Y;
                ((MENU_W, h), menu(&entries, &t, cx).into_any_element())
            }
        };
        // Das Feld wird jedes Bild neu vermessen: scrollt die Spurliste, wandert das Fenster mit
        // (Position des Chips im Fenster, schon um die Scroll Position verschoben). Das Menü am
        // Mauszeiger behält seinen Punkt.
        let anchor = match o.kind {
            Kind::Menu(MenuKind::Chip) => o.anchor,
            _ => self.bounds.get(o.track, o.slot).unwrap_or(o.anchor),
        };
        let (x, y) = popup_position(anchor, size, window_size);
        let close = |page: &mut SongPage, window: &mut Window, cx: &mut Context<SongPage>| {
            page.sends.close(window, cx, true);
        };
        let backdrop = div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |page, _, window, cx| close(page, window, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |page, _, window, cx| close(page, window, cx)),
            );
        let root = div()
            .key_context("SendOverlay")
            .track_focus(&o.focus)
            .on_key_down(cx.listener(|page, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    page.sends.close(window, cx, true);
                }
            }))
            .relative()
            .w(view.width)
            .h(view.height)
            .child(backdrop)
            .child(
                div()
                    .absolute()
                    .left(px(x))
                    .top(px(y))
                    .occlude()
                    .child(content),
            );
        Some(
            deferred(
                anchored()
                    .position(point(px(0.0), px(0.0)))
                    .anchor(Anchor::TopLeft)
                    .child(root),
            )
            .with_priority(2)
            .into_any_element(),
        )
    }
}

/// Das kleine Menü: eine Spalte Einträge, ein Klick wählt den Eintrag.
fn menu(entries: &[MenuEntry], t: &Theme, cx: &mut Context<SongPage>) -> impl IntoElement {
    let t = *t;
    let control = Hsla::from(t.control);
    let mut list = div()
        .flex()
        .flex_col()
        .w(px(MENU_W))
        .py(px(MENU_PAD_Y))
        .rounded(px(FIELD_RADIUS))
        .border_1()
        .border_color(Hsla::from(t.border_strong))
        .bg(Hsla::from(t.panel))
        .shadow_lg()
        .text_size(px(MENU_FONT))
        .text_color(Hsla::from(t.text));
    for (ix, entry) in entries.iter().enumerate() {
        list = list.child(
            div()
                .id(("send-menu-item", ix))
                .flex()
                .items_center()
                .h(px(MENU_ROW_H))
                .px(px(8.0))
                .cursor_pointer()
                .whitespace_nowrap()
                .hover(move |s| s.bg(control))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |page, _, window, cx| {
                        page.choose_send_menu_entry(ix, window, cx)
                    }),
                )
                .child(entry.label()),
        );
    }
    list
}

impl SongPage {
    /// Öffnet das Menü hinter dem "+" auf dem freien Platz `slot` der Spur, unter dem Feld des
    /// Platzes, ohne dessen Bounds an der Klickstelle `at` (Fensterkoordinaten).
    pub(crate) fn open_send_menu(
        &mut self,
        track: TrackId,
        slot: usize,
        at: Rect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let anchor = menu_anchor(self.sends.bounds.get(track, slot), at);
        if add_menu_entries(&self.project, track).is_empty() {
            return;
        }
        // Das Send Overlay ist das neuere: ein offenes Menü der Seite (Spur oder Insert) schließt.
        self.close_menu(cx);
        self.close_insert_menu(cx);
        self.dismiss_color_picker(window, cx);
        self.sends
            .open(track, slot, anchor, Kind::Menu(MenuKind::Add), window, cx);
    }

    /// Öffnet das Menü eines Send Chips an der Stelle `at` (Fensterkoordinaten).
    pub(crate) fn open_send_chip_menu(
        &mut self,
        track: TrackId,
        slot: usize,
        at: Rect,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if remove_send_edit(&self.project, track, slot).is_none() {
            return;
        }
        self.close_menu(cx);
        self.close_insert_menu(cx);
        self.dismiss_color_picker(window, cx);
        self.sends
            .open(track, slot, at, Kind::Menu(MenuKind::Chip), window, cx);
    }

    /// Öffnet das Send Fenster des Sends auf `slot` unter seinem Chip.
    pub(crate) fn open_send_popup(
        &mut self,
        track: TrackId,
        slot: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(anchor) = self.sends.bounds.get(track, slot) else {
            return;
        };
        let Some(t) = self.project.track(track) else {
            return;
        };
        let Some(send) = t.sends.get(slot).copied().filter(|s| s.target.is_some()) else {
            return;
        };
        let name = t.name.clone();
        let targets = send_targets(&self.project);
        let theme = self.theme;
        let view = {
            let targets = targets.clone();
            cx.new(|cx| SendPopup::new(name, slot, send, targets, theme, cx))
        };
        let sub = cx.subscribe_in(
            &view,
            window,
            move |page, _, event: &SendPopupEvent, window, cx| match *event {
                SendPopupEvent::Changed(send) => page.change_send(track, slot, send, cx),
                SendPopupEvent::Close => page.sends.close(window, cx, true),
            },
        );
        self.close_menu(cx);
        self.close_insert_menu(cx);
        self.dismiss_color_picker(window, cx);
        self.sends.open(
            track,
            slot,
            anchor,
            Kind::Popup {
                view,
                targets,
                _sub: sub,
            },
            window,
            cx,
        );
    }

    /// Führt den Menüeintrag `index` des offenen Menüs aus und schließt es.
    pub(crate) fn choose_send_menu_entry(
        &mut self,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some((track, slot, kind)) = self.sends.overlay.as_ref().and_then(|o| match o.kind {
            Kind::Menu(kind) => Some((o.track, o.slot, kind)),
            Kind::Popup { .. } => None,
        }) else {
            return;
        };
        let entry = kind.entries(&self.project, track).into_iter().nth(index);
        self.sends.close(window, cx, true);
        match entry {
            Some(MenuEntry::Target(target)) => {
                if let Some(edit) = add_send_edit(&self.project, track, slot, target.id) {
                    self.record_send(edit, cx);
                }
            }
            Some(MenuEntry::NewSendTrack) => {
                if let Some(edit) =
                    add_send_with_new_track_edit(&mut self.project, &self.theme, track, slot)
                {
                    self.record_send_track(edit, cx);
                }
            }
            Some(MenuEntry::Remove) => {
                if let Some(edit) = remove_send_edit(&self.project, track, slot) {
                    self.record_send(edit, cx);
                }
            }
            None => {}
        }
    }

    /// Übernimmt eine Änderung des Send Fensters als Edit.
    fn change_send(&mut self, track: TrackId, slot: usize, send: Send, cx: &mut Context<Self>) {
        if let Some(edit) = change_send_edit(&self.project, track, slot, send) {
            self.record_send(edit, cx);
        }
    }

    /// Wendet einen Send Edit an und meldet ihn.
    fn record_send(&mut self, edit: SetSendEdit, cx: &mut Context<Self>) {
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::SetSend(edit));
        self.project_edited(cx);
    }

    /// Wendet den Edit "Send Spur samt Send" an und meldet ihn.
    fn record_send_track(&mut self, edit: AddSendTrackEdit, cx: &mut Context<Self>) {
        edit.apply_project(&mut self.project);
        cx.emit(SongEvent::AddSendTrack(Box::new(edit)));
        self.project_edited(cx);
    }

    /// Entfernt den Send auf `slot` der Spur ohne Menü (Knopf in der Seitenleiste).
    pub(crate) fn remove_send_slot(&mut self, track: TrackId, slot: usize, cx: &mut Context<Self>) {
        if let Some(edit) = remove_send_edit(&self.project, track, slot) {
            self.record_send(edit, cx);
        }
    }

    /// Schließt das Send Overlay sofort und gibt den Fokus zurück.
    pub(crate) fn close_send_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sends.close(window, cx, true);
    }

    /// Gleicht das Overlay mit dem Projekt ab, siehe [`SendsView`]. Vor jedem Zeichnen.
    pub(crate) fn sync_send_overlay(
        &mut self,
        menu_open: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.sends.sync(&self.project, menu_open, window, cx);
    }

    /// Das Overlay der Sends als Element für die Wurzel der Seite.
    pub(crate) fn send_overlay(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        self.sends.render(&self.project, &self.theme, window, cx)
    }
}
