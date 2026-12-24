//! Leitmelodie von "Tune" (ADR 0075): welche Spur die Noten vorgibt, ohne gpui.
//!
//! Die Wahl steckt in Reglern des Effekts. Damit wandert sie beim Speichern, Laden, Kopieren und
//! Umsortieren mit. "Quelle" hält die [`TrackId`] plus 1, 0 ist keine.

use std::collections::BTreeMap;

use rustdaw_model::{ClipContent, Project, Rgb, Slot, Tick, Track, TrackId, TrackKind};

use crate::fx_params::FxKind;
use crate::fx_values::FxValues;
use crate::popup::effect_logic::InsertOwner;
use crate::tune::{TuneMap, is_tune};

/// Der Regler, der eine Spur des Songs nennt.
pub const SOURCE: &str = "Quelle";
/// Eintrag des Reglers "Ziel", bei dem eine Spur die Noten vorgibt.
pub const MELODY: &str = "Melodie";
/// Größte Kennung, die "Quelle" genau hält.
const MAX_ID: u32 = (1 << 24) - 2;

/// Eine Spur, die eine Melodie vorgeben kann.
#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    /// Kennung im Projekt.
    pub id: TrackId,
    /// Name der Spur.
    pub name: String,
    /// Farbe der Spur.
    pub color: Rgb,
}

/// Die wählbaren Spuren in der Reihenfolge des Projekts.
pub fn sources(project: &Project) -> Vec<Source> {
    let midi = |t: &&rustdaw_model::Track| t.kind == TrackKind::Midi && t.id.0 <= MAX_ID;
    let tracks = project.tracks.iter().filter(midi).map(|t| Source {
        id: t.id,
        name: t.name.clone(),
        color: t.color,
    });
    tracks.collect()
}

/// Welcher Spur jedes Tune im Ziel "Melodie" folgt, je Spur und Platz.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Leads(BTreeMap<(TrackId, usize), TrackId>);

impl FromIterator<((TrackId, usize), TrackId)> for Leads {
    fn from_iter<I: IntoIterator<Item = ((TrackId, usize), TrackId)>>(all: I) -> Self {
        Self(all.into_iter().collect())
    }
}

impl Leads {
    /// Liest sie aus den Reglern. Der Master fehlt, er wird nicht eingefroren.
    pub fn read(project: &Project, values: &FxValues) -> Self {
        let tunes = project.tracks.iter().flat_map(|t| {
            t.inserts.iter().enumerate().filter_map(|(slot, s)| {
                let Slot::Plugin { name, .. } = s else {
                    return None;
                };
                let kind = FxKind::from_name(name).filter(|k| is_tune(*k))?;
                let map = TuneMap::of(kind);
                let values = values.values((InsertOwner::Track(t.id), slot), kind);
                let source = map.source_of(&values).filter(|_| map.follows(&values))?;
                Some(((t.id, slot), source))
            })
        });
        tunes.collect()
    }

    /// Platz und Quelle jedes eingeschalteten Tune der Spur.
    pub fn of(&self, track: &Track) -> impl Iterator<Item = (usize, TrackId)> {
        track.inserts.iter().enumerate().filter_map(|(slot, s)| {
            let on = matches!(s, Slot::Plugin { bypass: false, .. });
            let source = self.0.get(&(track.id, slot)).filter(|_| on)?;
            Some((slot, *source))
        })
    }
}

/// Die Noten einer Spur im Song: Beginn, Ende und Tonhöhe, am Clip Ende abgeschnitten, sortiert.
pub fn melody(project: &Project, track: TrackId) -> Vec<(Tick, Tick, u8)> {
    let clips = project.track(track).map_or(&[][..], |t| &t.clips);
    let mut all: Vec<_> = clips
        .iter()
        .filter_map(|c| match &c.content {
            ClipContent::Midi { notes } => Some((c, notes)),
            ClipContent::Audio { .. } => None,
        })
        .flat_map(|(c, notes)| {
            notes.iter().filter_map(|n| {
                let end = n.start.saturating_add(n.length).min(c.length);
                let at = |t: Tick| c.start.saturating_add(t);
                (end > n.start).then(|| (at(n.start), at(end), n.pitch))
            })
        })
        .collect();
    all.sort_unstable();
    all
}

impl TuneMap {
    /// Ob eine Spur die Noten vorgibt.
    pub fn follows(&self, values: &[f32]) -> bool {
        self.goal
            .is_some_and(|i| self.labels(i).get(self.chosen(i, values)) == Some(&MELODY))
    }

    /// Die gemerkte Spur, auch wenn es sie nicht mehr gibt.
    pub fn source_of(&self, values: &[f32]) -> Option<TrackId> {
        let value = values.get(self.source?)?;
        (*value as u32).checked_sub(1).map(TrackId)
    }

    /// Die Regler, die sich ändern, wenn diese Spur die Noten vorgibt.
    pub fn follow(&self, values: &[f32], track: TrackId) -> Vec<(usize, f32)> {
        let value = (track.0 <= MAX_ID).then_some((track.0 + 1) as f32);
        let source = self.source.zip(value);
        let goal = self.goal_value(MELODY).filter(|_| source.is_some());
        let changes = goal.into_iter().chain(source);
        changes
            .filter(|&(i, value)| values.get(i) != Some(&value))
            .collect()
    }

    /// Die Regler, die sich beim Umschalten von "Ziel" auf den Eintrag `at` ändern. Ist noch keine
    /// Spur gewählt und gibt es genau eine, ist sie gleich die richtige.
    pub fn switch_goal(&self, values: &[f32], at: usize, tracks: &[Source]) -> Vec<(usize, f32)> {
        let Some((index, value)) = self
            .goal
            .and_then(|i| Some((i, self.choice_value(i, at)?)))
            .filter(|&(i, _)| self.chosen(i, values) != at)
        else {
            return Vec::new();
        };
        let known = self.source_of(values);
        let known = known.is_some_and(|id| tracks.iter().any(|t| t.id == id));
        match (self.labels(index).get(at), tracks) {
            (Some(&MELODY), [only]) if !known => self.follow(values, only.id),
            _ => vec![(index, value)],
        }
    }

    /// Ob die Melodie in ihrer eigenen Oktave gilt statt in der nächsten zur Stimme.
    pub fn exact_octave(&self, values: &[f32]) -> bool {
        self.follows(values) && self.octave.is_some_and(|i| self.chosen(i, values) == 1)
    }

    fn goal_value(&self, label: &str) -> Option<(usize, f32)> {
        let index = self.goal?;
        let at = self.labels(index).iter().position(|l| *l == label)?;
        Some((index, self.choice_value(index, at)?))
    }
}

/// Ob der Regler eine Spur dieses Songs nennt. Er gehört in kein Preset und auf keine Lane.
pub fn is_source(kind: FxKind, index: usize) -> bool {
    is_tune(kind) && kind.param(index).is_some_and(|p| p.name == SOURCE)
}

/// Übernimmt die Spur beim Laden eines Presets aus den Werten davor.
pub fn keep_source(kind: FxKind, before: &[f32], values: &mut [f32]) {
    for (index, (new, old)) in values.iter_mut().zip(before).enumerate() {
        if is_source(kind, index) {
            *new = *old;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fx_values::defaults;
    use rustdaw_model::Track;

    fn song() -> Project {
        let mut p = Project::new("t");
        for (id, name, kind) in [
            (4, "Gesang", TrackKind::Audio),
            (9, "Melodie", TrackKind::Midi),
            (2, "Bus", TrackKind::Bus),
            (3, "Bass", TrackKind::Midi),
        ] {
            p.tracks
                .push(Track::new(TrackId(id), name, Rgb(1, 2, 3), kind));
        }
        p
    }

    fn tune() -> (FxKind, TuneMap, Vec<f32>) {
        let kind = FxKind::from_name("Tune").unwrap();
        (kind, TuneMap::of(kind), defaults(kind))
    }

    fn set(values: &mut [f32], changes: Vec<(usize, f32)>) {
        for (index, value) in changes {
            values[index] = value;
        }
    }

    #[test]
    fn midi_tracks_are_offered_in_order() {
        let got: Vec<_> = sources(&song()).into_iter().map(|s| s.id.0).collect();
        assert_eq!(got, [9, 3]);
    }

    #[test]
    fn the_chosen_track_is_remembered_with_the_key() {
        let (_, map, mut values) = tune();
        assert!(!map.follows(&values) && map.source_of(&values).is_none());
        let changes = map.follow(&values, TrackId(9));
        set(&mut values, changes);
        assert!(map.follows(&values));
        assert_eq!(map.source_of(&values), Some(TrackId(9)));
        assert!(map.follow(&values, TrackId(9)).is_empty());
        let tracks = sources(&song());
        let changes = map.switch_goal(&values, 0, &tracks);
        set(&mut values, changes);
        assert!(!map.follows(&values));
        assert_eq!(map.source_of(&values), Some(TrackId(9)));
        assert_eq!(map.switch_goal(&values, 1, &tracks).len(), 1);
    }

    #[test]
    fn a_single_track_is_chosen_at_once() {
        let (_, map, mut values) = tune();
        let tracks = sources(&song());
        assert_eq!(map.switch_goal(&values, 1, &tracks).len(), 1);
        let changes = map.switch_goal(&values, 1, &tracks[..1]);
        set(&mut values, changes);
        assert_eq!(map.source_of(&values), Some(TrackId(9)));
        assert!(map.switch_goal(&values, 1, &tracks[..1]).is_empty());
    }

    #[test]
    fn huge_ids_are_refused_instead_of_rounded() {
        let (_, map, mut values) = tune();
        assert!(map.follow(&values, TrackId(MAX_ID + 1)).is_empty());
        let changes = map.follow(&values, TrackId(MAX_ID));
        set(&mut values, changes);
        assert_eq!(map.source_of(&values), Some(TrackId(MAX_ID)));
    }

    #[test]
    fn a_preset_keeps_the_track_of_the_song() {
        let (kind, map, mut before) = tune();
        let changes = map.follow(&before, TrackId(9));
        set(&mut before, changes);
        let mut values = defaults(kind);
        keep_source(FxKind::Eq, &before, &mut values);
        assert_eq!(map.source_of(&values), None);
        keep_source(kind, &before, &mut values);
        assert_eq!(map.source_of(&values), Some(TrackId(9)));
        assert!(!map.follows(&values), "nur die Spur bleibt");
        let source = map.source.unwrap();
        assert!(is_source(kind, source) && !kind.automatable(source));
        assert!(!is_source(FxKind::Eq, source));
    }
}
