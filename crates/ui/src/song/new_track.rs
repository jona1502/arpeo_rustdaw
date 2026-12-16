//! Neue normale Spuren: Namen ("Spur 1", "MIDI 1") und der Edit, der die Spur anlegt.
//!
//! Send Spuren haben ihre eigene Namensgebung in [`crate::song::send_track`], hier laufen
//! alle drei Arten über [`new_track_edit`].

use rustdaw_model::{Project, Track, TrackKind};

use crate::history::AddTrackEdit;
use crate::song::colors::next_free_color;
use crate::song::send_track::{new_send_edit, next_send_name};
use crate::theme::Theme;

/// Der Name der nächsten Spur der Art `kind`: "Spur 1", "Spur 2", ... für Audio, "MIDI 1", ...
/// für MIDI, für Bus der nächste Send Name. Vergeben wird der erste Name, den keine Spur trägt,
/// nach einem Undo ist der Name der entfernten Spur also wieder frei.
pub fn next_track_name(project: &Project, kind: TrackKind) -> String {
    let prefix = match kind {
        TrackKind::Audio => "Spur",
        TrackKind::Midi => "MIDI",
        TrackKind::Bus => return next_send_name(project),
    };
    let free = |name: &String| !project.tracks.iter().any(|t| &t.name == name);
    // Höchstens so viele Namen sind belegt wie Spuren da sind, der Suchlauf endet also.
    (1..=project.tracks.len() + 1)
        .map(|n| format!("{prefix} {n}"))
        .find(free)
        .unwrap_or_else(|| prefix.to_string())
}

/// Baut den Edit für eine neue Spur der Art `kind`: Name aus [`next_track_name`], Farbe aus
/// [`next_free_color`], neue Kennung aus dem Projekt. Der Edit ist noch nicht angewendet.
/// Send Spuren (Art Bus) baut [`new_send_edit`].
pub fn new_track_edit(project: &mut Project, kind: TrackKind, theme: &Theme) -> AddTrackEdit {
    if kind == TrackKind::Bus {
        return new_send_edit(project, theme);
    }
    let name = next_track_name(project, kind);
    let color = next_free_color(project, &theme.track_palette);
    let id = project.next_track_id();
    AddTrackEdit {
        track: Track::new(id, name, color, kind),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use crate::song::track_list::list_tracks;
    use rustdaw_model::Rgb;

    fn add(project: &mut Project, kind: TrackKind) -> AddTrackEdit {
        let edit = new_track_edit(project, kind, &Theme::dark());
        edit.apply_project(project);
        edit
    }

    fn names(project: &Project) -> Vec<&str> {
        project.tracks.iter().map(|t| t.name.as_str()).collect()
    }

    #[test]
    fn audio_names_run_spur_1_2_3() {
        let mut p = Project::new("t");
        assert_eq!(next_track_name(&p, TrackKind::Audio), "Spur 1");
        for _ in 0..3 {
            add(&mut p, TrackKind::Audio);
        }
        assert_eq!(names(&p), ["Spur 1", "Spur 2", "Spur 3"]);
        assert_eq!(next_track_name(&p, TrackKind::Audio), "Spur 4");
    }

    #[test]
    fn midi_names_run_midi_1_2_and_count_apart_from_audio() {
        let mut p = Project::new("t");
        add(&mut p, TrackKind::Audio);
        add(&mut p, TrackKind::Midi);
        add(&mut p, TrackKind::Midi);
        add(&mut p, TrackKind::Audio);
        assert_eq!(names(&p), ["Spur 1", "MIDI 1", "MIDI 2", "Spur 2"]);
        assert_eq!(next_track_name(&p, TrackKind::Midi), "MIDI 3");
        assert_eq!(next_track_name(&p, TrackKind::Audio), "Spur 3");
    }

    #[test]
    fn bus_names_are_the_send_names() {
        let mut p = Project::new("t");
        assert_eq!(next_track_name(&p, TrackKind::Bus), "Send A");
        assert_eq!(add(&mut p, TrackKind::Bus).track.name, "Send A");
    }

    #[test]
    fn undo_frees_the_name_again_for_audio_and_midi() {
        let mut p = Project::new("t");
        add(&mut p, TrackKind::Audio);
        let second = add(&mut p, TrackKind::Audio);
        let midi = add(&mut p, TrackKind::Midi);
        midi.revert_project(&mut p);
        assert_eq!(next_track_name(&p, TrackKind::Midi), "MIDI 1");
        second.revert_project(&mut p);
        assert_eq!(next_track_name(&p, TrackKind::Audio), "Spur 2");
        let again = add(&mut p, TrackKind::Audio);
        assert_eq!(again.track.name, "Spur 2");
        // Die Kennung wird nicht wiederverwendet.
        assert_ne!(again.track.id, second.track.id);
    }

    #[test]
    fn a_gap_is_filled_first_and_foreign_names_block() {
        let mut p = Project::new("t");
        add(&mut p, TrackKind::Audio);
        let second = add(&mut p, TrackKind::Audio);
        add(&mut p, TrackKind::Audio);
        second.revert_project(&mut p);
        assert_eq!(next_track_name(&p, TrackKind::Audio), "Spur 2");
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "Spur 2", Rgb(1, 2, 3), TrackKind::Midi));
        assert_eq!(next_track_name(&p, TrackKind::Audio), "Spur 4");
    }

    #[test]
    fn a_new_track_has_its_kind_a_fresh_id_and_a_free_colour() {
        let mut p = Project::new("t");
        let first = add(&mut p, TrackKind::Audio).track;
        let second = add(&mut p, TrackKind::Midi).track;
        assert_eq!(first.kind, TrackKind::Audio);
        assert_eq!(second.kind, TrackKind::Midi);
        assert_ne!(first.id, second.id);
        assert_ne!(first.color, second.color);
        let palette = Theme::dark().track_palette;
        assert_eq!(first.color, Rgb(palette[0].r, palette[0].g, palette[0].b));
        assert!(first.clips.is_empty());
        assert!(!first.mute && !first.solo && !first.rec_arm);
    }

    #[test]
    fn creating_the_edit_does_not_touch_the_track_list() {
        let mut p = Project::new("t");
        let _ = new_track_edit(&mut p, TrackKind::Audio, &Theme::dark());
        assert!(p.tracks.is_empty());
    }

    #[test]
    fn new_normal_tracks_land_before_the_send_tracks() {
        let mut p = Project::new("t");
        add(&mut p, TrackKind::Bus);
        add(&mut p, TrackKind::Audio);
        add(&mut p, TrackKind::Bus);
        add(&mut p, TrackKind::Midi);
        // Auch die Liste des Projekts hält die normalen Spuren vorn, nicht erst die Ansicht.
        assert_eq!(names(&p), ["Spur 1", "MIDI 1", "Send A", "Send B"]);
        let listed: Vec<&str> = list_tracks(&p).map(|t| t.name.as_str()).collect();
        assert_eq!(listed, names(&p));
    }

    #[test]
    fn a_track_added_to_an_empty_project_is_the_first() {
        let mut p = Project::new("t");
        add(&mut p, TrackKind::Audio);
        assert_eq!(names(&p), ["Spur 1"]);
    }
}
