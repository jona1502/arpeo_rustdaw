//! Radierer der Zeitleiste, ohne gpui: welche Clips ein Zug mit gedrückter Taste berührt.
//!
//! Der Zeiger springt zwischen zwei Mausereignissen oft mehrere Pixel weit. Damit dabei kein
//! Clip durchrutscht, wird der Weg zwischen zwei Punkten in Schritten von höchstens
//! [`PATH_STEP_PX`] abgetastet. Beim Loslassen löscht [`erase_edit`] alle berührten Clips als
//! ein [`GroupClipEdit`], also ein Undo Schritt. Abbrechen verwirft den Zustand, ohne dass das
//! Projekt je angefasst wurde.

use rustdaw_model::{ClipId, Project};

use super::group::{GroupClipEdit, group_delete_edit};
use super::input::{Hit, hit_test_in};
use super::rows::RowHeights;
use super::shuffle::shuffle_delete_edit;
use super::viewport::Viewport;

/// Größter Abstand zweier Abtastpunkte auf dem Weg des Zeigers, in Pixel.
pub const PATH_STEP_PX: f32 = 1.0;

/// Obergrenze der Abtastpunkte je Mausereignis, schützt vor riesigen Sprüngen.
const MAX_STEPS: f32 = 8192.0;

/// Laufender Radierzug: die berührten Clips in der Reihenfolge der ersten Berührung.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Eraser {
    last: Option<(f32, f32)>,
    touched: Vec<ClipId>,
}

impl Eraser {
    /// Beginnt den Zug bei `(x, y)` (lokal zur Zeitleiste) und berührt den Clip dort.
    pub fn begin(
        project: &Project,
        viewport: &Viewport,
        header_h: f32,
        row_h: impl RowHeights,
        scroll_y: f32,
        x: f32,
        y: f32,
    ) -> Self {
        let mut eraser = Self::default();
        eraser.move_to(project, viewport, header_h, row_h, scroll_y, x, y);
        eraser
    }

    /// Führt den Zeiger nach `(x, y)` und berührt jeden Clip auf der geraden Strecke vom
    /// letzten Punkt dorthin.
    #[allow(clippy::too_many_arguments)]
    pub fn move_to(
        &mut self,
        project: &Project,
        viewport: &Viewport,
        header_h: f32,
        row_h: impl RowHeights,
        scroll_y: f32,
        x: f32,
        y: f32,
    ) {
        if !(x.is_finite() && y.is_finite()) {
            return;
        }
        let from = self.last.unwrap_or((x, y));
        let (dx, dy) = (x - from.0, y - from.1);
        // Abtastpunkte nach Pixelabstand, bei riesigen Sprüngen gedeckelt.
        let steps = (dx.hypot(dy) / PATH_STEP_PX).ceil().clamp(1.0, MAX_STEPS) as u32;
        for i in 0..=steps {
            let t = i as f32 / steps as f32;
            let (px, py) = (from.0 + dx * t, from.1 + dy * t);
            if let Hit::Clip { clip, .. } =
                hit_test_in(project, viewport, header_h, row_h, scroll_y, px, py)
                && !self.touched.contains(&clip)
            {
                self.touched.push(clip);
            }
        }
        self.last = Some((x, y));
    }

    /// Die berührten Clips, in der Reihenfolge der ersten Berührung.
    pub fn touched(&self) -> &[ClipId] {
        &self.touched
    }
}

/// Der Edit, der alle `ids` löscht, ein Undo Schritt. Mit `ripple` (Edit Modus Shuffle) rücken
/// die Clips dahinter nach. `None`, wenn keiner der Clips existiert.
pub fn erase_edit(project: &Project, ids: &[ClipId], ripple: bool) -> Option<GroupClipEdit> {
    if ripple {
        shuffle_delete_edit(project, ids)
    } else {
        group_delete_edit(project, ids)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::{HEADER_H, TRACK_ROW_H};
    use crate::history::Edit;
    use rustdaw_model::{Clip, ClipContent, Rgb, Tick, Track, TrackId, TrackKind};

    const ROW_H: f32 = TRACK_ROW_H;
    /// 0.025 px je Tick: Clip 1 liegt bei x = 0..96, Clip 2 bei 192..288, Clip 3 (Spur 2) bei
    /// 96..192.
    fn vp() -> Viewport {
        Viewport::new(960.0, 0.025)
    }

    fn clip(id: u32, start: u64) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(start),
            length: Tick(3840),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        }
    }

    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Midi);
        a.clips = vec![clip(1, 0), clip(2, 7680)];
        let mut b = Track::new(TrackId(2), "B", Rgb(1, 2, 3), TrackKind::Midi);
        b.clips = vec![clip(3, 3840)];
        p.tracks = vec![a, b];
        p
    }

    fn y_row(row: usize) -> f32 {
        HEADER_H + ROW_H * row as f32 + ROW_H / 2.0
    }

    fn begin(p: &Project, x: f32, y: f32) -> Eraser {
        Eraser::begin(p, &vp(), HEADER_H, ROW_H, 0.0, x, y)
    }

    fn go(e: &mut Eraser, p: &Project, x: f32, y: f32) {
        e.move_to(p, &vp(), HEADER_H, ROW_H, 0.0, x, y);
    }

    #[test]
    fn a_press_on_a_clip_touches_it() {
        let p = project();
        assert_eq!(begin(&p, 10.0, y_row(0)).touched(), &[ClipId(1)]);
    }

    #[test]
    fn a_press_on_empty_space_touches_nothing() {
        let p = project();
        assert!(begin(&p, 150.0, y_row(0)).touched().is_empty());
        assert!(begin(&p, 10.0, y_row(5)).touched().is_empty());
        assert!(begin(&p, 10.0, 3.0).touched().is_empty());
    }

    #[test]
    fn a_fast_move_across_a_narrow_gap_touches_every_clip_on_the_way() {
        let p = project();
        let mut e = begin(&p, 10.0, y_row(0));
        // Ein einziger Sprung von x = 10 nach x = 250 überspringt die Lücke und liegt über
        // Clip 1 und Clip 2.
        go(&mut e, &p, 250.0, y_row(0));
        assert_eq!(e.touched(), &[ClipId(1), ClipId(2)]);
    }

    #[test]
    fn a_jump_over_a_one_pixel_wide_clip_still_hits_it() {
        let mut p = project();
        // Clip 9 ist 40 Ticks breit, 1 px, bei x = 120..121.
        let mut c = clip(9, 4800);
        c.length = Tick(40);
        p.tracks[0].clips = vec![c];
        let mut e = begin(&p, 0.0, y_row(0));
        go(&mut e, &p, 400.0, y_row(0));
        assert_eq!(e.touched(), &[ClipId(9)]);
    }

    #[test]
    fn a_diagonal_move_touches_clips_on_other_tracks() {
        let p = project();
        let mut e = begin(&p, 10.0, y_row(0));
        // Von Clip 1 (Spur 1) schräg nach unten auf Clip 3 (Spur 2, x = 96..192).
        go(&mut e, &p, 150.0, y_row(1));
        assert!(e.touched().contains(&ClipId(1)));
        assert!(e.touched().contains(&ClipId(3)));
        assert!(!e.touched().contains(&ClipId(2)));
    }

    #[test]
    fn a_clip_is_listed_once_and_the_move_order_is_kept() {
        let p = project();
        let mut e = begin(&p, 250.0, y_row(0));
        go(&mut e, &p, 5.0, y_row(0));
        go(&mut e, &p, 250.0, y_row(0));
        assert_eq!(e.touched(), &[ClipId(2), ClipId(1)]);
    }

    #[test]
    fn non_finite_positions_are_ignored() {
        let p = project();
        let mut e = begin(&p, 10.0, y_row(0));
        go(&mut e, &p, f32::NAN, y_row(0));
        go(&mut e, &p, f32::INFINITY, f32::NEG_INFINITY);
        assert_eq!(e.touched(), &[ClipId(1)]);
    }

    #[test]
    fn the_whole_drag_is_one_undo_step() {
        let mut p = project();
        let original = p.clone();
        let mut e = begin(&p, 10.0, y_row(0));
        go(&mut e, &p, 250.0, y_row(0));
        let edit = erase_edit(&p, e.touched(), false).expect("Edit");
        // Ein einziges Edit Objekt, ein Label.
        assert!(!edit.label().is_empty());
        edit.apply_project(&mut p);
        assert!(p.tracks[0].clips.is_empty());
        assert_eq!(p.tracks[1].clips.len(), 1);
        edit.revert_project(&mut p);
        assert_eq!(p, original);
    }

    #[test]
    fn erasing_in_shuffle_mode_closes_the_gap() {
        let mut p = project();
        let edit = erase_edit(&p, &[ClipId(1)], true).expect("Edit");
        edit.apply_project(&mut p);
        assert_eq!(p.tracks[0].clips.len(), 1);
        assert_eq!(p.tracks[0].clips[0].id, ClipId(2));
        assert_eq!(p.tracks[0].clips[0].start, Tick(3840));
    }

    #[test]
    fn nothing_to_erase_gives_no_edit() {
        let p = project();
        assert!(erase_edit(&p, &[], false).is_none());
        assert!(erase_edit(&p, &[ClipId(99)], false).is_none());
    }

    #[test]
    fn cancel_leaves_the_project_untouched() {
        let p = project();
        let original = p.clone();
        let mut e = begin(&p, 10.0, y_row(0));
        go(&mut e, &p, 250.0, y_row(0));
        // Abbrechen heißt: den Zustand wegwerfen, es gab nie einen Edit.
        drop(e);
        assert_eq!(p, original);
    }
}
