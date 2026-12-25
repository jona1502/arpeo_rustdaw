//! Grobe Größenschätzung der Modell Daten, die Edits der Historie halten (Issue #309).
//!
//! Alle Funktionen zählen nur den Heap, den ein Wert besitzt, also Texte und Listen samt deren
//! Inhalt, nicht die Größe des Werts selbst. Wer einen Wert als Feld hält, bekommt seine eigene
//! Größe über `size_of_val(self)`, ein Wert in einer `Vec` über `len * size_of::<T>()`. Es sind
//! Schätzungen: Kapazitäten, Zuteiler und Ausrichtung zählen nicht, die Größenordnung stimmt.

use std::mem::size_of;

use rustdaw_model::{
    AutoLane, AutoPoint, Clip, ClipContent, Markers, Note, PluginCables, Project, ScratchPad,
    Section, Slot, TakeGroup, TempoMap, Timeline, Track, TrackTimeline,
};

/// Heap eines Insert Platzes: der Name des Plugins, seine Kennung, Datei und Kabel.
pub fn slot_heap(slot: &Slot) -> usize {
    match slot {
        Slot::Empty => 0,
        Slot::Plugin { name, external, .. } => {
            let plugin = external.as_ref().map_or(0, |p| {
                p.id.len()
                    + p.path.as_os_str().len()
                    + size_of::<PluginCables>()
                    + std::mem::size_of_val(p.cables.outputs.as_slice())
            });
            name.len() + plugin
        }
    }
}

/// Heap der Noten einer Liste.
pub fn notes_heap(notes: &[Note]) -> usize {
    std::mem::size_of_val(notes)
}

/// Heap einer Lane: ihre Punkte.
pub fn lane_heap(lane: &AutoLane) -> usize {
    lane.points.len() * size_of::<AutoPoint>()
}

/// Heap einer Liste von Lanes samt der Lanes selbst.
pub fn lanes_heap(lanes: &[AutoLane]) -> usize {
    std::mem::size_of_val(lanes) + lanes.iter().map(lane_heap).sum::<usize>()
}

/// Heap eines Clips: Name und bei MIDI die Noten.
pub fn clip_heap(clip: &Clip) -> usize {
    clip.name.len()
        + match &clip.content {
            ClipContent::Audio { .. } => 0,
            ClipContent::Midi { notes } => notes_heap(notes),
        }
}

/// Heap eines Scratch Pads: Name und Einträge.
fn pad_heap(pad: &ScratchPad) -> usize {
    pad.name.len() + std::mem::size_of_val(pad.items.as_slice())
}

/// Heap einer Take Gruppe: Takes samt Namen und das Comp.
pub fn take_group_heap(group: &TakeGroup) -> usize {
    std::mem::size_of_val(group.takes.as_slice())
        + group.takes.iter().map(|t| t.name.len()).sum::<usize>()
        + std::mem::size_of_val(group.comp.as_slice())
}

/// Heap einer Spur: Name, Plätze, Clips und Lanes.
pub fn track_heap(track: &Track) -> usize {
    track.name.len()
        + track.inserts.iter().map(slot_heap).sum::<usize>()
        + std::mem::size_of_val(track.clips.as_slice())
        + track.clips.iter().map(clip_heap).sum::<usize>()
        + lanes_heap(&track.lanes)
        + std::mem::size_of_val(track.take_groups.as_slice())
        + track.take_groups.iter().map(take_group_heap).sum::<usize>()
        + track
            .frozen
            .as_ref()
            .map_or(0, |f| f.path.as_os_str().len())
}

/// Heap der Tempo Karte: Tempo Punkte und Taktart Wechsel.
pub fn tempo_map_heap(map: &TempoMap) -> usize {
    std::mem::size_of_val(map.tempo_points()) + std::mem::size_of_val(map.time_sigs())
}

fn section_heap(section: &Section) -> usize {
    section.name.len()
}

/// Heap der Marker: die Liste und die Namen.
pub fn markers_heap(markers: &Markers) -> usize {
    std::mem::size_of_val(markers.all()) + markers.all().iter().map(|m| m.name.len()).sum::<usize>()
}

/// Heap eines Stands der Abschnitts Bearbeitung.
pub fn timeline_heap(timeline: &Timeline) -> usize {
    let track = |part: &TrackTimeline| {
        std::mem::size_of_val(part.clips.as_slice())
            + part.clips.iter().map(clip_heap).sum::<usize>()
            + lanes_heap(&part.lanes)
            + std::mem::size_of_val(part.take_groups.as_slice())
            + part.take_groups.iter().map(take_group_heap).sum::<usize>()
    };
    std::mem::size_of_val(timeline.tracks.as_slice())
        + timeline.tracks.iter().map(track).sum::<usize>()
        + lanes_heap(&timeline.master_lanes)
        + std::mem::size_of_val(timeline.sections.as_slice())
        + timeline.sections.iter().map(section_heap).sum::<usize>()
        + std::mem::size_of_val(timeline.chords.as_slice())
        + std::mem::size_of_val(timeline.keys.as_slice())
        + markers_heap(&timeline.markers)
        + std::mem::size_of_val(timeline.pads.as_slice())
        + timeline.pads.iter().map(pad_heap).sum::<usize>()
}

/// Heap eines Projekts: alles, was es besitzt.
pub fn project_heap(project: &Project) -> usize {
    project.name.len()
        + tempo_map_heap(&project.tempo_map)
        + std::mem::size_of_val(project.tracks.as_slice())
        + project.tracks.iter().map(track_heap).sum::<usize>()
        + std::mem::size_of_val(project.sections.as_slice())
        + project.sections.iter().map(section_heap).sum::<usize>()
        + std::mem::size_of_val(project.chords.as_slice())
        + std::mem::size_of_val(project.keys.as_slice())
        + std::mem::size_of_val(project.pads.as_slice())
        + project.pads.iter().map(pad_heap).sum::<usize>()
        + project.master_inserts.iter().map(slot_heap).sum::<usize>()
        + lanes_heap(&project.master_lanes)
        + markers_heap(&project.markers)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{AutoMode, AutoTarget, LaneId, PointCurve, Rgb, Tick, TrackId, TrackKind};

    fn lane(points: u64) -> AutoLane {
        let mut lane = AutoLane {
            id: LaneId(1),
            target: AutoTarget::TrackVolume(TrackId(1)),
            mode: AutoMode::Read,
            points: Vec::new(),
        };
        for i in 0..points {
            lane.insert_point(AutoPoint {
                tick: Tick(i * 10),
                value: 0.5,
                curve: PointCurve::Linear,
            });
        }
        lane
    }

    #[test]
    fn a_lane_counts_its_points() {
        assert_eq!(lane_heap(&lane(0)), 0);
        assert_eq!(lane_heap(&lane(500)), 500 * size_of::<AutoPoint>());
    }

    #[test]
    fn a_track_counts_name_clips_notes_and_lanes() {
        let mut track = Track::new(TrackId(1), "Spur", Rgb(1, 2, 3), TrackKind::Audio);
        let empty = track_heap(&track);
        assert_eq!(empty, 4);
        track.lanes.push(lane(100));
        track.clips.push(Clip {
            comp_of: None,
            id: rustdaw_model::ClipId(1),
            start: Tick(0),
            length: Tick(10),
            offset: Tick(0),
            name: "abc".into(),
            color: None,
            content: ClipContent::Midi {
                notes: vec![
                    Note {
                        start: Tick(0),
                        length: Tick(1),
                        pitch: 60,
                        velocity: 100,
                    };
                    8
                ],
            },
        });
        let expected = empty
            + size_of::<Clip>()
            + 3
            + 8 * size_of::<Note>()
            + size_of::<AutoLane>()
            + 100 * size_of::<AutoPoint>();
        assert_eq!(track_heap(&track), expected);
    }

    #[test]
    fn a_project_counts_its_tracks_and_master_lanes() {
        let mut project = Project::new("abcd");
        let base = project_heap(&project);
        assert!(base >= 4);
        project.tracks.push(Track::new(
            TrackId(1),
            "Spur",
            Rgb(1, 2, 3),
            TrackKind::Audio,
        ));
        project.master_lanes.push(lane(10));
        let grown = project_heap(&project);
        assert_eq!(
            grown,
            base + size_of::<Track>() + 4 + size_of::<AutoLane>() + 10 * size_of::<AutoPoint>()
        );
    }

    #[test]
    fn a_plugin_slot_counts_its_name() {
        assert_eq!(slot_heap(&Slot::Empty), 0);
        let slot = Slot::Plugin {
            name: "Hall".into(),
            bypass: false,
            external: None,
            sidechain: None,
        };
        assert_eq!(slot_heap(&slot), 4);
    }
}
