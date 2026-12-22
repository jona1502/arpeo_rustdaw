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

/// Das Stück vom Take `take` über `from..to` mit der Blende `fade` an beiden Kanten.
fn piece(take: TakeId, from: Tick, to: Tick, fade: Tick) -> CompSegment {
    CompSegment {
        take,
        start: from,
        length: to.saturating_sub(from),
        fade_in: fade,
        fade_out: fade,
    }
}

/// Sortiert das Comp, fasst aneinanderstoßende Stücke desselben Takes zusammen und lässt
/// leere weg.
fn tidy(comp: &mut Vec<CompSegment>) {
    comp.retain(|s| s.length > Tick::ZERO);
    comp.sort_by_key(|s| s.start);
    let mut result: Vec<CompSegment> = Vec::with_capacity(comp.len());
    for s in comp.drain(..) {
        match result.last_mut() {
            Some(last) if last.take == s.take && last.end() == s.start => {
                last.length = last.length.saturating_add(s.length);
                last.fade_out = s.fade_out;
            }
            _ => result.push(s),
        }
    }
    *comp = result;
}

/// Füllt jede Lücke des Comps mit dem jüngsten Take, der dort Material hat. Neue Stücke
/// bekommen an beiden Kanten die Blende `fade`.
pub fn fill_gaps(group: &mut TakeGroup, fade: Tick) {
    let mut comp = group.playable_comp();
    // Die Lücken als Bereiche, jeder Take nimmt sich davon, was er abdecken kann.
    let mut gaps = Vec::new();
    let mut from = group.start;
    for s in &comp {
        if s.start > from {
            gaps.push((from, s.start));
        }
        from = s.end();
    }
    if group.end() > from {
        gaps.push((from, group.end()));
    }
    for take in group.takes.iter().rev() {
        if gaps.is_empty() {
            break;
        }
        let (has_from, has_to) = material(group, take);
        let mut rest = Vec::with_capacity(gaps.len());
        for (from, to) in gaps {
            let (a, b) = (from.max(has_from), to.min(has_to));
            if a >= b {
                rest.push((from, to));
                continue;
            }
            comp.push(piece(take.id, a, b, fade));
            if from < a {
                rest.push((from, a));
            }
            if b < to {
                rest.push((b, to));
            }
        }
        gaps = rest;
    }
    tidy(&mut comp);
    group.comp = comp;
}

/// Legt den Bereich `from..to` des Takes `take` ins Comp, soweit er dort Material hat.
#[must_use]
pub fn put_range(group: &TakeGroup, take: TakeId, from: Tick, to: Tick, fade: Tick) -> TakeGroup {
    let Some((has_from, has_to)) = group.take(take).map(|t| material(group, t)) else {
        return group.clone();
    };
    let (from, to) = (from.max(has_from), to.min(has_to));
    if from >= to {
        return group.clone();
    }
    let mut comp = Vec::new();
    for s in group.playable_comp() {
        if s.end() <= from || s.start >= to {
            let mut s = s;
            // Die Kante am neuen Stück ist eine neue Grenze.
            if s.end() == from {
                s.fade_out = fade;
            }
            if s.start == to {
                s.fade_in = fade;
            }
            comp.push(s);
            continue;
        }
        if s.start < from {
            comp.push(CompSegment {
                length: from.saturating_sub(s.start),
                fade_out: fade,
                ..s
            });
        }
        if s.end() > to {
            comp.push(CompSegment {
                start: to,
                length: s.end().saturating_sub(to),
                fade_in: fade,
                ..s
            });
        }
    }
    comp.push(piece(take, from, to, fade));
    tidy(&mut comp);
    TakeGroup {
        comp,
        ..group.clone()
    }
}

/// Klick auf eine Take Zeile bei `at`: das Stück (oder die Lücke) dort kommt aus `take`.
#[must_use]
pub fn put_at(group: &TakeGroup, take: TakeId, at: Tick, fade: Tick) -> TakeGroup {
    if at < group.start || at >= group.end() {
        return group.clone();
    }
    let comp = group.playable_comp();
    let (from, to) = match comp.iter().find(|s| s.start <= at && at < s.end()) {
        Some(s) => (s.start, s.end()),
        None => {
            let from = comp
                .iter()
                .map(CompSegment::end)
                .filter(|&e| e <= at)
                .max()
                .unwrap_or(group.start);
            let to = comp
                .iter()
                .map(|s| s.start)
                .filter(|&s| s > at)
                .min()
                .unwrap_or_else(|| group.end());
            (from, to)
        }
    };
    put_range(group, take, from, to, fade)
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
    let mut comp = group.playable_comp();
    // Die Grenze liegt zwischen `left` und `right`, eine freie Kante hat nur eines.
    let (left, right) = match side {
        Side::Start => (
            index
                .checked_sub(1)
                .filter(|&l| match (comp.get(l), comp.get(index)) {
                    (Some(l), Some(r)) => l.end() == r.start,
                    _ => false,
                }),
            Some(index),
        ),
        Side::End => (
            Some(index),
            Some(index + 1).filter(|&r| match (comp.get(index), comp.get(r)) {
                (Some(l), Some(r)) => l.end() == r.start,
                _ => false,
            }),
        ),
    };
    if comp.get(index).is_none() {
        return group.clone();
    }
    let has = |s: &CompSegment| group.take(s.take).map(|t| material(group, t));
    let mut lo = group.start;
    let mut hi = group.end();
    if let Some(l) = left.and_then(|i| comp.get(i)) {
        lo = lo.max(l.start.saturating_add(min_len));
        hi = hi.min(has(l).map_or(hi, |m| m.1));
    } else if let Some(previous) = index.checked_sub(1).and_then(|i| comp.get(i)) {
        lo = lo.max(previous.end());
    }
    if let Some(r) = right.and_then(|i| comp.get(i)) {
        lo = lo.max(has(r).map_or(lo, |m| m.0));
        hi = hi.min(r.end().saturating_sub(min_len));
    } else if let Some(next) = comp.get(index + 1) {
        hi = hi.min(next.start);
    }
    if lo > hi {
        return group.clone();
    }
    let at = to.max(lo).min(hi);
    if let Some(l) = left.and_then(|i| comp.get_mut(i)) {
        l.length = at.saturating_sub(l.start);
    }
    if let Some(r) = right.and_then(|i| comp.get_mut(i)) {
        r.length = r.end().saturating_sub(at);
        r.start = at;
    }
    tidy(&mut comp);
    TakeGroup {
        comp,
        ..group.clone()
    }
}

/// Die längste Überblendung an der Grenze vor dem Stück `index`, 0 ohne Grenze. Sie reicht je
/// zur Hälfte über die Grenze, braucht dort also Material beider Takes, und ist nicht länger
/// als das kürzere Stück.
#[must_use]
pub fn max_crossfade(group: &TakeGroup, index: usize) -> Tick {
    let comp = group.playable_comp();
    let Some((left, right)) = index
        .checked_sub(1)
        .and_then(|l| comp.get(l))
        .zip(comp.get(index))
        .filter(|(l, r)| l.end() == r.start)
    else {
        return Tick::ZERO;
    };
    let has = |s: &CompSegment| group.take(s.take).map(|t| material(group, t));
    let (Some(l), Some(r)) = (has(left), has(right)) else {
        return Tick::ZERO;
    };
    let half =
        l.1.saturating_sub(right.start)
            .min(right.start.saturating_sub(r.0));
    Tick(half.0.saturating_mul(2))
        .min(left.length)
        .min(right.length)
}

/// Stellt die Überblendung an der Grenze vor dem Stück `index` ein, höchstens
/// [`max_crossfade`].
#[must_use]
pub fn set_crossfade(group: &TakeGroup, index: usize, length: Tick) -> TakeGroup {
    let mut comp = group.playable_comp();
    let touching = index
        .checked_sub(1)
        .and_then(|l| comp.get(l))
        .zip(comp.get(index))
        .is_some_and(|(l, r)| l.end() == r.start);
    if !touching {
        return group.clone();
    }
    let length = length.min(max_crossfade(group, index));
    if let Some(l) = comp.get_mut(index - 1) {
        l.fade_out = length;
    }
    if let Some(r) = comp.get_mut(index) {
        r.fade_in = length;
    }
    TakeGroup {
        comp,
        ..group.clone()
    }
}

/// Löscht den Take, seine Stücke füllen die anderen. `None`, wenn kein Take bleibt.
#[must_use]
pub fn delete_take(group: &TakeGroup, take: TakeId, fade: Tick) -> Option<TakeGroup> {
    let mut new = group.clone();
    new.takes.retain(|t| t.id != take);
    if new.takes.len() == group.takes.len() {
        return Some(new);
    }
    if new.takes.is_empty() {
        return None;
    }
    new.comp.retain(|s| s.take != take);
    fill_gaps(&mut new, fade);
    Some(new)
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
    fn gaps_without_any_material_stay_silent() {
        let mut g = group(vec![take(0, 600, 1000), take(1, 0, 300)], &[]);
        fill_gaps(&mut g, FADE);
        assert_eq!(spans(&g), [(1, 1000, 1300), (0, 1600, 2000)]);
    }

    #[test]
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
    fn a_free_edge_moves_alone_up_to_the_neighbour() {
        let g = full(&[(0, 1000, 1300), (1, 1600, 2000)]);
        let grown = move_edge(&g, 0, Side::End, Tick(1900), Tick(50));
        assert_eq!(spans(&grown), [(0, 1000, 1600), (1, 1600, 2000)]);
        let shrunk = move_edge(&g, 1, Side::Start, Tick(1800), Tick(50));
        assert_eq!(spans(&shrunk), [(0, 1000, 1300), (1, 1800, 2000)]);
    }

    #[test]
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
    fn deleting_a_take_fills_its_pieces_from_the_others() {
        let g = full(&[(0, 1000, 1400), (1, 1400, 2000)]);
        let left = delete_take(&g, TakeId(1), FADE).expect("ein Take bleibt");
        assert_eq!(left.takes.len(), 1);
        assert_eq!(spans(&left), [(0, 1000, 2000)]);
        assert_eq!(delete_take(&left, TakeId(0), FADE), None);
        assert_eq!(delete_take(&g, TakeId(7), FADE), Some(g.clone()));
    }
}
