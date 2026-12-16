//! Sends bedienen: Send anlegen, ändern und entfernen als Projekt Edits, die Auswahl der
//! Ziele und die Lage des Send Fensters.
//!
//! Reine Logik ohne gpui. Die Ansicht (Menü, Send Fenster, Klickziele) liegt in
//! `send_overlay.rs` und in der Spurliste. Es geht nur um Projektdaten, die Engine
//! bekommt keine Sends (Spur A).

use rustdaw_model::{Project, Send, Track, TrackId, TrackKind};

use crate::history::{AddTrackEdit, Edit};
use crate::popup::send::SendTarget;
use crate::song::track_list::SlotWindow;
use crate::theme::Theme;

/// Pegel eines neu angelegten Sends in dB.
pub const NEW_SEND_LEVEL_DB: f32 = -12.0;

/// Abstand zwischen Chip und Fenster beziehungsweise Menü in Pixeln.
pub const OVERLAY_GAP: f32 = 4.0;

/// Mindestabstand von Fenster und Menü zum Rand des Programmfensters in Pixeln.
pub const WINDOW_MARGIN: f32 = 8.0;

/// Ein Rechteck in Fensterkoordinaten, etwa die Bounds eines Chips.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    /// Linke Kante.
    pub x: f32,
    /// Obere Kante.
    pub y: f32,
    /// Breite.
    pub w: f32,
    /// Höhe.
    pub h: f32,
}

/// Der Buchstabe eines Send Platzes: 0 ist A, 9 ist J, darüber hinaus `?`.
pub fn slot_letter(slot: usize) -> char {
    let _ = slot;
    '-'
}

/// Ob die Spur Sends haben darf. Send Spuren (Bus) haben in v1 keine, damit keine Schleifen
/// entstehen.
pub fn can_have_sends(track: &Track) -> bool {
    let _ = (track, TrackKind::Bus);
    true
}

/// Alle möglichen Ziele eines Sends: die Send Spuren (Bus) in der Reihenfolge der Projektliste.
pub fn send_targets(project: &Project) -> Vec<SendTarget> {
    let _ = project;
    Vec::new()
}

/// Ein frisch angelegter Send auf `target`.
pub fn new_send(target: TrackId) -> Send {
    let _ = target;
    Send::default()
}

/// Der `n`te freie Send Platz (ab 0) im Fenster, als Platz der ganzen Spur (0 bis 9).
pub fn nth_free_slot(track: &Track, window: SlotWindow, n: usize) -> Option<usize> {
    let _ = (track, window, n);
    None
}

/// Setzt den Send auf einem Platz einer Spur von `old` auf `new`. Anlegen, Ändern und
/// Entfernen sind derselbe Edit, ein entfernter Send ist [`Send::default`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SetSendEdit {
    /// Die Spur, die den Send hat.
    pub track: TrackId,
    /// Platz des Sends, 0 bis 9.
    pub slot: usize,
    /// Der Send vor der Änderung.
    pub old: Send,
    /// Der Send nach der Änderung.
    pub new: Send,
}

impl Edit for SetSendEdit {
    fn apply(&self, _out: &mut crate::history::Commands) {}

    fn revert(&self, _out: &mut crate::history::Commands) {}

    fn label(&self) -> String {
        String::new()
    }
}

/// Legt eine neue Send Spur an und setzt sofort einen Send darauf, als ein Undo Schritt.
#[derive(Clone, Debug, PartialEq)]
pub struct AddSendTrackEdit {
    /// Die neue Send Spur.
    pub add: AddTrackEdit,
    /// Der Send auf diese Spur.
    pub send: SetSendEdit,
}

impl Edit for AddSendTrackEdit {
    fn apply(&self, _out: &mut crate::history::Commands) {}

    fn revert(&self, _out: &mut crate::history::Commands) {}

    fn label(&self) -> String {
        String::new()
    }
}

/// Der Edit, der auf dem freien Platz `slot` der Spur einen Send auf `target` anlegt.
/// `None`, wenn es die Spur nicht gibt, sie eine Send Spur ist, der Platz außerhalb liegt
/// oder belegt ist, oder `target` keine Send Spur ist.
pub fn add_send_edit(
    project: &Project,
    track: TrackId,
    slot: usize,
    target: TrackId,
) -> Option<SetSendEdit> {
    let _ = (project, track, slot, target);
    None
}

/// Der Edit, der eine neue Send Spur anlegt und auf dem freien Platz `slot` der Spur sofort
/// einen Send darauf setzt. Wie [`crate::song::send_track::new_send_edit`] vergibt er die
/// Kennung der neuen Spur im Projekt, ist aber noch nicht angewendet. `None` unter den
/// Bedingungen von [`add_send_edit`].
pub fn add_send_with_new_track_edit(
    project: &mut Project,
    theme: &Theme,
    track: TrackId,
    slot: usize,
) -> Option<AddSendTrackEdit> {
    let _ = (project, theme, track, slot);
    None
}

/// Der Edit, der den Send auf `slot` durch `new` ersetzt. `None` bei fehlender Spur, Send
/// Spur, Platz außerhalb, unverändertem Send oder wenn `new` auf eine Spur zeigt, die keine
/// Send Spur ist.
pub fn change_send_edit(
    project: &Project,
    track: TrackId,
    slot: usize,
    new: Send,
) -> Option<SetSendEdit> {
    let _ = (project, track, slot, new);
    None
}

/// Der Edit, der den Send auf `slot` entfernt. `None`, wenn dort keiner liegt.
pub fn remove_send_edit(project: &Project, track: TrackId, slot: usize) -> Option<SetSendEdit> {
    let _ = (project, track, slot);
    None
}

/// Ein Eintrag der kleinen Menüs an den Send Feldern.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuEntry {
    /// Einen Send auf diese Send Spur anlegen.
    Target(SendTarget),
    /// Eine neue Send Spur anlegen und den Send darauf setzen.
    NewSendTrack,
    /// Den Send entfernen.
    Remove,
}

impl MenuEntry {
    /// Beschriftung des Eintrags.
    pub fn label(&self) -> String {
        String::new()
    }
}

/// Einträge des Menüs hinter einem "+": die Send Spuren, ohne Send Spur nur "Neue Send Spur".
/// Leer für eine Spur, die keine Sends haben darf.
pub fn add_menu_entries(project: &Project, track: TrackId) -> Vec<MenuEntry> {
    let _ = (project, track);
    Vec::new()
}

/// Einträge des Menüs eines Send Chips: Entfernen.
pub fn chip_menu_entries() -> Vec<MenuEntry> {
    Vec::new()
}

/// Linke obere Ecke eines Fensters der Größe `size` unter `anchor`, im Fenster der Größe
/// `window` gehalten.
pub fn popup_position(anchor: Rect, size: (f32, f32), window: (f32, f32)) -> (f32, f32) {
    let _ = (anchor, size, window);
    (0.0, 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use crate::song::send_track::new_send_edit;
    use crate::song::track_list::send_chips;
    use rustdaw_model::{Rgb, SEND_SLOTS};
    use std::time::{Duration, Instant};

    fn theme() -> Theme {
        Theme::dark()
    }

    /// Projekt mit zwei normalen Spuren (Drums, Bass) und `buses` Send Spuren.
    fn project(buses: usize) -> Project {
        let mut p = Project::new("t");
        for name in ["Drums", "Bass"] {
            let id = p.next_track_id();
            p.tracks
                .push(Track::new(id, name, Rgb(1, 2, 3), TrackKind::Audio));
        }
        for _ in 0..buses {
            let edit = new_send_edit(&mut p, &theme());
            edit.apply_project(&mut p);
        }
        p
    }

    fn id_of(p: &Project, name: &str) -> TrackId {
        match p.tracks.iter().find(|t| t.name == name) {
            Some(t) => t.id,
            None => panic!("{name} fehlt"),
        }
    }

    fn send_of(p: &Project, track: &str, slot: usize) -> Send {
        match p.track(id_of(p, track)) {
            Some(t) => t.sends[slot],
            None => panic!("{track} fehlt"),
        }
    }

    fn level_send(target: TrackId, level_db: f32) -> Send {
        Send {
            target: Some(target),
            level_db,
            ..Send::default()
        }
    }

    fn set(track: TrackId, slot: usize, old: Send, new: Send) -> SetSendEdit {
        SetSendEdit {
            track,
            slot,
            old,
            new,
        }
    }

    // ---- Grundlagen ----

    #[test]
    #[ignore = "implemented in next commit"]
    fn slot_letters_run_a_to_j_then_question_mark() {
        assert_eq!(slot_letter(0), 'A');
        assert_eq!(slot_letter(9), 'J');
        assert_eq!(slot_letter(10), '?');
        assert_eq!(slot_letter(usize::MAX), '?');
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn send_tracks_have_no_sends() {
        let p = project(1);
        assert!(can_have_sends(&p.tracks[0]));
        assert!(!can_have_sends(&p.tracks[2]));
        let bus = id_of(&p, "Send A");
        let drums = id_of(&p, "Drums");
        // Weder anlegen noch ändern noch das Menü gehen auf einer Send Spur.
        assert_eq!(add_send_edit(&p, bus, 0, bus), None);
        assert_eq!(change_send_edit(&p, bus, 0, level_send(bus, -6.0)), None);
        assert!(add_menu_entries(&p, bus).is_empty());
        assert!(!add_menu_entries(&p, drums).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn targets_are_all_send_tracks_in_project_order() {
        let p = project(3);
        let names: Vec<String> = send_targets(&p).into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["Send A", "Send B", "Send C"]);
        let ids: Vec<TrackId> = send_targets(&p).into_iter().map(|t| t.id).collect();
        assert_eq!(ids[0], id_of(&p, "Send A"));
        assert!(send_targets(&project(0)).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_new_send_is_post_fader_at_minus_12_db() {
        let s = new_send(TrackId(7));
        assert_eq!(s.target, Some(TrackId(7)));
        assert_eq!(s.level_db, NEW_SEND_LEVEL_DB);
        assert_eq!(NEW_SEND_LEVEL_DB, -12.0);
        assert!(!s.pre_fader);
        assert!(!s.mute);
        assert_eq!(s.pan, 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn nth_free_slot_counts_free_slots_inside_the_window() {
        let mut t = Track::new(TrackId(0), "T", Rgb(0, 0, 0), TrackKind::Audio);
        t.sends[0].target = Some(TrackId(1));
        t.sends[2].target = Some(TrackId(1));
        assert_eq!(nth_free_slot(&t, SlotWindow::AE, 0), Some(1));
        assert_eq!(nth_free_slot(&t, SlotWindow::AE, 1), Some(3));
        assert_eq!(nth_free_slot(&t, SlotWindow::AE, 2), Some(4));
        assert_eq!(nth_free_slot(&t, SlotWindow::AE, 3), None);
        assert_eq!(nth_free_slot(&t, SlotWindow::FJ, 0), Some(5));
        assert_eq!(nth_free_slot(&t, SlotWindow::FJ, 4), Some(9));
        assert_eq!(nth_free_slot(&t, SlotWindow::FJ, 5), None);
    }

    // ---- Send anlegen ----

    #[test]
    #[ignore = "implemented in next commit"]
    fn add_send_edit_sets_a_new_send_on_a_free_slot() {
        let p = project(2);
        let (drums, room) = (id_of(&p, "Drums"), id_of(&p, "Send B"));
        let edit = add_send_edit(&p, drums, 3, room);
        assert_eq!(edit, Some(set(drums, 3, Send::default(), new_send(room))));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn add_send_edit_refuses_what_makes_no_sense() {
        let mut p = project(1);
        let (drums, bass, bus) = (id_of(&p, "Drums"), id_of(&p, "Bass"), id_of(&p, "Send A"));
        // Fehlende Spur, Platz außerhalb, Ziel fehlt, Ziel ist keine Send Spur.
        assert_eq!(add_send_edit(&p, TrackId(999), 0, bus), None);
        assert_eq!(add_send_edit(&p, drums, SEND_SLOTS, bus), None);
        assert_eq!(add_send_edit(&p, drums, 0, TrackId(999)), None);
        assert_eq!(add_send_edit(&p, drums, 0, bass), None);
        // Belegter Platz.
        if let Some(t) = p.track_mut(drums) {
            t.sends[0] = new_send(bus);
        }
        assert_eq!(add_send_edit(&p, drums, 0, bus), None);
        assert!(add_send_edit(&p, drums, 1, bus).is_some());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn set_send_edit_applies_and_reverts_on_the_project() {
        let mut p = project(1);
        let (drums, bus) = (id_of(&p, "Drums"), id_of(&p, "Send A"));
        let Some(edit) = add_send_edit(&p, drums, 0, bus) else {
            panic!("kein Edit")
        };
        edit.apply_project(&mut p);
        assert_eq!(send_of(&p, "Drums", 0), new_send(bus));
        edit.revert_project(&mut p);
        assert_eq!(send_of(&p, "Drums", 0), Send::default());
        edit.apply_project(&mut p);
        assert_eq!(send_of(&p, "Drums", 0), new_send(bus));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn set_send_edit_on_a_missing_track_or_slot_does_nothing() {
        let mut p = project(1);
        let before = p.clone();
        let s = new_send(id_of(&p, "Send A"));
        set(TrackId(999), 0, Send::default(), s).apply_project(&mut p);
        set(id_of(&p, "Drums"), SEND_SLOTS, Send::default(), s).apply_project(&mut p);
        set(TrackId(999), 0, Send::default(), s).revert_project(&mut p);
        assert_eq!(p, before);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn set_send_edit_makes_no_engine_commands() {
        let e = set(TrackId(0), 0, Send::default(), new_send(TrackId(1)));
        let mut out = Vec::new();
        e.apply(&mut out);
        e.revert(&mut out);
        assert!(out.is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn labels_name_the_slot_and_the_action() {
        let s = new_send(TrackId(1));
        let id = TrackId(0);
        assert_eq!(set(id, 0, Send::default(), s).label(), "Send A anlegen");
        assert_eq!(set(id, 2, s, Send::default()).label(), "Send C entfernen");
        let louder = Send {
            level_db: -6.0,
            ..s
        };
        assert_eq!(set(id, 1, s, louder).label(), "Send B ändern");
    }

    // ---- Neue Send Spur plus Send ----

    #[test]
    #[ignore = "implemented in next commit"]
    fn new_send_track_and_send_are_one_edit() {
        let mut p = project(0);
        let drums = id_of(&p, "Drums");
        let Some(edit) = add_send_with_new_track_edit(&mut p, &theme(), drums, 0) else {
            panic!("kein Edit")
        };
        // Der Edit ist noch nicht angewendet.
        assert_eq!(p.tracks.len(), 2);
        assert_eq!(edit.add.track.name, "Send A");
        assert_eq!(edit.add.track.kind, TrackKind::Bus);
        assert_eq!(edit.send.new, new_send(edit.add.track.id));
        assert_eq!(edit.send.old, Send::default());
        let before = p.clone();
        edit.apply_project(&mut p);
        assert_eq!(p.tracks.len(), 3);
        assert_eq!(send_of(&p, "Drums", 0), new_send(edit.add.track.id));
        edit.revert_project(&mut p);
        assert_eq!(p.tracks, before.tracks);
        edit.apply_project(&mut p);
        assert_eq!(send_of(&p, "Drums", 0).target, Some(edit.add.track.id));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn new_send_track_and_send_undo_in_one_step() {
        let mut p = project(0);
        let drums = id_of(&p, "Drums");
        let before = p.tracks.clone();
        let Some(edit) = add_send_with_new_track_edit(&mut p, &theme(), drums, 4) else {
            panic!("kein Edit")
        };
        edit.apply_project(&mut p);
        let mut h = History::new();
        h.push(edit);
        assert_eq!(h.undo_len(), 1);
        assert_eq!(
            h.undo_label().as_deref(),
            Some("Send Spur Send A und Send E anlegen")
        );
        h.undo_in(&mut p);
        assert_eq!(p.tracks, before);
        assert!(h.redo_in(&mut p).is_some());
        assert_eq!(p.tracks.len(), 3);
        assert_eq!(send_of(&p, "Drums", 4).target, Some(id_of(&p, "Send A")));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn new_send_track_refuses_a_send_track_or_a_busy_slot() {
        let mut p = project(1);
        let (drums, bus) = (id_of(&p, "Drums"), id_of(&p, "Send A"));
        assert!(add_send_with_new_track_edit(&mut p, &theme(), bus, 0).is_none());
        assert!(add_send_with_new_track_edit(&mut p, &theme(), TrackId(999), 0).is_none());
        assert!(add_send_with_new_track_edit(&mut p, &theme(), drums, SEND_SLOTS).is_none());
        if let Some(t) = p.track_mut(drums) {
            t.sends[0] = new_send(bus);
        }
        assert!(add_send_with_new_track_edit(&mut p, &theme(), drums, 0).is_none());
        // Ohne Edit bleibt auch der Zähler der Kennungen unberührt.
        let next = p.next_track_id();
        assert!(add_send_with_new_track_edit(&mut p, &theme(), drums, 0).is_none());
        assert_eq!(p.next_track_id().0, next.0 + 1);
    }

    // ---- Ändern und Entfernen ----

    #[test]
    #[ignore = "implemented in next commit"]
    fn change_send_edit_takes_old_from_the_project() {
        let mut p = project(2);
        let (drums, a, b) = (id_of(&p, "Drums"), id_of(&p, "Send A"), id_of(&p, "Send B"));
        if let Some(t) = p.track_mut(drums) {
            t.sends[1] = new_send(a);
        }
        let new = Send {
            target: Some(b),
            level_db: -3.0,
            pan: 0.5,
            mute: true,
            pre_fader: true,
        };
        assert_eq!(
            change_send_edit(&p, drums, 1, new),
            Some(set(drums, 1, new_send(a), new))
        );
        // Unverändert, fehlende Spur, Ziel ohne Send Spur.
        assert_eq!(change_send_edit(&p, drums, 1, new_send(a)), None);
        assert_eq!(change_send_edit(&p, TrackId(999), 1, new), None);
        assert_eq!(change_send_edit(&p, drums, SEND_SLOTS, new), None);
        let bass = id_of(&p, "Bass");
        assert_eq!(change_send_edit(&p, drums, 1, level_send(bass, 0.0)), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn change_send_edit_may_free_the_slot_with_a_default_send() {
        let mut p = project(1);
        let (drums, a) = (id_of(&p, "Drums"), id_of(&p, "Send A"));
        if let Some(t) = p.track_mut(drums) {
            t.sends[0] = new_send(a);
        }
        let edit = change_send_edit(&p, drums, 0, Send::default());
        assert_eq!(edit.map(|e| e.new), Some(Send::default()));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn remove_send_edit_keeps_the_old_send_for_undo() {
        let mut p = project(1);
        let (drums, a) = (id_of(&p, "Drums"), id_of(&p, "Send A"));
        let old = Send {
            level_db: -9.0,
            pan: -0.25,
            ..new_send(a)
        };
        if let Some(t) = p.track_mut(drums) {
            t.sends[2] = old;
        }
        let Some(edit) = remove_send_edit(&p, drums, 2) else {
            panic!("kein Edit")
        };
        assert_eq!(edit, set(drums, 2, old, Send::default()));
        edit.apply_project(&mut p);
        assert_eq!(send_of(&p, "Drums", 2), Send::default());
        edit.revert_project(&mut p);
        assert_eq!(send_of(&p, "Drums", 2), old);
        // Freier Platz und fehlende Spur: nichts zu entfernen.
        assert_eq!(remove_send_edit(&p, drums, 3), None);
        assert_eq!(remove_send_edit(&p, TrackId(999), 2), None);
        assert_eq!(remove_send_edit(&p, drums, SEND_SLOTS), None);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn sends_on_a_vanished_send_track_show_a_question_mark() {
        let mut p = project(0);
        let drums = id_of(&p, "Drums");
        let Some(edit) = add_send_with_new_track_edit(&mut p, &theme(), drums, 0) else {
            panic!("kein Edit")
        };
        edit.apply_project(&mut p);
        // Nur die Spur geht weg (etwa durch Löschen), der Send bleibt stehen.
        edit.add.revert_project(&mut p);
        let Some(track) = p.track(drums) else {
            panic!("Drums fehlt")
        };
        let chips = send_chips(&p, track, SlotWindow::AE);
        assert_eq!(chips.len(), 1);
        assert_eq!(chips[0].name, "?");
    }

    // ---- Zusammenfassen beim Ziehen ----

    fn push(h: &mut History, e: SetSendEdit, t0: Instant, ms: u64) {
        h.push_at(e, t0 + Duration::from_millis(ms));
    }

    fn with_level(s: Send, db: f32) -> Send {
        Send { level_db: db, ..s }
    }

    fn with_pan(s: Send, pan: f32) -> Send {
        Send { pan, ..s }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dragging_the_level_is_one_undo_step() {
        let mut p = project(1);
        let (drums, a) = (id_of(&p, "Drums"), id_of(&p, "Send A"));
        let start = new_send(a);
        if let Some(t) = p.track_mut(drums) {
            t.sends[0] = start;
        }
        let mut h = History::new();
        let t0 = Instant::now();
        let mut cur = start;
        for (i, db) in [-11.0, -10.0, -8.0, -5.0, -3.0].into_iter().enumerate() {
            let next = with_level(cur, db);
            let Some(e) = change_send_edit(&p, drums, 0, next) else {
                panic!("kein Edit")
            };
            e.apply_project(&mut p);
            push(&mut h, e, t0, i as u64 * 20);
            cur = next;
        }
        assert_eq!(h.undo_len(), 1);
        assert_eq!(send_of(&p, "Drums", 0).level_db, -3.0);
        h.undo_in(&mut p);
        assert_eq!(send_of(&p, "Drums", 0), start);
        h.redo_in(&mut p);
        assert_eq!(send_of(&p, "Drums", 0).level_db, -3.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn dragging_the_pan_is_one_undo_step() {
        let id = TrackId(0);
        let s0 = new_send(TrackId(1));
        let mut h = History::new();
        let t0 = Instant::now();
        push(&mut h, set(id, 0, s0, with_pan(s0, 0.1)), t0, 0);
        push(
            &mut h,
            set(id, 0, with_pan(s0, 0.1), with_pan(s0, 0.4)),
            t0,
            10,
        );
        assert_eq!(h.undo_len(), 1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn only_continuous_changes_of_the_same_kind_merge() {
        let id = TrackId(0);
        let s0 = new_send(TrackId(1));
        let t0 = Instant::now();
        let steps = |first: SetSendEdit, second: SetSendEdit| {
            let mut h = History::new();
            push(&mut h, first, t0, 0);
            push(&mut h, second, t0, 10);
            h.undo_len()
        };
        // Level danach Pan: zwei Schritte.
        let a = with_level(s0, -6.0);
        assert_eq!(steps(set(id, 0, s0, a), set(id, 0, a, with_pan(a, 0.5))), 2);
        // Zweimal Pre/Post: zwei Schritte, auch innerhalb der Zeitspanne.
        let pre = Send {
            pre_fader: true,
            ..s0
        };
        assert_eq!(steps(set(id, 0, s0, pre), set(id, 0, pre, s0)), 2);
        // Zweimal Mute: zwei Schritte.
        let muted = Send { mute: true, ..s0 };
        assert_eq!(steps(set(id, 0, s0, muted), set(id, 0, muted, s0)), 2);
        // Ziel wechseln: zwei Schritte.
        let other = Send {
            target: Some(TrackId(2)),
            ..s0
        };
        assert_eq!(steps(set(id, 0, s0, other), set(id, 0, other, s0)), 2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn drags_on_other_sends_or_with_a_gap_do_not_merge() {
        let id = TrackId(0);
        let s0 = new_send(TrackId(1));
        let a = with_level(s0, -6.0);
        let b = with_level(s0, -3.0);
        let t0 = Instant::now();
        // Anderer Platz.
        let mut h = History::new();
        push(&mut h, set(id, 0, s0, a), t0, 0);
        push(&mut h, set(id, 1, a, b), t0, 10);
        assert_eq!(h.undo_len(), 2);
        // Andere Spur.
        let mut h = History::new();
        push(&mut h, set(id, 0, s0, a), t0, 0);
        push(&mut h, set(TrackId(5), 0, a, b), t0, 10);
        assert_eq!(h.undo_len(), 2);
        // Der zweite Edit setzt nicht dort fort, wo der erste aufhört.
        let mut h = History::new();
        push(&mut h, set(id, 0, s0, a), t0, 0);
        push(&mut h, set(id, 0, s0, b), t0, 10);
        assert_eq!(h.undo_len(), 2);
        // Zu lange Pause.
        let mut h = History::new();
        push(&mut h, set(id, 0, s0, a), t0, 0);
        push(&mut h, set(id, 0, a, b), t0, 5_000);
        assert_eq!(h.undo_len(), 2);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_new_send_is_not_swallowed_by_a_later_drag() {
        let id = TrackId(0);
        let s0 = new_send(TrackId(1));
        let t0 = Instant::now();
        let mut h = History::new();
        push(&mut h, set(id, 0, Send::default(), s0), t0, 0);
        push(&mut h, set(id, 0, s0, with_level(s0, -6.0)), t0, 10);
        assert_eq!(h.undo_len(), 2);
    }

    // ---- Menüs ----

    #[test]
    #[ignore = "implemented in next commit"]
    fn plus_menu_lists_the_send_tracks_by_name() {
        let p = project(2);
        let entries = add_menu_entries(&p, id_of(&p, "Drums"));
        let labels: Vec<String> = entries.iter().map(MenuEntry::label).collect();
        assert_eq!(labels, ["Send A", "Send B"]);
        assert_eq!(
            entries[1],
            MenuEntry::Target(SendTarget {
                id: id_of(&p, "Send B"),
                name: "Send B".into()
            })
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn plus_menu_without_send_tracks_offers_a_new_one() {
        let p = project(0);
        let entries = add_menu_entries(&p, id_of(&p, "Drums"));
        assert_eq!(entries, [MenuEntry::NewSendTrack]);
        assert_eq!(entries[0].label(), "Neue Send Spur");
        assert!(add_menu_entries(&p, TrackId(999)).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn chip_menu_only_removes() {
        assert_eq!(chip_menu_entries(), [MenuEntry::Remove]);
        assert_eq!(MenuEntry::Remove.label(), "Entfernen");
    }

    // ---- Lage des Fensters ----

    const WIN: (f32, f32) = (1280.0, 800.0);
    const POP: (f32, f32) = (508.0, 149.0);

    fn chip(x: f32, y: f32) -> Rect {
        Rect {
            x,
            y,
            w: 90.0,
            h: 28.0,
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn popup_sits_below_the_chip_aligned_left() {
        let pos = popup_position(chip(400.0, 100.0), POP, WIN);
        assert_eq!(pos, (400.0, 100.0 + 28.0 + OVERLAY_GAP));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn popup_is_held_inside_the_window_horizontally() {
        let right = popup_position(chip(1200.0, 100.0), POP, WIN);
        assert_eq!(right.0, WIN.0 - POP.0 - WINDOW_MARGIN);
        let left = popup_position(chip(-30.0, 100.0), POP, WIN);
        assert_eq!(left.0, WINDOW_MARGIN);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn popup_flips_above_the_chip_near_the_bottom() {
        let pos = popup_position(chip(400.0, 700.0), POP, WIN);
        assert_eq!(pos.1, 700.0 - OVERLAY_GAP - POP.1);
        assert!(pos.1 + POP.1 <= 700.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn popup_in_a_tiny_window_stays_on_the_margin_without_panicking() {
        let pos = popup_position(chip(10.0, 50.0), POP, (300.0, 120.0));
        assert_eq!(pos, (WINDOW_MARGIN, WINDOW_MARGIN));
        let none = popup_position(chip(f32::NAN, f32::NAN), POP, WIN);
        assert!(none.0.is_finite() && none.1.is_finite());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_point_anchor_works_like_a_zero_size_chip() {
        let at = Rect {
            x: 50.0,
            y: 60.0,
            w: 0.0,
            h: 0.0,
        };
        assert_eq!(
            popup_position(at, (168.0, 56.0), WIN),
            (50.0, 60.0 + OVERLAY_GAP)
        );
    }
}
