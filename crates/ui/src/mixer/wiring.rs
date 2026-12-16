//! Übersetzt Ereignisse der Mixer Ansicht in Edits für Projekt und Historie, ohne gpui.
//!
//! Die Ansicht meldet nur Spur und Werte. Hier entsteht daraus der passende Edit mit dem
//! Spurnamen für das Label. Die Shell wendet ihn über die Song Seite an und zeichnet ihn auf.

use rustdaw_model::Project;

use super::strip::{SetPanEdit, SetVolumeEdit};
use super::view::MixerEvent;
use crate::history::{Edit, TrackFlagEdit};

/// Ein Edit aus dem Mixer.
#[derive(Clone, Debug, PartialEq)]
pub enum MixerEdit {
    /// Lautstärke einer Spur.
    Volume(SetVolumeEdit),
    /// Panorama einer Spur.
    Pan(SetPanEdit),
    /// Mute oder Solo einer Spur.
    Flag(TrackFlagEdit),
}

impl MixerEdit {
    /// Der Edit zu `event`, `None` wenn die Spur nicht (mehr) im Projekt ist.
    pub fn from_event(project: &Project, event: &MixerEvent) -> Option<Self> {
        let edit = match *event {
            MixerEvent::Volume { track, from, to } => MixerEdit::Volume(SetVolumeEdit {
                track,
                name: project.track(track)?.name.clone(),
                from,
                to,
            }),
            MixerEvent::Pan { track, from, to } => MixerEdit::Pan(SetPanEdit {
                track,
                name: project.track(track)?.name.clone(),
                from,
                to,
            }),
            MixerEvent::Flag { track, flag, value } => MixerEdit::Flag(TrackFlagEdit {
                track,
                name: project.track(track)?.name.clone(),
                flag,
                value,
            }),
        };
        Some(edit)
    }

    /// Wendet den Edit auf das Projekt an.
    pub fn apply_project(&self, project: &mut Project) {
        self.inner().apply_project(project);
    }

    fn inner(&self) -> &dyn Edit {
        match self {
            MixerEdit::Volume(e) => e,
            MixerEdit::Pan(e) => e,
            MixerEdit::Flag(e) => e,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::TrackFlag;
    use rustdaw_model::{Rgb, Track, TrackId, TrackKind};

    fn drums() -> Project {
        let mut p = Project::new("T");
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "Drums", Rgb(1, 2, 3), TrackKind::Audio));
        p
    }

    #[test]
    fn volume_event_becomes_a_named_volume_edit() {
        let p = drums();
        let event = MixerEvent::Volume {
            track: TrackId(0),
            from: 0.0,
            to: -6.0,
        };
        let edit = MixerEdit::from_event(&p, &event);
        assert_eq!(
            edit,
            Some(MixerEdit::Volume(SetVolumeEdit {
                track: TrackId(0),
                name: "Drums".into(),
                from: 0.0,
                to: -6.0,
            }))
        );
    }

    #[test]
    fn pan_and_flag_events_become_their_edits_and_apply() {
        let mut p = drums();
        let pan = MixerEvent::Pan {
            track: TrackId(0),
            from: 0.0,
            to: -0.5,
        };
        let mute = MixerEvent::Flag {
            track: TrackId(0),
            flag: TrackFlag::Mute,
            value: true,
        };
        for event in [pan, mute] {
            MixerEdit::from_event(&p, &event)
                .expect("edit")
                .apply_project(&mut p);
        }
        let t = p.track(TrackId(0)).expect("track");
        assert_eq!((t.pan, t.mute), (-0.5, true));
    }

    #[test]
    fn unknown_track_gives_no_edit() {
        let p = drums();
        let event = MixerEvent::Volume {
            track: TrackId(9),
            from: 0.0,
            to: -6.0,
        };
        assert_eq!(MixerEdit::from_event(&p, &event), None);
    }
}
