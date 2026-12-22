//! Regeln des Comps (ADR 0038) ohne gpui: aus welchem Take welcher Bereich klingt.
//!
//! Alle Funktionen nehmen eine Gruppe und geben die neue zurück, die abgeleiteten Clips baut
//! danach `TakeGroup::materialize` (siehe [`crate::song::comp_edit`]). Ein Take liefert nur
//! dort Ton, wo er Material hat ([`material`]). Lücken gibt es nur, wo kein Take Material hat:
//! sonst füllt sie der jüngste Take, der dort etwas hat ([`fill_gaps`]).

use rustdaw_model::{CompSegment, Take, TakeGroup, TakeId, Tick};

/// Eine Kante eines Comp Stücks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    /// Der Beginn.
    Start,
    /// Das Ende.
    End,
}

/// Der Bereich der Zeitleiste, in dem `take` Material hat, leer: `from >= to`.
#[must_use]
pub fn material(group: &TakeGroup, take: &Take) -> (Tick, Tick) {
    let from = group.start.saturating_add(take.lead);
    let to = group.end().min(group.start.saturating_add(take.length));
    (from, to)
}

/// Füllt jede Lücke des Comps mit dem jüngsten Take, der dort Material hat. Neue Stücke
/// bekommen an beiden Kanten die Blende `fade`.
pub fn fill_gaps(group: &mut TakeGroup, fade: Tick) {
    let _ = (group, fade);
}

/// Legt den Bereich `from..to` des Takes `take` ins Comp, soweit er dort Material hat.
#[must_use]
pub fn put_range(group: &TakeGroup, take: TakeId, from: Tick, to: Tick, fade: Tick) -> TakeGroup {
    let _ = (take, from, to, fade);
    group.clone()
}

/// Klick auf eine Take Zeile bei `at`: das Stück (oder die Lücke) dort kommt aus `take`.
#[must_use]
pub fn put_at(group: &TakeGroup, take: TakeId, at: Tick, fade: Tick) -> TakeGroup {
    let _ = (take, at, fade);
    group.clone()
}

/// Verschiebt die Kante `side` des Stücks `index` (Nummer in `playable_comp`) auf `to`.
/// Stoßen zwei Stücke dort aneinander, wandert die Grenze beider. Sie bleibt im Material und
/// lässt jedem Stück mindestens `min_len`.
#[must_use]
pub fn move_edge(
    group: &TakeGroup,
    index: usize,
    side: Side,
    to: Tick,
    min_len: Tick,
) -> TakeGroup {
    let _ = (index, side, to, min_len);
    group.clone()
}

/// Die längste Überblendung an der Grenze vor dem Stück `index`, 0 ohne Grenze.
#[must_use]
pub fn max_crossfade(group: &TakeGroup, index: usize) -> Tick {
    let _ = (group, index);
    Tick::ZERO
}

/// Stellt die Überblendung an der Grenze vor dem Stück `index` ein, höchstens
/// [`max_crossfade`].
#[must_use]
pub fn set_crossfade(group: &TakeGroup, index: usize, length: Tick) -> TakeGroup {
    let _ = (index, length);
    group.clone()
}

/// Löscht den Take, seine Stücke füllen die anderen. `None`, wenn kein Take bleibt.
#[must_use]
pub fn delete_take(group: &TakeGroup, take: TakeId, fade: Tick) -> Option<TakeGroup> {
    let _ = (take, fade);
    Some(group.clone())
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{AssetId, TakeGroupId};

    const FADE: Tick = Tick(10);

    fn take(id: u32, lead: u64, length: u64) -> Take {
        Take {
            id: TakeId(id),
            name: format!("Take {}", id + 1),
            asset: AssetId(0),
            offset: Tick(u64::from(id) * 1000),
            lead: Tick(lead),
            length: Tick(length),
            gain_db: 0.0,
        }
    }

    /// Gruppe 1000..2000.
    fn group(takes: Vec<Take>, comp: &[(u32, u64, u64)]) -> TakeGroup {
        TakeGroup {
            id: TakeGroupId(0),
            start: Tick(1000),
            length: Tick(1000),
            takes,
            comp: comp
                .iter()
                .map(|&(t, from, to)| CompSegment {
                    take: TakeId(t),
                    start: Tick(from),
                    length: Tick(to - from),
                    fade_in: FADE,
                    fade_out: FADE,
                })
                .collect(),
        }
    }

    fn full(comp: &[(u32, u64, u64)]) -> TakeGroup {
        group(vec![take(0, 0, 1000), take(1, 0, 1000)], comp)
    }

    fn spans(g: &TakeGroup) -> Vec<(u32, u64, u64)> {
        g.comp
            .iter()
            .map(|s| (s.take.0, s.start.0, s.end().0))
            .collect()
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn an_empty_comp_takes_the_last_take_and_fills_from_the_earlier_ones() {
        // Take 1 spät begonnen, Take 2 voll, Take 3 nach 300 Ticks abgebrochen.
        let mut g = group(
            vec![take(0, 100, 1000), take(1, 0, 1000), take(2, 0, 300)],
            &[],
        );
        fill_gaps(&mut g, FADE);
        assert_eq!(spans(&g), [(2, 1000, 1300), (1, 1300, 2000)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn gaps_without_any_material_stay_silent() {
        let mut g = group(vec![take(0, 600, 1000), take(1, 0, 300)], &[]);
        fill_gaps(&mut g, FADE);
        assert_eq!(spans(&g), [(1, 1000, 1300), (0, 1600, 2000)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_range_replaces_what_is_under_it_and_neighbours_of_one_take_join() {
        let g = full(&[(1, 1000, 2000)]);
        let cut = put_range(&g, TakeId(0), Tick(1200), Tick(1500), FADE);
        assert_eq!(
            spans(&cut),
            [(1, 1000, 1200), (0, 1200, 1500), (1, 1500, 2000)]
        );
        // Über die Grenze hinaus aus demselben Take: ein Stück.
        let more = put_range(&cut, TakeId(0), Tick(1400), Tick(1700), FADE);
        assert_eq!(
            spans(&more),
            [(1, 1000, 1200), (0, 1200, 1700), (1, 1700, 2000)]
        );
        let back = put_range(&more, TakeId(1), Tick(900), Tick(2500), FADE);
        assert_eq!(spans(&back), [(1, 1000, 2000)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_range_stays_inside_the_material_of_the_take() {
        let g = group(
            vec![take(0, 200, 700), take(1, 0, 1000)],
            &[(1, 1000, 2000)],
        );
        let cut = put_range(&g, TakeId(0), Tick(1000), Tick(2000), FADE);
        assert_eq!(
            spans(&cut),
            [(1, 1000, 1200), (0, 1200, 1700), (1, 1700, 2000)]
        );
        // Außerhalb oder unbekannt: nichts ändert sich.
        assert_eq!(put_range(&g, TakeId(0), Tick(1800), Tick(1900), FADE), g);
        assert_eq!(put_range(&g, TakeId(9), Tick(1000), Tick(1900), FADE), g);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_click_swaps_the_piece_or_fills_the_gap_under_it() {
        let g = full(&[(1, 1000, 1500), (0, 1500, 1700)]);
        let swapped = put_at(&g, TakeId(0), Tick(1100), FADE);
        assert_eq!(spans(&swapped), [(0, 1000, 1700)]);
        let filled = put_at(&g, TakeId(1), Tick(1800), FADE);
        assert_eq!(
            spans(&filled),
            [(1, 1000, 1500), (0, 1500, 1700), (1, 1700, 2000)]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_boundary_moves_both_pieces_within_material_and_minimum() {
        let g = full(&[(0, 1000, 1500), (1, 1500, 2000)]);
        let moved = move_edge(&g, 1, Side::Start, Tick(1700), Tick(50));
        assert_eq!(spans(&moved), [(0, 1000, 1700), (1, 1700, 2000)]);
        let same = move_edge(&g, 0, Side::End, Tick(1700), Tick(50));
        assert_eq!(same, moved);
        let clamped = move_edge(&g, 1, Side::Start, Tick(5000), Tick(50));
        assert_eq!(spans(&clamped), [(0, 1000, 1950), (1, 1950, 2000)]);
        // Der rechte Take hat erst ab 1400 Material.
        let late = group(
            vec![take(0, 0, 1000), take(1, 400, 1000)],
            &[(0, 1000, 1500), (1, 1500, 2000)],
        );
        let moved = move_edge(&late, 1, Side::Start, Tick(1100), Tick(50));
        assert_eq!(spans(&moved), [(0, 1000, 1400), (1, 1400, 2000)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_free_edge_moves_alone_up_to_the_neighbour() {
        let g = full(&[(0, 1000, 1300), (1, 1600, 2000)]);
        let grown = move_edge(&g, 0, Side::End, Tick(1900), Tick(50));
        assert_eq!(spans(&grown), [(0, 1000, 1600), (1, 1600, 2000)]);
        let shrunk = move_edge(&g, 1, Side::Start, Tick(1800), Tick(50));
        assert_eq!(spans(&shrunk), [(0, 1000, 1300), (1, 1800, 2000)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn the_crossfade_is_limited_by_pieces_and_material() {
        let g = full(&[(0, 1000, 1500), (1, 1500, 1600)]);
        // Das kürzere Stück ist 100 lang.
        assert_eq!(max_crossfade(&g, 1), Tick(100));
        let faded = set_crossfade(&g, 1, Tick(80));
        assert_eq!(
            (faded.comp[0].fade_out, faded.comp[1].fade_in),
            (Tick(80), Tick(80))
        );
        assert_eq!(
            (faded.comp[0].fade_in, faded.comp[1].fade_out),
            (FADE, FADE)
        );
        assert_eq!(set_crossfade(&g, 1, Tick(9000)).comp[1].fade_in, Tick(100));
        // Take 2 beginnt 30 vor der Grenze: höchstens das Doppelte davon.
        let late = group(
            vec![take(0, 0, 1000), take(1, 470, 1000)],
            &[(0, 1000, 1500), (1, 1500, 2000)],
        );
        assert_eq!(max_crossfade(&late, 1), Tick(60));
        assert_eq!(max_crossfade(&g, 0), Tick::ZERO);
        assert_eq!(set_crossfade(&g, 0, Tick(50)), g);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn deleting_a_take_fills_its_pieces_from_the_others() {
        let g = full(&[(0, 1000, 1400), (1, 1400, 2000)]);
        let left = delete_take(&g, TakeId(1), FADE).expect("ein Take bleibt");
        assert_eq!(left.takes.len(), 1);
        assert_eq!(spans(&left), [(0, 1000, 2000)]);
        assert_eq!(delete_take(&left, TakeId(0), FADE), None);
        assert_eq!(delete_take(&g, TakeId(7), FADE), Some(g.clone()));
    }
}
