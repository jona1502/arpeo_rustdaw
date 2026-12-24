//! Takes und Comping (ADR 0038): mehrere Durchgänge einer Aufnahme Stelle und das daraus
//! zusammengesetzte Comp.
//!
//! Das Comp ist ein Auswahlmodell, die gespielten Clips sind sein Ergebnis:
//! [`TakeGroup::materialize`] leitet sie ab, sie stehen gespeichert in `Track::clips` und
//! tragen in `Clip::comp_of` die Gruppe.

use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};

use crate::clip::{Clip, ClipContent, FadeCurve, Fades};
use crate::id::{AssetId, ClipId, TakeGroupId, TakeId};
use crate::serde_util::db;
use crate::time::Tick;

/// Ein Durchgang. Verweist auf Material, hat keine eigene Datei.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Take {
    /// Kennung, im Projekt eindeutig.
    pub id: TakeId,
    /// Anzeigename, etwa "Take 3".
    #[serde(default)]
    pub name: String,
    /// Die Datei, bei Loop Aufnahme dieselbe für alle Takes.
    pub asset: AssetId,
    /// Wo in der Datei das erste Material des Takes liegt, wie `Clip::offset`. Es gehört zu
    /// `lead` hinter dem Anfang der Gruppe.
    #[serde(default)]
    pub offset: Tick,
    /// So weit hinter dem Anfang der Gruppe beginnt das Material (ADR 0038): die Aufnahme lief
    /// beim ersten Durchgang noch nicht, weil der Eingang erst nach dem Play öffnet oder
    /// mitten in der Schleife aufgenommen wurde.
    #[serde(default)]
    pub lead: Tick,
    /// Bis hierher reicht das Material, gemessen ab dem Anfang der Gruppe. Ein angefangener
    /// letzter Durchgang endet vor der Gruppe. Ist `lead` nicht kleiner, ist nichts zu hören.
    #[serde(default)]
    pub length: Tick,
    /// Verstärkung in Dezibel.
    #[serde(default, with = "db")]
    pub gain_db: f32,
}

/// Ein Stück Comp: aus welchem Take, welcher Bereich der Zeitleiste.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompSegment {
    /// Der Take.
    pub take: TakeId,
    /// Beginn auf der Zeitleiste.
    #[serde(default)]
    pub start: Tick,
    /// Länge auf der Zeitleiste.
    #[serde(default)]
    pub length: Tick,
    /// Überblendung zum Vorgänger, je zur Hälfte vor und hinter der Grenze.
    #[serde(default)]
    pub fade_in: Tick,
    /// Überblendung zum Nachfolger.
    #[serde(default)]
    pub fade_out: Tick,
}

impl CompSegment {
    /// Das Ende (exklusiv), sättigt.
    #[must_use]
    pub fn end(&self) -> Tick {
        self.start.saturating_add(self.length)
    }
}

/// Alle Takes einer Aufnahme Stelle samt Comp darüber.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TakeGroup {
    /// Kennung, im Projekt eindeutig.
    pub id: TakeGroupId,
    /// Beginn der Aufnahme (nach Punch gekürzt).
    #[serde(default)]
    pub start: Tick,
    /// Länge der Aufnahme.
    #[serde(default)]
    pub length: Tick,
    /// Takes in Aufnahme Reihenfolge, der erste zuerst.
    #[serde(default)]
    pub takes: Vec<Take>,
    /// Das Comp: sortiert, ohne Überlapp, Lücken sind Stille.
    #[serde(default)]
    pub comp: Vec<CompSegment>,
}

impl TakeGroup {
    /// Wendet `map` auf den Beginn der Gruppe und ihres Comps an (verschieben).
    pub(crate) fn shift(&mut self, map: impl Fn(Tick) -> Tick) {
        self.start = map(self.start);
        for segment in &mut self.comp {
            segment.start = map(segment.start);
        }
    }

    /// Teilt die Gruppe bei `at` (im Inneren). Die rechte heißt `right_id`, ihre Takes bekommen
    /// neue Kennungen und beginnen entsprechend später in der Datei.
    pub(crate) fn split(
        &self,
        at: Tick,
        right_id: TakeGroupId,
        mut new_take_id: impl FnMut() -> TakeId,
    ) -> (Self, Self) {
        let cut = at.saturating_sub(self.start);
        // Jede Hälfte behält nur die Takes, die in ihr Material haben.
        let mut left = self.clone();
        left.length = cut;
        left.takes.retain(|t| t.lead < cut);
        for take in &mut left.takes {
            take.length = take.length.min(cut);
        }
        let kept: HashSet<TakeId> = left.takes.iter().map(|t| t.id).collect();
        left.comp = self
            .comp
            .iter()
            .filter(|s| s.start < at && kept.contains(&s.take))
            .map(|s| {
                let mut s = *s;
                if s.end() > at {
                    s.length = at.saturating_sub(s.start);
                    s.fade_out = Tick::ZERO;
                }
                s
            })
            .collect();
        let mut renamed = HashMap::new();
        let takes = self
            .takes
            .iter()
            .filter(|t| t.length > cut)
            .map(|t| {
                let id = new_take_id();
                renamed.insert(t.id, id);
                // In der Datei rückt nur vor, was vom Schnitt hinter dem Beginn des
                // Materials liegt.
                Take {
                    id,
                    offset: t.offset.saturating_add(cut.saturating_sub(t.lead)),
                    lead: t.lead.saturating_sub(cut),
                    length: t.length.saturating_sub(cut),
                    ..t.clone()
                }
            })
            .collect();
        let comp = self
            .comp
            .iter()
            .filter(|s| s.end() > at)
            .filter_map(|s| {
                let mut s = *s;
                s.take = *renamed.get(&s.take)?;
                if s.start < at {
                    s.length = s.end().saturating_sub(at);
                    s.start = at;
                    s.fade_in = Tick::ZERO;
                }
                Some(s)
            })
            .collect();
        let right = Self {
            id: right_id,
            start: at,
            length: self.end().saturating_sub(at),
            takes,
            comp,
        };
        (left, right)
    }

    /// Das Ende (exklusiv), sättigt.
    #[must_use]
    pub fn end(&self) -> Tick {
        self.start.saturating_add(self.length)
    }

    /// Der Take mit dieser Kennung.
    #[must_use]
    pub fn take(&self, id: TakeId) -> Option<&Take> {
        self.takes.iter().find(|t| t.id == id)
    }

    /// Alle Takes nach Kennung, für viele Nachschläge.
    fn takes_by_id(&self) -> HashMap<TakeId, &Take> {
        self.takes.iter().map(|t| (t.id, t)).collect()
    }

    /// Die Segmente, die gespielt werden können: nach Beginn sortiert, auf die Gruppe und auf
    /// das Material ihres Takes (`lead` bis `length`) zugeschnitten, ohne Überlapp (das spätere beginnt, wo das
    /// frühere endet). Leere und solche ohne Take fallen weg.
    #[must_use]
    pub fn playable_comp(&self) -> Vec<CompSegment> {
        let mut sorted = self.comp.clone();
        sorted.sort_by_key(|s| s.start);
        let mut result = Vec::with_capacity(sorted.len());
        let mut free_from = self.start;
        let takes = self.takes_by_id();
        for mut segment in sorted {
            let Some(take) = takes.get(&segment.take) else {
                continue;
            };
            let limit = self.end().min(self.start.saturating_add(take.length));
            let start = segment
                .start
                .max(free_from)
                .max(self.start.saturating_add(take.lead));
            let end = segment.end().min(limit);
            if end <= start {
                continue;
            }
            segment.start = start;
            segment.length = end.saturating_sub(start);
            free_from = end;
            result.push(segment);
        }
        result
    }

    /// Ein Clip je spielbarem Segment. Grenzen zwei Segmente aneinander, reichen beide um die
    /// halbe Überblendung über die Grenze, soweit ihr Material das hergibt.
    pub fn materialize(&self, mut new_clip_id: impl FnMut() -> ClipId) -> Vec<Clip> {
        let comp = self.playable_comp();
        let mut clips = Vec::with_capacity(comp.len());
        let takes = self.takes_by_id();
        for (i, segment) in comp.iter().enumerate() {
            let Some(take) = takes.get(&segment.take) else {
                continue;
            };
            let touches_previous = i
                .checked_sub(1)
                .and_then(|p| comp.get(p))
                .is_some_and(|p| p.end() == segment.start);
            let touches_next = comp.get(i + 1).is_some_and(|n| n.start == segment.end());
            let material_start = self.start.saturating_add(take.lead);
            let material_end = self.start.saturating_add(take.length).min(self.end());
            let before = if touches_previous {
                Tick(segment.fade_in.0 / 2).min(segment.start.saturating_sub(material_start))
            } else {
                Tick::ZERO
            };
            let after = if touches_next {
                Tick(segment.fade_out.0 / 2).min(material_end.saturating_sub(segment.end()))
            } else {
                Tick::ZERO
            };
            let start = segment.start.saturating_sub(before);
            let end = segment.end().saturating_add(after);
            let length = end.saturating_sub(start);
            let fades = Fades {
                fade_in: segment.fade_in,
                fade_out: segment.fade_out,
                curve: FadeCurve::EqualPower,
            };
            clips.push(Clip {
                id: new_clip_id(),
                start,
                length,
                offset: take
                    .offset
                    .saturating_add(start.saturating_sub(material_start)),
                name: take.name.clone(),
                color: None,
                content: ClipContent::Audio {
                    warp: None,
                    asset: take.asset,
                    gain_db: take.gain_db,
                    fades: fades.clamped(length),
                },
                comp_of: Some(self.id),
            });
        }
        clips
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn take(id: u32, offset: u64, length: u64) -> Take {
        Take {
            id: TakeId(id),
            name: format!("Take {}", id + 1),
            asset: AssetId(7),
            offset: Tick(offset),
            lead: Tick::ZERO,
            length: Tick(length),
            gain_db: -1.0,
        }
    }

    fn segment(take: u32, start: u64, length: u64, fade: u64) -> CompSegment {
        CompSegment {
            take: TakeId(take),
            start: Tick(start),
            length: Tick(length),
            fade_in: Tick(fade),
            fade_out: Tick(fade),
        }
    }

    /// Gruppe ab 1000, 4000 lang, zwei volle Takes und ein halber.
    fn group(comp: Vec<CompSegment>) -> TakeGroup {
        TakeGroup {
            id: TakeGroupId(3),
            start: Tick(1000),
            length: Tick(4000),
            takes: vec![take(0, 0, 4000), take(1, 4000, 4000), take(2, 8000, 2000)],
            comp,
        }
    }

    fn materialize(group: &TakeGroup) -> Vec<Clip> {
        let mut next = 10;
        group.materialize(|| {
            next += 1;
            ClipId(next)
        })
    }

    fn spans(clips: &[Clip]) -> Vec<(u64, u64, u64)> {
        clips
            .iter()
            .map(|c| (c.start.0, c.length.0, c.offset.0))
            .collect()
    }

    #[test]
    fn one_segment_over_the_whole_group_is_one_clip_of_the_take() {
        let clips = materialize(&group(vec![segment(1, 1000, 4000, 100)]));
        assert_eq!(spans(&clips), [(1000, 4000, 4000)]);
        let c = &clips[0];
        assert_eq!((c.id, c.comp_of), (ClipId(11), Some(TakeGroupId(3))));
        assert_eq!(c.name, "Take 2");
        assert!(matches!(
            c.content,
            ClipContent::Audio {
                asset: AssetId(7),
                gain_db: -1.0,
                ..
            }
        ));
    }

    #[test]
    fn touching_segments_cross_fade_half_over_the_border() {
        let clips = materialize(&group(vec![
            segment(0, 1000, 2000, 100),
            segment(1, 3000, 2000, 100),
        ]));
        // Außen keine Verlängerung, an der Grenze je 50 Ticks.
        assert_eq!(spans(&clips), [(1000, 2050, 0), (2950, 2050, 5950)]);
    }

    #[test]
    fn gaps_stay_silent_and_are_not_extended() {
        let clips = materialize(&group(vec![
            segment(0, 1000, 500, 100),
            segment(1, 3000, 500, 100),
        ]));
        assert_eq!(spans(&clips), [(1000, 500, 0), (3000, 500, 6000)]);
    }

    #[test]
    fn segments_are_cut_to_the_group_the_material_and_each_other() {
        let comp = group(vec![
            segment(1, 2000, 9000, 0),
            segment(0, 0, 2500, 0),
            segment(2, 4000, 500, 0),
            segment(9, 4500, 100, 0),
        ])
        .playable_comp();
        let got: Vec<(u32, u64, u64)> = comp
            .iter()
            .map(|s| (s.take.0, s.start.0, s.length.0))
            .collect();
        // Take 0 ab Gruppenbeginn, Take 1 erst danach bis zum Gruppenende, Take 2 hat nur
        // Material bis 3000, der unbekannte Take fällt weg.
        assert_eq!(got, [(0, 1000, 1500), (1, 2500, 2500)]);
    }

    #[test]
    fn a_take_that_starts_late_plays_only_from_its_lead() {
        let mut g = group(vec![segment(0, 1000, 4000, 0)]);
        g.takes[0].lead = Tick(300);
        g.takes[0].offset = Tick(70);
        // Erst ab 1300 gibt es Material, dort steht es bei `offset` in der Datei.
        assert_eq!(spans(&materialize(&g)), [(1300, 3700, 70)]);
        // Ein Segment dahinter rechnet ab dem Beginn des Materials.
        g.comp = vec![segment(0, 2000, 500, 0)];
        assert_eq!(spans(&materialize(&g)), [(2000, 500, 770)]);
    }

    #[test]
    fn the_cross_fade_does_not_reach_before_the_material_of_a_late_take() {
        let mut g = group(vec![
            segment(1, 1000, 1000, 200),
            segment(0, 2000, 3000, 200),
        ]);
        g.takes[0].lead = Tick(970);
        g.takes[0].offset = Tick(0);
        // Von den 100 Ticks Verlängerung vor der Grenze hat Take 1 nur 30.
        assert_eq!(
            spans(&materialize(&g)),
            [(1000, 1100, 4000), (1970, 3030, 0)]
        );
    }

    #[test]
    fn a_take_whose_lead_reaches_its_length_has_nothing_to_play() {
        for lead in [2000, 5000] {
            let mut g = group(vec![segment(2, 1000, 4000, 0)]);
            g.takes[2].lead = Tick(lead);
            assert_eq!(g.playable_comp(), []);
            assert!(materialize(&g).is_empty());
        }
    }

    #[test]
    fn an_empty_group_has_no_clips() {
        assert!(materialize(&group(Vec::new())).is_empty());
        let mut g = group(vec![segment(0, 1000, 100, 0)]);
        g.takes.clear();
        assert!(materialize(&g).is_empty());
    }

    /// Gruppe 1000 bis 5000 mit drei Takes, deren Material bei 1000, 2500 und 3500 beginnt,
    /// und ein Comp aus allen dreien.
    fn late_group() -> TakeGroup {
        let mut g = group(vec![
            segment(0, 1000, 1500, 0),
            segment(1, 2500, 1000, 0),
            segment(2, 3500, 500, 0),
            segment(0, 4000, 1000, 0),
        ]);
        g.takes = vec![take(0, 100, 4000), take(1, 5000, 4000), take(2, 9000, 4000)];
        g.takes[1].lead = Tick(1500);
        g.takes[2].lead = Tick(2500);
        g
    }

    fn split_late(at: u64) -> (TakeGroup, TakeGroup) {
        let mut next = 20;
        late_group().split(Tick(at), TakeGroupId(8), || {
            next += 1;
            TakeId(next)
        })
    }

    /// Versatz in der Datei, `lead` und `length` je Take.
    fn material(group: &TakeGroup) -> Vec<(u64, u64, u64)> {
        group
            .takes
            .iter()
            .map(|t| (t.offset.0, t.lead.0, t.length.0))
            .collect()
    }

    /// Was an jeder 50. Stelle klingt: Stelle, Take und Stelle in der Datei.
    fn heard(groups: &[&TakeGroup]) -> Vec<(u64, String, u64)> {
        let clips: Vec<Clip> = groups.iter().flat_map(|g| materialize(g)).collect();
        (0..=6000)
            .step_by(50)
            .flat_map(|at| {
                clips
                    .iter()
                    .filter(move |c| c.start.0 <= at && at < c.end().0)
                    .map(move |c| (at, c.name.clone(), c.offset.0 + (at - c.start.0)))
            })
            .collect()
    }

    #[test]
    fn a_split_group_plays_the_same_at_every_position() {
        let whole = late_group();
        // Vor, auf und hinter dem Beginn des Materials der späten Takes.
        for at in [1050, 2000, 2500, 3000, 3500, 4500] {
            let (left, right) = split_late(at);
            assert_eq!(
                heard(&[&left, &right]),
                heard(&[&whole]),
                "Schnitt bei {at}"
            );
            for half in [&left, &right] {
                assert_eq!(half.playable_comp(), half.comp, "Schnitt bei {at}");
            }
        }
    }

    #[test]
    fn a_cut_inside_the_lead_keeps_the_rest_of_it_in_the_right_half() {
        let (left, right) = split_late(2000);
        assert_eq!(material(&left), [(100, 0, 1000)]);
        assert_eq!(
            material(&right),
            [(1100, 0, 3000), (5000, 500, 3000), (9000, 1500, 3000)]
        );
    }

    #[test]
    fn a_cut_at_the_end_of_the_lead_leaves_no_lead_and_the_offset() {
        let (left, right) = split_late(2500);
        assert_eq!(material(&left), [(100, 0, 1500)]);
        assert_eq!(
            material(&right),
            [(1600, 0, 2500), (5000, 0, 2500), (9000, 1000, 2500)]
        );
    }

    #[test]
    fn a_cut_behind_the_lead_moves_the_offset_only_by_what_lies_behind_it() {
        let (left, right) = split_late(3000);
        assert_eq!(material(&left), [(100, 0, 2000), (5000, 1500, 2000)]);
        assert_eq!(
            material(&right),
            [(2100, 0, 2000), (5500, 0, 2000), (9000, 500, 2000)]
        );
    }
}
