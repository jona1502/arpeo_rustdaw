//! Logik der Spur Einstellungsfenster ohne gpui: welche Fenster offen sind, ihre Reihenfolge und
//! Position, die Angaben, die ein Fenster aus dem Projekt liest, und die Ereignisse, die seine
//! Bedienelemente melden.
//!
//! Ein Fenster gehört zu einer Spur ([`TrackId`]). Es hält keine eigenen Werte: [`info`] liest
//! bei jedem Zeichnen aus dem Projekt der Song Seite, jede Änderung geht als [`MixerEvent`] an die
//! Shell und wird dort zu demselben Edit mit Undo wie im Mixer (siehe
//! [`crate::mixer::wiring::MixerEdit`]). Die Ansicht in [`crate::popup::track_settings`] zeichnet
//! nur, was hier entschieden wird.

use std::collections::HashMap;

use rustdaw_model::{Project, Rgb, SEND_SLOTS, Slot, Track, TrackId, TrackKind};

use crate::history::TrackFlag;
use crate::mixer::output::{OutputOption, output_options};
use crate::mixer::view::MixerEvent;
use crate::mixer::{InsertChoice, clamp_db, clamp_pan};
use crate::popup::effect_logic::clamp_position_for;
use crate::song::colors::set_color_edit;
use crate::song::sends::{can_have_sends, send_targets};
use crate::song::track_list::has_rec_button;

/// Breite eines Fensters in Pixeln.
pub const SETTINGS_W: f32 = 360.0;
/// Höhe der Titelleiste in Pixeln.
pub const SETTINGS_TITLE_H: f32 = 32.0;
/// Versatz neuer Fenster gegeneinander in Pixeln.
const CASCADE: f32 = 28.0;
/// Obere Kante des ersten neuen Fensters in Pixeln.
const DEFAULT_Y: f32 = 60.0;

/// Ein Insert Platz im Fenster.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InsertRow {
    /// Platz, 0 (A) bis 9 (J).
    pub slot: usize,
    /// Buchstabe des Platzes.
    pub letter: char,
    /// Kurzname des Effekts, `None` bei freiem Platz.
    pub name: Option<String>,
    /// Bypass ist an.
    pub bypass: bool,
}

/// Ein belegter Send im Fenster.
#[derive(Clone, Debug, PartialEq)]
pub struct SendRow {
    /// Platz, 0 (A) bis 9 (J).
    pub slot: usize,
    /// Buchstabe des Platzes.
    pub letter: char,
    /// Name der Zielspur, "?" wenn sie fehlt.
    pub target: String,
    /// Pegel in dB.
    pub level_db: f32,
    /// Abgriff vor dem Spur Regler.
    pub pre_fader: bool,
    /// Der Send ist stumm.
    pub mute: bool,
}

/// Alles, was ein Fenster aus dem Projekt zeigt.
#[derive(Clone, Debug, PartialEq)]
pub struct TrackSettingsInfo {
    /// Die Spur.
    pub track: TrackId,
    /// Name.
    pub name: String,
    /// Farbe.
    pub color: Rgb,
    /// Audio, MIDI oder Bus.
    pub kind: TrackKind,
    /// Pegel in dB.
    pub volume_db: f32,
    /// Panorama, -1 bis 1.
    pub pan: f32,
    /// Stumm.
    pub mute: bool,
    /// Solo.
    pub solo: bool,
    /// Die Spur hat einen Aufnahmeknopf (keine Bus Spur).
    pub has_rec: bool,
    /// Aufnahme scharf.
    pub rec_arm: bool,
    /// Die Spur hat "I" (Eingang mithören).
    pub has_monitor: bool,
    /// "I" ist an.
    pub monitor: bool,
    /// Beschriftung des Ausgangs.
    pub output_label: String,
    /// Wählbare Ausgänge (ohne gesperrte), die aktuelle Wahl steht in `output_selected`.
    pub outputs: Vec<OutputOption>,
    /// Index des aktuellen Ausgangs in `outputs`.
    pub output_selected: Option<usize>,
    /// Alle zehn Insert Plätze.
    pub inserts: Vec<InsertRow>,
    /// Die belegten Sends, leer bei Bus Spuren.
    pub sends: Vec<SendRow>,
    /// Die Spur kann Sends haben (keine Bus Spur).
    pub can_send: bool,
    /// Name des Instruments einer MIDI Spur, sonst `None`.
    pub instrument: Option<String>,
    /// Die Spur ist eingefroren.
    pub frozen: bool,
}

/// Buchstabe eines Platzes, A bis J, darüber "?".
pub fn slot_letter(slot: usize) -> char {
    u8::try_from(slot)
        .ok()
        .filter(|&i| i < 10)
        .map_or('?', |i| char::from(b'A' + i))
}

/// Die Angaben für das Fenster der Spur, `None`, wenn es die Spur nicht (mehr) gibt.
/// `frozen` und `monitor` kennt nicht das Projekt, die Shell reicht sie herein.
pub fn info(
    project: &Project,
    track: TrackId,
    frozen: bool,
    monitor: bool,
) -> Option<TrackSettingsInfo> {
    let t: &Track = project.track(track)?;
    let all = output_options(project, track);
    let output_label = all
        .iter()
        .find(|o| o.current)
        .map_or_else(|| "?".to_string(), |o| o.label.clone());
    let outputs: Vec<OutputOption> = all.into_iter().filter(|o| o.blocked.is_none()).collect();
    let output_selected = outputs.iter().position(|o| o.current);
    let inserts = (0..t.inserts.len())
        .map(|slot| {
            let (name, bypass) = match &t.inserts[slot] {
                Slot::Plugin { name, bypass, .. } => (Some(name.clone()), *bypass),
                Slot::Empty => (None, false),
            };
            InsertRow {
                slot,
                letter: slot_letter(slot),
                name,
                bypass,
            }
        })
        .collect();
    let sends = if can_have_sends(t) {
        (0..SEND_SLOTS)
            .filter_map(|slot| {
                let s = t.sends.get(slot)?;
                let target = s.target?;
                Some(SendRow {
                    slot,
                    letter: slot_letter(slot),
                    target: project
                        .track(target)
                        .map_or_else(|| "?".to_string(), |x| x.name.clone()),
                    level_db: s.level_db,
                    pre_fader: s.pre_fader,
                    mute: s.mute,
                })
            })
            .collect()
    } else {
        Vec::new()
    };
    Some(TrackSettingsInfo {
        track,
        name: t.name.clone(),
        color: t.color,
        kind: t.kind,
        volume_db: t.volume_db,
        pan: t.pan,
        mute: t.mute,
        solo: t.solo,
        has_rec: has_rec_button(t),
        rec_arm: t.rec_arm,
        has_monitor: crate::monitor::has_monitor_button(t),
        monitor,
        output_label,
        outputs,
        output_selected,
        inserts,
        sends,
        can_send: can_have_sends(t),
        instrument: crate::instrument::name(t).map(str::to_owned),
        frozen,
    })
}

/// Titel des Fensters.
pub fn title(name: &str) -> String {
    format!("{name} \u{b7} Spur Einstellungen")
}

/// Das Ereignis für einen neuen Pegel, `from` ist der Pegel im Projekt.
pub fn volume_event(project: &Project, track: TrackId, to: f32) -> Option<MixerEvent> {
    let from = project.track(track)?.volume_db;
    let to = clamp_db(to);
    (from != to).then_some(MixerEvent::Volume { track, from, to })
}

/// Das Ereignis für ein neues Panorama, `from` ist das Panorama im Projekt.
pub fn pan_event(project: &Project, track: TrackId, to: f32) -> Option<MixerEvent> {
    let from = project.track(track)?.pan;
    let to = clamp_pan(to);
    (from != to).then_some(MixerEvent::Pan { track, from, to })
}

/// Das Ereignis, das einen Schalter der Spur umlegt.
pub fn flag_event(project: &Project, track: TrackId, flag: TrackFlag) -> Option<MixerEvent> {
    let t = project.track(track)?;
    let value = match flag {
        TrackFlag::Mute => !t.mute,
        TrackFlag::Solo => !t.solo,
        TrackFlag::RecArm => {
            if !has_rec_button(t) {
                return None;
            }
            !t.rec_arm
        }
    };
    Some(MixerEvent::Flag { track, flag, value })
}

/// Das Ereignis für den Effekt `effect` (Index in der Liste der eingebauten Effekte) im freien
/// Platz `slot`.
pub fn insert_event(
    project: &Project,
    track: TrackId,
    slot: usize,
    effect: usize,
) -> Option<MixerEvent> {
    matches!(project.track(track)?.inserts.get(slot)?, Slot::Empty).then_some(MixerEvent::Insert {
        track,
        slot,
        choice: InsertChoice::Effect(effect),
    })
}

/// Das Ereignis für einen neuen Ausgang aus `outputs` (Index der Liste in [`TrackSettingsInfo`]).
pub fn output_event(
    project: &Project,
    track: TrackId,
    outputs: &[OutputOption],
    index: usize,
) -> Option<MixerEvent> {
    let option = outputs.get(index)?;
    project.track(track)?;
    Some(MixerEvent::Output {
        track,
        output: option.target,
    })
}

/// Das Ereignis für einen neuen Send auf das Ziel mit Index `index` der Liste
/// [`send_targets`], `None` ohne freien Platz, ohne Ziel oder bei einer Bus Spur.
pub fn add_send_event(project: &Project, track: TrackId, index: usize) -> Option<MixerEvent> {
    let t = project.track(track)?;
    if !can_have_sends(t) || t.sends.iter().all(|s| s.target.is_some()) {
        return None;
    }
    let target = send_targets(project).get(index)?.id;
    Some(MixerEvent::AddSend { track, target })
}

/// Das Ereignis für eine Farbe der Palette, mit Tausch wie in der Spurliste.
pub fn color_event(project: &Project, track: TrackId, color: Rgb) -> Option<MixerEvent> {
    set_color_edit(project, track, color)?;
    Some(MixerEvent::Color { track, color })
}

/// Die offenen Fenster, ihre Stapelreihenfolge und die gemerkten Positionen.
#[derive(Debug, Default)]
pub struct TrackSettingsWindows {
    /// Offene Fenster von hinten nach vorn, das letzte liegt oben.
    order: Vec<TrackId>,
    /// Zuletzt gewählte Position je Spur, auch von geschlossenen Fenstern.
    remembered: HashMap<TrackId, (f32, f32)>,
}

impl TrackSettingsWindows {
    /// Öffnet das Fenster oder holt es nach vorn, wenn es schon offen ist. Ein neues Fenster
    /// erscheint an seiner gemerkten Position, sonst versetzt zu den offenen. `view` ist die
    /// Größe des Hauptfensters. Gibt zurück, ob das Fenster neu geöffnet wurde.
    pub fn open(&mut self, track: TrackId, view: (f32, f32)) -> bool {
        let was_open = self.is_open(track);
        let n = self.order.len() as f32;
        let default = (
            view.0 / 2.0 - SETTINGS_W / 2.0 + CASCADE * n,
            DEFAULT_Y + CASCADE * n,
        );
        self.order.retain(|k| *k != track);
        self.order.push(track);
        self.remembered
            .entry(track)
            .or_insert_with(|| clamp_position_for(default, view, (SETTINGS_W, SETTINGS_TITLE_H)));
        !was_open
    }

    /// Holt ein offenes Fenster nach vorn. `false`, wenn es nicht offen ist.
    pub fn focus(&mut self, track: TrackId) -> bool {
        let Some(ix) = self.order.iter().position(|k| *k == track) else {
            return false;
        };
        let k = self.order.remove(ix);
        self.order.push(k);
        true
    }

    /// Schließt das Fenster, die Position bleibt gemerkt. `false`, wenn es nicht offen war.
    pub fn close(&mut self, track: TrackId) -> bool {
        let before = self.order.len();
        self.order.retain(|k| *k != track);
        self.order.len() != before
    }

    /// Ob das Fenster offen ist.
    pub fn is_open(&self, track: TrackId) -> bool {
        self.order.contains(&track)
    }

    /// Das oberste Fenster.
    pub fn top(&self) -> Option<TrackId> {
        self.order.last().copied()
    }

    /// Die offenen Fenster von hinten nach vorn, so wie sie gezeichnet werden.
    pub fn tracks(&self) -> &[TrackId] {
        &self.order
    }

    /// Die Position im Hauptfenster `view`, `None` ohne Fenster. Sie ist geklemmt, auch wenn das
    /// Hauptfenster seit dem Verschieben kleiner wurde.
    pub fn position(&self, track: TrackId, view: (f32, f32)) -> Option<(f32, f32)> {
        if !self.is_open(track) {
            return None;
        }
        self.remembered
            .get(&track)
            .map(|&p| clamp_position_for(p, view, (SETTINGS_W, SETTINGS_TITLE_H)))
    }

    /// Verschiebt das Fenster, die Position wird geklemmt und gemerkt.
    pub fn move_to(&mut self, track: TrackId, pos: (f32, f32), view: (f32, f32)) {
        if self.is_open(track) {
            self.remembered.insert(
                track,
                clamp_position_for(pos, view, (SETTINGS_W, SETTINGS_TITLE_H)),
            );
        }
    }

    /// Schließt alle Fenster, deren Spur weg ist (gelöscht, auch per Undo). Gibt die
    /// geschlossenen zurück.
    pub fn sync(&mut self, project: &Project) -> Vec<TrackId> {
        let closed: Vec<TrackId> = self
            .order
            .iter()
            .copied()
            .filter(|&t| project.track(t).is_none())
            .collect();
        self.order.retain(|t| !closed.contains(t));
        closed
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mixer::wiring::MixerEdit;
    use crate::song::inserts::EFFECTS;

    const VIEW: (f32, f32) = (1280.0, 800.0);
    const A: TrackId = TrackId(0);
    const B: TrackId = TrackId(1);
    const BUS: TrackId = TrackId(2);

    fn project() -> Project {
        let mut p = Project::new("T");
        for (name, color, kind) in [
            ("Bass", Rgb(1, 2, 3), TrackKind::Audio),
            ("Drums", Rgb(4, 5, 6), TrackKind::Midi),
            ("Hall", Rgb(7, 8, 9), TrackKind::Bus),
        ] {
            let id = p.next_track_id();
            p.tracks.push(Track::new(id, name, color, kind));
        }
        p.tracks[0].inserts[2] = Slot::Plugin {
            name: "EQ".into(),
            bypass: true,
            external: None,
        };
        p
    }

    fn apply(p: &mut Project, event: &MixerEvent) {
        MixerEdit::from_event(p, event)
            .expect("Edit")
            .apply_project(p);
    }

    #[test]
    fn open_adds_a_window_and_a_second_open_raises_it() {
        let mut w = TrackSettingsWindows::default();
        assert!(w.open(A, VIEW));
        assert!(w.open(B, VIEW));
        assert_eq!(w.tracks(), [A, B]);
        assert_eq!(w.top(), Some(B));
        // Zweites Öffnen derselben Spur: nicht neu, aber nach vorn.
        assert!(!w.open(A, VIEW));
        assert_eq!(w.tracks(), [B, A]);
        assert_eq!(w.top(), Some(A));
    }

    #[test]
    fn several_windows_cascade_instead_of_overlapping_exactly() {
        let mut w = TrackSettingsWindows::default();
        w.open(A, VIEW);
        w.open(B, VIEW);
        assert_ne!(w.position(A, VIEW), w.position(B, VIEW));
    }

    #[test]
    fn close_removes_the_window_but_remembers_the_position() {
        let mut w = TrackSettingsWindows::default();
        w.open(A, VIEW);
        w.move_to(A, (200.0, 150.0), VIEW);
        assert!(w.close(A));
        assert!(!w.close(A));
        assert_eq!(w.position(A, VIEW), None);
        w.open(A, VIEW);
        assert_eq!(w.position(A, VIEW), Some((200.0, 150.0)));
    }

    #[test]
    fn focus_only_raises_open_windows() {
        let mut w = TrackSettingsWindows::default();
        w.open(A, VIEW);
        w.open(B, VIEW);
        assert!(w.focus(A));
        assert_eq!(w.top(), Some(A));
        assert!(!w.focus(BUS));
    }

    #[test]
    fn position_stays_inside_a_smaller_main_window() {
        let mut w = TrackSettingsWindows::default();
        w.open(A, VIEW);
        w.move_to(A, (5000.0, 5000.0), VIEW);
        assert_eq!(
            w.position(A, VIEW),
            Some((VIEW.0 - SETTINGS_W, VIEW.1 - SETTINGS_TITLE_H))
        );
        let small = (400.0, 300.0);
        assert_eq!(
            w.position(A, small),
            Some((small.0 - SETTINGS_W, small.1 - SETTINGS_TITLE_H))
        );
        assert_eq!(w.position(B, VIEW), None);
    }

    #[test]
    fn deleted_tracks_close_their_window_and_undo_does_not_reopen_it() {
        let mut p = project();
        let mut w = TrackSettingsWindows::default();
        w.open(A, VIEW);
        w.open(B, VIEW);
        let saved = p.tracks.remove(1);
        assert_eq!(w.sync(&p), vec![B]);
        assert_eq!(w.tracks(), [A]);
        // Die Spur kommt zurück (Undo): das Fenster bleibt zu.
        p.tracks.insert(1, saved);
        assert!(w.sync(&p).is_empty());
        assert!(!w.is_open(B));
    }

    #[test]
    fn info_reads_every_field_from_the_project() {
        let mut p = project();
        p.tracks[0].volume_db = -6.0;
        p.tracks[0].pan = 0.25;
        p.tracks[0].mute = true;
        p.tracks[0].sends[1] = rustdaw_model::Send {
            target: Some(BUS),
            level_db: -12.0,
            pan: 0.0,
            mute: true,
            pre_fader: true,
        };
        let i = info(&p, A, true, true).expect("Spur");
        assert_eq!(i.name, "Bass");
        assert_eq!(i.color, Rgb(1, 2, 3));
        assert_eq!((i.volume_db, i.pan), (-6.0, 0.25));
        assert!(i.mute && !i.solo && i.has_rec && !i.rec_arm);
        assert!(i.has_monitor && i.monitor && i.frozen);
        assert_eq!(i.output_label, "Main");
        assert_eq!(i.inserts.len(), 10);
        assert_eq!(i.inserts[2].letter, 'C');
        assert_eq!(i.inserts[2].name.as_deref(), Some("EQ"));
        assert!(i.inserts[2].bypass);
        assert_eq!(i.inserts[0].name, None);
        assert_eq!(i.sends.len(), 1);
        assert_eq!(i.sends[0].slot, 1);
        assert_eq!(i.sends[0].letter, 'B');
        assert_eq!(i.sends[0].target, "Hall");
        assert!(i.sends[0].pre_fader && i.sends[0].mute);
        assert_eq!(info(&p, TrackId(99), false, false), None);
    }

    #[test]
    fn kind_decides_which_fields_exist() {
        let p = project();
        let midi = info(&p, B, false, false).expect("Spur");
        assert!(midi.has_rec && !midi.has_monitor && midi.can_send);
        let bus = info(&p, BUS, false, false).expect("Spur");
        assert!(!bus.has_rec && !bus.has_monitor && !bus.can_send);
        assert!(bus.sends.is_empty());
    }

    #[test]
    fn outputs_offer_main_and_buses_but_never_blocked_targets() {
        let p = project();
        let i = info(&p, A, false, false).expect("Spur");
        let labels: Vec<&str> = i.outputs.iter().map(|o| o.label.as_str()).collect();
        assert_eq!(labels, ["Main", "Hall"]);
        assert_eq!(i.output_selected, Some(0));
        // Ein Bus darf nicht in sich selbst münden.
        let bus = info(&p, BUS, false, false).expect("Spur");
        assert!(bus.outputs.iter().all(|o| o.target != Some(BUS)));
    }

    #[test]
    fn volume_and_pan_events_become_undoable_edits() {
        let mut p = project();
        let e = volume_event(&p, A, -9.0).expect("Ereignis");
        apply(&mut p, &e);
        assert_eq!(p.track(A).expect("Spur").volume_db, -9.0);
        let e = pan_event(&p, A, -0.5).expect("Ereignis");
        apply(&mut p, &e);
        assert_eq!(p.track(A).expect("Spur").pan, -0.5);
        // Gleicher Wert: nichts zu tun.
        assert_eq!(volume_event(&p, A, -9.0), None);
        assert_eq!(pan_event(&p, A, -0.5), None);
        assert_eq!(volume_event(&p, TrackId(99), 0.0), None);
    }

    #[test]
    fn flag_events_toggle_and_rec_needs_a_rec_button() {
        let mut p = project();
        for flag in [TrackFlag::Mute, TrackFlag::Solo, TrackFlag::RecArm] {
            let e = flag_event(&p, A, flag).expect("Ereignis");
            apply(&mut p, &e);
        }
        let t = p.track(A).expect("Spur");
        assert!(t.mute && t.solo && t.rec_arm);
        assert_eq!(flag_event(&p, BUS, TrackFlag::RecArm), None);
        assert!(flag_event(&p, BUS, TrackFlag::Mute).is_some());
    }

    #[test]
    fn insert_event_fills_only_free_slots() {
        let mut p = project();
        assert_eq!(insert_event(&p, A, 2, 0), None);
        assert_eq!(insert_event(&p, A, 10, 0), None);
        let e = insert_event(&p, A, 0, 1).expect("Ereignis");
        apply(&mut p, &e);
        assert_eq!(
            p.track(A).expect("Spur").inserts[0],
            Slot::Plugin {
                name: EFFECTS[1].short.to_string(),
                bypass: false,
                external: None
            }
        );
    }

    #[test]
    fn output_and_send_events_become_edits() {
        let mut p = project();
        let outputs = info(&p, A, false, false).expect("Spur").outputs;
        let e = output_event(&p, A, &outputs, 1).expect("Ereignis");
        apply(&mut p, &e);
        assert_eq!(p.track(A).expect("Spur").output, Some(BUS));
        assert_eq!(output_event(&p, A, &outputs, 9), None);

        let e = add_send_event(&p, A, 0).expect("Ereignis");
        apply(&mut p, &e);
        assert_eq!(p.track(A).expect("Spur").sends[0].target, Some(BUS));
        assert_eq!(add_send_event(&p, A, 5), None);
        assert_eq!(add_send_event(&p, BUS, 0), None);
    }

    #[test]
    fn color_event_swaps_with_the_owner_of_the_colour() {
        let mut p = project();
        let e = color_event(&p, A, Rgb(4, 5, 6)).expect("Ereignis");
        apply(&mut p, &e);
        assert_eq!(p.track(A).expect("Spur").color, Rgb(4, 5, 6));
        assert_eq!(p.track(B).expect("Spur").color, Rgb(1, 2, 3));
        assert_eq!(color_event(&p, A, Rgb(4, 5, 6)), None);
    }

    #[test]
    fn slot_letters_run_a_to_j() {
        assert_eq!(slot_letter(0), 'A');
        assert_eq!(slot_letter(9), 'J');
        assert_eq!(slot_letter(10), '?');
    }
}
