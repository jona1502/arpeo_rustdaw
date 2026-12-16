//! Send Spuren: Namen, Farben und die Edits, die eine neue Bus Spur anlegen.

use rustdaw_model::{Project, Rgb, Track, TrackKind};

use crate::history::AddTrackEdit;
use crate::theme::Theme;

/// Buchstaben der ersten 26 Send Spuren.
const LETTERS: [char; 26] = [
    'A', 'B', 'C', 'D', 'E', 'F', 'G', 'H', 'I', 'J', 'K', 'L', 'M', 'N', 'O', 'P', 'Q', 'R', 'S',
    'T', 'U', 'V', 'W', 'X', 'Y', 'Z',
];

/// Der Name der nächsten Send Spur: "Send A", "Send B", und so weiter bis "Send Z", danach
/// "Send 27", "Send 28". Vergeben wird der erste Name, den keine Spur trägt. Nach einem Undo
/// ist der Name der entfernten Spur also wieder frei.
pub fn next_send_name(project: &Project) -> String {
    let free = |name: &String| !project.tracks.iter().any(|t| &t.name == name);
    // Höchstens so viele Namen sind belegt wie Spuren da sind, der Suchlauf endet also.
    (0..=project.tracks.len())
        .map(|n| match LETTERS.get(n) {
            Some(letter) => format!("Send {letter}"),
            None => format!("Send {}", n + 1),
        })
        .find(free)
        .unwrap_or_else(|| "Send".to_string())
}

/// Baut den Edit für eine neue Send Spur: Art Bus, Name aus [`next_send_name`], Farbe reihum
/// aus der Palette des Themes (nach Zahl der vorhandenen Bus Spuren), neue Kennung aus dem
/// Projekt. Der Edit ist noch nicht angewendet.
pub fn new_send_edit(project: &mut Project, theme: &Theme) -> AddTrackEdit {
    let name = next_send_name(project);
    let buses = project
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Bus)
        .count();
    let palette = theme.track_palette;
    // Die Palette hat feste Länge ungleich null, der Rest liegt immer im Bereich.
    let color = palette
        .get(buses % palette.len())
        .map_or(Rgb(0, 0, 0), |c| Rgb(c.r, c.g, c.b));
    let id = project.next_track_id();
    AddTrackEdit {
        track: Track::new(id, name, color, TrackKind::Bus),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::Edit;
    use rustdaw_model::{Slot, TrackId};

    fn add(project: &mut Project) -> AddTrackEdit {
        let edit = new_send_edit(project, &Theme::dark());
        edit.apply_project(project);
        edit
    }

    fn names(project: &Project) -> Vec<&str> {
        project.tracks.iter().map(|t| t.name.as_str()).collect()
    }

    #[test]
    fn names_run_a_b_c() {
        let mut p = Project::new("t");
        assert_eq!(next_send_name(&p), "Send A");
        for _ in 0..3 {
            add(&mut p);
        }
        assert_eq!(names(&p), ["Send A", "Send B", "Send C"]);
        assert_eq!(next_send_name(&p), "Send D");
    }

    #[test]
    fn undo_frees_the_name_again() {
        let mut p = Project::new("t");
        add(&mut p);
        let b = add(&mut p);
        let c = add(&mut p);
        c.revert_project(&mut p);
        assert_eq!(next_send_name(&p), "Send C");
        b.revert_project(&mut p);
        // A bleibt, B ist frei, C war schon weg.
        assert_eq!(next_send_name(&p), "Send B");
        let again = add(&mut p);
        assert_eq!(again.track.name, "Send B");
        // Die Kennung wird nicht wiederverwendet.
        assert_ne!(again.track.id, b.track.id);
    }

    #[test]
    fn a_gap_in_the_middle_is_filled_first() {
        let mut p = Project::new("t");
        add(&mut p);
        let b = add(&mut p);
        add(&mut p);
        b.revert_project(&mut p);
        assert_eq!(next_send_name(&p), "Send B");
    }

    #[test]
    fn any_track_with_the_name_blocks_it() {
        let mut p = Project::new("t");
        let id = p.next_track_id();
        p.tracks
            .push(Track::new(id, "Send A", Rgb(0, 0, 0), TrackKind::Audio));
        assert_eq!(next_send_name(&p), "Send B");
    }

    #[test]
    fn after_z_the_names_count_numbers() {
        let mut p = Project::new("t");
        for _ in 0..26 {
            add(&mut p);
        }
        assert_eq!(names(&p).last().copied(), Some("Send Z"));
        assert_eq!(next_send_name(&p), "Send 27");
        add(&mut p);
        assert_eq!(next_send_name(&p), "Send 28");
    }

    #[test]
    fn new_send_is_an_empty_bus_with_a_fresh_id() {
        let mut p = Project::new("t");
        let first = add(&mut p).track;
        let second = add(&mut p).track;
        assert_eq!(first.kind, TrackKind::Bus);
        assert_ne!(first.id, second.id);
        assert!(first.clips.is_empty());
        assert!(!first.mute && !first.solo && !first.rec_arm);
        assert!(first.inserts.iter().all(|s| *s == Slot::Empty));
        assert!(first.sends.iter().all(|s| s.target.is_none()));
        assert_eq!(
            p.track(TrackId(first.id.0)).map(|t| &t.name),
            Some(&first.name)
        );
    }

    #[test]
    fn colors_cycle_through_the_palette_by_bus_count() {
        let palette = Theme::dark().track_palette;
        let mut p = Project::new("t");
        let colors: Vec<Rgb> = (0..9).map(|_| add(&mut p).track.color).collect();
        for (i, c) in colors.iter().enumerate() {
            let want = palette[i % palette.len()];
            assert_eq!(*c, Rgb(want.r, want.g, want.b), "{i}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_send_takes_the_first_colour_no_other_track_uses() {
        let palette = Theme::dark().track_palette;
        let c = |i: usize| Rgb(palette[i].r, palette[i].g, palette[i].b);
        let mut p = Project::new("t");
        for i in [0, 1] {
            let id = p.next_track_id();
            p.tracks
                .push(Track::new(id, format!("N{i}"), c(i), TrackKind::Audio));
        }
        assert_eq!(add(&mut p).track.color, c(2));
        assert_eq!(add(&mut p).track.color, c(3));
    }

    #[test]
    fn creating_the_edit_does_not_touch_the_track_list() {
        let mut p = Project::new("t");
        let _ = new_send_edit(&mut p, &Theme::dark());
        assert!(p.tracks.is_empty());
    }
}
