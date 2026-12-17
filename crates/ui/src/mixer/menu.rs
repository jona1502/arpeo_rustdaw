//! Kontextmenü eines Kanalzugs ohne gpui: Einträge je Art des Zugs, Beschriftung und die
//! Ereignisse, die ein Eintrag auslöst.

use rustdaw_model::{Project, Rgb, Track, TrackId};

use super::view::MixerEvent;
use super::{FADER_RESET_DB, PAN_RESET};
use crate::history::TrackFlag;
use crate::song::colors::set_color_edit;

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
    /// Spur duplizieren, nur im Vollbild Mixer.
    Duplicate,
    /// Spur löschen, nur im Vollbild Mixer.
    Delete,
}

/// Die Einträge des Menüs in Anzeigereihenfolge. Der Master hat keine.
pub fn strip_menu(kind: StripKind) -> &'static [StripAction] {
    match kind {
        StripKind::Track => &[
            StripAction::Rename,
            StripAction::Colors,
            StripAction::ToggleMute,
            StripAction::ToggleSolo,
            StripAction::ResetFader,
            StripAction::ResetPan,
        ],
        StripKind::Master => &[],
    }
}

/// Die Einträge des Menüs im Vollbild Mixer, dieselben Spur Befehle wie in der Spurliste. Der
/// Master hat keine.
pub fn full_strip_menu(kind: StripKind) -> &'static [StripAction] {
    match kind {
        StripKind::Track => &[
            StripAction::Rename,
            StripAction::Colors,
            StripAction::Duplicate,
            StripAction::Delete,
        ],
        StripKind::Master => &[],
    }
}

/// Beschriftung eines Eintrags. Mute und Solo bekommen ein Häkchen, solange sie an sind.
pub fn action_label(action: StripAction, track: &Track) -> String {
    let checked = |on: bool, text: &str| {
        if on {
            format!("\u{2713} {text}")
        } else {
            text.to_string()
        }
    };
    match action {
        StripAction::Rename => "Umbenennen".to_string(),
        StripAction::Colors => "Farbe".to_string(),
        StripAction::ToggleMute => checked(track.mute, "Stumm"),
        StripAction::ToggleSolo => checked(track.solo, "Solo"),
        StripAction::ResetFader => "Fader zurücksetzen".to_string(),
        StripAction::ResetPan => "Pan zurücksetzen".to_string(),
        StripAction::Duplicate => "Duplizieren".to_string(),
        StripAction::Delete => "Löschen".to_string(),
    }
}

/// Das Ereignis zu einem Eintrag. `None` für Umbenennen und Farbe (die öffnen nur Oberfläche)
/// und für ein Zurücksetzen, das nichts ändern würde.
pub fn action_event(track: &Track, action: StripAction) -> Option<MixerEvent> {
    let id = track.id;
    match action {
        StripAction::Rename | StripAction::Colors => None,
        StripAction::ToggleMute => Some(MixerEvent::Flag {
            track: id,
            flag: TrackFlag::Mute,
            value: !track.mute,
        }),
        StripAction::ToggleSolo => Some(MixerEvent::Flag {
            track: id,
            flag: TrackFlag::Solo,
            value: !track.solo,
        }),
        StripAction::ResetFader => {
            (track.volume_db != FADER_RESET_DB).then_some(MixerEvent::Volume {
                track: id,
                from: track.volume_db,
                to: FADER_RESET_DB,
            })
        }
        StripAction::Duplicate => Some(MixerEvent::Duplicate { track: id }),
        StripAction::Delete => Some(MixerEvent::Delete { track: id }),
        StripAction::ResetPan => (track.pan != PAN_RESET).then_some(MixerEvent::Pan {
            track: id,
            from: track.pan,
            to: PAN_RESET,
        }),
    }
}

/// Das Ereignis für eine gewählte Palettenfarbe. `None`, wenn es die Spur nicht gibt oder sie
/// die Farbe schon trägt.
pub fn color_event(project: &Project, track: TrackId, color: Rgb) -> Option<MixerEvent> {
    set_color_edit(project, track, color)?;
    Some(MixerEvent::Color { track, color })
}

/// Der Name im Kopf des Kanalzugs. Der Master heißt immer "Master".
pub fn strip_title(kind: StripKind, track: Option<&Track>) -> String {
    match kind {
        StripKind::Master => "Master".to_string(),
        StripKind::Track => track.map_or(String::new(), |t| t.name.clone()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::TrackKind;

    fn track() -> Track {
        Track::new(TrackId(0), "Drums", Rgb(1, 2, 3), TrackKind::Audio)
    }

    #[test]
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
    fn full_menu_lists_rename_color_duplicate_delete_and_none_for_master() {
        assert_eq!(
            full_strip_menu(StripKind::Track),
            [
                StripAction::Rename,
                StripAction::Colors,
                StripAction::Duplicate,
                StripAction::Delete,
            ]
        );
        assert!(full_strip_menu(StripKind::Master).is_empty());
    }

    #[test]
    fn duplicate_and_delete_are_labelled_and_emit_their_events() {
        let t = track();
        assert_eq!(action_label(StripAction::Duplicate, &t), "Duplizieren");
        assert_eq!(action_label(StripAction::Delete, &t), "Löschen");
        assert_eq!(
            action_event(&t, StripAction::Duplicate),
            Some(MixerEvent::Duplicate { track: TrackId(0) })
        );
        assert_eq!(
            action_event(&t, StripAction::Delete),
            Some(MixerEvent::Delete { track: TrackId(0) })
        );
    }

    #[test]
    fn master_has_no_menu_and_a_fixed_title() {
        assert!(strip_menu(StripKind::Master).is_empty());
        assert_eq!(strip_title(StripKind::Master, None), "Master");
        assert_eq!(strip_title(StripKind::Master, Some(&track())), "Master");
        assert_eq!(strip_title(StripKind::Track, Some(&track())), "Drums");
        assert_eq!(strip_title(StripKind::Track, None), "");
    }

    #[test]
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
    fn rename_and_colors_open_ui_only() {
        let t = track();
        assert_eq!(action_event(&t, StripAction::Rename), None);
        assert_eq!(action_event(&t, StripAction::Colors), None);
    }

    #[test]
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
