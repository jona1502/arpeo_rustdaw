//! Das Projekt: Tempo Karte, Spuren, Abschnitte und Akkorde.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};

use crate::automation::{AutoLane, LaneId};
use crate::chord::{ChordEvent, KeyChange};
use crate::clip::Clip;
use crate::id::{ChordId, ClipId, PadId, SectionId, TakeGroupId, TakeId, TrackId};
use crate::marker::Markers;
use crate::pad::ScratchPad;
use crate::serde_util::slots;
use crate::take::TakeGroup;
use crate::time::{TempoMap, Tick};
use crate::track::{INSERT_SLOTS, Rgb, Slot, Track};

/// Ein benannter Abschnitt des Songs (Strophe, Refrain, Bridge).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    /// Kennung, im Projekt eindeutig.
    pub id: SectionId,
    /// Anzeigename.
    #[serde(default)]
    pub name: String,
    /// Beginn.
    #[serde(default)]
    pub start: Tick,
    /// Länge.
    #[serde(default)]
    pub length: Tick,
    /// Farbe in der Abschnittsleiste.
    #[serde(default)]
    pub color: Rgb,
}

impl Section {
    /// Das Ende (exklusiv), sättigt bei `u64::MAX`.
    #[must_use]
    pub fn end(&self) -> Tick {
        self.start.saturating_add(self.length)
    }
}

/// Alle Daten eines Songs, wie die Song Seite sie zeigt.
///
/// Die Oberfläche und die app besitzen das Projekt, die Engine bekommt später Schnappschüsse
/// (siehe ADR 0010). Die Listen sind öffentlich, damit Edit Befehle sie direkt ändern können.
/// Kennungen vergeben die `next_*_id` Methoden, damit sie im Projekt eindeutig bleiben.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Project {
    /// Name des Songs.
    pub name: String,
    /// Tempo und Taktart über den Song.
    pub tempo_map: TempoMap,
    /// Spuren von oben nach unten.
    pub tracks: Vec<Track>,
    /// Abschnitte, nicht notwendig sortiert.
    pub sections: Vec<Section>,
    /// Akkord Spur (ADR 0042), nach Beginn sortiert und ohne Überlapp.
    pub chords: Vec<ChordEvent>,
    /// Tonart Wechsel, nach Stelle sortiert. Ohne Eintrag ist keine Tonart gesetzt.
    pub keys: Vec<KeyChange>,
    /// Scratch Pads (ADR 0039).
    pub pads: Vec<ScratchPad>,
    /// Das gespielte Pad, `None` heißt Hauptarrangement.
    pub active_pad: Option<PadId>,
    /// Marker auf der Zeitleiste.
    pub markers: Markers,
    /// Schleife als `[start, ende)`, `None` ohne Schleife.
    pub loop_range: Option<(Tick, Tick)>,
    /// Insert Plätze A bis J des Masters, hinter der Summe aller Spuren. Ein Projekt ohne
    /// diese Angabe (älterer Stand) hat lauter freie Plätze, siehe [`Default`].
    #[serde(deserialize_with = "slots::deserialize")]
    pub master_inserts: [Slot; INSERT_SLOTS],
    /// Automation Lanes des Masters (Pegel, Master Inserts), Standard leer.
    pub master_lanes: Vec<AutoLane>,
    pub(crate) next_track: u32,
    pub(crate) next_clip: u32,
    pub(crate) next_section: u32,
    pub(crate) next_lane: u32,
    pub(crate) next_take: u32,
    pub(crate) next_take_group: u32,
    pub(crate) next_chord: u32,
    pub(crate) next_pad: u32,
}

impl Project {
    /// Legt ein leeres Projekt an: 120 bpm in 4/4, ohne Spuren, Abschnitte und Akkorde.
    #[must_use]
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            ..Self::default()
        }
    }

    /// Übernimmt aus `old` alles, was man nicht hört: Marker, Akkorde, Tonarten, Zeilen der Spuren, Eingangswahl, eingefrorenen Stand
    /// (die Engine erfährt davon über den ersetzten Stand), Takes samt `Clip::comp_of` (es
    /// klingen nur die Clips) und die Kennungs Zähler. Sind beide Projekte danach gleich, hat
    /// sich am Klang nichts geändert. Alles, was hier nicht steht, gilt als hörbar.
    pub fn adopt_silent(&mut self, old: &Project) {
        self.markers.clone_from(&old.markers);
        self.chords.clone_from(&old.chords);
        self.keys.clone_from(&old.keys);
        self.next_chord = old.next_chord;
        self.next_track = old.next_track;
        self.next_clip = old.next_clip;
        self.next_section = old.next_section;
        self.next_lane = old.next_lane;
        self.next_take = old.next_take;
        self.next_take_group = old.next_take_group;
        self.next_pad = old.next_pad;
        self.adopt_arrangement(old);
        for track in &mut self.tracks {
            let Some(before) = old.track(track.id) else {
                continue;
            };
            track.input = before.input;
            track.row = before.row;
            track.frozen.clone_from(&before.frozen);
            track.take_groups.clone_from(&before.take_groups);
            for (clip, was) in track.clips.iter_mut().zip(&before.clips) {
                if clip.id == was.id {
                    clip.comp_of = was.comp_of;
                }
            }
        }
    }

    /// Abschnitte und Pads klingen erst, wenn ein Pad gespielt wird: dann zählen dieses Pad und
    /// die Abschnitte, aus denen es spielt.
    fn adopt_arrangement(&mut self, old: &Project) {
        match (self.active_pad, old.active_pad) {
            (None, None) => {
                self.sections.clone_from(&old.sections);
                self.pads.clone_from(&old.pads);
            }
            (Some(new), Some(before)) if new == before && self.pad(new) == old.pad(before) => {
                self.pads.clone_from(&old.pads);
            }
            _ => {}
        }
    }

    /// Gibt den Takes und Take Gruppen einer kopierten Spur neue Kennungen und zieht
    /// `Clip::comp_of` mit, damit sie im Projekt eindeutig bleiben.
    pub fn renumber_takes(&mut self, track: &mut Track) {
        self.renumber_groups(&mut track.take_groups, &mut track.clips);
    }

    /// Wie [`Self::renumber_takes`] für lose Gruppen und ihre Clips.
    pub(crate) fn renumber_groups(&mut self, take_groups: &mut [TakeGroup], clips: &mut [Clip]) {
        let mut groups = HashMap::new();
        for group in take_groups {
            let new = self.next_take_group_id();
            groups.insert(group.id, new);
            group.id = new;
            let mut takes = HashMap::new();
            for take in &mut group.takes {
                let new = self.next_take_id();
                takes.insert(take.id, new);
                take.id = new;
            }
            for segment in &mut group.comp {
                if let Some(new) = takes.get(&segment.take) {
                    segment.take = *new;
                }
            }
        }
        for clip in clips {
            clip.comp_of = clip.comp_of.and_then(|g| groups.get(&g).copied());
        }
    }

    /// Vergibt die nächste freie [`TrackId`]. Sie zählt ab 0 und sättigt bei `u32::MAX`.
    pub fn next_track_id(&mut self) -> TrackId {
        TrackId(take_id(&mut self.next_track))
    }

    /// Vergibt die nächste freie [`ClipId`], ab 0, sättigend.
    pub fn next_clip_id(&mut self) -> ClipId {
        ClipId(take_id(&mut self.next_clip))
    }

    /// Vergibt die nächste freie [`SectionId`], ab 0, sättigend.
    pub fn next_section_id(&mut self) -> SectionId {
        SectionId(take_id(&mut self.next_section))
    }

    /// Vergibt die nächste freie [`LaneId`], ab 0, sättigend.
    pub fn next_lane_id(&mut self) -> LaneId {
        LaneId(take_id(&mut self.next_lane))
    }

    /// Vergibt die nächste freie [`TakeId`], ab 0, sättigend.
    pub fn next_take_id(&mut self) -> TakeId {
        TakeId(take_id(&mut self.next_take))
    }

    /// Vergibt die nächste freie [`TakeGroupId`], ab 0, sättigend.
    pub fn next_take_group_id(&mut self) -> TakeGroupId {
        TakeGroupId(take_id(&mut self.next_take_group))
    }

    /// Vergibt die nächste freie [`ChordId`], ab 0, sättigend.
    pub fn next_chord_id(&mut self) -> ChordId {
        ChordId(take_id(&mut self.next_chord))
    }

    /// Vergibt die nächste freie [`PadId`], ab 0, sättigend.
    pub fn next_pad_id(&mut self) -> PadId {
        PadId(take_id(&mut self.next_pad))
    }

    /// Setzt beim Laden alle Aufnahme Modi (Touch, Latch, Write) der Lanes auf `Read`, damit
    /// ein Projekt nie schreibend startet. `Off` bleibt.
    pub fn normalise_lane_modes(&mut self) {
        let tracks = self.tracks.iter_mut().flat_map(|t| {
            let clips = t.clips.iter_mut().flat_map(|c| c.lanes.iter_mut());
            t.lanes.iter_mut().chain(clips)
        });
        for lane in tracks.chain(self.master_lanes.iter_mut()) {
            lane.normalise_mode();
        }
    }

    /// Findet eine Spur über ihre Kennung.
    #[must_use]
    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    /// Findet eine Spur über ihre Kennung zum Ändern.
    pub fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }
}

/// Gibt den Zählerstand zurück und zählt weiter. Bei `u32::MAX` bleibt der Zähler stehen.
fn take_id(counter: &mut u32) -> u32 {
    let id = *counter;
    *counter = id.saturating_add(1);
    id
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::track::TrackKind;

    fn project_with_tracks(ids: &[u32]) -> Project {
        let mut project = Project::new("Night Passage");
        for id in ids {
            project.tracks.push(Track::new(
                TrackId(*id),
                format!("Track {id}"),
                Rgb(9, 9, 9),
                TrackKind::Audio,
            ));
        }
        project
    }

    #[test]
    fn section_end_is_start_plus_length_and_saturates() {
        let section = |start, length| Section {
            id: SectionId(0),
            name: "Verse".to_string(),
            start: Tick(start),
            length: Tick(length),
            color: Rgb(0, 0, 0),
        };
        assert_eq!(section(7680, 30_720).end(), Tick(38_400));
        assert_eq!(section(u64::MAX, 5).end(), Tick(u64::MAX));
    }

    #[test]
    fn new_project_is_empty_with_default_tempo_map() {
        let project = Project::new("Night Passage");
        assert_eq!(project.name, "Night Passage");
        assert_eq!(project.tempo_map, TempoMap::default());
        assert!(project.tracks.is_empty());
        assert!(project.sections.is_empty());
        assert!(project.chords.is_empty());
        assert_eq!(project.loop_range, None);
        assert_eq!(project.master_inserts.len(), INSERT_SLOTS);
        assert!(project.master_inserts.iter().all(|s| *s == Slot::Empty));
    }

    #[test]
    fn ids_are_handed_out_in_order_and_independently() {
        let mut project = Project::new("x");
        assert_eq!(project.next_track_id(), TrackId(0));
        assert_eq!(project.next_track_id(), TrackId(1));
        assert_eq!(project.next_clip_id(), ClipId(0));
        assert_eq!(project.next_section_id(), SectionId(0));
        assert_eq!(project.next_track_id(), TrackId(2));
        assert_eq!(project.next_clip_id(), ClipId(1));
    }

    #[test]
    fn ids_saturate_instead_of_panicking() {
        let mut project = Project::new("x");
        project.next_track = u32::MAX;
        project.next_clip = u32::MAX;
        project.next_section = u32::MAX;
        assert_eq!(project.next_track_id(), TrackId(u32::MAX));
        assert_eq!(project.next_track_id(), TrackId(u32::MAX));
        assert_eq!(project.next_clip_id(), ClipId(u32::MAX));
        assert_eq!(project.next_section_id(), SectionId(u32::MAX));
    }

    #[test]
    fn lane_ids_are_handed_out_in_order_and_saturate() {
        let mut project = Project::new("x");
        assert_eq!(project.next_lane_id(), LaneId(0));
        assert_eq!(project.next_lane_id(), LaneId(1));
        project.next_lane = u32::MAX;
        assert_eq!(project.next_lane_id(), LaneId(u32::MAX));
        assert_eq!(project.next_lane_id(), LaneId(u32::MAX));
    }

    #[test]
    fn new_project_and_track_have_no_lanes() {
        let project = project_with_tracks(&[1]);
        assert!(project.master_lanes.is_empty());
        assert!(project.tracks.iter().all(|t| t.lanes.is_empty()));
    }

    #[test]
    fn normalise_lane_modes_covers_tracks_and_master() {
        use crate::automation::{AutoMode, AutoTarget};
        let mut project = project_with_tracks(&[1]);
        let mut a = AutoLane::new(LaneId(0), AutoTarget::TrackVolume(TrackId(1)));
        a.mode = AutoMode::Latch;
        let mut b = AutoLane::new(LaneId(1), AutoTarget::MasterVolume);
        b.mode = AutoMode::Write;
        let mut c = AutoLane::new(LaneId(2), AutoTarget::TrackPan(TrackId(1)));
        c.mode = AutoMode::Off;
        project.tracks[0].lanes = vec![a, c];
        project.master_lanes = vec![b];
        project.normalise_lane_modes();
        assert_eq!(project.tracks[0].lanes[0].mode, AutoMode::Read);
        assert_eq!(project.tracks[0].lanes[1].mode, AutoMode::Off);
        assert_eq!(project.master_lanes[0].mode, AutoMode::Read);
    }

    #[test]
    fn track_finds_by_id() {
        let project = project_with_tracks(&[4, 2, 9]);
        assert_eq!(
            project.track(TrackId(2)).map(|t| t.name.as_str()),
            Some("Track 2")
        );
        assert_eq!(project.track(TrackId(9)).map(|t| t.id), Some(TrackId(9)));
        assert!(project.track(TrackId(3)).is_none());
        assert!(Project::new("x").track(TrackId(0)).is_none());
    }

    #[test]
    fn track_mut_changes_the_stored_track() {
        let mut project = project_with_tracks(&[1, 2]);
        project.track_mut(TrackId(2)).expect("track 2 exists").mute = true;
        assert!(project.track(TrackId(2)).is_some_and(|t| t.mute));
        assert!(project.track(TrackId(1)).is_some_and(|t| !t.mute));
        assert!(project.track_mut(TrackId(5)).is_none());
    }
}
