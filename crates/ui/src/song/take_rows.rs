//! Take Zeilen unter den Spuren ohne gpui (ADR 0038): je Take jeder Gruppe eine Zeile, darunter
//! je Gruppe eine Fußzeile ("Comp auflösen"). Ob sie gezeigt werden, ist Zustand der Ansicht
//! (`LanesShown`), nicht des Projekts.
//!
//! In der Zeitleiste sind sie, wie die Automation Zeilen, Platzhalter Spuren ohne Clips. Eine
//! Take Zeile trägt eine Kopie ihrer Gruppe, deren Take Liste nur ihren Take enthält, die
//! Fußzeile eine mit leerer Liste.

use rustdaw_model::{Take, TakeGroup, Track, TrackId, TrackKind};

/// Die erste Kennung der Platzhalter Spuren für Take Zeilen. Sie liegt hinter allen echten
/// Kennungen und vor denen der Automation Zeilen.
pub const TAKE_ROW_ID_BASE: u32 = 0xFFFE_0000;

/// Eine Zeile: ein Take einer Gruppe, ohne Take die Fußzeile der Gruppe.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TakeRow<'a> {
    /// Die Gruppe.
    pub group: &'a TakeGroup,
    /// Der Take, `None` in der Fußzeile.
    pub take: Option<&'a Take>,
}

/// Die Zeilen der Spur in der Reihenfolge der Gruppen auf der Zeitleiste.
pub fn take_rows(track: &Track) -> impl Iterator<Item = TakeRow<'_>> {
    let mut groups: Vec<&TakeGroup> = track.take_groups.iter().collect();
    groups.sort_by_key(|g| (g.start, g.id.0));
    groups.into_iter().flat_map(|group| {
        group
            .takes
            .iter()
            .map(move |take| TakeRow {
                group,
                take: Some(take),
            })
            .chain(std::iter::once(TakeRow { group, take: None }))
    })
}

/// Die Platzhalter Spur einer Take Zeile, Farbe der Spur.
#[must_use]
pub fn take_row_track(id: TrackId, owner: &Track, row: TakeRow<'_>) -> Track {
    let mut track = Track::new(id, "", owner.color, TrackKind::Bus);
    track.take_groups = vec![TakeGroup {
        takes: row.take.cloned().into_iter().collect(),
        ..row.group.clone()
    }];
    track
}

/// Ob `id` zu einer Take Zeile oder ihrer Fußzeile gehört.
#[must_use]
pub fn is_take_row(id: TrackId) -> bool {
    (TAKE_ROW_ID_BASE..crate::song::wiring::LANE_ROW_ID_BASE).contains(&id.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{AssetId, Rgb, TakeGroupId, TakeId, Tick};

    fn group(id: u32, start: u64, takes: u32) -> TakeGroup {
        TakeGroup {
            id: TakeGroupId(id),
            start: Tick(start),
            length: Tick(100),
            takes: (0..takes)
                .map(|i| Take {
                    id: TakeId(id * 10 + i),
                    name: format!("Take {}", i + 1),
                    asset: AssetId(0),
                    offset: Tick::ZERO,
                    lead: Tick::ZERO,
                    length: Tick(100),
                    gain_db: 0.0,
                })
                .collect(),
            comp: Vec::new(),
        }
    }

    #[test]
    fn one_row_per_take_and_a_footer_per_group_in_timeline_order() {
        let mut t = Track::new(TrackId(1), "a", Rgb(1, 2, 3), TrackKind::Audio);
        t.take_groups = vec![group(2, 500, 1), group(1, 0, 2)];
        let got: Vec<(u32, Option<u32>)> = take_rows(&t)
            .map(|r| (r.group.id.0, r.take.map(|t| t.id.0)))
            .collect();
        assert_eq!(
            got,
            [
                (1, Some(10)),
                (1, Some(11)),
                (1, None),
                (2, Some(20)),
                (2, None)
            ]
        );
    }

    #[test]
    fn the_placeholder_carries_only_its_take() {
        let mut t = Track::new(TrackId(1), "a", Rgb(1, 2, 3), TrackKind::Audio);
        t.take_groups = vec![group(1, 0, 2)];
        let row = take_rows(&t).nth(1).unwrap();
        let p = take_row_track(TrackId(TAKE_ROW_ID_BASE), &t, row);
        assert_eq!(p.take_groups[0].takes.len(), 1);
        assert_eq!(p.take_groups[0].takes[0].id, TakeId(11));
        assert!(p.clips.is_empty());
        assert!(is_take_row(p.id));
        assert!(!is_take_row(TrackId(7)));
        assert!(!is_take_row(TrackId(crate::song::wiring::LANE_ROW_ID_BASE)));
    }
}
