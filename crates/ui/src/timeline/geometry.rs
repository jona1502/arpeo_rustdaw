//! Reine Geometrie der Zeitleiste ohne gpui: Zeilen, Clip Rechtecke, Sektionen, Akkorde.
//!
//! Alle Koordinaten sind lokal zur Zeitleiste in logischen Pixeln, `x` ab dem linken Rand der
//! Zeitleiste und `y` ab ihrem oberen Rand (Lineal). Die Spurzeilen beginnen bei
//! [`HEADER_H`]. Die Funktionen sind panikfrei und allozieren nichts, Iteratoren halten ihren
//! Zustand auf dem Stack.

use std::ops::Range;

use rustdaw_model::{ChordMark, Clip, Section, Tick, Track};

use super::viewport::Viewport;
use crate::design::{CLIP_INSET_Y, HEADER_H, SECTION_GAP, SECTION_H, SECTION_TOP};

/// Macht aus einer Länge einen brauchbaren Wert: endlich und nicht negativ, sonst 0.
fn positive(v: f32) -> f32 {
    if v.is_finite() { v.max(0.0) } else { 0.0 }
}

/// Ein Rechteck in logischen Pixeln.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Linke Kante.
    pub x: f32,
    /// Obere Kante.
    pub y: f32,
    /// Breite, nie negativ.
    pub w: f32,
    /// Höhe, nie negativ.
    pub h: f32,
}

impl Rect {
    /// Legt ein Rechteck an, negative Breite und Höhe werden 0.
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        let clean = |v: f32| if v.is_finite() { v } else { 0.0 };
        Self {
            x: clean(x),
            y: clean(y),
            w: clean(w).max(0.0),
            h: clean(h).max(0.0),
        }
    }

    /// Rechte Kante.
    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    /// Untere Kante.
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }

    /// Ob der Punkt im Rechteck liegt. Linke und obere Kante gehören dazu, rechte und untere
    /// nicht.
    pub fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.right() && y >= self.y && y < self.bottom()
    }
}

/// Höhe des Bereichs mit den Spurzeilen, wenn die Zeitleiste `total_h` hoch ist.
pub fn rows_view_h(total_h: f32) -> f32 {
    (total_h - HEADER_H).max(0.0)
}

/// Wie [`rows_view_h`] für einen Kopfbereich der Höhe `header_h` (Akkordleiste eingeklappt).
pub fn rows_view_h_in(_total_h: f32, _header_h: f32) -> f32 {
    unimplemented!()
}

/// Obere Kante der Zeile `index` relativ zum Spurbereich (unter [`HEADER_H`]), mit Scroll.
pub fn row_top(index: usize, row_h: f32, scroll_y: f32) -> f32 {
    index as f32 * row_h - scroll_y
}

/// Gesamthöhe aller Zeilen.
pub fn content_h(count: usize, row_h: f32) -> f32 {
    count as f32 * positive(row_h)
}

/// Größte erlaubte vertikale Scroll Position, 0 wenn alles hineinpasst.
pub fn max_scroll_y(count: usize, row_h: f32, view_h: f32) -> f32 {
    (content_h(count, row_h) - positive(view_h)).max(0.0)
}

/// Klemmt eine vertikale Scroll Position auf `0..=max_scroll_y`. Ungültige Werte werden 0.
pub fn clamp_scroll_y(scroll_y: f32, count: usize, row_h: f32, view_h: f32) -> f32 {
    if !scroll_y.is_finite() {
        return 0.0;
    }
    scroll_y.clamp(0.0, max_scroll_y(count, row_h, view_h))
}

/// Indizes der Zeilen, die im Spurbereich der Höhe `view_h` sichtbar sind (auch teilweise).
pub fn visible_rows(count: usize, row_h: f32, scroll_y: f32, view_h: f32) -> Range<usize> {
    let (row_h, view_h) = (positive(row_h), positive(view_h));
    if count == 0 || row_h == 0.0 || view_h == 0.0 {
        return 0..0;
    }
    let scroll_y = positive(scroll_y);
    // `as usize` sättigt, `min(count)` begrenzt auf die vorhandenen Zeilen.
    let first = ((scroll_y / row_h).floor() as usize).min(count);
    let last = (((scroll_y + view_h) / row_h).ceil() as usize).min(count);
    first..last
}

/// Zeile an der Höhe `y` relativ zum Spurbereich, `None` unterhalb der letzten Zeile oder
/// oberhalb des Bereichs.
pub fn row_at(y: f32, count: usize, row_h: f32, scroll_y: f32) -> Option<usize> {
    let row_h = positive(row_h);
    if row_h == 0.0 || !y.is_finite() || y < 0.0 {
        return None;
    }
    let index = ((y + positive(scroll_y)) / row_h).floor() as usize;
    (index < count).then_some(index)
}

/// Rechteck eines Clips. `row_top` ist die obere Kante der Zeile im Zeitleisten Raum (mit
/// [`HEADER_H`] und Scroll), `row_h` die Zeilenhöhe.
pub fn clip_rect(clip: &Clip, viewport: &Viewport, row_top: f32, row_h: f32) -> Rect {
    Rect::new(
        viewport.tick_to_x(clip.start) as f32,
        row_top + CLIP_INSET_Y,
        (clip.length.0 as f64 * viewport.px_per_tick()) as f32,
        row_h - 2.0 * CLIP_INSET_Y,
    )
}

/// Die Clips einer Spur, die im Viewport sichtbar sind. Nur diese werden gezeichnet.
pub fn visible_clips<'a>(
    track: &'a Track,
    viewport: &Viewport,
) -> impl Iterator<Item = &'a Clip> + 'a {
    let range = viewport.visible_range();
    track.clips_in_range(range.start, range.end)
}

/// Rechteck eines Sektionsblocks in der Sektionsleiste. Die Lücke zwischen zwei Blöcken
/// ([`SECTION_GAP`]) teilen sich beide Nachbarn.
pub fn section_rect(section: &Section, viewport: &Viewport) -> Rect {
    Rect::new(
        viewport.tick_to_x(section.start) as f32 + SECTION_GAP / 2.0,
        SECTION_TOP,
        (section.length.0 as f64 * viewport.px_per_tick()) as f32 - SECTION_GAP,
        SECTION_H,
    )
}

/// Die sichtbaren Sektionen mit ihren Rechtecken.
pub fn visible_sections<'a>(
    sections: &'a [Section],
    viewport: &Viewport,
) -> impl Iterator<Item = (&'a Section, Rect)> + 'a {
    let range = viewport.visible_range();
    let viewport = *viewport;
    sections
        .iter()
        .filter(move |s| s.length > Tick::ZERO && s.start < range.end && s.end() > range.start)
        .map(move |s| (s, section_rect(s, &viewport)))
}

/// Ein Akkordfeld in der Akkordleiste.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ChordCell {
    /// Index in der Akkordliste.
    pub index: usize,
    /// Linke Kante.
    pub x0: f32,
    /// Rechte Kante.
    pub x1: f32,
}

/// Die sichtbaren Akkordfelder. Ein Akkord gilt bis zum nächsten, der letzte (und jeder, vor
/// dem der nächste nicht später beginnt) `last_len` lang.
pub fn visible_chords<'a>(
    chords: &'a [ChordMark],
    viewport: &Viewport,
    last_len: Tick,
) -> impl Iterator<Item = ChordCell> + 'a {
    let range = viewport.visible_range();
    let viewport = *viewport;
    chords.iter().enumerate().filter_map(move |(index, mark)| {
        let next = chords.get(index + 1).map(|c| c.at).filter(|n| *n > mark.at);
        let end = next.unwrap_or_else(|| mark.at.saturating_add(last_len));
        if end <= mark.at || mark.at >= range.end || end <= range.start {
            return None;
        }
        Some(ChordCell {
            index,
            x0: viewport.tick_to_x(mark.at) as f32,
            x1: viewport.tick_to_x(end) as f32,
        })
    })
}

/// Spaltenbereich einer Wellenform, der im Sichtfenster `view_x0..view_x1` liegt. Das
/// Rechteck des Clips hat die Breite `clip_w` ab `clip_x`, die Wellenform `columns` Spalten.
/// Eine Spalte vor und hinter dem Sichtfenster gehört dazu, damit der Rand sauber ausläuft.
pub fn visible_columns(
    clip_x: f32,
    clip_w: f32,
    columns: usize,
    view_x0: f32,
    view_x1: f32,
) -> Range<usize> {
    if columns == 0 || !(clip_w.is_finite() && clip_w > 0.0) {
        return 0..0;
    }
    let col_w = clip_w / columns as f32;
    // `as usize` sättigt und macht aus negativen Zahlen und NaN eine 0.
    let first = (((view_x0 - clip_x) / col_w).floor() - 1.0) as usize;
    let last = ((((view_x1 - clip_x) / col_w).ceil() + 1.0) as usize).min(columns);
    first.min(last)..last
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{ClipContent, ClipId, SectionId};
    use rustdaw_model::{Rgb, TrackId, TrackKind};

    use crate::design::{CLIP_INSET_Y, HEADER_H, SECTION_GAP, SECTION_H, SECTION_TOP, TRACK_ROW_H};

    const ROW_H: f32 = TRACK_ROW_H;

    /// 960 px breit, 0,025 px pro Tick: ein Schlag 24 px, ein 4/4 Takt 96 px.
    fn viewport() -> Viewport {
        Viewport::new(960.0, 0.025)
    }

    fn clip(id: u32, start: u64, length: u64) -> Clip {
        Clip {
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        }
    }

    fn track(clips: Vec<Clip>) -> Track {
        let mut t = Track::new(TrackId(1), "T", Rgb(1, 2, 3), TrackKind::Audio);
        t.clips = clips;
        t
    }

    fn section(start: u64, length: u64) -> Section {
        Section {
            id: SectionId(1),
            name: "Verse".into(),
            start: Tick(start),
            length: Tick(length),
            color: Rgb(0, 0, 0),
        }
    }

    fn chord(at: u64) -> ChordMark {
        ChordMark {
            at: Tick(at),
            name: "C".into(),
        }
    }

    #[test]
    fn rect_edges_and_contains() {
        let r = Rect::new(10.0, 20.0, 30.0, 40.0);
        assert_eq!((r.right(), r.bottom()), (40.0, 60.0));
        assert!(r.contains(10.0, 20.0));
        assert!(r.contains(39.9, 59.9));
        assert!(!r.contains(40.0, 30.0));
        assert!(!r.contains(20.0, 60.0));
        assert!(!r.contains(9.9, 30.0));
        assert_eq!(Rect::new(0.0, 0.0, -5.0, f32::NAN).w, 0.0);
        assert_eq!(Rect::new(0.0, 0.0, -5.0, f32::NAN).h, 0.0);
    }

    #[test]
    fn rows_view_height_is_total_minus_header() {
        assert_eq!(rows_view_h(HEADER_H + 300.0), 300.0);
        assert_eq!(rows_view_h(10.0), 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn rows_view_height_follows_a_smaller_header() {
        assert_eq!(rows_view_h_in(200.0, 80.0), 120.0);
        assert_eq!(rows_view_h_in(50.0, 80.0), 0.0);
        assert_eq!(
            rows_view_h_in(HEADER_H + 7.0, HEADER_H),
            rows_view_h(HEADER_H + 7.0)
        );
    }

    #[test]
    fn row_top_follows_index_and_scroll() {
        assert_eq!(row_top(0, ROW_H, 0.0), 0.0);
        assert_eq!(row_top(2, ROW_H, 0.0), 2.0 * ROW_H);
        assert_eq!(row_top(2, ROW_H, 20.0), 2.0 * ROW_H - 20.0);
    }

    #[test]
    fn scroll_limit_is_content_minus_view() {
        assert_eq!(content_h(8, ROW_H), 8.0 * ROW_H);
        assert_eq!(max_scroll_y(8, ROW_H, 300.0), 8.0 * ROW_H - 300.0);
        assert_eq!(max_scroll_y(8, ROW_H, 1000.0), 0.0);
        assert_eq!(max_scroll_y(0, ROW_H, 300.0), 0.0);
    }

    #[test]
    fn scroll_is_clamped_and_cleans_bad_values() {
        let max = max_scroll_y(8, ROW_H, 300.0);
        assert_eq!(clamp_scroll_y(-5.0, 8, ROW_H, 300.0), 0.0);
        assert_eq!(clamp_scroll_y(9999.0, 8, ROW_H, 300.0), max);
        assert_eq!(clamp_scroll_y(50.0, 8, ROW_H, 300.0), 50.0);
        assert_eq!(clamp_scroll_y(f32::NAN, 8, ROW_H, 300.0), 0.0);
        assert_eq!(clamp_scroll_y(f32::INFINITY, 8, ROW_H, 300.0), 0.0);
    }

    #[test]
    fn visible_rows_cover_the_view_including_partial_rows() {
        assert_eq!(visible_rows(8, 50.0, 0.0, 100.0), 0..2);
        // Zeile 1 reicht von 50 bis 100, ein Pixel mehr zeigt Zeile 2 an.
        assert_eq!(visible_rows(8, 50.0, 0.0, 101.0), 0..3);
        assert_eq!(visible_rows(8, 50.0, 60.0, 100.0), 1..4);
        assert_eq!(visible_rows(8, 50.0, 0.0, 9999.0), 0..8);
        assert_eq!(visible_rows(8, 50.0, 9999.0, 100.0), 8..8);
    }

    #[test]
    fn visible_rows_of_nothing_is_empty() {
        assert!(visible_rows(0, 50.0, 0.0, 100.0).is_empty());
        assert!(visible_rows(8, 0.0, 0.0, 100.0).is_empty());
        assert!(visible_rows(8, 50.0, 0.0, 0.0).is_empty());
        assert!(visible_rows(8, f32::NAN, 0.0, 100.0).is_empty());
    }

    #[test]
    fn row_at_maps_height_to_index() {
        assert_eq!(row_at(0.0, 8, 50.0, 0.0), Some(0));
        assert_eq!(row_at(49.9, 8, 50.0, 0.0), Some(0));
        assert_eq!(row_at(50.0, 8, 50.0, 0.0), Some(1));
        assert_eq!(row_at(10.0, 8, 50.0, 60.0), Some(1));
        assert_eq!(row_at(-1.0, 8, 50.0, 0.0), None);
        assert_eq!(row_at(400.0, 8, 50.0, 0.0), None);
        assert_eq!(row_at(10.0, 0, 50.0, 0.0), None);
    }

    #[test]
    fn clip_rect_follows_viewport_and_row() {
        let r = clip_rect(&clip(1, 3840, 7680), &viewport(), 100.0, ROW_H);
        assert_eq!(r.x, 96.0);
        assert_eq!(r.w, 192.0);
        assert_eq!(r.y, 100.0 + CLIP_INSET_Y);
        assert_eq!(r.h, ROW_H - 2.0 * CLIP_INSET_Y);
    }

    #[test]
    fn clip_rect_moves_left_with_scroll_and_may_be_negative() {
        let mut vp = viewport();
        vp.set_scroll_ticks(1920.0);
        let r = clip_rect(&clip(1, 0, 3840), &vp, 0.0, ROW_H);
        assert_eq!(r.x, -48.0);
        assert_eq!(r.w, 96.0);
    }

    #[test]
    fn visible_clips_skip_clips_outside_the_viewport() {
        let vp = viewport(); // sichtbar 0..38400
        let t = track(vec![
            clip(1, 0, 3840),
            clip(2, 36000, 7680), // ragt hinten hinaus
            clip(3, 38400, 3840), // beginnt genau am rechten Rand
            clip(4, 100_000, 3840),
            clip(5, 5000, 0), // ohne Länge
        ]);
        let ids: Vec<u32> = visible_clips(&t, &vp).map(|c| c.id.0).collect();
        assert_eq!(ids, vec![1, 2]);
    }

    #[test]
    fn visible_clips_include_clips_starting_left_of_the_view() {
        let mut vp = viewport();
        vp.set_scroll_ticks(10_000.0);
        let t = track(vec![
            clip(1, 0, 3840),     // ganz links davon
            clip(2, 8000, 3000),  // endet bei 11000, ragt herein
            clip(3, 12_000, 100), // mitten drin
        ]);
        let ids: Vec<u32> = visible_clips(&t, &vp).map(|c| c.id.0).collect();
        assert_eq!(ids, vec![2, 3]);
    }

    #[test]
    fn section_rect_leaves_half_the_gap_on_each_side() {
        let r = section_rect(&section(0, 15_360), &viewport());
        assert_eq!(r.x, SECTION_GAP / 2.0);
        assert_eq!(r.w, 384.0 - SECTION_GAP);
        assert_eq!((r.y, r.h), (SECTION_TOP, SECTION_H));
        // Zwei Nachbarn lassen genau die Lücke frei.
        let a = section_rect(&section(0, 15_360), &viewport());
        let b = section_rect(&section(15_360, 15_360), &viewport());
        assert_eq!(b.x - a.right(), SECTION_GAP);
    }

    #[test]
    fn tiny_sections_never_get_negative_width() {
        let r = section_rect(&section(0, 10), &viewport());
        assert!(r.w >= 0.0);
    }

    #[test]
    fn visible_sections_filter_by_viewport() {
        let vp = viewport();
        let all = [
            section(0, 15_360),
            section(15_360, 15_360),
            section(30_720, 15_360), // beginnt bei 30720 < 38400, sichtbar
            section(46_080, 15_360), // jenseits
        ];
        let names: Vec<usize> = visible_sections(&all, &vp)
            .map(|(s, _)| (s.start.0 / 15_360) as usize)
            .collect();
        assert_eq!(names, vec![0, 1, 2]);
    }

    #[test]
    fn chord_cells_run_to_the_next_chord() {
        let chords = [chord(0), chord(3840), chord(7680)];
        let cells: Vec<ChordCell> = visible_chords(&chords, &viewport(), Tick(3840)).collect();
        assert_eq!(cells.len(), 3);
        assert_eq!((cells[0].x0, cells[0].x1), (0.0, 96.0));
        assert_eq!((cells[1].x0, cells[1].x1), (96.0, 192.0));
        // Der letzte Akkord gilt `last_len` lang.
        assert_eq!((cells[2].x0, cells[2].x1), (192.0, 288.0));
        assert_eq!(cells[2].index, 2);
    }

    #[test]
    fn chord_cells_filter_by_viewport_and_survive_bad_order() {
        let mut vp = viewport();
        vp.set_scroll_ticks(7700.0);
        let chords = [chord(0), chord(3840), chord(7680), chord(200_000)];
        let idx: Vec<usize> = visible_chords(&chords, &vp, Tick(3840))
            .map(|c| c.index)
            .collect();
        assert_eq!(idx, vec![2]);
        // Unsortiert oder doppelt: kein Panic, jede Zelle hat die Mindestlänge.
        let bad = [chord(3840), chord(3840), chord(0)];
        for c in visible_chords(&bad, &viewport(), Tick(3840)) {
            assert!(c.x1 > c.x0);
        }
    }

    #[test]
    fn visible_columns_clip_to_the_view() {
        // Clip von x=-100 bis 900 mit 100 Spalten, 10 px je Spalte, Sicht 0..500.
        let r = visible_columns(-100.0, 1000.0, 100, 0.0, 500.0);
        assert_eq!(r, 9..61);
        // Ganz sichtbar.
        assert_eq!(visible_columns(0.0, 100.0, 10, 0.0, 500.0), 0..10);
        // Außerhalb.
        assert!(visible_columns(600.0, 100.0, 10, 0.0, 500.0).is_empty());
        assert!(visible_columns(-200.0, 100.0, 10, 0.0, 500.0).is_empty());
        // Entartet.
        assert!(visible_columns(0.0, 0.0, 10, 0.0, 500.0).is_empty());
        assert!(visible_columns(0.0, 100.0, 0, 0.0, 500.0).is_empty());
    }
}
