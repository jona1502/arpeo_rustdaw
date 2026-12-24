//! Leitmelodie von "Tune" (ADR 0075): welche Spur die Noten vorgibt, ohne gpui.
//!
//! Die Wahl steckt in zwei Reglern des Effekts. Damit wandert sie beim Speichern, Laden, Kopieren
//! und Umsortieren mit. "Quelle" hält die [`TrackId`] plus 1, 0 ist keine.

use rustdaw_model::{Project, TrackId, TrackKind};

use crate::fx_params::FxKind;
use crate::history::{Commands, Edit, InsertState};
use crate::popup::effect_logic::Key;

/// Nummer des Reglers "Ziel" (0 Tonart, 1 Melodie).
pub const GOAL: usize = 31;
/// Nummer des Reglers "Quelle".
pub const SOURCE: usize = 33;
/// Größte Kennung, die "Quelle" genau hält.
const MAX_ID: u32 = (1 << 24) - 2;

/// Wonach Tune die Note wählt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Goal {
    /// Nach Tonart und Tonleiter.
    Key,
    /// Nach den Noten dieser Spur.
    Track(TrackId),
    /// Nach einer Spur, die fehlt oder nie gewählt war. Es gilt die Tonart.
    Missing,
}

/// Die Spuren, die eine Melodie vorgeben können, in der Reihenfolge des Projekts.
pub fn sources(project: &Project) -> Vec<(TrackId, String)> {
    let midi = |t: &&rustdaw_model::Track| t.kind == TrackKind::Midi && t.id.0 <= MAX_ID;
    (project.tracks.iter().filter(midi))
        .map(|t| (t.id, t.name.clone()))
        .collect()
}

/// Was die Regler `values` eines Platzes mit Tune meinen.
pub fn goal(project: &Project, values: &[f32]) -> Goal {
    if values.get(GOAL).is_none_or(|v| *v < 0.5) {
        return Goal::Key;
    }
    let id = values.get(SOURCE).map_or(0, |v| *v as u32).checked_sub(1);
    let track = id.and_then(|id| project.track(TrackId(id)));
    let track = track.filter(|t| t.kind == TrackKind::Midi);
    track.map_or(Goal::Missing, |t| Goal::Track(t.id))
}

/// Die Regler nach der Wahl, `None` schaltet auf Tonart und merkt sich die Spur. Nichts, wenn
/// Tune diese Regler nicht hat oder die Kennung nicht passt.
pub fn choose(values: &[f32], track: Option<TrackId>) -> Option<Vec<f32>> {
    let mut out = values.to_vec();
    *out.get_mut(GOAL)? = f32::from(u8::from(track.is_some()));
    if let Some(id) = track {
        *out.get_mut(SOURCE)? = (id.0 <= MAX_ID).then_some((id.0 + 1) as f32)?;
    }
    Some(out)
}

/// Ob der Regler eine Spur dieses Songs nennt. Er gehört in kein Preset und auf keine Lane.
pub fn is_source(kind: FxKind, index: usize) -> bool {
    index == SOURCE && FxKind::from_name("Tune") == Some(kind)
}

/// Übernimmt die Spur beim Laden eines Presets aus den Werten davor.
pub fn keep_source(kind: FxKind, before: &[f32], values: &mut [f32]) {
    if is_source(kind, SOURCE)
        && let (Some(old), Some(new)) = (before.get(SOURCE), values.get_mut(SOURCE))
    {
        *new = *old;
    }
}

/// Die Wahl der Melodie als Undo Schritt.
#[derive(Clone, Debug, PartialEq)]
pub struct ChooseMelodyEdit {
    /// Der Platz.
    pub key: Key,
    /// Art des Effekts.
    pub kind: FxKind,
    /// Alle Werte vorher.
    pub from: Vec<f32>,
    /// Alle Werte nachher.
    pub to: Vec<f32>,
}

impl Edit for ChooseMelodyEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn insert_values(&self, redo: bool) -> Option<InsertState> {
        Some(InsertState {
            key: self.key,
            kind: self.kind,
            values: if redo { &self.to } else { &self.from }.clone(),
        })
    }

    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self) + (self.from.len() + self.to.len()) * std::mem::size_of::<f32>()
    }

    fn label(&self) -> String {
        "Melodie für Tune wählen".to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::popup::effect_logic::InsertOwner;
    use rustdaw_model::{Rgb, Track};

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

    #[test]
    fn midi_tracks_are_offered_in_order() {
        let want = [
            (TrackId(9), "Melodie".to_owned()),
            (TrackId(3), "Bass".into()),
        ];
        assert_eq!(sources(&song()), want);
    }

    #[test]
    fn the_choice_follows_its_track_and_survives_its_loss() {
        let mut p = song();
        let start = vec![0.0; SOURCE + 1];
        assert_eq!(goal(&p, &start), Goal::Key);
        let values = choose(&start, Some(TrackId(9))).unwrap();
        assert_eq!(goal(&p, &values), Goal::Track(TrackId(9)));
        p.tracks.reverse();
        assert_eq!(goal(&p, &values), Goal::Track(TrackId(9)));
        let gone = p.tracks.iter().position(|t| t.id == TrackId(9)).unwrap();
        let track = p.tracks.remove(gone);
        assert_eq!(goal(&p, &values), Goal::Missing);
        p.tracks.push(track);
        // Aus und wieder an: die Spur ist gemerkt.
        let off = choose(&values, None).unwrap();
        assert_eq!((goal(&p, &off), off[SOURCE]), (Goal::Key, 10.0));
        let mut on = off;
        on[GOAL] = 1.0;
        assert_eq!(goal(&p, &on), Goal::Track(TrackId(9)));
    }

    #[test]
    fn short_tables_and_huge_ids_are_refused() {
        assert_eq!(choose(&[0.0; 7], Some(TrackId(1))), None);
        assert_eq!(goal(&song(), &[1.0; 7]), Goal::Key);
        let start = vec![0.0; SOURCE + 1];
        assert_eq!(choose(&start, Some(TrackId(MAX_ID + 1))), None);
        let last = choose(&start, Some(TrackId(MAX_ID))).unwrap();
        assert_eq!(last[SOURCE] as u32 - 1, MAX_ID);
    }

    #[test]
    fn undo_gives_back_every_knob() {
        let from = vec![0.5; SOURCE + 1];
        let edit = ChooseMelodyEdit {
            key: (InsertOwner::Track(TrackId(4)), 2),
            kind: FxKind::from_name("Tune").unwrap(),
            from: from.clone(),
            to: choose(&from, Some(TrackId(9))).unwrap(),
        };
        assert_eq!(edit.insert_values(false).unwrap().values, from);
        assert_eq!(edit.insert_values(true).unwrap().values, edit.to);
    }

    #[test]
    fn a_preset_keeps_the_track_of_the_song() {
        let tune = FxKind::from_name("Tune").unwrap();
        let before = choose(&[0.0; SOURCE + 1], Some(TrackId(9))).unwrap();
        let mut values = vec![0.0; SOURCE + 1];
        keep_source(FxKind::Eq, &before, &mut values);
        assert_eq!(values[SOURCE], 0.0);
        keep_source(tune, &before, &mut values);
        assert_eq!(values[SOURCE], 10.0);
        assert!(!is_source(tune, GOAL) && !is_source(FxKind::Eq, SOURCE));
    }
}
