//! Kontextmenü eines Kanalzugs ohne gpui: Einträge je Art des Zugs, Beschriftung und die
//! Ereignisse, die ein Eintrag auslöst.

use rustdaw_model::{Project, Rgb, Track, TrackId};

use super::view::MixerEvent;

/// Die Art eines Kanalzugs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripKind {
    /// Der Zug einer Spur.
    Track,
    /// Der Master: kein Umbenennen, keine Farbe, kein Menü.
    Master,
}

/// Ein Eintrag im Kontextmenü eines Kanalzugs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StripAction {
    /// Name am Ort ändern.
    Rename,
    /// Farbauswahl öffnen.
    Colors,
    /// Mute umlegen.
    ToggleMute,
    /// Solo umlegen.
    ToggleSolo,
    /// Fader auf 0 dB.
    ResetFader,
    /// Pan in die Mitte.
    ResetPan,
}

/// Die Einträge des Menüs in Anzeigereihenfolge. Der Master hat keine.
pub fn strip_menu(kind: StripKind) -> &'static [StripAction] {
    let _ = kind;
    &[]
}

/// Beschriftung eines Eintrags. Mute und Solo bekommen ein Häkchen, solange sie an sind.
pub fn action_label(action: StripAction, track: &Track) -> String {
    let _ = (action, track);
    String::new()
}

/// Das Ereignis zu einem Eintrag. `None` für Umbenennen und Farbe (die öffnen nur Oberfläche)
/// und für ein Zurücksetzen, das nichts ändern würde.
pub fn action_event(track: &Track, action: StripAction) -> Option<MixerEvent> {
    let _ = (track, action);
    None
}

/// Das Ereignis für eine gewählte Palettenfarbe. `None`, wenn es die Spur nicht gibt oder sie
/// die Farbe schon trägt.
pub fn color_event(project: &Project, track: TrackId, color: Rgb) -> Option<MixerEvent> {
    let _ = (project, track, color);
    None
}

/// Der Name im Kopf des Kanalzugs. Der Master heißt immer "Master".
pub fn strip_title(kind: StripKind, track: Option<&Track>) -> String {
    let _ = (kind, track);
    String::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::TrackFlag;
    use rustdaw_model::TrackKind;

    fn track() -> Track {
        Track::new(TrackId(0), "Drums", Rgb(1, 2, 3), TrackKind::Audio)
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn track_menu_lists_all_actions_in_order() {
        assert_eq!(
            strip_menu(StripKind::Track),
            [
                StripAction::Rename,
                StripAction::Colors,
                StripAction::ToggleMute,
                StripAction::ToggleSolo,
                StripAction::ResetFader,
                StripAction::ResetPan,
            ]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn master_has_no_menu_and_a_fixed_title() {
        assert!(strip_menu(StripKind::Master).is_empty());
        assert_eq!(strip_title(StripKind::Master, None), "Master");
        assert_eq!(strip_title(StripKind::Master, Some(&track())), "Master");
        assert_eq!(strip_title(StripKind::Track, Some(&track())), "Drums");
        assert_eq!(strip_title(StripKind::Track, None), "");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn labels_are_german_and_flags_show_a_check() {
        let mut t = track();
        assert_eq!(action_label(StripAction::Rename, &t), "Umbenennen");
        assert_eq!(action_label(StripAction::Colors, &t), "Farbe");
        assert_eq!(action_label(StripAction::ToggleMute, &t), "Stumm");
        assert_eq!(action_label(StripAction::ToggleSolo, &t), "Solo");
        assert_eq!(
            action_label(StripAction::ResetFader, &t),
            "Fader zurücksetzen"
        );
        assert_eq!(action_label(StripAction::ResetPan, &t), "Pan zurücksetzen");
        t.mute = true;
        t.solo = true;
        assert_eq!(action_label(StripAction::ToggleMute, &t), "\u{2713} Stumm");
        assert_eq!(action_label(StripAction::ToggleSolo, &t), "\u{2713} Solo");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn flag_actions_toggle_the_current_value() {
        let mut t = track();
        assert_eq!(
            action_event(&t, StripAction::ToggleMute),
            Some(MixerEvent::Flag {
                track: TrackId(0),
                flag: TrackFlag::Mute,
                value: true
            })
        );
        t.solo = true;
        assert_eq!(
            action_event(&t, StripAction::ToggleSolo),
            Some(MixerEvent::Flag {
                track: TrackId(0),
                flag: TrackFlag::Solo,
                value: false
            })
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn resets_go_to_unity_and_center_or_do_nothing() {
        let mut t = track();
        assert_eq!(action_event(&t, StripAction::ResetFader), None);
        assert_eq!(action_event(&t, StripAction::ResetPan), None);
        t.volume_db = -9.0;
        t.pan = 0.4;
        assert_eq!(
            action_event(&t, StripAction::ResetFader),
            Some(MixerEvent::Volume {
                track: TrackId(0),
                from: -9.0,
                to: 0.0
            })
        );
        assert_eq!(
            action_event(&t, StripAction::ResetPan),
            Some(MixerEvent::Pan {
                track: TrackId(0),
                from: 0.4,
                to: 0.0
            })
        );
        t.volume_db = f32::NEG_INFINITY;
        assert!(action_event(&t, StripAction::ResetFader).is_some());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn rename_and_colors_open_ui_only() {
        let t = track();
        assert_eq!(action_event(&t, StripAction::Rename), None);
        assert_eq!(action_event(&t, StripAction::Colors), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn color_event_skips_the_current_color_and_missing_tracks() {
        let mut p = Project::new("T");
        p.tracks.push(track());
        assert_eq!(color_event(&p, TrackId(0), Rgb(1, 2, 3)), None);
        assert_eq!(color_event(&p, TrackId(9), Rgb(9, 9, 9)), None);
        assert_eq!(
            color_event(&p, TrackId(0), Rgb(9, 9, 9)),
            Some(MixerEvent::Color {
                track: TrackId(0),
                color: Rgb(9, 9, 9)
            })
        );
    }
}
