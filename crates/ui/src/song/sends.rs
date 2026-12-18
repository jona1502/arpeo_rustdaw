//! Sends bedienen: Send anlegen, ändern und entfernen als Projekt Edits, die Auswahl der
//! Ziele und die Lage des Send Fensters.
//!
//! Reine Logik ohne gpui. Die Ansicht (Menü, Send Fenster, Klickziele) liegt in
//! `send_overlay.rs` und in der Spurliste. Es geht nur um Projektdaten, die Engine
//! bekommt keine Sends (Spur A).
//!
//! # Verwaiste Sends
//!
//! Verschwindet die Zielspur eines Sends (die Send Spur wird gelöscht, falls es das gibt,
//! oder ein Undo nimmt sie zurück), bleibt der Send mit seiner Kennung stehen und die
//! Spurliste zeigt "?" als Name. Nichts räumt ihn auf, denn ein Undo der Spur soll den Send
//! heil wiederfinden. Der Send lässt sich über das Menü des Chips entfernen. Die Edits dieser
//! Datei lassen Sends nie auf eine Spur zeigen, die nicht da ist: der kombinierte Edit
//! [`AddSendTrackEdit`] nimmt Spur und Send gemeinsam zurück.

use std::any::Any;

use rustdaw_model::{Project, SEND_SLOTS, Send, Track, TrackId, TrackKind};

use crate::history::{AddTrackEdit, Commands, Edit};
use crate::popup::send::SendTarget;
use crate::song::send_track::new_send_edit;
use crate::song::track_list::SlotWindow;
use crate::theme::Theme;

/// Pegel eines neu angelegten Sends in dB.
///
/// Minus 12 dB statt 0 dB: ein Effekt Send (Hall, Delay) auf Nullpegel überdeckt das
/// Signal, und die Spur klingt beim ersten Anlegen plötzlich laut und nass. Der Entwurf zeigt
/// ebenfalls Werte zwischen -12 und -24 dB. Wer mehr will, zieht den Regler im Send Fenster,
/// ein Doppelklick darauf setzt auf 0 dB.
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
    u8::try_from(slot)
        .ok()
        .filter(|&i| usize::from(i) < SEND_SLOTS)
        .map_or('?', |i| char::from(b'A' + i))
}

/// Ob die Spur Sends haben darf. Send Spuren (Bus) haben in v1 keine, damit keine Schleifen
/// entstehen.
pub fn can_have_sends(track: &Track) -> bool {
    track.kind != TrackKind::Bus
}

/// Wo das Menü hinter dem "+" erscheint: unter dem gemessenen Feld des Platzes, fehlen seine
/// Bounds (noch nicht gezeichnet, etwa nach einem Wechsel der Ansicht), an der Klickstelle `at`.
/// Das Menü öffnet so immer, es steht nur nicht immer am Feld.
pub fn menu_anchor(bounds: Option<Rect>, at: Rect) -> Rect {
    bounds.unwrap_or(at)
}

/// Alle möglichen Ziele eines Sends: die Send Spuren (Bus) in der Reihenfolge der Projektliste.
pub fn send_targets(project: &Project) -> Vec<SendTarget> {
    project
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Bus)
        .map(|t| SendTarget {
            id: t.id,
            name: t.name.clone(),
        })
        .collect()
}

/// Ein frisch angelegter Send auf `target`: [`NEW_SEND_LEVEL_DB`], Mitte, nicht stumm, hinter
/// dem Spur Regler (Post). Post ist der übliche Fall für Effekt Sends: der Anteil folgt dem
/// Spur Pegel und verschwindet mit ihm.
pub fn new_send(target: TrackId) -> Send {
    Send {
        target: Some(target),
        level_db: NEW_SEND_LEVEL_DB,
        pan: 0.0,
        mute: false,
        pre_fader: false,
    }
}

/// Der `n`te freie Send Platz (ab 0) im Fenster, als Platz der ganzen Spur (0 bis 9).
pub fn nth_free_slot(track: &Track, window: SlotWindow, n: usize) -> Option<usize> {
    window
        .range()
        .filter(|&i| track.sends.get(i).is_some_and(|s| s.target.is_none()))
        .nth(n)
}

/// Was an einem Send stetig verändert wird: Pegel und Panorama sind Regler, alles andere
/// sind einzelne Entscheidungen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DragField {
    Level,
    Pan,
}

/// Ob sich zwischen `old` und `new` genau ein Regler geändert hat und sonst nichts.
fn drag_field(old: &Send, new: &Send) -> Option<DragField> {
    let same_rest =
        |a: &Send, b: &Send| a.target == b.target && a.mute == b.mute && a.pre_fader == b.pre_fader;
    if !same_rest(old, new) {
        return None;
    }
    match (old.level_db != new.level_db, old.pan != new.pan) {
        (true, false) => Some(DragField::Level),
        (false, true) => Some(DragField::Pan),
        _ => None,
    }
}

/// Setzt den Send auf einem Platz einer Spur von `old` auf `new`. Anlegen, Ändern und
/// Entfernen sind derselbe Edit, ein entfernter Send ist [`Send::default`].
///
/// Fortlaufendes Ziehen eines Reglers meldet das Send Fenster als viele kleine Änderungen.
/// Der Edit fasst sie über [`Edit::merge`] in der Historie zusammen (siehe dort), ein Zug
/// ist ein Undo Schritt.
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

impl SetSendEdit {
    /// Schreibt `send` auf den Platz, eine fehlende Spur oder ein Platz außerhalb bleibt
    /// unberührt.
    fn set(&self, project: &mut Project, send: Send) {
        if let Some(slot) = project
            .track_mut(self.track)
            .and_then(|t| t.sends.get_mut(self.slot))
        {
            *slot = send;
        }
    }
}

impl Edit for SetSendEdit {
    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        self.set(project, self.new);
    }

    fn revert_project(&self, project: &mut Project) {
        self.set(project, self.old);
    }

    fn label(&self) -> String {
        let letter = slot_letter(self.slot);
        match (self.old.target, self.new.target) {
            (None, Some(_)) => format!("Send {letter} anlegen"),
            (Some(_), None) => format!("Send {letter} entfernen"),
            _ => format!("Send {letter} ändern"),
        }
    }

    /// Nimmt einen Edit auf, der denselben Regler desselben Sends dort weiterzieht, wo dieser
    /// aufhört. Anlegen, Entfernen, Ziel, Pre/Post und Mute fassen nie zusammen.
    ///
    /// Die Historie fasst nur innerhalb ihrer Zeitspanne (500 ms seit dem letzten Edit) zusammen.
    /// Wer den Regler gedrückt hält und länger als das stillhält, bekommt beim Weiterziehen
    /// einen zweiten Schritt. Der Send Regler meldet kein Loslassen, ein Edit erst dann
    /// aufzuzeichnen wäre also nur mit Änderungen am Regler möglich gewesen.
    fn merge(&mut self, next: &dyn Edit) -> bool {
        let Some(next) = next
            .as_any()
            .and_then(|any| any.downcast_ref::<SetSendEdit>())
        else {
            return false;
        };
        let field = drag_field(&self.old, &self.new);
        if next.track != self.track
            || next.slot != self.slot
            || next.old != self.new
            || field.is_none()
            || field != drag_field(&next.old, &next.new)
        {
            return false;
        }
        self.new = next.new;
        true
    }

    fn as_any(&self) -> Option<&dyn Any> {
        Some(self)
    }
}

/// Legt eine neue Send Spur an und setzt sofort einen Send darauf, als ein Undo Schritt.
///
/// Ein zusammengesetzter Edit statt zweier Edits mit gemeinsamem Label: die Historie kennt
/// keine Gruppen, und zwei Schritte ließen nach dem ersten Strg+Z eine Send Spur ohne Send
/// zurück, die der Nutzer so nie angelegt hat.
#[derive(Clone, Debug, PartialEq)]
pub struct AddSendTrackEdit {
    /// Die neue Send Spur.
    pub add: AddTrackEdit,
    /// Der Send auf diese Spur.
    pub send: SetSendEdit,
}

impl Edit for AddSendTrackEdit {
    fn approx_bytes(&self) -> usize {
        std::mem::size_of_val(self) + crate::history_size::track_heap(&self.add.track)
    }

    fn assets(&self, out: &mut std::collections::BTreeSet<rustdaw_model::AssetId>) {
        self.add.assets(out);
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        self.add.apply_project(project);
        self.send.apply_project(project);
    }

    fn revert_project(&self, project: &mut Project) {
        self.send.revert_project(project);
        self.add.revert_project(project);
    }

    fn label(&self) -> String {
        format!(
            "{} und Send {} anlegen",
            self.add.track.name,
            slot_letter(self.send.slot)
        )
    }
}

/// Die Spur, die einen Send auf `slot` haben darf: es gibt sie, sie ist keine Send Spur
/// und der Platz liegt im Bereich.
fn sender(project: &Project, track: TrackId, slot: usize) -> Option<&Track> {
    let t = project.track(track).filter(|t| can_have_sends(t))?;
    (slot < SEND_SLOTS).then_some(t)
}

/// Ob `id` eine Send Spur im Projekt ist.
fn is_send_track(project: &Project, id: TrackId) -> bool {
    project.track(id).is_some_and(|t| t.kind == TrackKind::Bus)
}

/// Die Spur mit einem freien Platz `slot`, sonst `None`.
fn free_sender(project: &Project, track: TrackId, slot: usize) -> Option<&Track> {
    sender(project, track, slot).filter(|t| t.sends.get(slot).is_some_and(|s| s.target.is_none()))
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
    let t = free_sender(project, track, slot)?;
    is_send_track(project, target).then_some(())?;
    Some(SetSendEdit {
        track,
        slot,
        old: *t.sends.get(slot)?,
        new: new_send(target),
    })
}

/// Der Edit, der eine neue Send Spur anlegt und auf dem freien Platz `slot` der Spur sofort
/// einen Send darauf setzt. Wie [`new_send_edit`] vergibt er die Kennung der neuen Spur im
/// Projekt, ist aber noch nicht angewendet. `None` unter den Bedingungen von
/// [`add_send_edit`], dann wird auch keine Kennung vergeben.
pub fn add_send_with_new_track_edit(
    project: &mut Project,
    theme: &Theme,
    track: TrackId,
    slot: usize,
) -> Option<AddSendTrackEdit> {
    let old = *free_sender(project, track, slot)?.sends.get(slot)?;
    let add = new_send_edit(project, theme);
    let send = SetSendEdit {
        track,
        slot,
        old,
        new: new_send(add.track.id),
    };
    Some(AddSendTrackEdit { add, send })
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
    let old = *sender(project, track, slot)?.sends.get(slot)?;
    if old == new {
        return None;
    }
    if let Some(target) = new.target
        && !is_send_track(project, target)
    {
        return None;
    }
    Some(SetSendEdit {
        track,
        slot,
        old,
        new,
    })
}

/// Der Edit, der den Send auf `slot` entfernt. `None`, wenn dort keiner liegt.
pub fn remove_send_edit(project: &Project, track: TrackId, slot: usize) -> Option<SetSendEdit> {
    let old = *project.track(track)?.sends.get(slot)?;
    old.target?;
    Some(SetSendEdit {
        track,
        slot,
        old,
        new: Send::default(),
    })
}

/// Die beiden Overlays der Song Seite, die sich ausschließen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OverlayKind {
    /// Das offene Menü der Song Seite (`OpenMenu`): Kontextmenü einer Spur, Menü eines Insert
    /// Platzes oder Farbauswahl.
    Menu,
    /// Menü oder Fenster an einem Send Feld.
    Send,
}

/// Es ist nur ein Overlay gleichzeitig offen: das zuletzt geöffnete (`newest`) gewinnt. Liefert,
/// ob das Menü der Seite und ob das Send Overlay geschlossen werden müssen, gegeben welche gerade
/// offen sind.
pub fn overlays_to_close(newest: OverlayKind, menu_open: bool, send_open: bool) -> (bool, bool) {
    match newest {
        OverlayKind::Menu => (false, menu_open && send_open),
        OverlayKind::Send => (menu_open, false),
    }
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
        match self {
            Self::Target(t) => t.name.clone(),
            Self::NewSendTrack => "Neue Send Spur".to_string(),
            Self::Remove => "Entfernen".to_string(),
        }
    }
}

/// Einträge des Menüs hinter einem "+": die Send Spuren, ohne Send Spur nur "Neue Send Spur".
/// Leer für eine fehlende Spur oder eine Spur, die keine Sends haben darf.
pub fn add_menu_entries(project: &Project, track: TrackId) -> Vec<MenuEntry> {
    if !project.track(track).is_some_and(can_have_sends) {
        return Vec::new();
    }
    let targets = send_targets(project);
    if targets.is_empty() {
        return vec![MenuEntry::NewSendTrack];
    }
    targets.into_iter().map(MenuEntry::Target).collect()
}

/// Einträge des Menüs eines Send Chips: Entfernen.
pub fn chip_menu_entries() -> Vec<MenuEntry> {
    vec![MenuEntry::Remove]
}

/// Linke obere Ecke eines Fensters der Größe `size` unter `anchor`, im Fenster der Größe
/// `window` gehalten.
///
/// Es steht links bündig unter dem Anker. Passt es unten nicht mehr hinein, springt es über
/// den Anker, passt es auch dort nicht, wird es an den Rand geschoben. Das Fenster wird mit
/// [`WINDOW_MARGIN`] Abstand gehalten, ein zu kleines Fenster lässt es am oberen linken Rand
/// stehen. Nicht endliche Eingaben ergeben die Randposition statt einer Panik.
pub fn popup_position(anchor: Rect, size: (f32, f32), window: (f32, f32)) -> (f32, f32) {
    let (w, h) = size;
    let (win_w, win_h) = window;
    let max_x = (win_w - w - WINDOW_MARGIN).max(WINDOW_MARGIN);
    let max_y = (win_h - h - WINDOW_MARGIN).max(WINDOW_MARGIN);
    let x = anchor.x.max(WINDOW_MARGIN).min(max_x);
    let below = anchor.y + anchor.h + OVERLAY_GAP;
    let above = anchor.y - OVERLAY_GAP - h;
    let y = if below <= max_y {
        below.max(WINDOW_MARGIN)
    } else if above >= WINDOW_MARGIN {
        above
    } else {
        below.max(WINDOW_MARGIN).min(max_y)
    };
    (x, y)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::history::History;
    use crate::song::send_track::new_send_edit;
    use crate::song::track_list::send_chips;
    use rustdaw_model::{Rgb, SEND_SLOTS};
    use std::time::{Duration, Instant};

    #[test]
    fn the_add_menu_falls_back_to_the_click_when_the_slot_has_no_bounds() {
        let field = Rect {
            x: 10.0,
            y: 20.0,
            w: 30.0,
            h: 18.0,
        };
        let click = Rect {
            x: 12.0,
            y: 25.0,
            ..Rect::default()
        };
        assert_eq!(menu_anchor(Some(field), click), field);
        assert_eq!(
            menu_anchor(None, click),
            click,
            "ohne Bounds die Klickstelle"
        );
    }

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
    fn slot_letters_run_a_to_j_then_question_mark() {
        assert_eq!(slot_letter(0), 'A');
        assert_eq!(slot_letter(9), 'J');
        assert_eq!(slot_letter(10), '?');
        assert_eq!(slot_letter(usize::MAX), '?');
    }

    #[test]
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
    fn targets_are_all_send_tracks_in_project_order() {
        let p = project(3);
        let names: Vec<String> = send_targets(&p).into_iter().map(|t| t.name).collect();
        assert_eq!(names, ["Send A", "Send B", "Send C"]);
        let ids: Vec<TrackId> = send_targets(&p).into_iter().map(|t| t.id).collect();
        assert_eq!(ids[0], id_of(&p, "Send A"));
        assert!(send_targets(&project(0)).is_empty());
    }

    #[test]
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
    fn add_send_edit_sets_a_new_send_on_a_free_slot() {
        let p = project(2);
        let (drums, room) = (id_of(&p, "Drums"), id_of(&p, "Send B"));
        let edit = add_send_edit(&p, drums, 3, room);
        assert_eq!(edit, Some(set(drums, 3, Send::default(), new_send(room))));
    }

    #[test]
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
    fn set_send_edit_makes_no_engine_commands() {
        let e = set(TrackId(0), 0, Send::default(), new_send(TrackId(1)));
        let mut out = Vec::new();
        e.apply(&mut out);
        e.revert(&mut out);
        assert!(out.is_empty());
    }

    #[test]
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
        assert_eq!(h.undo_label().as_deref(), Some("Send A und Send E anlegen"));
        h.undo_in(&mut p);
        assert_eq!(p.tracks, before);
        assert!(h.redo_in(&mut p).is_some());
        assert_eq!(p.tracks.len(), 3);
        assert_eq!(send_of(&p, "Drums", 4).target, Some(id_of(&p, "Send A")));
    }

    #[test]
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
    fn plus_menu_without_send_tracks_offers_a_new_one() {
        let p = project(0);
        let entries = add_menu_entries(&p, id_of(&p, "Drums"));
        assert_eq!(entries, [MenuEntry::NewSendTrack]);
        assert_eq!(entries[0].label(), "Neue Send Spur");
        assert!(add_menu_entries(&p, TrackId(999)).is_empty());
    }

    #[test]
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
    fn popup_sits_below_the_chip_aligned_left() {
        let pos = popup_position(chip(400.0, 100.0), POP, WIN);
        assert_eq!(pos, (400.0, 100.0 + 28.0 + OVERLAY_GAP));
    }

    #[test]
    fn popup_is_held_inside_the_window_horizontally() {
        let right = popup_position(chip(1200.0, 100.0), POP, WIN);
        assert_eq!(right.0, WIN.0 - POP.0 - WINDOW_MARGIN);
        let left = popup_position(chip(-30.0, 100.0), POP, WIN);
        assert_eq!(left.0, WINDOW_MARGIN);
    }

    #[test]
    fn popup_flips_above_the_chip_near_the_bottom() {
        let pos = popup_position(chip(400.0, 700.0), POP, WIN);
        assert_eq!(pos.1, 700.0 - OVERLAY_GAP - POP.1);
        assert!(pos.1 + POP.1 <= 700.0);
    }

    #[test]
    fn popup_in_a_tiny_window_stays_on_the_margin_without_panicking() {
        let pos = popup_position(chip(10.0, 50.0), POP, (300.0, 120.0));
        assert_eq!(pos, (WINDOW_MARGIN, WINDOW_MARGIN));
        let none = popup_position(chip(f32::NAN, f32::NAN), POP, WIN);
        assert!(none.0.is_finite() && none.1.is_finite());
    }

    #[test]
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

    // ---- Nur ein Overlay ----

    #[test]
    fn opening_a_page_menu_closes_the_send_overlay_and_vice_versa() {
        use OverlayKind::{Menu, Send};
        // Menü (Spur oder Insert) geöffnet, Send Overlay war offen: Send schließt.
        assert_eq!(overlays_to_close(Menu, true, true), (false, true));
        // Send Overlay geöffnet, Menü war offen: das Menü schließt.
        assert_eq!(overlays_to_close(Send, true, true), (true, false));
        // Ist nur das neue offen, schließt nichts.
        assert_eq!(overlays_to_close(Menu, true, false), (false, false));
        assert_eq!(overlays_to_close(Send, false, true), (false, false));
        assert_eq!(overlays_to_close(Send, false, false), (false, false));
    }

    #[test]
    fn a_freshly_opened_send_overlay_survives_the_sync_before_its_first_draw() {
        use OverlayKind::Menu;
        // Kein Menü der Seite offen, das Send Overlay gerade geöffnet: nichts schließt.
        assert_eq!(overlays_to_close(Menu, false, true), (false, false));
        assert_eq!(overlays_to_close(Menu, false, false), (false, false));
    }
}
