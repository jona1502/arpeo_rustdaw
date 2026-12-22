//! Akkord Spur in der Zeitleiste: Anzeige ein und aus, Bezugsspur, erkannte Blöcke und deren
//! Hinweis beim Überfahren. Die Regeln stehen ohne gpui in [`super::super::chordlane`], die
//! erkannten Blöcke rechnet die Song Seite aus der Erkennung. Sie sind nie Teil des Projekts, die
//! Akkorde des Projekts bearbeitet [`super::chordedit`].

use super::*;
use crate::chords::ChordBlock;
use crate::design::CHORD_LANE_H;
use crate::timeline::chordlane::{confidence_text, in_lane as lane_contains};

impl TimelineView {
    /// Ob die Akkord Spur gezeigt wird.
    pub fn chord_lane_on(&self) -> bool {
        self.chord_on
    }

    /// Die gewählte Bezugsspur, `None` heißt die erste Audio Spur.
    pub fn chord_choice(&self) -> Option<TrackId> {
        self.chord_choice
    }

    /// Schaltet die Spur ein oder aus und meldet [`TimelineEvent::ChordLaneChanged`].
    pub fn set_chord_lane_on(&mut self, on: bool, cx: &mut Context<Self>) {
        if self.chord_on != on {
            self.chord_on = on;
            self.chord_hover = None;
            self.emit_chord_changed(cx);
            cx.notify();
        }
    }

    /// Schaltet die Spur um (Befehl "Akkord Spur anzeigen").
    pub fn toggle_chord_lane(&mut self, cx: &mut Context<Self>) {
        self.set_chord_lane_on(!self.chord_on, cx);
    }

    /// Wählt die Bezugsspur und meldet es.
    pub fn set_chord_choice(&mut self, choice: Option<TrackId>, cx: &mut Context<Self>) {
        if self.chord_choice != choice {
            self.chord_choice = choice;
            self.emit_chord_changed(cx);
            cx.notify();
        }
    }

    /// Übernimmt die Blöcke und den Namen der Bezugsspur, die die Song Seite aus der Erkennung
    /// rechnet.
    pub fn set_chord_blocks(
        &mut self,
        reference: Option<String>,
        blocks: Arc<Vec<ChordBlock>>,
        cx: &mut Context<Self>,
    ) {
        if self.chord_reference != reference || self.chord_blocks != blocks {
            self.chord_reference = reference;
            self.chord_blocks = blocks;
            self.chord_hover = None;
            cx.notify();
        }
    }

    fn emit_chord_changed(&self, cx: &mut Context<Self>) {
        cx.emit(TimelineEvent::ChordLaneChanged {
            on: self.chord_on,
            choice: self.chord_choice,
        });
    }

    /// Ob ein Punkt bei `y` in der sichtbaren Akkord Spur liegt.
    pub(super) fn is_chord_lane(&self, y: f32) -> bool {
        let tempo_h = if self.tempo_on {
            crate::design::TEMPO_LANE_H
        } else {
            0.0
        };
        self.chord_on
            && lane_contains(
                y,
                self.header_h() - self.master_lane_h - tempo_h,
                CHORD_LANE_H,
            )
    }

    /// Ob die Master Spur an ist.
    pub fn master_lane_on(&self) -> bool {
        self.master_lane_h > 0.0
    }

    /// Schaltet die leere Master Spur unter dem Kopf ein oder aus. Sie ist eine Spurzeile hoch,
    /// damit die Zeilen der Spurliste (mit der Master Zeile) bündig bleiben.
    pub fn set_master_lane(&mut self, on: bool, cx: &mut Context<Self>) {
        let h = if on { crate::design::TRACK_ROW_H } else { 0.0 };
        if self.master_lane_h != h {
            self.master_lane_h = h;
            self.scroll_y = self.clamped_scroll(self.scroll_y);
            cx.notify();
        }
    }

    /// Ob ein Punkt bei `y` in der Master Spur liegt.
    pub(super) fn is_master_lane(&self, y: f32) -> bool {
        lane_contains(y, self.header_h(), self.master_lane_h)
    }

    /// Hinweis beim Überfahren: der Block unter dem Zeiger. `true`, wenn sich etwas änderte.
    pub(super) fn update_chord_hover(&mut self, x: f32, y: f32) -> bool {
        let at = self.viewport.x_to_tick(f64::from(x));
        // Über einem Akkord des Projekts liegt die Erkennung verdeckt.
        let hover = if self.is_chord_lane(y) && self.project.chord_at(at).is_none() {
            self.chord_blocks
                .iter()
                .position(|b| b.start <= at && at < b.end)
                .map(|ix| (ix, x))
        } else {
            None
        };
        let changed = hover.map(|h| h.0) != self.chord_hover.map(|h| h.0);
        self.chord_hover = hover;
        changed
    }

    /// Der Hinweis zum Block unter dem Zeiger mit Namen und Zuverlässigkeit.
    pub(super) fn render_chord_tip(&self) -> Option<Div> {
        let (ix, x) = self.chord_hover?;
        let block = self.chord_blocks.get(ix)?;
        let t = self.theme;
        let name = block.label.clone().unwrap_or_default();
        Some(
            div()
                .absolute()
                .left(px(x + 12.0))
                .top(px(self.header_h() + 4.0))
                .px(px(6.0))
                .py(px(2.0))
                .whitespace_nowrap()
                .bg(Hsla::from(t.panel))
                .border_1()
                .border_color(Hsla::from(t.border_strong))
                .rounded(px(4.0))
                .text_size(px(FONT_SMALL))
                .text_color(Hsla::from(t.text))
                .child(format!(
                    "{name} \u{b7} Sicherheit {} \u{b7} erkannt",
                    confidence_text(block.confidence)
                )),
        )
    }
}
