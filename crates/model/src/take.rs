//! Takes und Comping (ADR 0038): mehrere Durchgänge einer Aufnahme Stelle und das daraus
//! zusammengesetzte Comp.
//!
//! Das Comp ist ein Auswahlmodell, die gespielten Clips sind sein Ergebnis:
//! [`TakeGroup::materialize`] leitet sie ab, sie stehen gespeichert in `Track::clips` und
//! tragen in `Clip::comp_of` die Gruppe.

use serde::{Deserialize, Serialize};

use crate::clip::Clip;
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
    /// Beginn des Takes in der Datei, wie `Clip::offset`. Entspricht dem Anfang der Gruppe.
    #[serde(default)]
    pub offset: Tick,
    /// So viel Material hat der Take ab dem Anfang der Gruppe. Ein angefangener letzter
    /// Durchgang ist kürzer als die Gruppe.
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

    /// Die Segmente, die gespielt werden können.
    #[must_use]
    pub fn playable_comp(&self) -> Vec<CompSegment> {
        Vec::new()
    }

    /// Ein Clip je spielbarem Segment.
    pub fn materialize(&self, _new_clip_id: impl FnMut() -> ClipId) -> Vec<Clip> {
        Vec::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clip::ClipContent;

    fn take(id: u32, offset: u64, length: u64) -> Take {
        Take {
            id: TakeId(id),
            name: format!("Take {}", id + 1),
            asset: AssetId(7),
            offset: Tick(offset),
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn touching_segments_cross_fade_half_over_the_border() {
        let clips = materialize(&group(vec![
            segment(0, 1000, 2000, 100),
            segment(1, 3000, 2000, 100),
        ]));
        // Außen keine Verlängerung, an der Grenze je 50 Ticks.
        assert_eq!(spans(&clips), [(1000, 2050, 0), (2950, 2050, 5950)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn gaps_stay_silent_and_are_not_extended() {
        let clips = materialize(&group(vec![
            segment(0, 1000, 500, 100),
            segment(1, 3000, 500, 100),
        ]));
        assert_eq!(spans(&clips), [(1000, 500, 0), (3000, 500, 6000)]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn an_empty_group_has_no_clips() {
        assert!(materialize(&group(Vec::new())).is_empty());
        let mut g = group(vec![segment(0, 1000, 100, 0)]);
        g.takes.clear();
        assert!(materialize(&g).is_empty());
    }
}
