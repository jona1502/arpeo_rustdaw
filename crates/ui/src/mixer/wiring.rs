//! Übersetzt Ereignisse der Mixer Ansicht in Edits für Projekt und Historie, ohne gpui.
//!
//! Die Ansicht meldet nur Spur und Werte. Hier entsteht daraus der passende Edit mit dem
//! Spurnamen für das Label. Die Shell wendet ihn über die Song Seite an und zeichnet ihn auf.

use rustdaw_model::{Project, Slot, TrackId};

use super::strip::{SetPanEdit, SetVolumeEdit};
use super::view::MixerEvent;
use crate::fxdrop::{FxOwner, slot_of};
use crate::history::{Edit, SetTrackColorEdit, TrackFlagEdit};
use crate::mixer::full::insert_move::{ReorderSlotEdit, reorder_edit};
use crate::mixer::full::rows::first_free_send;
use crate::mixer::master::{self, SetMasterSlotEdit};
use crate::mixer::move_effect::{MoveEffectEdit, move_effect_edit};
use crate::mixer::output::{self, SetOutputEdit};
use crate::mixer::{InsertChoice, clamp_db, clamp_pan};
use crate::popup::effect_logic::InsertOwner;
use crate::song::colors::set_color_edit;
use crate::song::inserts::{self, SetSlotEdit};
use crate::song::plugin_choice::{self, copy_slot};
use crate::song::sends::{self, SetSendEdit};
use crate::song::track_input::{self, SetInputEdit};
use crate::song::track_ops::{RenameTrackEdit, rename_edit};

/// Ein Edit aus dem Mixer.
#[derive(Clone, Debug, PartialEq)]
pub enum MixerEdit {
    /// Lautstärke einer Spur.
    Volume(SetVolumeEdit),
    /// Panorama einer Spur.
    Pan(SetPanEdit),
    /// Mute oder Solo einer Spur.
    Flag(TrackFlagEdit),
    /// Einsetzen oder Entfernen eines Inserts, derselbe Edit wie auf der Song Seite.
    Insert(SetSlotEdit),
    /// Umbenennen, derselbe Edit wie auf der Song Seite.
    Rename(RenameTrackEdit),
    /// Farbe ändern (mit Tausch), derselbe Edit wie auf der Song Seite.
    Color(SetTrackColorEdit),
    /// Send anlegen, ändern oder entfernen, derselbe Edit wie auf der Song Seite.
    Send(SetSendEdit),
    /// Ein Insert im Stack des Inspektors verschieben.
    Reorder(ReorderSlotEdit),
    /// Ein Insert zu einem anderen Besitzer verschieben.
    MoveEffect(MoveEffectEdit),
    /// Einsetzen, Entfernen oder Bypass eines Master Inserts.
    Master(SetMasterSlotEdit),
    /// Ausgang einer Spur.
    Output(SetOutputEdit),
    /// Eingang einer Spur.
    Input(SetInputEdit),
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
            MixerEvent::Insert {
                track,
                slot,
                choice,
            } => MixerEdit::Insert(match new_slot(project, choice) {
                Some(new) => inserts::insert_edit(project, track, slot, new?)?,
                None => inserts::remove_edit(project, track, slot)?,
            }),
            MixerEvent::Rename { track, ref name } => {
                MixerEdit::Rename(rename_edit(project, track, name)?)
            }
            MixerEvent::Color { track, color } => {
                MixerEdit::Color(set_color_edit(project, track, color)?)
            }
            // Das Effektfenster und die Auswahl sind Oberfläche, kein Projekt Edit.
            MixerEvent::ToggleMonitor { .. }
            | MixerEvent::InputMenu { .. }
            | MixerEvent::OpenChains { .. }
            | MixerEvent::MidiMenu { .. }
            | MixerEvent::OpenEffect { .. }
            | MixerEvent::FxDrop { .. }
            | MixerEvent::OpenMasterEffect { .. }
            | MixerEvent::Select { .. }
            | MixerEvent::Duplicate { .. }
            | MixerEvent::Delete { .. } => return None,
            MixerEvent::Bypass { track, slot } => {
                MixerEdit::Insert(inserts::bypass_edit(project, track, slot)?)
            }
            MixerEvent::AddSend { track, target } => {
                let slot = first_free_send(project.track(track)?)?;
                MixerEdit::Send(sends::add_send_edit(project, track, slot, target)?)
            }
            MixerEvent::SendLevel { track, slot, to } => {
                let mut new = *project.track(track)?.sends.get(slot)?;
                new.target?;
                new.level_db = clamp_db(to);
                MixerEdit::Send(sends::change_send_edit(project, track, slot, new)?)
            }
            MixerEvent::RemoveSend { track, slot } => {
                MixerEdit::Send(sends::remove_send_edit(project, track, slot)?)
            }
            MixerEvent::MoveInsert { owner, from, to } => {
                MixerEdit::Reorder(reorder_edit(project, owner.into(), from, to)?)
            }
            MixerEvent::MoveEffect { from, to } => {
                let key = |(owner, slot): (FxOwner, usize)| (InsertOwner::from(owner), slot);
                MixerEdit::MoveEffect(move_effect_edit(project, key(from), key(to))?)
            }
            MixerEvent::SendPrePost { track, slot, pre } => {
                change_send(project, track, slot, |s| s.pre_fader = pre)?
            }
            MixerEvent::SendPan { track, slot, to } => {
                change_send(project, track, slot, |s| s.pan = clamp_pan(to))?
            }
            MixerEvent::SendMute { track, slot, mute } => {
                change_send(project, track, slot, |s| s.mute = mute)?
            }
            MixerEvent::MasterInsert { slot, choice } => {
                MixerEdit::Master(match new_slot(project, choice) {
                    Some(new) => master::master_insert_edit(project, slot, new?)?,
                    None => master::master_remove_edit(project, slot)?,
                })
            }
            MixerEvent::MasterBypass { slot } => {
                MixerEdit::Master(master::master_bypass_edit(project, slot)?)
            }
            MixerEvent::Input { track, input } => {
                MixerEdit::Input(track_input::input_edit(project, track, input)?)
            }
            MixerEvent::Output { track, output } => {
                MixerEdit::Output(output::output_edit(project, track, output)?)
            }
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
            MixerEdit::Insert(e) => e,
            MixerEdit::Rename(e) => e,
            MixerEdit::Color(e) => e,
            MixerEdit::Send(e) => e,
            MixerEdit::Reorder(e) => e,
            MixerEdit::MoveEffect(e) => e,
            MixerEdit::Master(e) => e,
            MixerEdit::Output(e) => e,
            MixerEdit::Input(e) => e,
        }
    }
}

/// Was `choice` in den Platz bringt: `None` leert ihn, `Some(None)` gibt es nicht (mehr).
fn new_slot(project: &Project, choice: InsertChoice) -> Option<Option<Slot>> {
    match choice {
        InsertChoice::Effect(i) => Some(plugin_choice::choice(i).map(|c| c.slot())),
        InsertChoice::Copy(owner, slot) => Some(slot_of(project, owner, slot).map(copy_slot)),
        InsertChoice::Remove => None,
    }
}

/// Der Send Edit, der einen belegten Send mit `change` ändert. `None` bei freiem Platz, fehlender
/// Spur oder ohne Änderung.
fn change_send(
    project: &Project,
    track: TrackId,
    slot: usize,
    change: impl FnOnce(&mut rustdaw_model::Send),
) -> Option<MixerEdit> {
    let mut new = *project.track(track)?.sends.get(slot)?;
    new.target?;
    change(&mut new);
    Some(MixerEdit::Send(sends::change_send_edit(
        project, track, slot, new,
    )?))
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

    #[test]
    fn insert_events_become_the_song_page_edit_and_undo() {
        use crate::song::inserts::EFFECTS;
        use rustdaw_model::Slot;
        let mut p = drums();
        let set = MixerEvent::Insert {
            track: TrackId(0),
            slot: 2,
            choice: InsertChoice::Effect(1),
        };
        let edit = MixerEdit::from_event(&p, &set).expect("edit");
        let MixerEdit::Insert(inner) = &edit else {
            panic!("kein Insert Edit");
        };
        assert_eq!(inner.name, "Drums");
        edit.apply_project(&mut p);
        assert_eq!(
            p.track(TrackId(0)).expect("track").inserts[2],
            Slot::Plugin {
                name: EFFECTS[1].short.to_string(),
                bypass: false,
                external: None
            }
        );
        let remove = MixerEvent::Insert {
            track: TrackId(0),
            slot: 2,
            choice: InsertChoice::Remove,
        };
        let edit = MixerEdit::from_event(&p, &remove).expect("edit");
        edit.apply_project(&mut p);
        assert_eq!(p.track(TrackId(0)).expect("track").inserts[2], Slot::Empty);
    }

    #[test]
    fn opening_an_effect_window_is_no_edit() {
        let mut p = drums();
        p.tracks[0].inserts[0] = rustdaw_model::Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: None,
        };
        let event = MixerEvent::OpenEffect {
            track: TrackId(0),
            slot: 0,
        };
        assert_eq!(MixerEdit::from_event(&p, &event), None);
    }

    #[test]
    fn master_insert_and_bypass_events_become_master_slot_edits() {
        use rustdaw_model::Slot;
        let mut p = drums();
        let set = MixerEvent::MasterInsert {
            slot: 9,
            choice: InsertChoice::Effect(1),
        };
        let edit = MixerEdit::from_event(&p, &set).expect("edit");
        assert!(matches!(edit, MixerEdit::Master(_)));
        edit.apply_project(&mut p);
        assert_eq!(
            p.master_inserts[9],
            Slot::Plugin {
                name: crate::song::inserts::EFFECTS[1].short.into(),
                bypass: false,
                external: None
            }
        );
        let bypass = MixerEvent::MasterBypass { slot: 9 };
        MixerEdit::from_event(&p, &bypass)
            .expect("bypass")
            .apply_project(&mut p);
        assert!(matches!(
            p.master_inserts[9],
            Slot::Plugin { bypass: true, .. }
        ));
        let remove = MixerEvent::MasterInsert {
            slot: 9,
            choice: InsertChoice::Remove,
        };
        MixerEdit::from_event(&p, &remove)
            .expect("remove")
            .apply_project(&mut p);
        assert_eq!(p.master_inserts[9], Slot::Empty);
        // Die Spur bleibt unberührt, leere und fremde Plätze geben nichts.
        assert!(p.tracks[0].inserts.iter().all(|s| *s == Slot::Empty));
        assert_eq!(
            MixerEdit::from_event(&p, &MixerEvent::MasterBypass { slot: 9 }),
            None
        );
        assert_eq!(
            MixerEdit::from_event(&p, &MixerEvent::MasterBypass { slot: 10 }),
            None
        );
    }

    #[test]
    fn output_event_routes_the_track_and_rejects_bad_targets() {
        let mut p = drums_and_room();
        let event = MixerEvent::Output {
            track: TrackId(0),
            output: Some(TrackId(1)),
        };
        let edit = MixerEdit::from_event(&p, &event).expect("edit");
        assert!(matches!(edit, MixerEdit::Output(_)));
        edit.apply_project(&mut p);
        assert_eq!(p.tracks[0].output, Some(TrackId(1)));
        // Der Bus darf nicht in sich selbst, eine Audio Spur ist kein Ziel.
        for (track, output) in [
            (TrackId(1), Some(TrackId(1))),
            (TrackId(1), Some(TrackId(0))),
        ] {
            let event = MixerEvent::Output { track, output };
            assert_eq!(MixerEdit::from_event(&p, &event), None);
        }
    }

    #[test]
    fn impossible_insert_events_give_no_edit() {
        let p = drums();
        let cases = [
            (TrackId(9), 0, InsertChoice::Effect(0)),
            (TrackId(0), 10, InsertChoice::Effect(0)),
            (TrackId(0), 0, InsertChoice::Effect(99)),
            (TrackId(0), 0, InsertChoice::Remove),
        ];
        for (track, slot, choice) in cases {
            let event = MixerEvent::Insert {
                track,
                slot,
                choice,
            };
            assert_eq!(MixerEdit::from_event(&p, &event), None);
        }
    }

    fn two_tracks() -> Project {
        let mut p = drums();
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "Bass", Rgb(9, 9, 9), TrackKind::Audio));
        p
    }

    #[test]
    fn rename_event_becomes_the_song_page_rename_and_undoes() {
        let mut p = drums();
        let event = MixerEvent::Rename {
            track: TrackId(0),
            name: "  Kick ".into(),
        };
        let edit = MixerEdit::from_event(&p, &event).expect("edit");
        let MixerEdit::Rename(inner) = &edit else {
            panic!("kein Rename Edit");
        };
        assert_eq!((inner.from.as_str(), inner.to.as_str()), ("Drums", "Kick"));
        edit.apply_project(&mut p);
        assert_eq!(p.track(TrackId(0)).map(|t| t.name.as_str()), Some("Kick"));
        inner.revert_project(&mut p);
        assert_eq!(p.track(TrackId(0)).map(|t| t.name.as_str()), Some("Drums"));
    }

    #[test]
    fn empty_or_unchanged_rename_gives_no_edit() {
        let p = drums();
        for name in ["", "   ", "Drums", " Drums "] {
            let event = MixerEvent::Rename {
                track: TrackId(0),
                name: name.into(),
            };
            assert_eq!(MixerEdit::from_event(&p, &event), None, "{name:?}");
        }
        let event = MixerEvent::Rename {
            track: TrackId(9),
            name: "X".into(),
        };
        assert_eq!(MixerEdit::from_event(&p, &event), None);
    }

    #[test]
    fn taken_color_swaps_and_undoes() {
        let mut p = two_tracks();
        let event = MixerEvent::Color {
            track: TrackId(0),
            color: Rgb(9, 9, 9),
        };
        let edit = MixerEdit::from_event(&p, &event).expect("edit");
        let MixerEdit::Color(inner) = &edit else {
            panic!("kein Color Edit");
        };
        assert_eq!(inner.swapped_with, Some((TrackId(1), Rgb(9, 9, 9))));
        edit.apply_project(&mut p);
        assert_eq!(p.tracks[0].color, Rgb(9, 9, 9));
        assert_eq!(p.tracks[1].color, Rgb(1, 2, 3));
        inner.revert_project(&mut p);
        assert_eq!(p.tracks[0].color, Rgb(1, 2, 3));
        assert_eq!(p.tracks[1].color, Rgb(9, 9, 9));
    }

    /// Drums (Audio) und Room (Bus), Drums mit EQ auf Platz 0.
    fn drums_and_room() -> Project {
        let mut p = drums();
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "Room", Rgb(9, 9, 9), TrackKind::Bus));
        p.tracks[0].inserts[0] = rustdaw_model::Slot::Plugin {
            name: "EQ".into(),
            bypass: false,
            external: None,
        };
        p
    }

    #[test]
    fn bypass_event_toggles_the_slot_like_the_song_page() {
        use rustdaw_model::Slot;
        let mut p = drums_and_room();
        let event = MixerEvent::Bypass {
            track: TrackId(0),
            slot: 0,
        };
        let edit = MixerEdit::from_event(&p, &event).expect("edit");
        assert!(matches!(edit, MixerEdit::Insert(_)));
        edit.apply_project(&mut p);
        assert_eq!(
            p.tracks[0].inserts[0],
            Slot::Plugin {
                name: "EQ".into(),
                bypass: true,
                external: None
            }
        );
        // Ein leerer Platz hat keinen Bypass.
        let empty = MixerEvent::Bypass {
            track: TrackId(0),
            slot: 1,
        };
        assert_eq!(MixerEdit::from_event(&p, &empty), None);
    }

    #[test]
    fn add_send_takes_the_first_free_slot_and_undoes() {
        let mut p = drums_and_room();
        p.tracks[0].sends[0].target = Some(TrackId(1));
        let event = MixerEvent::AddSend {
            track: TrackId(0),
            target: TrackId(1),
        };
        let edit = MixerEdit::from_event(&p, &event).expect("edit");
        let MixerEdit::Send(inner) = &edit else {
            panic!("kein Send Edit");
        };
        assert_eq!(inner.slot, 1);
        edit.apply_project(&mut p);
        assert_eq!(p.tracks[0].sends[1].target, Some(TrackId(1)));
        assert_eq!(
            p.tracks[0].sends[1].level_db,
            crate::song::sends::NEW_SEND_LEVEL_DB
        );
        inner.revert_project(&mut p);
        assert_eq!(p.tracks[0].sends[1].target, None);
    }

    #[test]
    fn add_send_refuses_buses_non_bus_targets_and_full_tracks() {
        let mut p = drums_and_room();
        let bus_to_bus = MixerEvent::AddSend {
            track: TrackId(1),
            target: TrackId(1),
        };
        assert_eq!(MixerEdit::from_event(&p, &bus_to_bus), None);
        let to_audio = MixerEvent::AddSend {
            track: TrackId(0),
            target: TrackId(0),
        };
        assert_eq!(MixerEdit::from_event(&p, &to_audio), None);
        for s in &mut p.tracks[0].sends {
            s.target = Some(TrackId(1));
        }
        let full = MixerEvent::AddSend {
            track: TrackId(0),
            target: TrackId(1),
        };
        assert_eq!(MixerEdit::from_event(&p, &full), None);
    }

    #[test]
    fn send_level_steps_merge_and_remove_clears_the_slot() {
        let mut p = drums_and_room();
        p.tracks[0].sends[2].target = Some(TrackId(1));
        p.tracks[0].sends[2].level_db = -12.0;
        let step = |p: &Project, to: f32| {
            let event = MixerEvent::SendLevel {
                track: TrackId(0),
                slot: 2,
                to,
            };
            match MixerEdit::from_event(p, &event) {
                Some(MixerEdit::Send(e)) => e,
                other => panic!("kein Send Edit: {other:?}"),
            }
        };
        let mut first = step(&p, -11.5);
        first.apply_project(&mut p);
        let second = step(&p, -11.0);
        second.apply_project(&mut p);
        assert!(first.merge(&second), "ein Undo Schritt je Geste");
        assert_eq!(p.tracks[0].sends[2].level_db, -11.0);
        // Über +6 dB wird geklemmt, unverändert ergibt keinen Edit.
        assert_eq!(step(&p, 40.0).new.level_db, 6.0);
        let same = MixerEvent::SendLevel {
            track: TrackId(0),
            slot: 2,
            to: -11.0,
        };
        assert_eq!(MixerEdit::from_event(&p, &same), None);
        let remove = MixerEvent::RemoveSend {
            track: TrackId(0),
            slot: 2,
        };
        MixerEdit::from_event(&p, &remove)
            .expect("edit")
            .apply_project(&mut p);
        assert_eq!(p.tracks[0].sends[2].target, None);
        assert_eq!(MixerEdit::from_event(&p, &remove), None);
    }

    #[test]
    fn rec_arm_flag_becomes_a_flag_edit() {
        let mut p = drums();
        let event = MixerEvent::Flag {
            track: TrackId(0),
            flag: TrackFlag::RecArm,
            value: true,
        };
        MixerEdit::from_event(&p, &event)
            .expect("edit")
            .apply_project(&mut p);
        assert!(p.tracks[0].rec_arm);
    }

    #[test]
    fn move_insert_event_reorders_the_stack_and_undoes() {
        use rustdaw_model::Slot;
        let mut p = drums_and_room();
        p.tracks[0].inserts[1] = Slot::Plugin {
            name: "Comp".into(),
            bypass: false,
            external: None,
        };
        let event = MixerEvent::MoveInsert {
            owner: FxOwner::Track(TrackId(0)),
            from: 0,
            to: 1,
        };
        let edit = MixerEdit::from_event(&p, &event).expect("edit");
        let MixerEdit::Reorder(inner) = &edit else {
            panic!("kein Reorder Edit");
        };
        assert_eq!(inner.label(), "EQ in Drums verschieben");
        edit.apply_project(&mut p);
        let name = |p: &Project, i: usize| match &p.tracks[0].inserts[i] {
            Slot::Plugin { name, .. } => name.clone(),
            Slot::Empty => String::new(),
        };
        assert_eq!((name(&p, 0), name(&p, 1)), ("Comp".into(), "EQ".into()));
        inner.revert_project(&mut p);
        assert_eq!((name(&p, 0), name(&p, 1)), ("EQ".into(), "Comp".into()));
        let same = MixerEvent::MoveInsert {
            owner: FxOwner::Track(TrackId(0)),
            from: 1,
            to: 1,
        };
        assert_eq!(MixerEdit::from_event(&p, &same), None);
    }

    #[test]
    fn pre_post_event_becomes_a_send_edit_and_undoes() {
        let mut p = drums_and_room();
        p.tracks[0].sends[0].target = Some(TrackId(1));
        let event = MixerEvent::SendPrePost {
            track: TrackId(0),
            slot: 0,
            pre: true,
        };
        let edit = MixerEdit::from_event(&p, &event).expect("edit");
        let MixerEdit::Send(inner) = &edit else {
            panic!("kein Send Edit");
        };
        assert!(!inner.old.pre_fader && inner.new.pre_fader);
        assert_eq!(inner.new.level_db, inner.old.level_db);
        edit.apply_project(&mut p);
        assert!(p.tracks[0].sends[0].pre_fader);
        assert_eq!(MixerEdit::from_event(&p, &event), None, "schon Pre");
        inner.revert_project(&mut p);
        assert!(!p.tracks[0].sends[0].pre_fader);
        let empty = MixerEvent::SendPrePost {
            track: TrackId(0),
            slot: 4,
            pre: true,
        };
        assert_eq!(MixerEdit::from_event(&p, &empty), None, "freier Platz");
    }

    #[test]
    fn send_pan_and_mute_events_become_send_edits() {
        let mut p = drums_and_room();
        p.tracks[0].sends[1].target = Some(TrackId(1));
        let pan = MixerEvent::SendPan {
            track: TrackId(0),
            slot: 1,
            to: -3.0,
        };
        let edit = MixerEdit::from_event(&p, &pan).expect("edit");
        edit.apply_project(&mut p);
        assert_eq!(p.tracks[0].sends[1].pan, -1.0, "geklemmt");
        let mute = MixerEvent::SendMute {
            track: TrackId(0),
            slot: 1,
            mute: true,
        };
        MixerEdit::from_event(&p, &mute)
            .expect("edit")
            .apply_project(&mut p);
        assert!(p.tracks[0].sends[1].mute);
        let empty = MixerEvent::SendMute {
            track: TrackId(0),
            slot: 5,
            mute: true,
        };
        assert_eq!(MixerEdit::from_event(&p, &empty), None);
    }

    #[test]
    fn selecting_is_no_edit() {
        let event = MixerEvent::Select { track: TrackId(0) };
        assert_eq!(MixerEdit::from_event(&drums(), &event), None);
    }
}
