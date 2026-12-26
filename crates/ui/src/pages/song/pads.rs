//! Die Pad Ansicht der Song Seite (ADR 0039, Schritt 5): ein Feld mit den Scratch Pads, der
//! Reihenfolge des gewählten Pads und "Übernehmen". Die Regeln stehen ohne gpui in
//! [`crate::song::pads`]. Jeder Klick meldet der Shell eine [`PadRequest`], sie lehnt sie
//! während einer Aufnahme ab oder reicht sie an [`SongPage::apply_pad`] zurück.

use gpui::{Div, SharedString, anchored, deferred};

use super::*;
use crate::design::FONT_LABEL;
use crate::song::pads::{PadEdit, PadRequest, READ_ONLY_NOTE};
use crate::timeline::arrange::TextField;
use crate::widgets::caret::typed;
use rustdaw_model::{PadId, ScratchPad};

/// Breite des Felds.
const PANEL_W: f32 = 280.0;
/// Höhe einer Zeile.
const ROW_H: f32 = 24.0;

/// Zustand der Pad Ansicht, nicht Teil des Projekts.
#[derive(Default)]
pub(super) struct PadPanel {
    /// Wo das Feld liegt, `None` geschlossen.
    at: Option<gpui::Point<Pixels>>,
    /// Das Pad, dessen Reihenfolge das Feld zeigt.
    selected: Option<PadId>,
    /// Laufende Namenseingabe.
    rename: Option<(PadId, TextField)>,
    focus: Option<FocusHandle>,
}

/// Ob ein Ereignis der Zeitleiste den Inhalt der Spuren ändern würde. Solange ein Pad spielt,
/// geschieht das nicht.
fn edits_tracks(event: &TimelineEvent) -> bool {
    matches!(
        event,
        TimelineEvent::Edit(_)
            | TimelineEvent::GroupEdit(_)
            | TimelineEvent::LaneEdit(_)
            | TimelineEvent::RemoveLane { .. }
            | TimelineEvent::Arrange(_)
            | TimelineEvent::PasteRequest
            | TimelineEvent::DetectTempo { .. }
            | TimelineEvent::StretchClip { .. }
            | TimelineEvent::AlignClips { .. }
    )
}

impl SongPage {
    /// Ob gerade ein Scratch Pad statt des Arrangements spielt.
    pub fn pad_playing(&self) -> bool {
        self.project
            .active_pad
            .is_some_and(|id| self.project.pad(id).is_some())
    }

    /// Lehnt ein Ereignis der Zeitleiste ab, das während eines Pads Spuren ändern würde, und
    /// stellt den Stand der Zeitleiste wieder her. `true`, wenn es abgelehnt ist.
    pub(super) fn refuse_read_only(
        &mut self,
        event: &TimelineEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        if !(self.pad_playing() && edits_tracks(event)) {
            return false;
        }
        // Die Zeitleiste hat die Änderung an ihrer Kopie vielleicht schon vorgenommen.
        self.project_edited(cx);
        cx.emit(SongEvent::Status(READ_ONLY_NOTE.to_owned()));
        true
    }

    /// Öffnet die Pad Ansicht bei `at` oder schließt sie.
    pub(crate) fn toggle_pad_panel(&mut self, at: gpui::Point<Pixels>, cx: &mut Context<Self>) {
        self.pad_panel.at = match self.pad_panel.at {
            Some(_) => None,
            None => Some(at),
        };
        self.pad_panel.rename = None;
        cx.notify();
    }

    /// Wendet eine Absicht aus der Pad Ansicht an und gibt den Edit für die Historie zurück,
    /// `None` wenn sich nichts geändert hat.
    pub fn apply_pad(&mut self, request: PadRequest, cx: &mut Context<Self>) -> Option<PadEdit> {
        let created = request == PadRequest::Create;
        let edit = match request.into_edit(&mut self.project) {
            Ok(edit) => edit?,
            Err(why) => {
                cx.emit(SongEvent::Status(why.to_owned()));
                return None;
            }
        };
        let was_playing = self.pad_playing();
        edit.apply_project(&mut self.project);
        if created {
            self.pad_panel.selected = self.project.pads.last().map(|p| p.id);
        }
        if !was_playing && self.pad_playing() {
            cx.emit(SongEvent::Status(READ_ONLY_NOTE.to_owned()));
        }
        self.project_edited(cx);
        Some(edit)
    }

    fn request_pad(&mut self, request: PadRequest, cx: &mut Context<Self>) {
        cx.emit(SongEvent::PadRequest(request));
    }

    fn commit_pad_name(&mut self, cx: &mut Context<Self>) {
        if let Some((pad, field)) = self.pad_panel.rename.take() {
            self.release_focus = true;
            let name = field.text().to_owned();
            self.request_pad(PadRequest::Rename { pad, name }, cx);
            cx.notify();
        }
    }

    fn begin_pad_name(&mut self, pad: PadId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(name) = self.project.pad(pad).map(|p| p.name.clone()) else {
            return;
        };
        self.pad_panel.rename = Some((pad, TextField::new(name)));
        let focus = self
            .pad_panel
            .focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        window.focus(&focus, cx);
        cx.notify();
    }

    fn on_pad_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        let k = &event.keystroke;
        let m = &k.modifiers;
        let key = rename_key(&k.key, k.key_char.as_deref(), m.control, m.alt, m.platform);
        match key {
            RenameKey::Commit => self.commit_pad_name(cx),
            RenameKey::Cancel => {
                self.pad_panel.rename = None;
                self.release_focus = true;
            }
            RenameKey::Backspace => {
                if let Some((_, field)) = &mut self.pad_panel.rename {
                    field.backspace();
                }
            }
            RenameKey::Type(text) => {
                if let Some((_, field)) = &mut self.pad_panel.rename {
                    field.push_text(&text);
                }
            }
            RenameKey::Ignore => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Ein kleiner Knopf, der `request` meldet.
    fn pad_button(
        &self,
        id: (&'static str, usize),
        label: impl Into<SharedString>,
        request: PadRequest,
        cx: &mut Context<Self>,
    ) -> gpui::Stateful<Div> {
        let t = self.theme;
        div()
            .id(id)
            .flex_none()
            .px(px(6.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(Hsla::from(t.border))
            .text_color(Hsla::from(t.text))
            .hover(move |s| s.bg(Hsla::from(t.control)))
            .child(label.into())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |page, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    page.request_pad(request.clone(), cx);
                }),
            )
    }

    fn pad_row(&self) -> Div {
        div()
            .flex()
            .items_center()
            .gap(px(4.0))
            .h(px(ROW_H))
            .px(px(8.0))
    }

    /// Die Zeile eines Pads: Wahl, was spielt, Name und Löschen.
    fn pad_line(&self, ix: usize, pad: &ScratchPad, cx: &mut Context<Self>) -> Div {
        let t = self.theme;
        let id = pad.id;
        let playing = self.project.active_pad == Some(id);
        let shown = self.pad_panel.selected == Some(id);
        let name = match &self.pad_panel.rename {
            Some((renamed, field)) if *renamed == id => typed(field.text().to_owned()),
            _ => div().child(pad.name.clone()),
        };
        let mark = if playing { "\u{25CF}" } else { "\u{25B6}" };
        let play = self.pad_button(("pad-play", ix), mark, PadRequest::Activate(Some(id)), cx);
        let delete = self.pad_button(
            ("pad-del", ix),
            "Löschen",
            PadRequest::Delete { pad: id },
            cx,
        );
        self.pad_row()
            .child(play.when(playing, |d| d.text_color(Hsla::from(t.accent))))
            .child(
                div()
                    .id(("pad-name", ix))
                    .flex_1()
                    .min_w_0()
                    .px(px(4.0))
                    .rounded(px(4.0))
                    .when(shown, |d| d.bg(Hsla::from(t.control)))
                    .child(name)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |page, event: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            page.pad_panel.selected = Some(id);
                            if event.click_count >= 2 {
                                page.begin_pad_name(id, window, cx);
                            }
                            cx.notify();
                        }),
                    ),
            )
            .child(delete)
    }

    /// Die Reihenfolge eines Pads mit den Knöpfen je Eintrag, die Abschnitte zum Anhängen und
    /// "Übernehmen".
    fn pad_items(&self, mut panel: Div, pad: &ScratchPad, cx: &mut Context<Self>) -> Div {
        let id = pad.id;
        for (index, item) in pad.items.iter().enumerate() {
            let name = self
                .project
                .sections
                .iter()
                .find(|s| s.id == item.section)
                .map_or_else(String::new, |s| s.name.clone());
            let less = PadRequest::Repeat {
                pad: id,
                index,
                more: false,
            };
            let more = PadRequest::Repeat {
                pad: id,
                index,
                more: true,
            };
            let up = PadRequest::Move {
                pad: id,
                index,
                up: true,
            };
            let down = PadRequest::Move {
                pad: id,
                index,
                up: false,
            };
            let row = self
                .pad_row()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .child(format!("{}. {name}", index + 1)),
                )
                .child(self.pad_button(("item-less", index), "\u{2212}", less, cx))
                .child(format!("\u{00D7}{}", item.repeat))
                .child(self.pad_button(("item-more", index), "+", more, cx))
                .child(self.pad_button(("item-up", index), "\u{2191}", up, cx))
                .child(self.pad_button(("item-down", index), "\u{2193}", down, cx))
                .child(self.pad_button(
                    ("item-del", index),
                    "\u{00D7}",
                    PadRequest::Remove { pad: id, index },
                    cx,
                ));
            panel = panel.child(row);
        }
        let mut add = div()
            .flex()
            .flex_wrap()
            .gap(px(4.0))
            .px(px(8.0))
            .py(px(4.0));
        for (ix, section) in self.project.sections.iter().enumerate() {
            let request = PadRequest::Add {
                pad: id,
                section: section.id,
            };
            add = add.child(self.pad_button(
                ("pad-add", ix),
                format!("+ {}", section.name),
                request,
                cx,
            ));
        }
        if self.project.sections.is_empty() {
            add = add.child("Erst Abschnitte in der Arranger Spur anlegen");
        }
        panel.child(add).child(self.pad_row().child(self.pad_button(
            ("pad-apply", 0),
            "Übernehmen",
            PadRequest::Apply { pad: id },
            cx,
        )))
    }

    /// Das Feld der Pad Ansicht, `None` wenn es geschlossen ist.
    pub(super) fn pad_panel_view(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let at = self.pad_panel.at?;
        let t = self.theme;
        let close = div()
            .id("pad-close")
            .px(px(6.0))
            .child("\u{00D7}")
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |page, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    page.toggle_pad_panel(at, cx);
                }),
            );
        let arrangement = self.pad_button(
            ("pad-arrangement", 0),
            if self.pad_playing() {
                "\u{25B6} Arrangement"
            } else {
                "\u{25CF} Arrangement"
            },
            PadRequest::Activate(None),
            cx,
        );
        let mut panel = div()
            .occlude()
            .w(px(PANEL_W))
            .py(px(4.0))
            .bg(Hsla::from(t.panel))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .rounded(px(6.0))
            .text_size(px(FONT_LABEL))
            .text_color(Hsla::from(t.text))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                self.pad_row()
                    .child(div().flex_1().child("Scratch Pads"))
                    .child(close),
            )
            .child(self.pad_row().child(arrangement));
        if self.pad_panel.rename.is_some()
            && let Some(focus) = &self.pad_panel.focus
        {
            panel = panel
                .track_focus(focus)
                .key_context("ArrangeInput")
                .on_key_down(
                    cx.listener(|page, event: &KeyDownEvent, _, cx| page.on_pad_key(event, cx)),
                );
        }
        for (ix, pad) in self.project.pads.iter().enumerate() {
            panel = panel.child(self.pad_line(ix, pad, cx));
        }
        panel = panel.child(self.pad_row().child(self.pad_button(
            ("pad-new", 0),
            "+ Neues Pad",
            PadRequest::Create,
            cx,
        )));
        if let Some(pad) = self.pad_panel.selected.and_then(|id| self.project.pad(id)) {
            panel = self.pad_items(panel, pad, cx);
        }
        Some(deferred(anchored().position(at).snap_to_window().child(panel)).with_priority(3))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::arrange::ArrangeRequest;

    #[test]
    fn a_playing_pad_blocks_changes_to_the_tracks_only() {
        let arrange = ArrangeRequest::DeleteContent {
            id: rustdaw_model::SectionId(1),
            close_gap: true,
        };
        assert!(edits_tracks(&TimelineEvent::Arrange(arrange)));
        assert!(edits_tracks(&TimelineEvent::PasteRequest));
        assert!(!edits_tracks(&TimelineEvent::Seek(Tick::ZERO)));
        assert!(!edits_tracks(&TimelineEvent::Select(None)));
        assert!(!edits_tracks(&TimelineEvent::ToggleLoop));
    }
}
