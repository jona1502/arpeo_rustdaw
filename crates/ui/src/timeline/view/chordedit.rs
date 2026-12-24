//! Bearbeiten der Akkorde und Tonarten in der Akkord Spur (ADR 0042): Klick wählt und zieht,
//! Doppelklick legt an oder öffnet die Wahl, Rechtsklick öffnet das Menü. Die Regeln stehen ohne
//! gpui in [`super::super::chordtrack`] und [`crate::song::chord_edit`].
//!
//! Die Ansicht spiegelt jede Änderung in ihrer Kopie des Projekts und meldet
//! [`TimelineEvent::ChordEdit`] oder [`TimelineEvent::KeyEdit`], der Besitzer wendet sie an und
//! legt sie in die Historie. Ein Zug ist ein Edit beim Loslassen.

use gpui::Stateful;
use rustdaw_analysis::theory::{ChordQuality, PitchClass};
use rustdaw_model::{ChordSym, KeyMode, Project};

use super::*;
use crate::design::CHORD_LANE_H;
use crate::song::chord_edit::{transposed, without, without_key};
use crate::song::chord_names::{chord_name, flats_at, from_theory, key_name, to_theory};
use crate::timeline::canvas::{ChordDraw, ChordLaneInput};
use crate::timeline::chordlane::{audio_tracks, block_at, block_range, reference_track};
use crate::timeline::chordtrack::{PickTarget, hit, new_range};
use crate::timeline::looprange::snap_tick;

/// Breite des Menüs der Akkord Spur.
const CHORD_MENU_W: f32 = 220.0;
/// Breite der Akkord und Tonart Wahl.
const PICKER_W: f32 = 372.0;

/// Ein Eintrag im Menü der Akkord Spur.
#[derive(Clone, Copy, Debug)]
enum Action {
    /// Die Wahl für diesen Akkord oder die Tonart öffnen.
    Edit,
    /// Hier einen Akkord anlegen.
    Add,
    /// Hier eine Tonart setzen.
    AddKey,
    /// Die Tonart entfernen.
    RemoveKey(Tick),
    /// Die gewählten Akkorde löschen.
    Delete,
    /// Die gewählten Akkorde transponieren.
    Transpose(i32),
    /// Alle Akkorde transponieren.
    TransposeAll(i32),
    /// Den Bereich als Schleife wählen.
    Loop(LoopRange),
    /// Die Bezugsspur der Erkennung wählen.
    Reference(TrackId),
}

impl TimelineView {
    /// Vergisst gewählte Akkorde und die Wahl, die es im neuen Projekt nicht mehr gibt.
    pub(super) fn retain_chord_selection(&mut self, project: &Project) {
        let exists = |id| project.chords.iter().any(|e| e.id == id);
        self.chord_sel.retain(|&id| exists(id));
        if let Some((_, draft)) = &self.chord_picker
            && let PickTarget::Chord(id) = draft.target
            && !exists(id)
        {
            self.chord_picker = None;
        }
    }

    fn emit_chords(&mut self, edit: ChordEdit, cx: &mut Context<Self>) {
        edit.apply_project(Arc::make_mut(&mut self.project));
        self.retain_chord_selection(&self.project.clone());
        cx.emit(TimelineEvent::ChordEdit(Box::new(edit)));
        cx.notify();
    }

    fn emit_keys(&mut self, edit: KeyEdit, cx: &mut Context<Self>) {
        edit.apply_project(Arc::make_mut(&mut self.project));
        cx.emit(TimelineEvent::KeyEdit(Box::new(edit)));
        cx.notify();
    }

    /// Höhe `y` (lokal zur Zeitleiste) ab der Oberkante der Spur.
    fn chord_lane_y(&self, y: f32) -> f32 {
        let tempo_h = if self.tempo_on {
            crate::design::TEMPO_LANE_H
        } else {
            0.0
        };
        y - (self.header_h() - self.master_lane_h - tempo_h - CHORD_LANE_H)
    }

    /// Die erkannte Art an der Stelle `at`, als Vorschlag für einen neuen Akkord.
    fn suggestion(&self, at: Tick) -> Option<ChordSym> {
        block_at(&self.chord_blocks, at).and_then(|b| b.sym)
    }

    fn open_picker(&mut self, at: Point<Pixels>, target: PickTarget, cx: &mut Context<Self>) {
        let suggestion = match target {
            PickTarget::NewChord { start, .. } => self.suggestion(start),
            _ => None,
        };
        let draft = Draft::new(&self.project, target, suggestion);
        self.menu = None;
        self.chord_drag = None;
        self.chord_picker = Some((at, draft));
        cx.notify();
    }

    /// Übernimmt die offene Wahl als einen Edit. Ohne Wahl passiert nichts.
    pub(super) fn commit_chord_picker(&mut self, cx: &mut Context<Self>) {
        let Some((_, draft)) = self.chord_picker.take() else {
            return;
        };
        if let Some(edit) = draft.key_edit(&self.project) {
            self.emit_keys(edit, cx);
        } else {
            let mut ids = (*self.project).clone();
            if let Some(edit) = draft.chord_edit(&self.project, &mut || ids.next_chord_id()) {
                self.emit_chords(edit, cx);
            }
        }
        cx.notify();
    }

    /// Escape: schließt die Wahl oder bricht den Zug ab. `true`, wenn eines davon lief.
    pub(super) fn cancel_chord_gesture(&mut self) -> bool {
        self.chord_picker.take().is_some() | self.chord_drag.take().is_some()
    }

    /// Löscht die gewählten Akkorde. `false` ohne Auswahl.
    pub(super) fn delete_selected_chords(&mut self, cx: &mut Context<Self>) -> bool {
        if self.chord_sel.is_empty() {
            return false;
        }
        let after = without(&self.project.chords, &self.chord_sel);
        let label = if self.chord_sel.len() == 1 {
            "Akkord löschen"
        } else {
            "Akkorde löschen"
        };
        if let Some(edit) = ChordEdit::new(label, &self.project, after) {
            self.emit_chords(edit, cx);
        }
        self.chord_sel.clear();
        true
    }

    /// Transponiert die gewählten oder alle Akkorde um `semitones`.
    fn transpose_chords(&mut self, all: bool, semitones: i32, cx: &mut Context<Self>) {
        let ids = (!all).then_some(self.chord_sel.as_slice());
        let after = transposed(&self.project.chords, ids, semitones);
        if let Some(edit) = ChordEdit::new("Akkorde transponieren", &self.project, after) {
            self.emit_chords(edit, cx);
        }
    }

    /// Mausdruck in der Spur. Ein Akkord wird gewählt (Strg oder Umschalt: dazu) und gezogen,
    /// ein Doppelklick öffnet die Wahl oder legt an, ein Klick ins Leere setzt den Kopf.
    pub(super) fn on_chord_down(
        &mut self,
        event: &MouseDownEvent,
        x: f32,
        y: f32,
        cx: &mut Context<Self>,
    ) {
        let double = event.click_count >= 2;
        let raw = self.viewport.x_to_tick(f64::from(x));
        let under = hit(&self.project, &self.viewport, x, self.chord_lane_y(y));
        let add = event.modifiers.control || event.modifiers.shift;
        match under {
            ChordHit::Chord(id, _) if double => {
                self.chord_sel = vec![id];
                self.open_picker(event.position, PickTarget::Chord(id), cx);
            }
            ChordHit::Chord(id, part) => {
                if add {
                    if let Some(ix) = self.chord_sel.iter().position(|&s| s == id) {
                        self.chord_sel.remove(ix);
                        return;
                    }
                    self.chord_sel.push(id);
                } else if !self.chord_sel.contains(&id) {
                    self.chord_sel = vec![id];
                }
                self.chord_drag = ChordDrag::begin(&self.project, id, part, &self.chord_sel, x);
            }
            ChordHit::Key(at) if double => {
                self.open_picker(event.position, PickTarget::Key(at), cx);
            }
            ChordHit::Key(_) => {}
            ChordHit::KeyStrip if double => {
                let at = snap_tick(&self.project, self.snap, raw);
                self.open_picker(event.position, PickTarget::Key(at), cx);
            }
            ChordHit::Empty if double => {
                let (start, length) = new_range(&self.project, self.snap, raw);
                self.open_picker(event.position, PickTarget::NewChord { start, length }, cx);
            }
            ChordHit::KeyStrip | ChordHit::Empty => {
                self.chord_sel.clear();
                let tick = self.ruler_tick(x, event.modifiers.alt);
                cx.emit(TimelineEvent::Seek(tick));
            }
        }
    }

    /// Rechtsklick in der Spur.
    pub(super) fn on_chord_right(&mut self, event: &MouseDownEvent, x: f32, y: f32) {
        if !x.is_finite() {
            return;
        }
        let under = hit(&self.project, &self.viewport, x, self.chord_lane_y(y));
        if let ChordHit::Chord(id, _) = under
            && !self.chord_sel.contains(&id)
        {
            self.chord_sel = vec![id];
        }
        self.menu = Some(Menu {
            at: event.position,
            target: MenuTarget::ChordLane {
                at: self.viewport.x_to_tick(f64::from(x)),
                hit: under,
            },
        });
    }

    /// Mausbewegung während des Zugs.
    pub(super) fn on_chord_move(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if event.pressed_button != Some(MouseButton::Left) {
            // Die Taste wurde außerhalb losgelassen, ohne dass wir es erfuhren.
            self.finish_chord_drag(cx);
            return;
        }
        let (x, _) = self.local(event.position);
        if let Some(drag) = self.chord_drag.as_mut() {
            drag.update(
                &self.project,
                self.snap,
                &self.viewport,
                x,
                event.modifiers.alt,
            );
            cx.notify();
        }
    }

    /// Beendet den Zug und meldet ihn als einen Edit, falls sich etwas geändert hat.
    pub(super) fn finish_chord_drag(&mut self, cx: &mut Context<Self>) {
        let Some(drag) = self.chord_drag.take() else {
            return;
        };
        let mut ids = (*self.project).clone();
        if let Some(edit) = drag.finish(&self.project, &mut || ids.next_chord_id()) {
            self.emit_chords(edit, cx);
        }
        cx.notify();
    }

    /// Was die Zeichnung der Spur braucht.
    pub(super) fn chord_input(&self) -> Option<ChordLaneInput> {
        if !self.chord_on {
            return None;
        }
        let project = &self.project;
        let preview = self.chord_drag.as_ref().map(ChordDrag::preview);
        let events = preview
            .as_deref()
            .unwrap_or(&project.chords)
            .iter()
            .map(|e| ChordDraw {
                start: e.start,
                end: e.end(),
                label: e.chord.map(|c| chord_name(c, flats_at(project, e.start))),
                selected: self.chord_sel.contains(&e.id),
            })
            .collect();
        Some(ChordLaneInput {
            blocks: self.chord_blocks.clone(),
            reference: self.chord_reference.clone(),
            hover: self.chord_hover.map(|h| h.0),
            events,
            keys: project
                .keys
                .iter()
                .map(|k| (k.at, key_name(k.tonic, k.mode)))
                .collect(),
        })
    }

    fn on_chord_action(&mut self, action: Action, at: Tick, cx: &mut Context<Self>) {
        let position = self.menu.take().map(|m| (m.at, m.target));
        match action {
            Action::Edit => {
                if let Some((pos, MenuTarget::ChordLane { hit, .. })) = position {
                    match hit {
                        ChordHit::Chord(id, _) => {
                            self.open_picker(pos, PickTarget::Chord(id), cx);
                        }
                        ChordHit::Key(key) => self.open_picker(pos, PickTarget::Key(key), cx),
                        ChordHit::KeyStrip | ChordHit::Empty => {}
                    }
                }
            }
            Action::Add => {
                if let Some((pos, _)) = position {
                    let (start, length) = new_range(&self.project, self.snap, at);
                    self.open_picker(pos, PickTarget::NewChord { start, length }, cx);
                }
            }
            Action::AddKey => {
                if let Some((pos, _)) = position {
                    let tick = snap_tick(&self.project, self.snap, at);
                    self.open_picker(pos, PickTarget::Key(tick), cx);
                }
            }
            Action::RemoveKey(key) => {
                let after = without_key(&self.project.keys, key);
                if let Some(edit) = KeyEdit::new("Tonart entfernen", &self.project, after) {
                    self.emit_keys(edit, cx);
                }
            }
            Action::Delete => {
                self.delete_selected_chords(cx);
            }
            Action::Transpose(n) => self.transpose_chords(false, n, cx),
            Action::TransposeAll(n) => self.transpose_chords(true, n, cx),
            Action::Loop(range) => {
                self.loop_range = Some(range);
                self.sync_loop_clock();
            }
            Action::Reference(track) => self.set_chord_choice(Some(track), cx),
        }
        cx.notify();
    }

    fn menu_entries(&self, at: Tick, under: ChordHit) -> Vec<(String, Action)> {
        let mut entries: Vec<(String, Action)> = Vec::new();
        let mut add = |label: &str, action| entries.push((label.to_string(), action));
        match under {
            ChordHit::Chord(id, _) => {
                add("Akkord bearbeiten…", Action::Edit);
                add("Löschen", Action::Delete);
                add("Halbton höher", Action::Transpose(1));
                add("Halbton tiefer", Action::Transpose(-1));
                if let Some(event) = self.project.chords.iter().find(|e| e.id == id)
                    && let Some(range) = LoopRange::new(event.start, event.end())
                {
                    add("Als Schleife wählen", Action::Loop(range));
                }
            }
            ChordHit::Key(key) => {
                add("Tonart ändern…", Action::Edit);
                add("Tonart entfernen", Action::RemoveKey(key));
            }
            ChordHit::KeyStrip | ChordHit::Empty => {
                add("Akkord hier einfügen…", Action::Add);
                add("Tonart hier setzen…", Action::AddKey);
                if let Some(range) = block_at(&self.chord_blocks, at).and_then(block_range) {
                    add("Erkannten Bereich als Schleife", Action::Loop(range));
                }
            }
        }
        if !self.project.chords.is_empty() {
            add("Alle Akkorde höher", Action::TransposeAll(1));
            add("Alle Akkorde tiefer", Action::TransposeAll(-1));
        }
        let current = reference_track(&self.project, self.chord_choice);
        for (id, name) in audio_tracks(&self.project) {
            let mark = if Some(id) == current { "\u{2713} " } else { "" };
            entries.push((format!("{mark}Erkennung aus {name}"), Action::Reference(id)));
        }
        entries
    }

    /// Das Menü der Spur.
    pub(super) fn render_chord_menu(
        &self,
        position: Point<Pixels>,
        at: Tick,
        under: ChordHit,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let t = self.theme;
        let mut panel = div()
            .w(px(CHORD_MENU_W))
            .py(px(4.0))
            .bg(Hsla::from(t.panel))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .rounded(px(6.0));
        for (ix, (label, action)) in self.menu_entries(at, under).into_iter().enumerate() {
            panel = panel.child(
                div()
                    .id(("chord-menu", ix))
                    .flex()
                    .items_center()
                    .h(px(MENU_ROW_H))
                    .px(px(10.0))
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_size(px(FONT_LABEL))
                    .text_color(Hsla::from(t.text))
                    .hover(|s| s.bg(Hsla::from(t.control)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.on_chord_action(action, at, cx);
                        }),
                    )
                    .child(label),
            );
        }
        menu_at(position, panel)
    }

    /// Ein Knopf der Wahl, `change` ändert den Entwurf.
    fn pick_button(
        &self,
        id: (&'static str, usize),
        label: String,
        on: bool,
        change: impl Fn(&mut Draft) + 'static,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let t = self.theme;
        div()
            .id(id)
            .flex()
            .items_center()
            .justify_center()
            .min_w(px(30.0))
            .h(px(22.0))
            .px(px(4.0))
            .rounded(px(4.0))
            .text_size(px(FONT_SMALL))
            .bg(Hsla::from(if on { t.accent } else { t.control }))
            .text_color(Hsla::from(if on { t.on_accent } else { t.text }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    if let Some((_, draft)) = this.chord_picker.as_mut() {
                        change(draft);
                        cx.notify();
                    }
                }),
            )
            .child(label)
    }

    fn pick_row(&self, buttons: Vec<Stateful<Div>>) -> Div {
        div().flex().flex_wrap().gap(px(3.0)).children(buttons)
    }

    /// Die Zeilen der Akkord Wahl: Grundton, Art, Bass und "kein Akkord".
    fn chord_rows(&self, draft: Draft, flats: bool, cx: &mut Context<Self>) -> Vec<Div> {
        let current = draft.chord;
        let base = current.unwrap_or_default();
        let name = |pc: u8| PitchClass::new(pc).name(flats).to_string();
        let roots = (0..12u8)
            .map(|pc| {
                let on = current.is_some_and(|c| c.root == pc);
                let change = move |d: &mut Draft| {
                    d.chord = Some(ChordSym {
                        root: pc,
                        ..d.chord.unwrap_or(base)
                    });
                };
                self.pick_button(("pick-root", pc.into()), name(pc), on, change, cx)
            })
            .collect();
        let kinds = ChordQuality::ALL
            .iter()
            .enumerate()
            .map(|(ix, &quality)| {
                let chord = rustdaw_analysis::theory::Chord::new(PitchClass::C, quality);
                let kind = from_theory(chord).kind;
                let label = match quality.symbol() {
                    "" => "Major".to_string(),
                    symbol => symbol.to_string(),
                };
                let on = current.is_some_and(|c| c.kind == kind);
                let change = move |d: &mut Draft| {
                    d.chord = Some(ChordSym {
                        kind,
                        ..d.chord.unwrap_or(base)
                    });
                };
                self.pick_button(("pick-kind", ix), label, on, change, cx)
            })
            .collect();
        let basses = std::iter::once(None)
            .chain((0..12u8).map(Some))
            .enumerate()
            .map(|(ix, bass)| {
                let on = current.is_some_and(|c| c.bass == bass);
                let change = move |d: &mut Draft| {
                    d.chord = Some(ChordSym {
                        bass,
                        ..d.chord.unwrap_or(base)
                    });
                };
                let label = bass.map_or_else(|| "ohne".to_string(), name);
                self.pick_button(("pick-bass", ix), label, on, change, cx)
            })
            .collect();
        let none = vec![self.pick_button(
            ("pick-none", 0),
            "kein Akkord".to_string(),
            current.is_none(),
            |d| d.chord = None,
            cx,
        )];
        let title = match current {
            Some(c) if to_theory(c).is_none() => {
                format!("{} (unbekannte Art {})", chord_name(c, flats), c.kind)
            }
            Some(c) => chord_name(c, flats),
            None => "kein Akkord".to_string(),
        };
        vec![
            div().child(title),
            div().child("Grundton"),
            self.pick_row(roots),
            div().child("Art"),
            self.pick_row(kinds),
            div().child("Basston"),
            self.pick_row(basses),
            self.pick_row(none),
        ]
    }

    /// Die Zeilen der Tonart Wahl: Grundton und Geschlecht.
    fn key_rows(&self, draft: Draft, cx: &mut Context<Self>) -> Vec<Div> {
        let (tonic, mode) = draft.key;
        let flats = crate::song::chord_names::key_flats(tonic, mode);
        let tonics = (0..12u8)
            .map(|pc| {
                let label = PitchClass::new(pc).name(flats).to_string();
                let change = move |d: &mut Draft| d.key.0 = pc;
                self.pick_button(("pick-tonic", pc.into()), label, pc == tonic, change, cx)
            })
            .collect();
        let modes = [(KeyMode::Major, "Major"), (KeyMode::Minor, "Minor")]
            .into_iter()
            .enumerate()
            .map(|(ix, (m, label))| {
                let change = move |d: &mut Draft| d.key.1 = m;
                self.pick_button(("pick-mode", ix), label.to_string(), m == mode, change, cx)
            })
            .collect();
        vec![
            div().child(format!("Tonart {}", key_name(tonic, mode))),
            self.pick_row(tonics),
            self.pick_row(modes),
        ]
    }

    /// Die Akkord oder Tonart Wahl, wenn eine offen ist. Ein Klick außerhalb übernimmt sie.
    pub(super) fn render_chord_picker(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let (position, draft) = self.chord_picker?;
        let t = self.theme;
        let rows = match draft.target {
            PickTarget::Key(_) => self.key_rows(draft, cx),
            PickTarget::NewChord { start, .. } => {
                self.chord_rows(draft, flats_at(&self.project, start), cx)
            }
            PickTarget::Chord(id) => {
                let start = self
                    .project
                    .chords
                    .iter()
                    .find(|e| e.id == id)
                    .map_or(Tick::ZERO, |e| e.start);
                self.chord_rows(draft, flats_at(&self.project, start), cx)
            }
        };
        let button = |id: &'static str, label: &'static str| {
            div()
                .id(id)
                .px(px(10.0))
                .h(px(MENU_ROW_H))
                .flex()
                .items_center()
                .rounded(px(4.0))
                .bg(Hsla::from(t.control))
                .hover(|s| s.bg(Hsla::from(t.border_strong)))
                .child(label)
        };
        let actions = div()
            .flex()
            .gap(px(6.0))
            .child(button("pick-ok", "Übernehmen").on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.commit_chord_picker(cx);
                }),
            ))
            .child(button("pick-cancel", "Abbrechen").on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.cancel_chord_gesture();
                    cx.notify();
                }),
            ));
        let panel = div()
            .w(px(PICKER_W))
            .p(px(8.0))
            .flex()
            .flex_col()
            .gap(px(4.0))
            .bg(Hsla::from(t.panel))
            .border_1()
            .border_color(Hsla::from(t.border_strong))
            .rounded(px(6.0))
            .text_size(px(FONT_LABEL))
            .text_color(Hsla::from(t.text))
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation())
            .on_mouse_down_out(
                cx.listener(|this, _: &MouseDownEvent, _, cx| this.commit_chord_picker(cx)),
            )
            .children(rows)
            .child(actions);
        Some(menu_at(position, panel))
    }
}
