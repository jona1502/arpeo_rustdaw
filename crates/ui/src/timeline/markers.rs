//! Marker der Song Seite ohne gpui: Benennung, Reihenfolge, Suche nach dem vorigen und nächsten
//! Marker, Treffertest der Fähnchen, Ziehen und Schleife bis zum nächsten Marker (siehe ADR 0011,
//! Nachtrag Marker).
//!
//! Marker sind Zustand der Oberfläche und nicht Teil des Modells, die Historie kennt sie nicht
//! (ihr `Edit` arbeitet nur auf Befehlen an die Engine und dem Projekt). Sie wandern mit dem
//! Speichern später ins Modell, dann mit Undo.

use rustdaw_model::{Project, Tick};

use super::looprange::{LoopRange, snap_tick};
use super::viewport::{Snap, Viewport, drag_snap};
use crate::design::{MARKER_LANE_H, MARKER_LANE_TOP};

/// Höhe eines Fähnchens in Pixel, innerhalb der Markerspur.
pub const FLAG_H: f32 = MARKER_LANE_H - 2.0;
/// Waagrechter Innenabstand des Namens im Fähnchen.
pub const FLAG_PAD_X: f32 = 5.0;
/// Geschätzte Breite eines Zeichens des Namens, für Breite und Treffer des Fähnchens.
pub const FLAG_CHAR_W: f32 = 6.0;
/// Kleinste Breite eines Fähnchens.
pub const FLAG_MIN_W: f32 = 14.0;
/// Größte Breite eines Fähnchens, längere Namen werden abgeschnitten.
pub const FLAG_MAX_W: f32 = 140.0;
/// Fangbreite links der Fahnenstange in Pixel.
pub const POLE_SLOP_PX: f32 = 3.0;
/// Weg in Pixel, bis aus einem Klick auf einen Marker ein Zug wird.
pub const DRAG_SLOP_PX: f32 = 3.0;
/// Lücke zwischen zwei Fähnchen in Pixel, wenn das erste vom nächsten gekürzt wird.
pub const FLAG_GAP_PX: f32 = 1.0;

/// Kennung eines Markers, nur innerhalb einer Sitzung eindeutig.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MarkerId(pub u32);

/// Ein Marker: Name an einem Tick.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Marker {
    /// Kennung.
    pub id: MarkerId,
    /// Anzeigename.
    pub name: String,
    /// Position.
    pub tick: Tick,
}

/// Die Marker, nach Tick sortiert. An einem Tick steht höchstens einer.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Markers {
    items: Vec<Marker>,
    next_id: u32,
}

/// Name für einen neuen Marker: "Marker n" mit der kleinsten Zahl ab 1, die noch frei ist.
pub fn next_name(markers: &[Marker]) -> String {
    let n = (1u32..)
        .find(|n| {
            let name = format!("Marker {n}");
            !markers.iter().any(|m| m.name == name)
        })
        .unwrap_or(1);
    format!("Marker {n}")
}

impl Markers {
    /// Leere Liste.
    pub fn new() -> Self {
        Self::default()
    }

    /// Alle Marker, nach Tick sortiert.
    pub fn all(&self) -> &[Marker] {
        &self.items
    }

    /// Der Marker mit dieser Kennung.
    pub fn get(&self, id: MarkerId) -> Option<&Marker> {
        self.items.iter().find(|m| m.id == id)
    }

    /// Legt einen Marker mit dem nächsten freien Namen bei `tick` an. Steht dort schon einer,
    /// geschieht nichts und das Ergebnis ist `None`.
    pub fn add(&mut self, tick: Tick) -> Option<MarkerId> {
        if self.items.iter().any(|m| m.tick == tick) {
            return None;
        }
        let id = MarkerId(self.next_id);
        self.next_id = self.next_id.saturating_add(1);
        let name = next_name(&self.items);
        self.items.push(Marker { id, name, tick });
        self.items.sort_by_key(|m| m.tick);
        Some(id)
    }

    /// Entfernt einen Marker. `true`, wenn er existierte.
    pub fn remove(&mut self, id: MarkerId) -> bool {
        let before = self.items.len();
        self.items.retain(|m| m.id != id);
        self.items.len() != before
    }

    /// Benennt um. Leerer (nach dem Kürzen) oder unveränderter Name ändert nichts: `false`.
    pub fn rename(&mut self, id: MarkerId, name: &str) -> bool {
        let name = name.trim();
        match self.items.iter_mut().find(|m| m.id == id) {
            Some(m) if !name.is_empty() && m.name != name => {
                m.name = name.to_string();
                true
            }
            _ => false,
        }
    }

    /// Verschiebt einen Marker und hält die Reihenfolge. Ein Tick, an dem schon ein anderer
    /// steht, wird abgelehnt: `false`, nichts ändert sich.
    pub fn move_to(&mut self, id: MarkerId, tick: Tick) -> bool {
        if self.items.iter().any(|m| m.tick == tick) {
            return false;
        }
        let Some(m) = self.items.iter_mut().find(|m| m.id == id) else {
            return false;
        };
        m.tick = tick;
        self.items.sort_by_key(|m| m.tick);
        true
    }

    /// Tick des letzten Markers echt vor `tick`.
    pub fn prev_before(&self, tick: Tick) -> Option<Tick> {
        self.items
            .iter()
            .rev()
            .find(|m| m.tick < tick)
            .map(|m| m.tick)
    }

    /// Tick des ersten Markers echt nach `tick`.
    pub fn next_after(&self, tick: Tick) -> Option<Tick> {
        self.items.iter().find(|m| m.tick > tick).map(|m| m.tick)
    }

    /// Schleifenbereich vom Marker bis zum nächsten. Beim letzten Marker endet er am Songende
    /// `song_end`, liegt das nicht dahinter, gibt es keinen Bereich.
    pub fn loop_to_next(&self, id: MarkerId, song_end: Tick) -> Option<LoopRange> {
        let start = self.get(id)?.tick;
        let end = self.next_after(start).unwrap_or(song_end);
        (end > start).then(|| LoopRange::new(start, end)).flatten()
    }
}

/// Ob `y` (lokal zur Zeitleiste) in der Markerspur liegt.
pub fn in_lane(y: f32) -> bool {
    (MARKER_LANE_TOP..MARKER_LANE_TOP + MARKER_LANE_H).contains(&y)
}

/// Breite des Fähnchens für `name` in Pixel.
pub fn flag_width(name: &str) -> f32 {
    let chars = name.chars().count() as f32;
    (2.0 * FLAG_PAD_X + chars * FLAG_CHAR_W).clamp(FLAG_MIN_W, FLAG_MAX_W)
}

/// Pixelspanne `(Stange, Ende)` jedes Fähnchens in Reihenfolge der Marker. Ein Fähnchen endet
/// spätestens [`FLAG_GAP_PX`] vor der Stange des nächsten, damit sich nichts überdeckt.
pub fn flag_spans<'a>(
    markers: &'a [Marker],
    viewport: &'a Viewport,
) -> impl Iterator<Item = (&'a Marker, f32, f32)> + 'a {
    markers.iter().enumerate().map(move |(i, m)| {
        let x = viewport.tick_to_x(m.tick) as f32;
        let mut end = x + flag_width(&m.name);
        if let Some(next) = markers.get(i + 1) {
            end = end.min(viewport.tick_to_x(next.tick) as f32 - FLAG_GAP_PX);
        }
        (m, x, end.max(x))
    })
}

/// Der Marker, dessen Fähnchen oder Stange bei `(x, y)` liegt.
pub fn marker_hit(markers: &[Marker], viewport: &Viewport, x: f32, y: f32) -> Option<MarkerId> {
    if !(x.is_finite() && in_lane(y)) {
        return None;
    }
    flag_spans(markers, viewport)
        .filter(|(_, start, end)| x >= start - POLE_SLOP_PX && x <= *end)
        .last()
        .map(|(m, _, _)| m.id)
}

/// Ziel eines Zugs bei Zeigerposition `raw`: gerastet auf `snap`, mit `alt` frei.
pub fn drag_target(project: &Project, snap: Snap, alt: bool, raw: Tick) -> Tick {
    snap_tick(project, drag_snap(snap, alt), raw)
}

/// Ob ein Weg von `dx` Pixeln noch als Klick gilt.
pub fn is_click(dx: f32) -> bool {
    dx.abs() <= DRAG_SLOP_PX
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::MARKER_LANE_TOP;

    /// Ein Takt in 4/4 sind 3840 Ticks, bei diesem Maßstab 96 Pixel.
    const BAR: u64 = 3840;
    /// Y Mitte der Markerspur.
    const LANE_Y: f32 = MARKER_LANE_TOP + MARKER_LANE_H / 2.0;

    fn viewport() -> Viewport {
        Viewport::new(960.0, 0.025)
    }

    fn markers(ticks: &[u64]) -> Markers {
        let mut m = Markers::new();
        for t in ticks {
            m.add(Tick(*t)).expect("frei");
        }
        m
    }

    fn names(m: &Markers) -> Vec<&str> {
        m.all().iter().map(|x| x.name.as_str()).collect()
    }

    fn ticks(m: &Markers) -> Vec<u64> {
        m.all().iter().map(|x| x.tick.0).collect()
    }

    #[test]
    fn new_markers_are_named_in_counting_order() {
        let m = markers(&[0, BAR, 2 * BAR]);
        assert_eq!(names(&m), ["Marker 1", "Marker 2", "Marker 3"]);
    }

    #[test]
    fn the_name_fills_the_smallest_free_number() {
        let mut m = markers(&[0, BAR, 2 * BAR]);
        let second = m.all()[1].id;
        assert!(m.remove(second));
        assert_eq!(next_name(m.all()), "Marker 2");
        // Ein umbenannter Marker gibt seine Nummer frei, ein eigener Name zählt nicht.
        let first = m.all()[0].id;
        assert!(m.rename(first, "Refrain"));
        assert_eq!(next_name(m.all()), "Marker 1");
        assert_eq!(next_name(&[]), "Marker 1");
    }

    #[test]
    fn markers_stay_sorted_by_tick() {
        let mut m = Markers::new();
        m.add(Tick(2 * BAR));
        m.add(Tick(0));
        m.add(Tick(BAR));
        assert_eq!(ticks(&m), [0, BAR, 2 * BAR]);
        // Die Namen folgen der Reihenfolge des Anlegens, nicht der Position.
        assert_eq!(names(&m), ["Marker 2", "Marker 3", "Marker 1"]);
    }

    #[test]
    fn a_second_marker_on_the_same_tick_is_refused() {
        let mut m = markers(&[BAR]);
        assert_eq!(m.add(Tick(BAR)), None);
        assert_eq!(m.all().len(), 1);
    }

    #[test]
    fn ids_are_not_reused_after_a_delete() {
        let mut m = Markers::new();
        let a = m.add(Tick(0)).expect("a");
        assert!(m.remove(a));
        let b = m.add(Tick(0)).expect("b");
        assert_ne!(a, b);
        assert!(!m.remove(a));
        assert_eq!(m.get(a), None);
        assert_eq!(m.get(b).map(|x| x.tick), Some(Tick(0)));
    }

    #[test]
    fn rename_trims_and_refuses_empty_or_unchanged_names() {
        let mut m = markers(&[0]);
        let id = m.all()[0].id;
        assert!(m.rename(id, "  Intro  "));
        assert_eq!(names(&m), ["Intro"]);
        assert!(!m.rename(id, "Intro"));
        assert!(!m.rename(id, "   "));
        assert!(!m.rename(MarkerId(99), "x"));
        assert_eq!(names(&m), ["Intro"]);
    }

    #[test]
    fn moving_resorts_and_refuses_an_occupied_tick() {
        let mut m = markers(&[0, BAR, 2 * BAR]);
        let first = m.all()[0].id;
        assert!(m.move_to(first, Tick(3 * BAR)));
        assert_eq!(ticks(&m), [BAR, 2 * BAR, 3 * BAR]);
        assert_eq!(m.all()[2].id, first);
        // Auf einen besetzten Tick geht es nicht, auf den eigenen ist es ein Nichts.
        assert!(!m.move_to(first, Tick(BAR)));
        assert!(!m.move_to(first, Tick(3 * BAR)));
        assert!(!m.move_to(MarkerId(99), Tick(5)));
        assert_eq!(ticks(&m), [BAR, 2 * BAR, 3 * BAR]);
    }

    #[test]
    fn previous_and_next_are_strict_and_handle_the_edges() {
        let m = markers(&[BAR, 3 * BAR]);
        assert_eq!(m.prev_before(Tick(0)), None);
        assert_eq!(m.prev_before(Tick(BAR)), None);
        assert_eq!(m.prev_before(Tick(BAR + 1)), Some(Tick(BAR)));
        assert_eq!(m.prev_before(Tick(3 * BAR)), Some(Tick(BAR)));
        assert_eq!(m.prev_before(Tick(9 * BAR)), Some(Tick(3 * BAR)));
        assert_eq!(m.next_after(Tick(0)), Some(Tick(BAR)));
        assert_eq!(m.next_after(Tick(BAR)), Some(Tick(3 * BAR)));
        assert_eq!(m.next_after(Tick(3 * BAR - 1)), Some(Tick(3 * BAR)));
        assert_eq!(m.next_after(Tick(3 * BAR)), None);
        let empty = Markers::new();
        assert_eq!(empty.prev_before(Tick(5)), None);
        assert_eq!(empty.next_after(Tick(5)), None);
    }

    #[test]
    fn loop_to_next_spans_two_markers_and_ends_at_the_song_end_for_the_last() {
        let m = markers(&[BAR, 3 * BAR]);
        let (a, b) = (m.all()[0].id, m.all()[1].id);
        let song_end = Tick(8 * BAR);
        assert_eq!(
            m.loop_to_next(a, song_end),
            LoopRange::new(Tick(BAR), Tick(3 * BAR))
        );
        assert_eq!(
            m.loop_to_next(b, song_end),
            LoopRange::new(Tick(3 * BAR), song_end)
        );
        // Liegt der letzte Marker am oder hinter dem Songende, gibt es nichts zu schleifen.
        assert_eq!(m.loop_to_next(b, Tick(3 * BAR)), None);
        assert_eq!(m.loop_to_next(b, Tick(BAR)), None);
        assert_eq!(m.loop_to_next(MarkerId(99), song_end), None);
    }

    #[test]
    fn the_lane_sits_between_ticks_and_sections() {
        assert!(in_lane(MARKER_LANE_TOP));
        assert!(in_lane(MARKER_LANE_TOP + MARKER_LANE_H - 0.5));
        assert!(!in_lane(MARKER_LANE_TOP - 0.5));
        assert!(!in_lane(MARKER_LANE_TOP + MARKER_LANE_H));
        assert!(!in_lane(f32::NAN));
    }

    #[test]
    fn flag_width_follows_the_name_within_limits() {
        assert_eq!(flag_width(""), FLAG_MIN_W);
        assert!(flag_width("Marker 1") > flag_width("A"));
        assert_eq!(flag_width(&"x".repeat(500)), FLAG_MAX_W);
    }

    #[test]
    fn a_flag_is_cut_off_before_the_next_pole() {
        // Zwei Marker 24 Pixel auseinander, der Name wäre breiter.
        let m = markers(&[BAR, BAR + 960]);
        let spans: Vec<(f32, f32)> = flag_spans(m.all(), &viewport())
            .map(|(_, a, b)| (a, b))
            .collect();
        assert_eq!(spans[0].0, 96.0);
        assert_eq!(spans[0].1, 120.0 - FLAG_GAP_PX);
        assert_eq!(spans[1].0, 120.0);
        assert_eq!(spans[1].1, 120.0 + flag_width("Marker 2"));
    }

    #[test]
    fn hit_finds_the_flag_and_the_pole_slop_in_the_lane_only() {
        let m = markers(&[BAR, 3 * BAR]);
        let vp = viewport();
        let id = m.all()[0].id;
        assert_eq!(marker_hit(m.all(), &vp, 96.0, LANE_Y), Some(id));
        assert_eq!(
            marker_hit(m.all(), &vp, 96.0 - POLE_SLOP_PX, LANE_Y),
            Some(id)
        );
        assert_eq!(
            marker_hit(m.all(), &vp, 96.0 - POLE_SLOP_PX - 0.5, LANE_Y),
            None
        );
        let end = 96.0 + flag_width("Marker 1");
        assert_eq!(marker_hit(m.all(), &vp, end - 0.5, LANE_Y), Some(id));
        assert_eq!(marker_hit(m.all(), &vp, end + 0.5, LANE_Y), None);
        // Außerhalb der Spur oder bei unsinnigen Werten trifft nichts.
        assert_eq!(marker_hit(m.all(), &vp, 100.0, MARKER_LANE_TOP - 1.0), None);
        assert_eq!(marker_hit(m.all(), &vp, 100.0, f32::NAN), None);
        assert_eq!(marker_hit(m.all(), &vp, f32::NAN, LANE_Y), None);
        assert_eq!(marker_hit(&[], &vp, 100.0, LANE_Y), None);
    }

    #[test]
    fn hit_picks_the_second_marker_where_flags_touch() {
        let m = markers(&[BAR, BAR + 960]);
        let vp = viewport();
        // x = 120 ist die Stange des zweiten, das erste Fähnchen endet davor.
        assert_eq!(marker_hit(m.all(), &vp, 120.0, LANE_Y), Some(m.all()[1].id));
        assert_eq!(marker_hit(m.all(), &vp, 110.0, LANE_Y), Some(m.all()[0].id));
    }

    #[test]
    fn dragging_snaps_to_the_grid_and_alt_is_free() {
        let p = Project::new("T");
        // 4/4: eine Viertel sind 960 Ticks.
        assert_eq!(drag_target(&p, Snap::Div(4), false, Tick(1300)), Tick(960));
        assert_eq!(drag_target(&p, Snap::Div(4), false, Tick(1500)), Tick(1920));
        assert_eq!(drag_target(&p, Snap::Div(4), true, Tick(1300)), Tick(1300));
        assert_eq!(
            drag_target(&p, Snap::Bar, false, Tick(BAR + 100)),
            Tick(BAR)
        );
        assert_eq!(drag_target(&p, Snap::Off, false, Tick(77)), Tick(77));
    }

    #[test]
    fn a_short_move_is_still_a_click() {
        assert!(is_click(0.0));
        assert!(is_click(DRAG_SLOP_PX));
        assert!(is_click(-DRAG_SLOP_PX));
        assert!(!is_click(DRAG_SLOP_PX + 0.5));
        assert!(!is_click(-DRAG_SLOP_PX - 0.5));
    }
}
