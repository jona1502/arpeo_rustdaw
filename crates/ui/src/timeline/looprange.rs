//! Schleifenbereich der Song Seite ohne gpui: Einrasten, Anfassen der Ränder, Ziehen,
//! Verschieben und der Standardbereich (siehe ADR 0011, Nachtrag Schleifenbereich).
//!
//! Der Bereich ist Zustand der Oberfläche und nicht Teil des Modells. Er wandert mit dem
//! Speichern später ins Modell.

use rustdaw_model::{ClipId, Project, Tick};

use super::viewport::{Snap, Viewport};

/// Höhe des Streifens oben im Lineal, in dem der Schleifenbereich gezogen wird. Ein Klick im
/// restlichen Lineal setzt weiter den Abspielkopf.
pub const LOOP_STRIP_H: f32 = 10.0;
/// Breite der Randzonen zum Ändern der Länge in Pixel.
pub const LOOP_EDGE_PX: f32 = 6.0;
/// Zusätzliche Fangbreite außerhalb des Bereichs an den Rändern in Pixel.
pub const LOOP_EDGE_SLOP_PX: f32 = 3.0;
/// Länge des Standardbereichs in Takten, wenn keine Clips gewählt sind.
pub const DEFAULT_LOOP_BARS: u32 = 4;

/// Ein Schleifenbereich, Beginn immer vor dem Ende.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LoopRange {
    /// Beginn, inklusiv.
    pub start: Tick,
    /// Ende, exklusiv.
    pub end: Tick,
}

impl LoopRange {
    /// Bereich zwischen zwei Ticks in beliebiger Reihenfolge. Leer (gleiche Ticks) ergibt
    /// `None`.
    pub fn new(a: Tick, b: Tick) -> Option<Self> {
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        (start != end).then_some(Self { start, end })
    }

    /// Länge in Ticks.
    pub fn length(&self) -> u64 {
        self.end.0 - self.start.0
    }

    /// Ob `tick` im Bereich liegt (Beginn inklusiv, Ende exklusiv).
    pub fn contains(&self, tick: Tick) -> bool {
        self.start <= tick && tick < self.end
    }
}

/// Woran der Bereich angefasst wurde.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopGrab {
    /// Linker Rand, ändert den Beginn.
    Start,
    /// Rechter Rand, ändert das Ende.
    End,
    /// Mitte, verschiebt den ganzen Bereich.
    Body,
}

/// Ob `y` (lokal zur Zeitleiste) im Streifen für den Schleifenbereich liegt.
pub fn in_strip(y: f32) -> bool {
    (0.0..LOOP_STRIP_H).contains(&y)
}

/// Was bei `x` am Bereich liegt, oder `None` daneben. Die Randzonen sind höchstens ein Drittel
/// der Breite, damit auch ein schmaler Bereich eine Mitte behält.
pub fn loop_hit(range: LoopRange, viewport: &Viewport, x: f32) -> Option<LoopGrab> {
    let xs = viewport.tick_to_x(range.start) as f32;
    let xe = viewport.tick_to_x(range.end) as f32;
    if !(x.is_finite() && xs.is_finite() && xe.is_finite()) {
        return None;
    }
    let edge = LOOP_EDGE_PX.min((xe - xs) / 3.0);
    if x < xs - LOOP_EDGE_SLOP_PX || x > xe + LOOP_EDGE_SLOP_PX {
        None
    } else if x < xs + edge {
        Some(LoopGrab::Start)
    } else if x >= xe - edge {
        Some(LoopGrab::End)
    } else {
        Some(LoopGrab::Body)
    }
}

/// Rastet `raw` auf `snap` ein, mit der Taktart an dieser Stelle.
pub fn snap_tick(project: &Project, snap: Snap, raw: Tick) -> Tick {
    let map = &project.tempo_map;
    let meter = map.time_sig_at_bar(map.tick_to_barbeat(raw).bar);
    snap.snap(raw, meter)
}

/// Ein laufender Zug im Streifen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoopDrag {
    /// Neuer Bereich ab dem Punkt, an dem die Maus gedrückt wurde.
    Create {
        /// Tick beim Drücken, ungerastet.
        anchor: Tick,
    },
    /// Ein Rand wird bewegt, der andere bleibt stehen.
    Resize {
        /// Der feste Rand.
        fixed: Tick,
    },
    /// Der ganze Bereich wird verschoben.
    Move {
        /// Abstand des Zeigers zum Beginn beim Anfassen.
        offset: u64,
        /// Länge des Bereichs.
        len: u64,
    },
}

impl LoopDrag {
    /// Beginnt einen Zug bei `press`. Ohne Bereich oder neben ihm (`grab` ist `None`) entsteht
    /// ein neuer, sonst gilt der Griff.
    pub fn begin(range: Option<LoopRange>, grab: Option<LoopGrab>, press: Tick) -> Self {
        match (range, grab) {
            (Some(r), Some(LoopGrab::Start)) => Self::Resize { fixed: r.end },
            (Some(r), Some(LoopGrab::End)) => Self::Resize { fixed: r.start },
            (Some(r), Some(LoopGrab::Body)) => Self::Move {
                offset: press.0.saturating_sub(r.start.0),
                len: r.length(),
            },
            _ => Self::Create { anchor: press },
        }
    }

    /// Der Bereich, wenn der Zeiger bei `raw` steht. `None`, wenn er leer wäre: der Aufrufer
    /// behält dann den letzten gültigen. Mit `Snap::Off` ist der Zug frei (Alt).
    pub fn update(&self, project: &Project, snap: Snap, raw: Tick) -> Option<LoopRange> {
        match *self {
            Self::Create { anchor } => LoopRange::new(
                snap_tick(project, snap, anchor),
                snap_tick(project, snap, raw),
            ),
            Self::Resize { fixed } => LoopRange::new(fixed, snap_tick(project, snap, raw)),
            Self::Move { offset, len } => {
                let start = snap_tick(project, snap, Tick(raw.0.saturating_sub(offset)));
                LoopRange::new(start, Tick(start.0.saturating_add(len)))
            }
        }
    }
}

/// Der Bereich, wenn die Schleife eingeschaltet wird und noch keiner gesetzt ist: die Ausdehnung
/// der gewählten Clips, sonst die ersten [`DEFAULT_LOOP_BARS`] Takte.
pub fn default_range(project: &Project, selected: &[ClipId]) -> LoopRange {
    let clips = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter(|c| selected.contains(&c.id));
    let (start, end) = clips.fold((None::<Tick>, None::<Tick>), |(s, e), c| {
        (
            Some(s.map_or(c.start, |s| s.min(c.start))),
            Some(e.map_or(c.end(), |e| e.max(c.end()))),
        )
    });
    if let (Some(start), Some(end)) = (start, end)
        && let Some(range) = LoopRange::new(start, end)
    {
        return range;
    }
    let map = &project.tempo_map;
    LoopRange {
        start: map.bar_start_tick(1),
        end: map.bar_start_tick(1 + DEFAULT_LOOP_BARS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Clip, ClipContent, Rgb, Track, TrackId, TrackKind};

    /// Ein Takt in 4/4 sind 3840 Ticks, bei diesem Maßstab 96 Pixel.
    const BAR: u64 = 3840;

    fn viewport() -> Viewport {
        Viewport::new(960.0, 0.025)
    }

    fn range(a: u64, b: u64) -> LoopRange {
        LoopRange::new(Tick(a), Tick(b)).expect("nicht leer")
    }

    fn clip(id: u32, start: u64, length: u64) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        }
    }

    fn project() -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        a.clips = vec![clip(10, BAR, BAR), clip(11, 4 * BAR, BAR)];
        let mut b = Track::new(TrackId(2), "B", Rgb(1, 2, 3), TrackKind::Audio);
        b.clips = vec![clip(20, 2 * BAR, 2 * BAR)];
        p.tracks = vec![a, b];
        p
    }

    #[test]
    fn a_range_is_ordered_and_never_empty() {
        let r = LoopRange::new(Tick(500), Tick(100)).expect("Bereich");
        assert_eq!((r.start, r.end), (Tick(100), Tick(500)));
        assert_eq!(r.length(), 400);
        assert_eq!(LoopRange::new(Tick(7), Tick(7)), None);
    }

    #[test]
    fn contains_includes_the_start_and_excludes_the_end() {
        let r = range(100, 200);
        assert!(r.contains(Tick(100)));
        assert!(r.contains(Tick(199)));
        assert!(!r.contains(Tick(200)));
        assert!(!r.contains(Tick(99)));
    }

    #[test]
    fn the_strip_is_the_top_of_the_ruler() {
        assert!(in_strip(0.0));
        assert!(in_strip(LOOP_STRIP_H - 0.5));
        assert!(!in_strip(LOOP_STRIP_H));
        assert!(!in_strip(-1.0));
        assert!(!in_strip(f32::NAN));
    }

    #[test]
    fn hit_finds_edges_and_body() {
        // Bereich 1 bis 3 Takte: x = 96 bis 288.
        let (r, vp) = (range(BAR, 3 * BAR), viewport());
        assert_eq!(loop_hit(r, &vp, 96.0), Some(LoopGrab::Start));
        assert_eq!(
            loop_hit(r, &vp, 96.0 + LOOP_EDGE_PX - 0.5),
            Some(LoopGrab::Start)
        );
        assert_eq!(
            loop_hit(r, &vp, 96.0 + LOOP_EDGE_PX + 0.5),
            Some(LoopGrab::Body)
        );
        assert_eq!(loop_hit(r, &vp, 192.0), Some(LoopGrab::Body));
        assert_eq!(loop_hit(r, &vp, 288.0 - LOOP_EDGE_PX), Some(LoopGrab::End));
        assert_eq!(loop_hit(r, &vp, 288.0), Some(LoopGrab::End));
    }

    #[test]
    fn hit_has_a_small_slop_outside_and_misses_far_away() {
        let (r, vp) = (range(BAR, 3 * BAR), viewport());
        assert_eq!(
            loop_hit(r, &vp, 96.0 - LOOP_EDGE_SLOP_PX),
            Some(LoopGrab::Start)
        );
        assert_eq!(
            loop_hit(r, &vp, 288.0 + LOOP_EDGE_SLOP_PX),
            Some(LoopGrab::End)
        );
        assert_eq!(loop_hit(r, &vp, 96.0 - LOOP_EDGE_SLOP_PX - 1.0), None);
        assert_eq!(loop_hit(r, &vp, 288.0 + LOOP_EDGE_SLOP_PX + 1.0), None);
        assert_eq!(loop_hit(r, &vp, f32::NAN), None);
    }

    #[test]
    fn a_narrow_range_keeps_a_body() {
        // 12 Pixel breit: Rand höchstens ein Drittel, also 4 Pixel.
        let vp = viewport();
        let r = range(BAR, BAR + 480);
        assert_eq!(loop_hit(r, &vp, 96.0 + 6.0), Some(LoopGrab::Body));
        assert_eq!(loop_hit(r, &vp, 96.0 + 1.0), Some(LoopGrab::Start));
        assert_eq!(loop_hit(r, &vp, 96.0 + 11.0), Some(LoopGrab::End));
    }

    #[test]
    fn snap_follows_the_grid_and_alt_is_free() {
        let p = project();
        assert_eq!(snap_tick(&p, Snap::Bar, Tick(BAR + 1000)), Tick(BAR));
        assert_eq!(snap_tick(&p, Snap::Bar, Tick(BAR + 2000)), Tick(2 * BAR));
        assert_eq!(snap_tick(&p, Snap::Beat, Tick(1000)), Tick(960));
        assert_eq!(snap_tick(&p, Snap::Off, Tick(1234)), Tick(1234));
    }

    #[test]
    fn dragging_in_empty_space_creates_a_snapped_range() {
        let p = project();
        let drag = LoopDrag::begin(None, None, Tick(BAR + 100));
        let got = drag.update(&p, Snap::Bar, Tick(3 * BAR + 200));
        assert_eq!(got, Some(range(BAR, 3 * BAR)));
        // Nach links ziehen ordnet die Ränder.
        let got = drag.update(&p, Snap::Bar, Tick(100));
        assert_eq!(got, Some(range(0, BAR)));
    }

    #[test]
    fn a_range_without_extent_is_not_reported() {
        let p = project();
        let drag = LoopDrag::begin(None, None, Tick(BAR + 100));
        assert_eq!(drag.update(&p, Snap::Bar, Tick(BAR + 300)), None);
        // Ohne Raster ist schon ein Tick Unterschied ein Bereich.
        assert_eq!(
            drag.update(&p, Snap::Off, Tick(BAR + 101)),
            Some(range(BAR + 100, BAR + 101))
        );
    }

    #[test]
    fn an_edge_resizes_and_may_cross_the_other_edge() {
        let p = project();
        let r = range(BAR, 3 * BAR);
        let end = LoopDrag::begin(Some(r), Some(LoopGrab::End), Tick(3 * BAR));
        assert_eq!(
            end.update(&p, Snap::Bar, Tick(4 * BAR + 50)),
            Some(range(BAR, 4 * BAR))
        );
        assert_eq!(
            end.update(&p, Snap::Bar, Tick(BAR / 2 - 10)),
            Some(range(0, BAR))
        );
        assert_eq!(end.update(&p, Snap::Bar, Tick(BAR)), None);
        let start = LoopDrag::begin(Some(r), Some(LoopGrab::Start), Tick(BAR));
        assert_eq!(
            start.update(&p, Snap::Bar, Tick(2 * BAR)),
            Some(range(2 * BAR, 3 * BAR))
        );
    }

    #[test]
    fn the_body_moves_the_range_and_keeps_its_length() {
        let p = project();
        let r = range(BAR, 3 * BAR);
        let drag = LoopDrag::begin(Some(r), Some(LoopGrab::Body), Tick(BAR + 500));
        // Zeiger 2 Takte weiter: Beginn 3 Takte.
        assert_eq!(
            drag.update(&p, Snap::Bar, Tick(3 * BAR + 500)),
            Some(range(3 * BAR, 5 * BAR))
        );
        // Frei: genau um die Zeigerbewegung.
        assert_eq!(
            drag.update(&p, Snap::Off, Tick(BAR + 700)),
            Some(range(BAR + 200, 3 * BAR + 200))
        );
    }

    #[test]
    fn the_body_never_moves_before_the_song_start() {
        let p = project();
        let r = range(BAR, 3 * BAR);
        let drag = LoopDrag::begin(Some(r), Some(LoopGrab::Body), Tick(BAR + 500));
        assert_eq!(drag.update(&p, Snap::Bar, Tick(0)), Some(range(0, 2 * BAR)));
    }

    #[test]
    fn a_grab_without_a_range_creates_one() {
        let drag = LoopDrag::begin(None, Some(LoopGrab::Body), Tick(5));
        assert_eq!(drag, LoopDrag::Create { anchor: Tick(5) });
    }

    #[test]
    fn default_range_is_the_extent_of_the_selected_clips() {
        let p = project();
        // Clip 10 (1 bis 2 Takte) und Clip 20 (2 bis 4 Takte): Takt 1 bis 4 nach Null.
        assert_eq!(
            default_range(&p, &[ClipId(10), ClipId(20)]),
            range(BAR, 4 * BAR)
        );
        assert_eq!(default_range(&p, &[ClipId(11)]), range(4 * BAR, 5 * BAR));
    }

    #[test]
    fn default_range_without_selection_is_the_first_four_bars() {
        let p = project();
        assert_eq!(default_range(&p, &[]), range(0, 4 * BAR));
        // Unbekannte Kennungen zählen wie keine Auswahl.
        assert_eq!(default_range(&p, &[ClipId(99)]), range(0, 4 * BAR));
    }
}
