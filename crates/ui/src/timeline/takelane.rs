//! Take Zeilen der Zeitleiste ohne gpui (ADR 0038): was unter dem Zeiger liegt und was ein Zug
//! dort am Comp ändert. Die Regeln selbst stehen in [`crate::song::comp`].

use rustdaw_model::{TakeGroup, TakeId, Tick};

use super::viewport::Viewport;
use crate::song::comp::{Side, move_edge, put_at, put_range, set_crossfade};
use crate::song::comp_edit::CompKind;

/// Fangbreite um eine Grenze in Pixeln.
pub const EDGE_PX: f32 = 5.0;
/// Höhe des Streifens oben in der Zeile, in dem an einer Grenze die Überblendung gezogen wird.
pub const FADE_STRIP_H: f32 = 12.0;
/// Weiter als so viele Pixel heißt ein Druck "Bereich ziehen" und nicht "Klick".
pub const SLOP_PX: f32 = 3.0;

/// Was unter dem Zeiger liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeHit {
    /// Der Griff der Überblendung an der Grenze vor dem Stück `index`.
    Crossfade {
        /// Nummer in `playable_comp`.
        index: usize,
    },
    /// Eine Kante eines Stücks.
    Edge {
        /// Nummer in `playable_comp`.
        index: usize,
        /// Welche Kante. Eine Grenze zweier Stücke meldet den Beginn des rechten.
        side: Side,
    },
    /// Die Fläche der Zeile im Bereich der Gruppe.
    Body,
}

/// Was bei `(x, y)` liegt, `y` ab der Oberkante der Take Zeile. `None` außerhalb der Gruppe.
/// Die Grenzen gelten in jeder Zeile der Gruppe.
#[must_use]
pub fn take_hit(group: &TakeGroup, viewport: &Viewport, x: f32, y: f32) -> Option<TakeHit> {
    let at = |t: Tick| viewport.tick_to_x(t) as f32;
    let inside = x.is_finite()
        && y.is_finite()
        && x >= at(group.start) - EDGE_PX
        && x <= at(group.end()) + EDGE_PX;
    if !inside {
        return None;
    }
    let comp = group.playable_comp();
    let touches_previous =
        |i: usize| i > 0 && comp.get(i - 1).map(|p| p.end()) == comp.get(i).map(|s| s.start);
    let mut nearest: Option<(f32, TakeHit)> = None;
    let mut offer = |edge: f32, hit: TakeHit| {
        let distance = (x - edge).abs();
        if distance <= EDGE_PX && nearest.is_none_or(|(d, _)| distance < d) {
            nearest = Some((distance, hit));
        }
    };
    for (index, s) in comp.iter().enumerate() {
        // Der Griff der Überblendung reicht so weit wie sie selbst.
        if y < FADE_STRIP_H && touches_previous(index) {
            let half = (s.fade_in.0 as f64 * viewport.px_per_tick() / 2.0) as f32;
            if (x - at(s.start)).abs() <= half.max(EDGE_PX) {
                return Some(TakeHit::Crossfade { index });
            }
        }
        offer(
            at(s.start),
            TakeHit::Edge {
                index,
                side: Side::Start,
            },
        );
        if !touches_previous(index + 1) {
            offer(
                at(s.end()),
                TakeHit::Edge {
                    index,
                    side: Side::End,
                },
            );
        }
    }
    if let Some((_, hit)) = nearest {
        return Some(hit);
    }
    (x >= at(group.start) && x <= at(group.end())).then_some(TakeHit::Body)
}

/// Ein laufender Zug in einer Take Zeile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TakeDrag {
    /// Ein Bereich der Zeile kommt ins Comp.
    Range {
        /// Tick beim Drücken.
        anchor: Tick,
        /// Tick jetzt.
        current: Tick,
        /// Ob der Zeiger die Klickschwelle verlassen hat.
        moved: bool,
    },
    /// Eine Kante wandert.
    Edge {
        /// Nummer in `playable_comp`.
        index: usize,
        /// Welche Kante.
        side: Side,
        /// Tick jetzt.
        current: Tick,
        /// Ob der Zeiger die Klickschwelle verlassen hat.
        moved: bool,
    },
    /// Die Überblendung an einer Grenze.
    Crossfade {
        /// Nummer in `playable_comp`.
        index: usize,
        /// Tick der Grenze.
        boundary: Tick,
        /// Tick jetzt.
        current: Tick,
        /// Ob der Zeiger die Klickschwelle verlassen hat.
        moved: bool,
    },
}

impl TakeDrag {
    /// Beginnt den Zug für den Treffer `hit` bei `tick`.
    #[must_use]
    pub fn begin(group: &TakeGroup, hit: TakeHit, tick: Tick) -> Self {
        match hit {
            TakeHit::Body => Self::Range {
                anchor: tick,
                current: tick,
                moved: false,
            },
            TakeHit::Edge { index, side } => Self::Edge {
                index,
                side,
                current: tick,
                moved: false,
            },
            TakeHit::Crossfade { index } => Self::Crossfade {
                index,
                boundary: group.playable_comp().get(index).map_or(tick, |s| s.start),
                current: tick,
                moved: false,
            },
        }
    }

    /// Nimmt eine neue Stelle auf. `far`: der Zeiger hat die Klickschwelle verlassen.
    pub fn update(&mut self, tick: Tick, far: bool) {
        match self {
            Self::Range { current, moved, .. }
            | Self::Edge { current, moved, .. }
            | Self::Crossfade { current, moved, .. } => {
                *current = tick;
                *moved |= far;
            }
        }
    }

    /// Die Gruppe, wie sie beim Loslassen wäre. `snap` rastet Grenzen und Bereiche ein, `fade`
    /// ist die Blende neuer Grenzen, `min_len` das kürzeste Stück beim Verschieben. `take` ist
    /// der Take der Zeile.
    #[must_use]
    pub fn apply(
        &self,
        group: &TakeGroup,
        take: TakeId,
        snap: impl Fn(Tick) -> Tick,
        fade: Tick,
        min_len: Tick,
    ) -> TakeGroup {
        match *self {
            Self::Range {
                anchor,
                moved: false,
                ..
            } => put_at(group, take, anchor, fade),
            Self::Range {
                anchor, current, ..
            } => put_range(
                group,
                take,
                snap(anchor.min(current)),
                snap(anchor.max(current)),
                fade,
            ),
            Self::Edge {
                index,
                side,
                current,
                moved: true,
            } => move_edge(group, index, side, snap(current), min_len),
            Self::Crossfade {
                index,
                boundary,
                current,
                moved: true,
            } => {
                let half = current.0.abs_diff(boundary.0);
                set_crossfade(group, index, Tick(half.saturating_mul(2)))
            }
            Self::Edge { .. } | Self::Crossfade { .. } => group.clone(),
        }
    }

    /// Die Art des Edits, den der Zug ergibt.
    #[must_use]
    pub fn kind(&self) -> CompKind {
        match self {
            Self::Range { .. } => CompKind::Select,
            Self::Edge { .. } => CompKind::Boundary,
            Self::Crossfade { .. } => CompKind::Crossfade,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{AssetId, CompSegment, Take, TakeGroupId};

    const FADE: Tick = Tick(10);

    /// Zwei volle Takes über 0..4000, Grenze bei 2000, 0,1 Pixel je Tick.
    fn group() -> TakeGroup {
        let take = |id| Take {
            id: TakeId(id),
            name: String::new(),
            asset: AssetId(0),
            offset: Tick::ZERO,
            lead: Tick::ZERO,
            length: Tick(4000),
            gain_db: 0.0,
        };
        let piece = |id, from| CompSegment {
            take: TakeId(id),
            start: Tick(from),
            length: Tick(2000),
            fade_in: Tick(200),
            fade_out: Tick(200),
        };
        TakeGroup {
            id: TakeGroupId(0),
            start: Tick::ZERO,
            length: Tick(4000),
            takes: vec![take(0), take(1)],
            comp: vec![piece(0, 0), piece(1, 2000)],
        }
    }

    fn viewport() -> Viewport {
        Viewport::new(1000.0, 0.1)
    }

    fn spans(g: &TakeGroup) -> Vec<(u32, u64, u64)> {
        g.comp
            .iter()
            .map(|s| (s.take.0, s.start.0, s.end().0))
            .collect()
    }

    #[test]
    fn the_boundary_has_a_fade_strip_above_and_a_move_zone_below() {
        let (g, v) = (group(), viewport());
        assert_eq!(
            take_hit(&g, &v, 202.0, 4.0),
            Some(TakeHit::Crossfade { index: 1 })
        );
        // Der Griff reicht so weit wie die Überblendung.
        assert_eq!(
            take_hit(&g, &v, 209.0, 4.0),
            Some(TakeHit::Crossfade { index: 1 })
        );
        assert_eq!(
            take_hit(&g, &v, 197.0, 30.0),
            Some(TakeHit::Edge {
                index: 1,
                side: Side::Start
            })
        );
        assert_eq!(take_hit(&g, &v, 100.0, 4.0), Some(TakeHit::Body));
        assert_eq!(
            take_hit(&g, &v, 399.0, 30.0),
            Some(TakeHit::Edge {
                index: 1,
                side: Side::End
            })
        );
        assert_eq!(
            take_hit(&g, &v, 1.0, 30.0),
            Some(TakeHit::Edge {
                index: 0,
                side: Side::Start
            })
        );
        assert_eq!(take_hit(&g, &v, 450.0, 30.0), None);
        assert_eq!(take_hit(&g, &v, f32::NAN, 30.0), None);
    }

    #[test]
    fn a_click_swaps_the_piece_and_a_drag_takes_the_snapped_range() {
        let g = group();
        let round = |t: Tick| Tick((t.0 + 500) / 1000 * 1000);
        let click = TakeDrag::begin(&g, TakeHit::Body, Tick(2500));
        assert_eq!(click.kind(), CompKind::Select);
        let out = click.apply(&g, TakeId(0), round, FADE, FADE);
        assert_eq!(spans(&out), [(0, 0, 4000)]);
        let mut drag = TakeDrag::begin(&g, TakeHit::Body, Tick(3100));
        drag.update(Tick(900), true);
        let out = drag.apply(&g, TakeId(1), round, FADE, FADE);
        assert_eq!(spans(&out), [(0, 0, 1000), (1, 1000, 4000)]);
        // Einmal gezogen bleibt ein Zug, auch zurück an der Ausgangsstelle.
        drag.update(Tick(3100), false);
        assert!(matches!(drag, TakeDrag::Range { moved: true, .. }));
    }

    #[test]
    fn dragging_an_edge_moves_it_snapped() {
        let g = group();
        let round = |t: Tick| Tick((t.0 + 500) / 1000 * 1000);
        let hit = TakeHit::Edge {
            index: 1,
            side: Side::Start,
        };
        let mut drag = TakeDrag::begin(&g, hit, Tick(2000));
        assert_eq!(drag.kind(), CompKind::Boundary);
        assert_eq!(drag.apply(&g, TakeId(0), round, FADE, FADE), g);
        drag.update(Tick(2900), true);
        let out = drag.apply(&g, TakeId(0), round, FADE, FADE);
        assert_eq!(spans(&out), [(0, 0, 3000), (1, 3000, 4000)]);
    }

    #[test]
    fn dragging_the_fade_handle_sets_twice_the_distance() {
        let g = group();
        let none = |t: Tick| t;
        let mut drag = TakeDrag::begin(&g, TakeHit::Crossfade { index: 1 }, Tick(2090));
        assert_eq!(drag.kind(), CompKind::Crossfade);
        drag.update(Tick(2300), true);
        let out = drag.apply(&g, TakeId(0), none, FADE, FADE);
        assert_eq!(out.comp[1].fade_in, Tick(600));
        drag.update(Tick(1850), true);
        let out = drag.apply(&g, TakeId(0), none, FADE, FADE);
        assert_eq!(out.comp[0].fade_out, Tick(300));
    }
}
