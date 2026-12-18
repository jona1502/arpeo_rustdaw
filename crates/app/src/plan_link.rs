//! Weg des Plans vom Thread des Songs zur Engine (ADR 0019, Schritt 5).
//!
//! Der Thread des Songs (`song_port`) besitzt den Lader und baut den Plan, der Befehlskanal der
//! Engine ([`CommandSender`]) gehört der Brücke im UI Thread und hat nur diesen einen Besitzer.
//! Dazwischen liegt ein Kanal: [`PlanOutbox`] auf der Seite des Songs, [`PlanInbox`] in der
//! Brücke. Die Brücke ruft [`PlanInbox::deliver`] in jedem Poll, das reicht den neuesten Plan mit
//! `set_plan` an die Engine und gibt zurückgekommene Pläne mit `reclaim` frei, außerhalb des Audio
//! Threads.
//!
//! Live Werte der Spuren (Lautstärke, Pan, Mute, Solo nach einer reinen Mixer Änderung, siehe
//! [`crate::plan_live`]) laufen über denselben Kanal, in der Reihenfolge des Sendens: `deliver`
//! reicht sie nach dem Plan als `SetPlanTrack` weiter und trägt sie in einen Plan ein, der noch
//! wartet. Zu jedem Plan kommt die `TrackId` jeder Plan Spur mit, für die Pegel der Clip Spuren.
//!
//! Die Inserts der Spuren (Art und Bypass aus dem Modell) laufen ebenfalls über diesen Kanal, die
//! Reglerwerte kommen aus der Oberfläche direkt in die Brücke. Beides gleicht ein
//! [`InsertMirror`] mit der Engine ab: `deliver` trägt die Kette jeder Spur in den Plan ein, bevor
//! er an die Engine geht, und schickt danach den Unterschied als Insert Befehle (siehe
//! [`crate::insert_sync`]).
//!
//! Die Master Inserts (Art und Bypass aus dem Modell) laufen ebenfalls über diesen Kanal,
//! `deliver` gleicht sie nach Plan und Live Werten mit der Engine ab (siehe
//! [`crate::master_sync`]).
//!
//! In die andere Richtung meldet die Brücke über [`PlanInbox::engine_changed`] die Rate einer neu
//! eingehängten Engine. Der Thread des Songs lädt dann auf diese Rate und baut den Plan neu, denn
//! die neue Engine hat noch keinen.

use std::sync::mpsc::{self, Receiver, Sender};

use rustdaw_engine::{Command, CommandSender, Plan, PlanTrack, PlanTrackValue, TempoTable};
use rustdaw_model::TrackId;

use crate::insert_sync::{InsertMirror, TrackInserts};
use crate::master_sync::{MasterMirror, MasterSlots};
use rustdaw_engine::InsertKind;

/// Eine Nachricht vom Thread des Songs an die Brücke, in der Reihenfolge des Sendens.
enum Message {
    /// Ein neuer Plan mit der `TrackId` jeder Plan Spur.
    Plan {
        plan: Box<Plan>,
        tracks: Vec<TrackId>,
    },
    /// Live Werte je Plan Spur, gebaut nach allen Plänen davor.
    Live(Vec<(usize, PlanTrackValue)>),
    /// Art und Bypass der Insert Plätze aller Spuren aus dem Modell.
    Inserts(Vec<TrackInserts>),
    /// Art und Bypass der Master Plätze aus dem Modell.
    Master(MasterSlots),
}

/// Seite des Songs: schickt fertige Pläne und Live Werte an die Brücke. Kehrt sofort zurück.
pub struct PlanOutbox {
    tx: Sender<Message>,
}

impl PlanOutbox {
    /// Schickt einen Plan ohne Ids der Spuren (keine Pegel für Clip Spuren). `false`, wenn die
    /// Brücke weg ist.
    pub fn send(&self, plan: Box<Plan>) -> bool {
        self.send_plan(plan, Vec::new())
    }

    /// Schickt einen Plan mit der `TrackId` jeder Plan Spur (Index wie `Plan::tracks`), für die
    /// Pegel der Clip Spuren. `false`, wenn die Brücke weg ist.
    pub fn send_plan(&self, plan: Box<Plan>, tracks: Vec<TrackId>) -> bool {
        self.tx.send(Message::Plan { plan, tracks }).is_ok()
    }

    /// Schickt Live Werte je Plan Spur (Index wie `Plan::tracks`), ohne neuen Plan. Sie gelten
    /// nach allen vorher geschickten Plänen. `false`, wenn die Brücke weg ist.
    pub fn send_live(&self, values: Vec<(usize, PlanTrackValue)>) -> bool {
        self.tx.send(Message::Live(values)).is_ok()
    }

    /// Schickt Art und Bypass der Insert Plätze aller Spuren, wie das Modell sie gerade trägt.
    /// Spuren, die fehlen, haben leere Plätze. `false`, wenn die Brücke weg ist.
    pub fn send_inserts(&self, tracks: Vec<TrackInserts>) -> bool {
        self.tx.send(Message::Inserts(tracks)).is_ok()
    }

    /// Schickt Art und Bypass der Master Plätze, wie das Modell sie gerade trägt. `false`, wenn
    /// die Brücke weg ist.
    pub fn send_master(&self, slots: MasterSlots) -> bool {
        self.tx.send(Message::Master(slots)).is_ok()
    }
}

/// Seite der Brücke: nimmt Pläne und Live Werte an und reicht sie an die Engine.
pub struct PlanInbox {
    rx: Receiver<Message>,
    /// Ein Plan mit den Ids seiner Spuren, den die Engine noch nicht angenommen hat (Ring voll).
    pending: Option<(Box<Plan>, Vec<TrackId>)>,
    /// Live Werte, die noch an die Engine gehen, alle neuer als `pending`.
    live: Vec<(usize, PlanTrackValue)>,
    /// Ids der Spuren des zuletzt übergebenen Plans.
    tracks: Vec<TrackId>,
    /// Tempo Tabelle und Rate des zuletzt übergebenen Plans, für die Anzeige der Position.
    tempo: Option<(TempoTable, u32)>,
    /// Bekommt die Rate jeder neu eingehängten Engine.
    rate_listener: Option<Box<dyn FnMut(u32)>>,
    /// Abgleich der Inserts mit der Engine.
    inserts: InsertMirror,
    /// Abgleich der Master Inserts mit der Engine.
    master: MasterMirror,
}

/// Ein neuer Kanal für Pläne.
pub fn plan_channel() -> (PlanOutbox, PlanInbox) {
    let (tx, rx) = mpsc::channel();
    (
        PlanOutbox { tx },
        PlanInbox {
            rx,
            pending: None,
            live: Vec::new(),
            tracks: Vec::new(),
            tempo: None,
            rate_listener: None,
            inserts: InsertMirror::new(),
            master: MasterMirror::new(),
        },
    )
}

impl PlanInbox {
    /// Setzt den Empfänger für die Rate einer neuen Engine (siehe [`PlanInbox::engine_changed`]).
    pub fn on_engine_rate(&mut self, listener: impl FnMut(u32) + 'static) {
        self.rate_listener = Some(Box::new(listener));
    }

    /// Holt alle angekommenen Nachrichten in ihrer Reihenfolge ab. Ein neuer Plan ersetzt einen
    /// wartenden und alle Live Werte davor (er ist später aus dem Modell gebaut). Live Werte
    /// gehen auch in einen wartenden Plan, damit er beim Tausch nicht den alten Wert zurückbringt.
    fn receive(&mut self) {
        while let Ok(message) = self.rx.try_recv() {
            match message {
                Message::Plan { plan, tracks } => {
                    self.pending = Some((plan, tracks));
                    self.live.clear();
                }
                Message::Live(values) => {
                    if let Some((plan, _)) = &mut self.pending {
                        for &(track, value) in &values {
                            if let Some(t) = plan.tracks.get_mut(track) {
                                apply(t, value);
                            }
                        }
                    }
                    self.live.extend(values);
                }
                Message::Inserts(tracks) => self.inserts.set_model(tracks),
                Message::Master(slots) => self.master.set_model(slots),
            }
        }
    }

    /// Der neueste Plan, der angekommen und noch nicht an die Engine gegangen ist. Ältere fallen
    /// hier weg, im UI Thread.
    pub fn take(&mut self) -> Option<Box<Plan>> {
        self.receive();
        self.pending.take().map(|(plan, _)| plan)
    }

    /// Reicht den neuesten Plan an die Engine (mit der Insert Kette jeder Spur), danach die Live
    /// Werte als `SetPlanTrack` und die Inserts als Insert Befehle, und gibt zurückgekommene Pläne
    /// frei. Ist der Ring der Engine voll, bleibt der Plan für den nächsten
    /// Aufruf liegen, es sei denn, bis dahin kommt ein neuerer. Die Live Werte gehen trotzdem an
    /// den laufenden Plan. Gibt die Kennung des übergebenen Plans zurück.
    pub fn deliver(&mut self, tx: &mut CommandSender) -> Option<u32> {
        self.receive();
        let delivered = match self.pending.take() {
            Some((mut plan, tracks)) => {
                let id = plan.id;
                let tempo = (plan.tempo.clone(), plan.sample_rate);
                self.inserts.assign(&mut plan, &tracks);
                match tx.set_plan(plan) {
                    Ok(()) => {
                        self.tempo = Some(tempo);
                        self.inserts.delivered(&tracks);
                        self.tracks = tracks;
                        Some(id)
                    }
                    Err(plan) => {
                        self.pending = Some((plan, tracks));
                        None
                    }
                }
            }
            None => None,
        };
        for (track, value) in self.live.drain(..) {
            // Ein voller Ring verliert den Wert, der nächste Plan bringt ihn mit.
            let _ = tx.send(Command::SetPlanTrack { track, value });
        }
        self.inserts.reconcile(tx);
        self.master.reconcile(tx);
        tx.reclaim();
        delivered
    }

    /// Ein Reglerwert der Oberfläche für den Insert Platz `slot` der Spur `track` mit der Art
    /// `kind`. Geht sofort an die Engine, wenn die Spur im laufenden Plan diese Art im Platz hat,
    /// sonst, sobald es so weit ist.
    pub fn set_insert_param(
        &mut self,
        tx: &mut CommandSender,
        track: TrackId,
        slot: usize,
        kind: InsertKind,
        param: u8,
        value: f32,
    ) {
        self.receive();
        self.inserts.set_param(track, slot, kind, param, value);
        self.inserts.reconcile(tx);
    }

    /// Ein Reglerwert der Oberfläche für den Master Platz `slot` mit der Art `kind`. Geht sofort
    /// an die Engine, wenn der Platz diese Art trägt, sonst, sobald es so weit ist.
    pub fn set_master_insert_param(
        &mut self,
        tx: &mut CommandSender,
        slot: usize,
        kind: InsertKind,
        param: u8,
        value: f32,
    ) {
        self.receive();
        self.master.set_param(slot, kind, param, value);
        self.master.reconcile(tx);
    }

    /// Tempo Tabelle des Plans, den die Engine zuletzt bekam, und seine Rate. Ohne Plan `None`.
    pub fn tempo(&self) -> Option<(&TempoTable, u32)> {
        self.tempo.as_ref().map(|(t, r)| (t, *r))
    }

    /// Die Insert Kette der Spur, `None` ohne Kette.
    pub fn insert_chain(&self, track: TrackId) -> Option<usize> {
        self.inserts.chain_of(track)
    }

    /// Die `TrackId` jeder Plan Spur des zuletzt an die Engine übergebenen Plans, leer vor dem
    /// ersten und bei einem Plan ohne Ids.
    pub fn tracks(&self) -> &[TrackId] {
        &self.tracks
    }

    /// Meldet eine neu eingehängte Engine mit ihrer Rate an den Thread des Songs.
    pub fn engine_changed(&mut self, sample_rate: u32) {
        // Die neue Engine hat leere Ketten, der nächste Abgleich baut sie aus dem Soll neu auf.
        self.inserts.engine_reset();
        // Die neue Engine hat eine leere Master Kette, der nächste Abgleich baut sie neu auf.
        self.master.engine_reset();
        if let Some(listener) = &mut self.rate_listener {
            listener(sample_rate);
        }
    }
}

/// Setzt einen Live Wert in die Startwerte einer Plan Spur. Nicht endliche Werte ändern nichts,
/// begrenzt wird beim Normalisieren in `set_plan`.
fn apply(track: &mut PlanTrack, value: PlanTrackValue) {
    match value {
        PlanTrackValue::Gain(g) if g.is_finite() => track.gain = g,
        PlanTrackValue::Pan(p) if p.is_finite() => track.pan = p,
        PlanTrackValue::Gain(_) | PlanTrackValue::Pan(_) => {}
        PlanTrackValue::Mute(m) => track.mute = m,
        PlanTrackValue::Solo(solo) => track.solo = solo,
        PlanTrackValue::SendLevel(slot, l) if l.is_finite() => {
            if let Some(Some(s)) = track.sends.get_mut(slot) {
                s.level = l;
            }
        }
        PlanTrackValue::SendLevel(..) => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_engine::{PLAN_CAPACITY, command_queue};
    use std::cell::RefCell;
    use std::rc::Rc;

    fn plan(id: u32) -> Box<Plan> {
        Box::new(Plan::new(id, 48_000))
    }

    #[test]
    fn the_inbox_keeps_the_tempo_of_the_delivered_plan() {
        let (out, mut inbox) = plan_channel();
        let (mut tx, _rx) = command_queue(48_000.0);
        assert!(inbox.tempo().is_none());
        let mut p = plan(1);
        p.tempo = rustdaw_engine::TempoTable::constant(12.5);
        let want = p.tempo.clone();
        out.send(p);
        inbox.deliver(&mut tx);
        let (table, rate) = inbox.tempo().unwrap();
        assert_eq!((table, rate), (&want, 48_000));
    }

    #[test]
    fn only_the_newest_plan_goes_to_the_engine() {
        let (out, mut inbox) = plan_channel();
        let (mut tx, _rx) = command_queue(48_000.0);
        assert_eq!(inbox.deliver(&mut tx), None);
        assert!(out.send(plan(1)));
        assert!(out.send(plan(2)));
        assert_eq!(inbox.deliver(&mut tx), Some(2));
        assert_eq!(inbox.deliver(&mut tx), None, "nichts Neues");
    }

    #[test]
    fn a_full_ring_keeps_the_plan_until_there_is_room() {
        let (out, mut inbox) = plan_channel();
        let (mut tx, _rx) = command_queue(48_000.0);
        for id in 1..=PLAN_CAPACITY as u32 {
            tx.set_plan(plan(id)).unwrap();
        }
        out.send(plan(10));
        assert_eq!(inbox.deliver(&mut tx), None, "Ring voll");
        assert_eq!(inbox.take().map(|p| p.id), Some(10), "der Plan wartet");
        out.send(plan(11));
        out.send(plan(12));
        assert_eq!(inbox.deliver(&mut tx), None);
        assert_eq!(inbox.take().map(|p| p.id), Some(12), "der neueste wartet");
    }

    #[test]
    fn a_new_engine_is_reported_with_its_rate() {
        let (_out, mut inbox) = plan_channel();
        inbox.engine_changed(44_100);
        let seen = Rc::new(RefCell::new(Vec::new()));
        let log = Rc::clone(&seen);
        inbox.on_engine_rate(move |rate| log.borrow_mut().push(rate));
        inbox.engine_changed(96_000);
        assert_eq!(*seen.borrow(), vec![96_000]);
    }

    /// Plan mit `n` Spuren auf Pegel 1.
    fn plan_with_tracks(id: u32, n: usize) -> Box<Plan> {
        let mut p = plan(id);
        p.tracks = vec![rustdaw_engine::PlanTrack::default(); n];
        p
    }

    /// Alle Befehle, die bei der Engine angekommen sind.
    fn received(rx: &mut rustdaw_engine::CommandReceiver) -> Vec<(usize, PlanTrackValue)> {
        std::iter::from_fn(|| rx.try_recv())
            .filter_map(|c| match c {
                rustdaw_engine::Command::SetPlanTrack { track, value } => Some((track, value)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn live_values_reach_the_engine_as_commands() {
        let (out, mut inbox) = plan_channel();
        let (mut tx, mut rx) = command_queue(48_000.0);
        let values = vec![
            (1, PlanTrackValue::Gain(0.5)),
            (0, PlanTrackValue::Mute(true)),
        ];
        assert!(out.send_live(values.clone()));
        assert_eq!(inbox.deliver(&mut tx), None, "kein Plan");
        assert_eq!(received(&mut rx), values);
        assert_eq!(inbox.deliver(&mut tx), None);
        assert!(received(&mut rx).is_empty(), "jeder Wert geht einmal");
    }

    #[test]
    fn live_values_after_a_plan_go_into_the_plan_that_still_waits() {
        // Der Plan wartet (Ring voll), danach kommt ein Live Wert: der Plan bekommt ihn, damit er
        // beim Tausch nicht den alten Wert zurückbringt.
        let (out, mut inbox) = plan_channel();
        let (mut tx, mut rx) = command_queue(48_000.0);
        for id in 1..=PLAN_CAPACITY as u32 {
            tx.set_plan(plan(id)).unwrap();
        }
        out.send_plan(plan_with_tracks(10, 2), vec![TrackId(3), TrackId(8)]);
        out.send_live(vec![(1, PlanTrackValue::Gain(0.25))]);
        out.send_live(vec![
            (0, PlanTrackValue::Solo(true)),
            (5, PlanTrackValue::Pan(1.0)),
        ]);
        assert_eq!(inbox.deliver(&mut tx), None, "Ring voll");
        assert_eq!(
            received(&mut rx).len(),
            3,
            "der laufende Plan bekommt die Werte auch"
        );
        let waiting = inbox.take().expect("der Plan wartet");
        assert_eq!(waiting.tracks[1].gain, 0.25);
        assert!(waiting.tracks[0].solo);
        assert_eq!(waiting.tracks.len(), 2, "unbekannte Spuren bleiben weg");
    }

    #[test]
    fn live_values_before_a_plan_do_not_touch_it() {
        let (out, mut inbox) = plan_channel();
        let (mut tx, _rx) = command_queue(48_000.0);
        out.send_live(vec![(0, PlanTrackValue::Gain(0.25))]);
        out.send_plan(plan_with_tracks(2, 1), vec![TrackId(0)]);
        inbox.deliver(&mut tx);
        out.send_plan(plan_with_tracks(3, 1), vec![TrackId(0)]);
        assert_eq!(inbox.take().map(|p| p.tracks[0].gain), Some(1.0));
    }

    #[test]
    fn the_track_ids_change_with_the_delivered_plan() {
        let (out, mut inbox) = plan_channel();
        let (mut tx, _rx) = command_queue(48_000.0);
        assert!(inbox.tracks().is_empty());
        out.send_plan(plan_with_tracks(1, 2), vec![TrackId(4), TrackId(2)]);
        assert!(inbox.tracks().is_empty(), "erst mit der Übergabe");
        assert_eq!(inbox.deliver(&mut tx), Some(1));
        assert_eq!(inbox.tracks(), &[TrackId(4), TrackId(2)]);
        out.send_plan(plan_with_tracks(2, 1), vec![TrackId(9)]);
        out.send_plan(plan_with_tracks(3, 1), vec![TrackId(6)]);
        assert_eq!(inbox.deliver(&mut tx), Some(3));
        assert_eq!(inbox.tracks(), &[TrackId(6)], "die Ids des neuesten Plans");
    }

    #[test]
    fn master_slots_reach_the_engine_with_the_next_delivery() {
        use rustdaw_engine::{INSERT_SLOTS, InsertKind, InsertTarget, demo_engine};
        let (out, mut inbox) = plan_channel();
        let (mut engine, mut tx) = demo_engine(48_000.0);
        let mut slots = [None; INSERT_SLOTS];
        slots[9] = Some((InsertKind::Limiter, false));
        assert!(out.send_master(slots));
        assert_eq!(inbox.deliver(&mut tx), None, "kein Plan");
        engine.render(&mut [0.0; 128]);
        assert_eq!(
            engine.insert_kind(InsertTarget::Master, 9),
            Some(InsertKind::Limiter)
        );
        // Eine neue Engine bekommt die Kette beim nächsten Abgleich wieder.
        let (mut fresh, mut tx) = demo_engine(48_000.0);
        inbox.engine_changed(48_000);
        inbox.deliver(&mut tx);
        fresh.render(&mut [0.0; 128]);
        assert_eq!(
            fresh.insert_kind(InsertTarget::Master, 9),
            Some(InsertKind::Limiter)
        );
    }

    #[test]
    fn a_gone_bridge_is_reported_to_the_sender() {
        let (out, inbox) = plan_channel();
        drop(inbox);
        assert!(!out.send(plan(1)));
    }
}
