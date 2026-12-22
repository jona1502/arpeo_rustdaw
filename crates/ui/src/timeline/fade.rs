//! Blenden eines Audio Clips in der Zeitleiste, ohne gpui: Griffe an den oberen Ecken, der Zug
//! und der Edit (ADR 0010, Nachtrag Blenden).
//!
//! # Regeln (v1)
//!
//! * Jeder Audio Clip hat zwei Griffe an den oberen Ecken, einen kleinen Würfel. Der linke sitzt
//!   am Ende der Einblendung, der rechte am Anfang der Ausblendung, ohne Blende also genau in der
//!   Ecke. Sie zeigen sich bei gewähltem Clip, unter dem Zeiger und während des Ziehens.
//! * Ziehen setzt die Länge der Blende auf den Abstand zwischen Clip Rand und Zeiger, gerastet
//!   auf das Snap Raster der Zeitleiste (Alt oder Modus Slip: Tick genau). Die Länge bleibt in
//!   `0..=Clip Länge - andere Blende`.
//! * Ein Doppelklick auf den Griff entfernt die Blende. Das Loslassen schreibt genau einen Edit.

use rustdaw_model::{Clip, ClipContent, ClipId, FadeCurve, Fades, Project, Tick};

use super::edit::{ClipEditKind, ClipPlacement, ReplaceClipEdit, placement_of, snap_at};
use super::geometry::Rect;
use super::group::GroupClipEdit;
use super::viewport::Snap;

/// Kantenlänge des Griffs in Pixel.
pub const HANDLE_SIZE: f32 = 10.0;
/// Schmalere Clips bekommen keine Griffe.
pub const MIN_CLIP_W: f32 = 24.0;

/// Welche Blende ein Griff bedient.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FadeEdge {
    /// Einblendung, Griff links.
    In,
    /// Ausblendung, Griff rechts.
    Out,
}

/// Gain der Kurve bei `x` (0 bis 1 entlang der Einblendung). Wie in der Engine
/// (`RegionFade::gain`), damit Zeichnung und Klang übereinstimmen.
pub fn curve_gain(curve: FadeCurve, x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    match curve {
        FadeCurve::Linear => x,
        FadeCurve::EqualPower => (x * std::f32::consts::FRAC_PI_2).sin(),
    }
}

/// Mitte des Griffs `edge` für einen Clip im Rechteck `rect` bei `px_per_tick` Pixeln pro Tick.
/// Die Mitte liegt auf dem oberen Rand des Clips, nie außerhalb von `rect`.
pub fn handle_center(rect: Rect, fades: Fades, px_per_tick: f64, edge: FadeEdge) -> (f32, f32) {
    let ticks = match edge {
        FadeEdge::In => fades.fade_in,
        FadeEdge::Out => fades.fade_out,
    };
    let dx = ((ticks.0 as f64 * px_per_tick) as f32).clamp(0.0, rect.w);
    let x = match edge {
        FadeEdge::In => rect.x + dx,
        FadeEdge::Out => rect.right() - dx,
    };
    (x, rect.y)
}

/// Welcher Griff bei `(x, y)` liegt (lokale Pixel wie `rect`), `None` bei zu schmalem Clip oder
/// daneben. Greifzone ist ein Quadrat von [`HANDLE_SIZE`] um die Mitte, nach unten in den Clip
/// hinein. Liegen beide Zonen über dem Punkt, gewinnt der nähere Griff.
pub fn hit_handle(rect: Rect, fades: Fades, px_per_tick: f64, x: f32, y: f32) -> Option<FadeEdge> {
    if rect.w < MIN_CLIP_W || y < rect.y || y >= rect.y + HANDLE_SIZE {
        return None;
    }
    [FadeEdge::In, FadeEdge::Out]
        .into_iter()
        .map(|edge| {
            let (cx, _) = handle_center(rect, fades, px_per_tick, edge);
            (edge, (x - cx).abs())
        })
        .filter(|&(_, d)| d <= HANDLE_SIZE / 2.0)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(edge, _)| edge)
}

/// Der Partner für eine Überblendung mit `clip`: der Audio Clip derselben Spur, der am längsten
/// überlappt und dabei links oder rechts über `clip` hinausragt. Gibt `(links, rechts)` zurück,
/// `None` ohne Partner (kein Überlapp, ein Clip liegt ganz im anderen, MIDI).
pub fn crossfade_pair(project: &Project, clip: ClipId) -> Option<(ClipId, ClipId)> {
    let place = placement_of(project, clip)?;
    let this = &place.clip;
    this.fades()?;
    let track = project.track(place.track)?;
    track
        .clips
        .iter()
        .filter(|o| o.id != this.id && o.fades().is_some())
        .filter_map(|o| {
            // Links liegt der Clip, der früher beginnt und früher endet.
            let (left, right) = if (this.start, this.end()) < (o.start, o.end()) {
                (this, o)
            } else {
                (o, this)
            };
            let overlap = left.end().0.checked_sub(right.start.0)?;
            (overlap > 0 && left.start < right.start && left.end() < right.end())
                .then_some((overlap, left.id, right.id))
        })
        .max_by_key(|&(overlap, _, _)| overlap)
        .map(|(_, l, r)| (l, r))
}

/// Edit "Crossfade": setzt die Ausblendung des linken und die Einblendung des rechten Clips auf
/// die Länge des Überlapps (begrenzt auf den Platz neben der jeweils anderen Blende), als ein
/// Undo Schritt. `None` ohne Partner oder wenn sich nichts ändert.
pub fn crossfade_edit(project: &Project, clip: ClipId) -> Option<GroupClipEdit> {
    let (l, r) = crossfade_pair(project, clip)?;
    let (left, right) = (
        placement_of(project, l)?.clip,
        placement_of(project, r)?.clip,
    );
    let overlap = Tick(left.end().0.checked_sub(right.start.0)?);
    let new_left = left.fades()?.with_fade_out(left.length, overlap);
    let new_right = right.fades()?.with_fade_in(right.length, overlap);
    let edits: Vec<ReplaceClipEdit> = [(l, new_left), (r, new_right)]
        .into_iter()
        .filter_map(|(id, fades)| fades_edit(project, id, fades))
        .map(|mut e| {
            e.kind = ClipEditKind::Crossfade;
            e
        })
        .collect();
    (!edits.is_empty()).then_some(GroupClipEdit {
        kind: ClipEditKind::Crossfade,
        edits,
    })
}

/// Ein laufender Zug an einem Blendengriff.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FadeDrag {
    /// Der Clip.
    pub clip: ClipId,
    /// Die bediente Blende.
    pub edge: FadeEdge,
    start: Tick,
    length: Tick,
    origin: Fades,
    current: Fades,
}

impl FadeDrag {
    /// Beginnt einen Zug an `clip` (Beginn, Länge und Blenden beim Mausdruck).
    pub fn new(clip: &Clip, fades: Fades, edge: FadeEdge) -> Self {
        Self {
            clip: clip.id,
            edge,
            start: clip.start,
            length: clip.length,
            origin: fades,
            current: fades,
        }
    }

    /// Neuer Zeigerstand als Tick (Bruchteil erlaubt), gerastet mit `snap`.
    pub fn update(&mut self, project: &Project, snap: Snap, pointer_tick: f64) {
        if !pointer_tick.is_finite() {
            return;
        }
        // `as` sättigt, negative Werte werden 0.
        let at = snap_at(project, snap, Tick(pointer_tick.round().max(0.0) as u64));
        let end = self.start.saturating_add(self.length);
        self.current = match self.edge {
            FadeEdge::In => self
                .origin
                .with_fade_in(self.length, Tick(at.0.saturating_sub(self.start.0))),
            FadeEdge::Out => self
                .origin
                .with_fade_out(self.length, Tick(end.0.saturating_sub(at.0))),
        };
    }

    /// Die Blenden, wie der Zug sie gerade setzt.
    pub fn fades(&self) -> Fades {
        self.current
    }

    /// Ob sich die Blenden gegenüber dem Start geändert haben.
    pub fn moved(&self) -> bool {
        self.current != self.origin
    }
}

/// Edit, der die Blenden von `clip` auf `fades` setzt, vorher auf die Länge des Clips begrenzt.
/// `None` bei MIDI, unbekanntem Clip oder wenn sich nichts ändert.
pub fn fades_edit(project: &Project, clip: ClipId, fades: Fades) -> Option<ReplaceClipEdit> {
    let before = placement_of(project, clip)?;
    let ClipContent::Audio {
        asset,
        gain_db,
        fades: old,
        ..
    } = before.clip.content
    else {
        return None;
    };
    let fades = fades.clamped(before.clip.length);
    if fades == old {
        return None;
    }
    let after = ClipPlacement {
        clip: rustdaw_model::Clip {
            content: ClipContent::Audio {
                warp: None,
                asset,
                gain_db,
                fades,
            },
            ..before.clip.clone()
        },
        ..before.clone()
    };
    Some(ReplaceClipEdit {
        kind: ClipEditKind::Fade,
        before: Some(before),
        after: Some(after),
        also: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use crate::timeline::viewport::Snap;
    use rustdaw_model::{AssetId, Rgb, Track, TrackId, TrackKind};

    fn project(content: ClipContent) -> Project {
        let mut p = Project::default();
        let mut t = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        t.clips.push(Clip {
            comp_of: None,
            id: ClipId(1),
            start: Tick(0),
            length: Tick(1000),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content,
        });
        p.tracks.push(t);
        p
    }

    fn audio() -> ClipContent {
        ClipContent::Audio {
            warp: None,
            asset: AssetId(1),
            gain_db: -2.0,
            fades: Fades::NONE,
        }
    }

    fn fades_of(p: &Project) -> Fades {
        p.tracks[0].clips[0].fades().expect("audio")
    }

    #[test]
    fn sets_clamps_and_undoes() {
        let mut p = project(audio());
        let want = Fades {
            fade_in: Tick(800),
            fade_out: Tick(800),
            curve: FadeCurve::EqualPower,
        };
        let edit = fades_edit(&p, ClipId(1), want).expect("edit");
        edit.apply_project(&mut p);
        assert_eq!(fades_of(&p).fade_in, Tick(800));
        assert_eq!(fades_of(&p).fade_out, Tick(200), "sum clamped to length");
        assert!(matches!(
            p.tracks[0].clips[0].content,
            ClipContent::Audio { gain_db, .. } if gain_db == -2.0
        ));
        edit.revert_project(&mut p);
        assert_eq!(fades_of(&p), Fades::NONE);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn changing_the_fades_keeps_the_source_tempo() {
        use rustdaw_model::{Warp, WarpQuality};
        let tempo = Some(Warp {
            source_bpm: 93.0,
            follow: true,
            quality: WarpQuality::Tonal,
        });
        let mut p = project(ClipContent::Audio {
            asset: AssetId(1),
            gain_db: 0.0,
            fades: Fades::NONE,
            warp: tempo,
        });
        let want = Fades {
            fade_in: Tick(100),
            ..Fades::NONE
        };
        let edit = fades_edit(&p, ClipId(1), want).expect("edit");
        edit.apply_project(&mut p);
        assert!(matches!(
            p.tracks[0].clips[0].content,
            ClipContent::Audio { warp, .. } if warp == tempo
        ));
    }

    #[test]
    fn no_edit_for_midi_unknown_or_same() {
        let midi = project(ClipContent::Midi { notes: Vec::new() });
        assert!(fades_edit(&midi, ClipId(1), Fades::NONE).is_none());
        let p = project(audio());
        assert!(fades_edit(&p, ClipId(9), Fades::NONE).is_none());
        assert!(fades_edit(&p, ClipId(1), Fades::NONE).is_none());
    }

    #[test]
    fn resize_clamps_fades_in_one_step() {
        use crate::timeline::edit::resize_edit;
        let mut p = project(ClipContent::Audio {
            warp: None,
            asset: AssetId(1),
            gain_db: 0.0,
            fades: Fades {
                fade_in: Tick(400),
                fade_out: Tick(400),
                curve: FadeCurve::Linear,
            },
        });
        let edit = resize_edit(&p, ClipId(1), Tick(500)).expect("edit");
        edit.apply_project(&mut p);
        assert_eq!(fades_of(&p).fade_in, Tick(400));
        assert_eq!(fades_of(&p).fade_out, Tick(100));
        edit.revert_project(&mut p);
        assert_eq!(fades_of(&p).fade_out, Tick(400));
    }

    fn rect() -> Rect {
        Rect::new(100.0, 20.0, 200.0, 40.0)
    }

    fn fades(i: u64, o: u64) -> Fades {
        Fades {
            fade_in: Tick(i),
            fade_out: Tick(o),
            curve: FadeCurve::Linear,
        }
    }

    #[test]
    fn handles_sit_in_the_corners_without_fades_and_move_with_them() {
        // 0,1 Pixel pro Tick.
        assert_eq!(
            handle_center(rect(), Fades::NONE, 0.1, FadeEdge::In),
            (100.0, 20.0)
        );
        assert_eq!(
            handle_center(rect(), Fades::NONE, 0.1, FadeEdge::Out),
            (300.0, 20.0)
        );
        assert_eq!(
            handle_center(rect(), fades(300, 500), 0.1, FadeEdge::In).0,
            130.0
        );
        assert_eq!(
            handle_center(rect(), fades(300, 500), 0.1, FadeEdge::Out).0,
            250.0
        );
        // Nie über den Clip hinaus.
        assert_eq!(
            handle_center(rect(), fades(99_999, 0), 0.1, FadeEdge::In).0,
            300.0
        );
    }

    #[test]
    fn hit_test_finds_the_nearer_handle_at_the_top_edge_only() {
        let f = Fades::NONE;
        assert_eq!(hit_handle(rect(), f, 0.1, 102.0, 22.0), Some(FadeEdge::In));
        assert_eq!(hit_handle(rect(), f, 0.1, 298.0, 25.0), Some(FadeEdge::Out));
        assert_eq!(hit_handle(rect(), f, 0.1, 200.0, 22.0), None, "middle");
        assert_eq!(hit_handle(rect(), f, 0.1, 102.0, 40.0), None, "too low");
        assert_eq!(hit_handle(rect(), f, 0.1, 102.0, 19.0), None, "above");
        let narrow = Rect::new(0.0, 0.0, 20.0, 40.0);
        assert_eq!(hit_handle(narrow, f, 0.1, 2.0, 2.0), None);
        // Beide Blenden bis zur Mitte: der nähere Griff gewinnt.
        let meet = fades(950, 950);
        assert_eq!(
            hit_handle(rect(), meet, 0.1, 198.0, 22.0),
            Some(FadeEdge::In)
        );
        assert_eq!(
            hit_handle(rect(), meet, 0.1, 202.0, 22.0),
            Some(FadeEdge::Out)
        );
    }

    fn clip(start: u64, length: u64) -> (Clip, Project) {
        let c = Clip {
            comp_of: None,
            id: ClipId(1),
            start: Tick(start),
            length: Tick(length),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(1),
                gain_db: 0.0,
                fades: Fades::NONE,
            },
        };
        (c, Project::default())
    }

    #[test]
    fn drag_sets_the_fade_from_the_pointer_snapped_and_clamped() {
        let (c, p) = clip(960, 3840);
        let mut d = FadeDrag::new(&c, Fades::NONE, FadeEdge::In);
        assert!(!d.moved());
        d.update(&p, Snap::Off, 960.0 + 500.0);
        assert_eq!(d.fades().fade_in, Tick(500));
        assert!(d.moved());
        // Raster: ein Viertel (960 Ticks).
        d.update(&p, Snap::Beat, 960.0 + 1000.0);
        assert_eq!(d.fades().fade_in, Tick(960));
        // Vor dem Clip Anfang: 0. Hinter dem Ende: Clip Länge.
        d.update(&p, Snap::Off, 10.0);
        assert_eq!(d.fades().fade_in, Tick::ZERO);
        d.update(&p, Snap::Off, 99_999.0);
        assert_eq!(d.fades().fade_in, Tick(3840));
        // Nicht endlich bleibt, was es war.
        d.update(&p, Snap::Off, f64::NAN);
        assert_eq!(d.fades().fade_in, Tick(3840));
    }

    #[test]
    fn drag_out_measures_from_the_clip_end_and_leaves_room_for_the_other_fade() {
        let (c, p) = clip(0, 1000);
        let origin = fades(300, 0);
        let mut d = FadeDrag::new(&c, origin, FadeEdge::Out);
        d.update(&p, Snap::Off, 1000.0 - 200.0);
        assert_eq!(d.fades(), fades(300, 200));
        d.update(&p, Snap::Off, 0.0);
        assert_eq!(
            d.fades(),
            fades(300, 700),
            "only the room the fade-in leaves"
        );
    }

    #[test]
    fn curve_gain_matches_the_engine_curves() {
        assert_eq!(curve_gain(FadeCurve::Linear, 0.25), 0.25);
        assert!((curve_gain(FadeCurve::EqualPower, 0.5) - 0.5f32.sqrt()).abs() < 1e-6);
        assert_eq!(curve_gain(FadeCurve::EqualPower, 2.0), 1.0);
        assert_eq!(curve_gain(FadeCurve::Linear, -1.0), 0.0);
    }

    fn two_clips(a: (u64, u64), b: (u64, u64)) -> Project {
        let mut p = Project::default();
        let mut t = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        for (id, (start, length)) in [(1, a), (2, b)] {
            let (mut c, _) = clip(start, length);
            c.id = ClipId(id);
            t.clips.push(c);
        }
        p.tracks.push(t);
        p
    }

    fn fades_at(p: &Project, index: usize) -> Fades {
        p.tracks[0].clips[index].fades().expect("audio")
    }

    #[test]
    fn crossfade_pairs_overlapping_audio_clips_left_to_right() {
        let p = two_clips((0, 1000), (800, 1000));
        assert_eq!(crossfade_pair(&p, ClipId(1)), Some((ClipId(1), ClipId(2))));
        assert_eq!(crossfade_pair(&p, ClipId(2)), Some((ClipId(1), ClipId(2))));
        assert_eq!(
            crossfade_pair(&two_clips((0, 1000), (1000, 500)), ClipId(1)),
            None,
            "touching"
        );
        assert_eq!(
            crossfade_pair(&two_clips((0, 1000), (200, 300)), ClipId(1)),
            None,
            "contained"
        );
        assert_eq!(crossfade_pair(&p, ClipId(9)), None);
    }

    #[test]
    fn crossfade_sets_both_fades_to_the_overlap_in_one_undo_step() {
        let mut p = two_clips((0, 1000), (800, 1000));
        let edit = crossfade_edit(&p, ClipId(2)).expect("edit");
        edit.apply_project(&mut p);
        assert_eq!(fades_at(&p, 0).fade_out, Tick(200));
        assert_eq!(fades_at(&p, 0).fade_in, Tick::ZERO);
        assert_eq!(fades_at(&p, 1).fade_in, Tick(200));
        assert_eq!(fades_at(&p, 1).fade_out, Tick::ZERO);
        assert_eq!(edit.label(), "Crossfade");
        // Zweites Mal ändert nichts mehr.
        assert!(crossfade_edit(&p, ClipId(1)).is_none());
        edit.revert_project(&mut p);
        assert_eq!(fades_at(&p, 0), Fades::NONE);
        assert_eq!(fades_at(&p, 1), Fades::NONE);
    }

    #[test]
    fn crossfade_keeps_the_far_fades_and_clamps_to_the_room() {
        let mut p = two_clips((0, 1000), (900, 300));
        // Rechts: Ausblendung 250 von 300, bleibt nur 50 Platz für die Einblendung.
        if let ClipContent::Audio { fades, .. } = &mut p.tracks[0].clips[1].content {
            fades.fade_out = Tick(250);
        }
        let edit = crossfade_edit(&p, ClipId(1)).expect("edit");
        edit.apply_project(&mut p);
        assert_eq!(fades_at(&p, 1).fade_in, Tick(50));
        assert_eq!(fades_at(&p, 1).fade_out, Tick(250));
        assert_eq!(fades_at(&p, 0).fade_out, Tick(100));
    }
}
