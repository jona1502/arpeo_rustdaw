//! "Alles zeigen" und "Auswahl zeigen": welchen Bereich die Zeitleiste füllen soll, ohne gpui.
//!
//! Die Maßstabsgrenzen und das Setzen des Ausschnitts gehören [`Viewport::zoom_to_fit`], hier
//! steht nur, welcher Bereich es sein soll.

use std::ops::Range;

use rustdaw_model::{ClipId, Project, Tick};

use super::viewport::Viewport;
use crate::song::playhead::song_length;

/// So viele Takte zeigt "Alles zeigen" mindestens, auch bei leerem Projekt oder einem kurzen Clip.
pub const MIN_FIT_BARS: u32 = 4;

/// Rand links und rechts von "Auswahl zeigen", als Teil der Länge der Auswahl.
pub const SELECTION_MARGIN: f64 = 0.05;

/// Bereich für "Alles zeigen": vom Songanfang bis zum Ende des letzten Clips (auf einen Takt
/// aufgerundet, wie die Songlänge), mindestens [`MIN_FIT_BARS`] Takte.
pub fn fit_all_range(project: &Project) -> Range<Tick> {
    let map = &project.tempo_map;
    let end = song_length(project).max(map.bar_start_tick(MIN_FIT_BARS + 1));
    Tick::ZERO..end
}

/// Bereich für "Auswahl zeigen": die Ausdehnung der gewählten Clips mit [`SELECTION_MARGIN`]
/// Rand, mindestens ein Takt lang (ein sehr kurzer Clip wird nicht auf Pixelgröße gezogen).
/// `None`, wenn keine der Kennungen einen Clip im Projekt hat.
pub fn fit_selection_range(project: &Project, selected: &[ClipId]) -> Option<Range<Tick>> {
    let clips = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter(|c| selected.contains(&c.id));
    let (start, end) = clips.fold((None::<u64>, None::<u64>), |(s, e), c| {
        (
            Some(s.map_or(c.start.0, |s| s.min(c.start.0))),
            Some(e.map_or(c.end().0, |e| e.max(c.end().0))),
        )
    });
    let (start, end) = (start?, end?);
    // Ein Takt als kürzeste Länge, der Clip steht dann in der Mitte.
    let map = &project.tempo_map;
    let bar = map
        .bar_start_tick(2)
        .0
        .saturating_sub(map.bar_start_tick(1).0);
    let len = (end - start).max(bar.max(1));
    let pad = (len - (end - start)) / 2;
    let margin = (len as f64 * SELECTION_MARGIN) as u64;
    let before = pad.saturating_add(margin);
    let lo = start.saturating_sub(before);
    // Was links hinter Tick 0 fehlt, kommt rechts dazu, die Länge bleibt.
    let missing = before - (start - lo);
    let hi = end.saturating_add(before).saturating_add(missing);
    Some(Tick(lo)..Tick(hi))
}

/// Wendet "Alles zeigen" auf den Ausschnitt an.
pub fn fit_all(viewport: &mut Viewport, project: &Project) {
    viewport.zoom_to_fit(fit_all_range(project));
}

/// Wendet "Auswahl zeigen" an. Liefert `false` und ändert nichts, wenn nichts gewählt ist.
pub fn fit_selection(viewport: &mut Viewport, project: &Project, selected: &[ClipId]) -> bool {
    let Some(range) = fit_selection_range(project, selected) else {
        return false;
    };
    viewport.zoom_to_fit(range);
    true
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::timeline::viewport::{MAX_PX_PER_TICK, MIN_PX_PER_TICK};
    use rustdaw_model::{Clip, ClipContent, Rgb, Track, TrackId, TrackKind};

    /// Ein Takt in 4/4.
    const BAR: u64 = 3840;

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

    fn project(clips: &[Clip]) -> Project {
        let mut p = Project::new("T");
        let mut a = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        a.clips = clips.to_vec();
        p.tracks = vec![a];
        p
    }

    fn r(a: u64, b: u64) -> Range<Tick> {
        Tick(a)..Tick(b)
    }

    #[test]
    fn fit_all_of_an_empty_project_is_four_bars() {
        assert_eq!(fit_all_range(&project(&[])), r(0, 4 * BAR));
    }

    #[test]
    fn fit_all_of_a_short_clip_is_still_four_bars() {
        let p = project(&[clip(1, BAR, 480)]);
        assert_eq!(fit_all_range(&p), r(0, 4 * BAR));
    }

    #[test]
    fn fit_all_reaches_the_last_clip_end_rounded_up_to_a_bar() {
        let p = project(&[clip(1, 0, 2 * BAR), clip(2, 6 * BAR, BAR + 10)]);
        assert_eq!(fit_all_range(&p), r(0, 8 * BAR));
        let exact = project(&[clip(1, 0, 10 * BAR)]);
        assert_eq!(fit_all_range(&exact), r(0, 10 * BAR));
    }

    #[test]
    fn fit_selection_without_a_known_clip_is_none() {
        let p = project(&[clip(1, 0, BAR)]);
        assert_eq!(fit_selection_range(&p, &[]), None);
        assert_eq!(fit_selection_range(&p, &[ClipId(99)]), None);
    }

    #[test]
    fn fit_selection_spans_the_clips_with_a_margin() {
        let p = project(&[clip(1, 4 * BAR, 4 * BAR), clip(2, 12 * BAR, 4 * BAR)]);
        // Von Takt 5 bis Takt 17 (12 Takte), 5 % Rand: 0,6 Takte je Seite.
        let range = fit_selection_range(&p, &[ClipId(1), ClipId(2)]).expect("Bereich");
        let margin = 12 * BAR / 20;
        assert_eq!(range, r(4 * BAR - margin, 16 * BAR + margin));
        // Einzeln nur der eine Clip.
        let one = fit_selection_range(&p, &[ClipId(2)]).expect("Bereich");
        assert_eq!(one, r(12 * BAR - 4 * BAR / 20, 16 * BAR + 4 * BAR / 20));
    }

    #[test]
    fn fit_selection_of_a_very_short_clip_spans_at_least_one_bar() {
        let p = project(&[clip(1, 8 * BAR, 120)]);
        let range = fit_selection_range(&p, &[ClipId(1)]).expect("Bereich");
        let len = range.end.0 - range.start.0;
        assert!(len >= BAR, "Länge {len}");
        // Der Clip liegt mittig im Bereich.
        assert!(range.start.0 < 8 * BAR && range.end.0 > 8 * BAR + 120);
    }

    #[test]
    fn fit_selection_near_the_start_never_goes_below_zero() {
        let p = project(&[clip(1, 0, 100)]);
        let range = fit_selection_range(&p, &[ClipId(1)]).expect("Bereich");
        assert_eq!(range.start, Tick::ZERO);
        assert!(range.end.0 >= BAR);
    }

    #[test]
    fn fit_all_fills_the_width_for_an_empty_project() {
        let mut v = Viewport::new(1000.0, 0.5);
        v.set_scroll_ticks(99_999.0);
        fit_all(&mut v, &project(&[]));
        assert_eq!(v.scroll_ticks(), 0.0);
        assert!((v.px_per_tick() - 1000.0 / (4.0 * BAR as f64)).abs() < 1e-12);
    }

    #[test]
    fn fit_selection_changes_nothing_without_a_selection() {
        let mut v = Viewport::new(1000.0, 0.01);
        v.set_scroll_ticks(500.0);
        let before = v;
        assert!(!fit_selection(&mut v, &project(&[clip(1, 0, BAR)]), &[]));
        assert_eq!(v, before);
    }

    #[test]
    fn fit_selection_scrolls_to_the_range_start() {
        let p = project(&[clip(1, 4 * BAR, 4 * BAR)]);
        let mut v = Viewport::new(1000.0, 0.01);
        assert!(fit_selection(&mut v, &p, &[ClipId(1)]));
        let range = fit_selection_range(&p, &[ClipId(1)]).expect("Bereich");
        assert_eq!(v.scroll_ticks(), range.start.0 as f64);
        let span = (range.end.0 - range.start.0) as f64;
        assert!((v.px_per_tick() - 1000.0 / span).abs() < 1e-12);
    }

    #[test]
    fn fit_respects_the_zoom_limits() {
        // Ein extrem langes Projekt: der Maßstab bleibt über dem Minimum.
        let p = project(&[clip(1, 0, 4_000_000_000)]);
        let mut v = Viewport::new(1000.0, 0.01);
        fit_all(&mut v, &p);
        assert_eq!(v.px_per_tick(), MIN_PX_PER_TICK);
        // Eine winzige Breite für vier Takte darf den Maßstab nie über das Maximum ziehen.
        let mut wide = Viewport::new(1.0e9, 0.01);
        fit_all(&mut wide, &project(&[]));
        assert_eq!(wide.px_per_tick(), MAX_PX_PER_TICK);
    }
}
