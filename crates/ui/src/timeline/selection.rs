//! Auswahl mehrerer Clips und Rahmenauswahl der Zeitleiste, ohne gpui.
//!
//! [`Selection`] hält die gewählten Clips und den Hauptclip (den zuletzt angeklickten, ihn
//! kennen Piano Roll und Taste S). [`Marquee`] ist der Rahmen, der mit dem Ziehen auf der
//! Fläche aufgespannt wird, [`rect_hits`] liefert die Clips, die er berührt.
//!
//! # Regeln
//!
//! * Klick wählt nur den Clip. Mit Umschalt oder Strg wird der Clip hinzugefügt oder, wenn er
//!   schon gewählt war, wieder abgewählt.
//! * Ein Klick auf einen Clip einer größeren Auswahl lässt die Auswahl stehen, damit sich die
//!   Gruppe ziehen lässt. Der Hauptclip wechselt auf ihn.
//! * Der Rahmen ersetzt die Auswahl, mit Umschalt ergänzt er sie.
//! * Der Rahmen steht in Welt Koordinaten (Tick und Höhe im Inhalt), damit Scrollen und Zoomen
//!   während des Ziehens ihn nicht verrutschen lassen.

#![expect(
    unused_imports,
    unused_variables,
    reason = "Rumpf folgt im nächsten Commit"
)]

use rustdaw_model::{ClipId, Project};

use super::geometry::{Rect, clip_rect, row_top};
use super::rows::RowHeights;
use super::viewport::Viewport;

/// Wie weit der Zeiger sich bewegen muss, bevor ein Rahmen aufgespannt wird, in Pixel.
pub const MARQUEE_THRESHOLD_PX: f32 = 3.0;

/// Die gewählten Clips mit dem Hauptclip.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    clips: Vec<ClipId>,
    primary: Option<ClipId>,
}

impl Selection {
    /// Der Hauptclip: der zuletzt gewählte.
    pub fn primary(&self) -> Option<ClipId> {
        todo!("implemented in next commit")
    }

    /// Alle gewählten Clips in der Reihenfolge der Wahl.
    pub fn ids(&self) -> &[ClipId] {
        todo!("implemented in next commit")
    }

    /// Anzahl der gewählten Clips.
    pub fn len(&self) -> usize {
        todo!("implemented in next commit")
    }

    /// Ob nichts gewählt ist.
    pub fn is_empty(&self) -> bool {
        todo!("implemented in next commit")
    }

    /// Ob `clip` gewählt ist.
    pub fn contains(&self, clip: ClipId) -> bool {
        todo!("implemented in next commit")
    }

    /// Leert die Auswahl.
    pub fn clear(&mut self) {
        todo!("implemented in next commit")
    }

    /// Wählt genau diesen einen Clip (oder nichts).
    pub fn set_single(&mut self, clip: Option<ClipId>) {
        todo!("implemented in next commit")
    }

    /// Klick auf `clip`. Mit `extend` (Umschalt oder Strg) wird er hinzugefügt oder
    /// abgewählt, sonst gilt er allein, außer er gehört zu einer größeren Auswahl.
    pub fn click(&mut self, clip: ClipId, extend: bool) {
        todo!("implemented in next commit")
    }

    /// Übernimmt das Ergebnis eines Rahmens: ersetzt die Auswahl oder ergänzt sie (`extend`).
    /// Der Hauptclip ist der letzte Treffer, ohne Treffer bleibt er wie er war.
    pub fn apply_hits(&mut self, hits: &[ClipId], extend: bool) {
        todo!("implemented in next commit")
    }

    /// Wählt alle Clips des Projekts, Hauptclip ist der letzte.
    pub fn select_all(&mut self, project: &Project) {
        todo!("implemented in next commit")
    }

    /// Wirft Clips hinaus, die es im Projekt nicht mehr gibt. `true`, wenn sich etwas
    /// geändert hat.
    pub fn retain_existing(&mut self, project: &Project) -> bool {
        todo!("implemented in next commit")
    }
}

/// Der Rahmen der Rahmenauswahl.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Marquee {
    start_tick: f64,
    /// Höhe des Startpunkts im Inhalt (ohne Kopf, mit Scroll).
    start_y: f32,
    /// Aktueller Zeiger, lokal zur Zeitleiste.
    current: (f32, f32),
    down_px: (f32, f32),
    active: bool,
    /// Umschalt oder Strg beim Drücken: die Auswahl wird ergänzt.
    pub extend: bool,
    /// Clip unter dem Zeiger beim Drücken, für den Klick ohne Ziehen.
    pub clicked: Option<ClipId>,
}

impl Marquee {
    /// Beginnt einen Rahmen bei `(x, y)` (lokal zur Zeitleiste).
    pub fn begin(
        viewport: &Viewport,
        header_h: f32,
        scroll_y: f32,
        (x, y): (f32, f32),
        extend: bool,
        clicked: Option<ClipId>,
    ) -> Self {
        todo!("implemented in next commit")
    }

    /// Führt den Zeiger nach. Unter der Schwelle bleibt der Rahmen aus.
    pub fn update(&mut self, (x, y): (f32, f32)) {
        todo!("implemented in next commit")
    }

    /// Ob die Schwelle überschritten ist und der Rahmen gilt.
    pub fn is_active(&self) -> bool {
        todo!("implemented in next commit")
    }

    /// Das Rechteck, lokal zur Zeitleiste, oben nicht über den Kopf hinaus. `None`, solange
    /// der Rahmen nicht aktiv ist.
    pub fn rect(&self, viewport: &Viewport, header_h: f32, scroll_y: f32) -> Option<Rect> {
        todo!("implemented in next commit")
    }
}

/// Das Rechteck zwischen zwei Eckpunkten, in beliebiger Reihenfolge.
pub fn corners_rect(a: (f32, f32), b: (f32, f32)) -> Rect {
    todo!("implemented in next commit")
}

/// Ob sich zwei Rechtecke überlappen. Das bloße Berühren der Kanten zählt nicht.
pub fn intersects(a: Rect, b: Rect) -> bool {
    todo!("implemented in next commit")
}

/// Alle Clips, deren Rechteck `rect` (lokal zur Zeitleiste) schneidet, in Zeichenreihenfolge.
pub fn rect_hits(
    project: &Project,
    viewport: &Viewport,
    header_h: f32,
    row_h: impl RowHeights,
    scroll_y: f32,
    rect: Rect,
) -> Vec<ClipId> {
    todo!("implemented in next commit")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::design::TRACK_ROW_H;
    use rustdaw_model::{Clip, ClipContent, Rgb, Tick, Track, TrackId, TrackKind};

    const ROW_H: f32 = TRACK_ROW_H;
    const HEADER: f32 = 60.0;

    fn id(n: u32) -> ClipId {
        ClipId(n)
    }

    fn clip(n: u32, start: u64, length: u64) -> Clip {
        Clip {
            id: id(n),
            start: Tick(start),
            length: Tick(length),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        }
    }

    /// Spur 1: Clips 1 (0..3840) und 2 (7680..11520), Spur 2: Clip 3 (1000..5000).
    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Midi);
        a.clips = vec![clip(1, 0, 3840), clip(2, 7680, 3840)];
        let mut b = Track::new(TrackId(2), "B", Rgb(1, 2, 3), TrackKind::Midi);
        b.clips = vec![clip(3, 1000, 4000)];
        p.tracks = vec![a, b];
        p
    }

    fn viewport() -> Viewport {
        // 0.025 px je Tick: Clip 2 liegt bei x = 192..288.
        Viewport::new(960.0, 0.025)
    }

    fn sel(ids: &[u32]) -> Selection {
        let mut s = Selection::default();
        for n in ids {
            s.click(id(*n), true);
        }
        s
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn plain_click_selects_only_that_clip() {
        let mut s = sel(&[1, 2]);
        s.click(id(3), false);
        assert_eq!(s.ids(), &[id(3)]);
        assert_eq!(s.primary(), Some(id(3)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn extend_click_adds_and_makes_the_clip_primary() {
        let mut s = sel(&[1]);
        s.click(id(2), true);
        assert_eq!(s.ids(), &[id(1), id(2)]);
        assert_eq!(s.primary(), Some(id(2)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn extend_click_on_a_selected_clip_removes_it() {
        let mut s = sel(&[1, 2, 3]);
        s.click(id(2), true);
        assert_eq!(s.ids(), &[id(1), id(3)]);
        assert_eq!(s.primary(), Some(id(3)));
        // Der Hauptclip fällt weg: der zuletzt gewählte rückt nach.
        s.click(id(3), true);
        assert_eq!(s.primary(), Some(id(1)));
        s.click(id(1), true);
        assert!(s.is_empty());
        assert_eq!(s.primary(), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn plain_click_inside_a_group_keeps_the_group() {
        let mut s = sel(&[1, 2, 3]);
        s.click(id(1), false);
        assert_eq!(s.len(), 3);
        assert_eq!(s.primary(), Some(id(1)));
        // Ein einzelner gewählter Clip bleibt einfach gewählt.
        let mut single = sel(&[2]);
        single.click(id(2), false);
        assert_eq!(single.ids(), &[id(2)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn set_single_and_clear() {
        let mut s = sel(&[1, 2]);
        s.set_single(Some(id(3)));
        assert_eq!((s.ids(), s.primary()), (&[id(3)][..], Some(id(3))));
        s.set_single(None);
        assert!(s.is_empty());
        assert_eq!(s.primary(), None);
        let mut t = sel(&[1, 2]);
        t.clear();
        assert!(t.is_empty() && t.primary().is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn marquee_hits_replace_or_extend() {
        let mut s = sel(&[1]);
        s.apply_hits(&[id(2), id(3)], false);
        assert_eq!(s.ids(), &[id(2), id(3)]);
        assert_eq!(s.primary(), Some(id(3)));
        let mut t = sel(&[1, 2]);
        t.apply_hits(&[id(2), id(3)], true);
        assert_eq!(t.ids(), &[id(1), id(2), id(3)]);
        assert_eq!(t.primary(), Some(id(3)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn marquee_without_hits_clears_unless_extending() {
        let mut s = sel(&[1, 2]);
        s.apply_hits(&[], true);
        assert_eq!(s.ids(), &[id(1), id(2)]);
        assert_eq!(s.primary(), Some(id(2)));
        s.apply_hits(&[], false);
        assert!(s.is_empty() && s.primary().is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn select_all_takes_every_clip() {
        let mut s = Selection::default();
        s.select_all(&project());
        assert_eq!(s.ids(), &[id(1), id(2), id(3)]);
        assert_eq!(s.primary(), Some(id(3)));
        let mut empty = sel(&[1]);
        empty.select_all(&Project::new("leer"));
        assert!(empty.is_empty() && empty.primary().is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn retain_existing_drops_gone_clips_and_fixes_the_primary() {
        let mut s = sel(&[1, 9]);
        assert_eq!(s.primary(), Some(id(9)));
        assert!(s.retain_existing(&project()));
        assert_eq!(s.ids(), &[id(1)]);
        assert_eq!(s.primary(), Some(id(1)));
        assert!(!s.retain_existing(&project()));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn corners_rect_orders_the_corners() {
        let r = corners_rect((30.0, 40.0), (10.0, 5.0));
        assert_eq!(r, Rect::new(10.0, 5.0, 20.0, 35.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn touching_edges_do_not_intersect() {
        let a = Rect::new(0.0, 0.0, 10.0, 10.0);
        assert!(intersects(a, Rect::new(9.0, 9.0, 5.0, 5.0)));
        assert!(!intersects(a, Rect::new(10.0, 0.0, 5.0, 5.0)));
        assert!(!intersects(a, Rect::new(0.0, 10.0, 5.0, 5.0)));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn rect_hits_find_intersecting_clips_across_tracks() {
        let (p, vp) = (project(), viewport());
        // Von x = 10 (Clip 1) bis x = 200 (Clip 2), Spur 1 und Spur 2 (Clip 3: x = 25..125).
        let r = corners_rect((10.0, HEADER + 5.0), (200.0, HEADER + ROW_H + 10.0));
        let hits = rect_hits(&p, &vp, HEADER, ROW_H, 0.0, r);
        assert_eq!(hits, vec![id(1), id(2), id(3)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn rect_hits_respect_row_and_time() {
        let (p, vp) = (project(), viewport());
        // Nur Spur 2, rechts von Clip 3.
        let r = corners_rect(
            (150.0, HEADER + ROW_H + 5.0),
            (400.0, HEADER + ROW_H + 20.0),
        );
        assert!(rect_hits(&p, &vp, HEADER, ROW_H, 0.0, r).is_empty());
        // Nur Spur 1 zwischen den Clips.
        let gap = corners_rect((110.0, HEADER + 5.0), (150.0, HEADER + 20.0));
        assert!(rect_hits(&p, &vp, HEADER, ROW_H, 0.0, gap).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn rect_hits_follow_the_vertical_scroll() {
        let (p, vp) = (project(), viewport());
        // Um eine Zeile gescrollt liegt Spur 2 direkt unter dem Kopf.
        let r = corners_rect((0.0, HEADER + 1.0), (500.0, HEADER + 5.0));
        assert_eq!(rect_hits(&p, &vp, HEADER, ROW_H, ROW_H, r), vec![id(3)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn marquee_stays_inactive_below_the_threshold() {
        let vp = viewport();
        let mut m = Marquee::begin(&vp, HEADER, 0.0, (50.0, 100.0), false, None);
        m.update((51.0, 101.0));
        assert!(!m.is_active());
        assert_eq!(m.rect(&vp, HEADER, 0.0), None);
        m.update((60.0, 120.0));
        assert!(m.is_active());
        assert_eq!(
            m.rect(&vp, HEADER, 0.0),
            Some(Rect::new(50.0, 100.0, 10.0, 20.0))
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn marquee_rect_is_clamped_below_the_header_and_follows_scroll() {
        let mut vp = viewport();
        let mut m = Marquee::begin(&vp, HEADER, 0.0, (50.0, HEADER + 30.0), true, Some(id(1)));
        m.update((20.0, 5.0));
        let r = m.rect(&vp, HEADER, 0.0).expect("aktiv");
        assert_eq!((r.x, r.y, r.w), (20.0, HEADER, 30.0));
        assert_eq!(r.bottom(), HEADER + 30.0);
        // Nach rechts gescrollt wandert der Startpunkt mit dem Inhalt nach links.
        vp.set_scroll_ticks(400.0);
        let r = m.rect(&vp, HEADER, 0.0).expect("aktiv");
        assert_eq!(r.right(), 40.0);
        assert!(m.extend);
        assert_eq!(m.clicked, Some(id(1)));
        // Um 10 Pixel nach unten gescrollt wandert er nach oben.
        let r = m.rect(&vp, HEADER, 10.0).expect("aktiv");
        assert_eq!(r.bottom(), HEADER + 20.0);
    }
}
