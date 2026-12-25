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
//! **Override der Lanes (ADR 0040, Schritt 4).** [`PlanInbox::lane_override_changed`] hält fest,
//! welche Lanes im Override sind, und kennt die Lanes des zuletzt übergebenen Plans
//! ([`LaneKind`]). Es stellt dafür drei Dinge her: (1) Bei einer Insert Lane holt ein neuer
//! Override den festen Wert des Parameters in die Engine zurück (der Effekt steht sonst auf dem
//! letzten Wert der Lane). (2) Ein neuer Plan, dem eine Insert Lane der letzten fehlt (entfernt,
//! Modus Aus), holt ebenfalls den festen Wert zurück, bei einem nie bewegten Regler den Startwert
//! (siehe `InsertMirror::restore_param`). (3) Die Brücke fragt über
//! [`PlanInbox::has_master_lane`], ob der Plan eine Master Lautstärke Lane hat.
//!
//! In die andere Richtung meldet die Brücke über [`PlanInbox::engine_changed`] die Rate einer neu
//! eingehängten Engine. Der Thread des Songs lädt dann auf diese Rate und baut den Plan neu, denn
//! die neue Engine hat noch keinen.

use std::sync::Arc;
use std::sync::mpsc::{self, Receiver, Sender};

use rustdaw_engine::{
    Command, CommandSender, Plan, PlanTarget, PlanTrack, PlanTrackValue, TempoTable,
};
use rustdaw_model::TrackId;

use crate::insert_sync::{Hold, InsertMirror, TrackInserts};
use crate::master_sync::{MasterMirror, MasterSlots};
use crate::plugin_rack::PluginRack;
use crate::tune_learn::{Material, TuneLearner};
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
    /// Das Material der Spuren für [`TuneLearner`].
    Material(Material),
    /// Art und Bypass der Master Plätze aus dem Modell.
    Master(Box<MasterSlots>),
}

/// Ziel einer Lane des übergebenen Plans, soweit die Brücke es für den Override braucht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LaneKind {
    /// Master Lautstärke.
    MasterVolume,
    /// Parameter `param` im Insert Platz `slot` der Spur.
    Insert {
        /// Die Spur.
        track: TrackId,
        /// Platz, 0 bis 9.
        slot: u8,
        /// Parameter der Art, Tabelle in der Engine.
        param: u8,
    },
    /// Parameter `param` im Insert Platz `slot` des Masters.
    MasterInsert {
        /// Platz, 0 bis 9.
        slot: u8,
        /// Parameter der Art.
        param: u8,
    },
    /// Alle anderen Ziele (Pegel, Pan, Mute, Send): der Live Wert steckt im Plan der Engine.
    Other,
}

/// Eine Lane des zuletzt übergebenen Plans.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LaneInfo {
    id: u32,
    kind: LaneKind,
}

/// Die Lanes von `plan`, `tracks` ist die `TrackId` je Plan Spur.
fn lane_infos(plan: &Plan, tracks: &[TrackId]) -> Vec<LaneInfo> {
    plan.lanes
        .iter()
        .map(|lane| LaneInfo {
            id: lane.id,
            kind: match lane.target {
                PlanTarget::MasterVolume => LaneKind::MasterVolume,
                PlanTarget::Insert {
                    track, slot, param, ..
                } => tracks
                    .get(track)
                    .map_or(LaneKind::Other, |&track| LaneKind::Insert {
                        track,
                        slot,
                        param,
                    }),
                PlanTarget::MasterInsert { slot, param, .. } => {
                    LaneKind::MasterInsert { slot, param }
                }
                _ => LaneKind::Other,
            },
        })
        .collect()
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

    /// Schickt den Stand des Songs, aus dem Tune lernt. `false`, wenn die Brücke weg ist.
    pub fn send_material(&self, material: Material) -> bool {
        self.tx.send(Message::Material(material)).is_ok()
    }

    /// Schickt Art und Bypass der Master Plätze, wie das Modell sie gerade trägt. `false`, wenn
    /// die Brücke weg ist.
    pub fn send_master(&self, slots: MasterSlots) -> bool {
        self.tx.send(Message::Master(Box::new(slots))).is_ok()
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
    /// Lernt im Hintergrund, wie weit die Stimmen danebenliegen.
    learner: TuneLearner,
    /// Ob seit der letzten Frage neues Material kam.
    new_material: bool,
    /// Abgleich der Master Inserts mit der Engine.
    master: MasterMirror,
    /// Lanes des zuletzt übergebenen Plans.
    lanes: Vec<LaneInfo>,
    /// Lanes, deren Override an ist (wie die Oberfläche ihn geschaltet hat).
    overrides: Vec<u32>,
    /// Die Plugins des Projekts, `None` ohne (Tests).
    rack: Option<Arc<PluginRack>>,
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
            learner: TuneLearner::default(),
            new_material: false,
            master: MasterMirror::new(),
            lanes: Vec::new(),
            overrides: Vec::new(),
            rack: None,
        },
    )
}

impl PlanInbox {
    /// Setzt die Plugins, die in die Insert Plätze der Engine kommen.
    pub fn use_rack(&mut self, rack: Arc<PluginRack>) {
        self.rack = Some(rack);
    }

    /// Hält Reglerwerte aller Ketten zurück, solange `hold` sie nennt.
    pub fn set_hold(&mut self, hold: Option<Hold>) {
        self.inserts.set_hold(hold);
        self.master.set_hold(hold);
    }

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
                Message::Material(material) => {
                    self.learner.set_material(material);
                    self.new_material = true;
                }
                Message::Master(slots) => self.master.set_model(*slots),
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
                // Die Lanes nach dem Normalisieren, wie die Engine sie bekommt (`set_plan` tut es
                // noch einmal, ohne Wirkung).
                plan.normalize();
                let lanes = lane_infos(&plan, &tracks);
                match tx.set_plan(plan) {
                    Ok(()) => {
                        self.tempo = Some(tempo);
                        self.inserts.delivered(&tracks);
                        self.tracks = tracks;
                        self.lanes_changed(tx, lanes);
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
        self.learn();
        self.inserts.reconcile(tx, self.rack.as_deref());
        self.master.reconcile(tx, self.rack.as_deref());
        tx.reclaim();
        delivered
    }

    /// Fragt den [`TuneLearner`], wenn sich etwas geändert hat, und übernimmt seine Antworten.
    fn learn(&mut self) {
        let mut again = std::mem::take(&mut self.new_material);
        for (place, miss) in self.learner.answers() {
            self.inserts.set_miss(place, miss);
            // Ein zweites Tune dahinter hört jetzt etwas anderes.
            again = true;
        }
        if let Some(tunes) = self.inserts.tunes(again) {
            for place in self.learner.ask(tunes) {
                self.inserts.set_miss(place, None);
            }
        }
    }

    /// Ob der [`TuneLearner`] auf keine Antwort mehr wartet.
    #[cfg(test)]
    pub(crate) fn has_learned(&self) -> bool {
        self.learner.is_idle()
    }

    /// Was Tune im Platz über die Stimme weiß.
    #[cfg(test)]
    pub(crate) fn miss(&self, track: TrackId, slot: usize) -> Option<f32> {
        self.inserts.miss((track, slot))
    }

    /// Der Plan mit den Lanes `new` ist bei der Engine angekommen. Fehlt ihm eine Insert Lane der
    /// letzten, holt die Brücke den festen Wert ihres Parameters zurück (die Engine lässt den
    /// Effekt sonst auf dem letzten Wert der Lane stehen). Overrides von Lanes, die der Plan nicht
    /// mehr hat, gehen aus.
    fn lanes_changed(&mut self, tx: &mut CommandSender, new: Vec<LaneInfo>) {
        let old = std::mem::replace(&mut self.lanes, new);
        let kept = |kind: LaneKind| self.lanes.iter().any(|l| l.kind == kind);
        for lane in &old {
            if kept(lane.kind) {
                continue;
            }
            match lane.kind {
                LaneKind::Insert { track, slot, param } => {
                    self.inserts
                        .restore_param(track, usize::from(slot), param, true);
                }
                LaneKind::MasterInsert { slot, param } => {
                    self.master.restore_param(usize::from(slot), param, true);
                }
                LaneKind::MasterVolume | LaneKind::Other => {}
            }
        }
        // Ein Override ohne Lane hielte einen Platz der Engine für immer: ausschalten.
        let lanes = &self.lanes;
        self.overrides.retain(|id| {
            let alive = lanes.iter().any(|l| l.id == *id);
            if !alive {
                let _ = tx.send(Command::SetLaneOverride {
                    lane: *id,
                    on: false,
                });
            }
            alive
        });
    }

    /// Die Oberfläche hat den Override der Lane `lane` geschaltet (der Befehl `SetLaneOverride`
    /// ist schon an die Engine gegangen). Merkt ihn für eine neue Engine und den Master, und holt
    /// bei einer Insert Lane mit neuem Override den festen Wert des Parameters zurück: ohne ihn
    /// bliebe der Effekt auf dem Wert der Lane, bis der Regler sich bewegt. Ein Parameter, den die
    /// Oberfläche nie gesetzt hat, behält den Wert der Lane (eine neue Instanz würde die Fahne
    /// kappen).
    pub fn lane_override_changed(&mut self, tx: &mut CommandSender, lane: u32, on: bool) {
        self.receive();
        self.overrides.retain(|&id| id != lane);
        if !on {
            return;
        }
        // Auch für eine Lane, die der Engine erst mit dem nächsten Plan kommt: der Plan Wechsel
        // wirft Overrides ohne Lane wieder hinaus (`lanes_changed`).
        self.overrides.push(lane);
        match self.lanes.iter().find(|l| l.id == lane).map(|l| l.kind) {
            Some(LaneKind::Insert { track, slot, param }) => {
                self.inserts
                    .restore_param(track, usize::from(slot), param, false);
                self.inserts.reconcile(tx, self.rack.as_deref());
            }
            Some(LaneKind::MasterInsert { slot, param }) => {
                self.master.restore_param(usize::from(slot), param, false);
                self.master.reconcile(tx, self.rack.as_deref());
            }
            Some(LaneKind::MasterVolume | LaneKind::Other) | None => {}
        }
    }

    /// Ob der Plan der Engine eine Master Lautstärke Lane hat. Dann wirkt der Master Fader der
    /// Oberfläche in der Engine (als Live Wert der Lane) und nicht in der Brücke (ADR 0040,
    /// Schritt 4). Ohne Plan, auch nach einer neuen Engine bis zu ihrem ersten Plan, `false`.
    pub fn has_master_lane(&self) -> bool {
        self.lanes.iter().any(|l| l.kind == LaneKind::MasterVolume)
    }

    /// Schickt die Overrides einer neu eingehängten Engine noch einmal.
    pub fn resend_overrides(&self, tx: &mut CommandSender) {
        for &lane in &self.overrides {
            let _ = tx.send(Command::SetLaneOverride { lane, on: true });
        }
    }

    /// Ein Reglerwert der Oberfläche für den Insert Platz `slot` der Spur `track` mit der Art
    /// `kind`. Geht sofort an die Engine, wenn die Spur im laufenden Plan diese Art im Platz hat,
    /// sonst, sobald es so weit ist. `true`, wenn der Wert zurückgehalten wird.
    pub fn set_insert_param(
        &mut self,
        tx: &mut CommandSender,
        track: TrackId,
        slot: usize,
        kind: InsertKind,
        param: u8,
        value: f32,
    ) -> bool {
        self.receive();
        self.inserts.set_param(track, slot, kind, param, value);
        self.inserts.reconcile(tx, self.rack.as_deref());
        self.inserts.is_waiting(track, slot, param)
    }

    /// Ein Reglerwert der Oberfläche für den Master Platz `slot` mit der Art `kind`. Geht sofort
    /// an die Engine, wenn der Platz diese Art trägt, sonst, sobald es so weit ist. `true`, wenn der
    /// Wert zurückgehalten wird.
    pub fn set_master_insert_param(
        &mut self,
        tx: &mut CommandSender,
        slot: usize,
        kind: InsertKind,
        param: u8,
        value: f32,
    ) -> bool {
        self.receive();
        self.master.set_param(slot, kind, param, value);
        self.master.reconcile(tx, self.rack.as_deref());
        self.master.is_waiting(slot, param)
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
        // Die neue Engine hat keinen Plan, also auch keine Lanes, bis der nächste ankommt.
        self.lanes.clear();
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
        PlanTrackValue::SendPan(slot, p) if p.is_finite() => {
            if let Some(Some(s)) = track.sends.get_mut(slot) {
                s.pan = p;
            }
        }
        PlanTrackValue::SendLevel(..) | PlanTrackValue::SendPan(..) => {}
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

    // Override und fester Wert (ADR 0040, Schritt 4)

    use rustdaw_engine::{InsertKind, ParamScale, PlanLane, PlanPoint, command_queue as queue};
    use std::sync::Arc;

    /// Plan mit einer Spur und, mit `lane`, einer Insert Lane (Kennung 5) auf Platz 0, Parameter
    /// `param` des Limiters.
    fn insert_plan(id: u32, lane: Option<u8>) -> Box<Plan> {
        let mut p = plan_with_tracks(id, 1);
        if let Some(param) = lane {
            let d = rustdaw_model::ParamDescriptor::new(
                rustdaw_model::ParamId(0),
                "p",
                -60.0,
                0.0,
                0.0,
            )
            .unwrap();
            p.lanes.push(PlanLane {
                id: 5,
                target: PlanTarget::Insert {
                    track: 0,
                    slot: 0,
                    param,
                    kind: InsertKind::Limiter,
                },
                points: Box::new([PlanPoint {
                    sample: 0,
                    value: 0.5,
                    curve: rustdaw_model::PointCurve::Hold,
                }]),
                scale: Some(ParamScale::new(Arc::new(d), 0.0)),
            });
        }
        p
    }

    fn limiter_slot() -> Vec<TrackInserts> {
        let mut slots = [None; rustdaw_engine::INSERT_SLOTS];
        slots[0] = Some((InsertKind::Limiter, false));
        vec![TrackInserts {
            track: TrackId(4),
            slots,
        }]
    }

    fn drain(rx: &mut rustdaw_engine::CommandReceiver) -> Vec<Command> {
        std::iter::from_fn(|| rx.try_recv()).collect()
    }

    fn params(cmds: &[Command]) -> Vec<(u8, f32)> {
        cmds.iter()
            .filter_map(|c| match c {
                Command::SetInsertParam { param, value, .. } => Some((*param, *value)),
                _ => None,
            })
            .collect()
    }

    fn kinds(cmds: &[Command]) -> Vec<Option<InsertKind>> {
        cmds.iter()
            .filter_map(|c| match c {
                Command::SetInsertKind { kind, .. } => Some(*kind),
                _ => None,
            })
            .collect()
    }

    /// Eingang, Ausgang, Sender und Empfänger mit einer Limiter Spur samt Lane auf `param` und
    /// einem gesetzten Reglerwert für Parameter 0.
    fn with_insert_lane(
        param: u8,
    ) -> (
        PlanOutbox,
        PlanInbox,
        CommandSender,
        rustdaw_engine::CommandReceiver,
    ) {
        let (out, mut inbox) = plan_channel();
        let (mut tx, mut rx) = queue(48_000.0);
        out.send_inserts(limiter_slot());
        out.send_plan(insert_plan(1, Some(param)), vec![TrackId(4)]);
        inbox.deliver(&mut tx);
        inbox.set_insert_param(&mut tx, TrackId(4), 0, InsertKind::Limiter, 0, -12.0);
        drain(&mut rx);
        (out, inbox, tx, rx)
    }

    #[test]
    fn a_new_override_on_an_insert_lane_brings_the_fixed_value_back() {
        let (_out, mut inbox, mut tx, mut rx) = with_insert_lane(0);
        inbox.lane_override_changed(&mut tx, 5, true);
        let sent = drain(&mut rx);
        assert_eq!(params(&sent), vec![(0, -12.0)]);
        assert!(kinds(&sent).is_empty(), "keine neue Instanz");
        // Aus tut nichts weiter.
        inbox.lane_override_changed(&mut tx, 5, false);
        assert!(drain(&mut rx).is_empty());
    }

    #[test]
    fn an_override_without_a_known_fixed_value_leaves_the_effect_alone() {
        // Die Lane führt Parameter 1, den die Oberfläche nie gesetzt hat.
        let (_out, mut inbox, mut tx, mut rx) = with_insert_lane(1);
        inbox.lane_override_changed(&mut tx, 5, true);
        assert!(drain(&mut rx).is_empty());
    }

    #[test]
    fn a_plan_without_the_insert_lane_brings_the_fixed_value_back() {
        let (out, mut inbox, mut tx, mut rx) = with_insert_lane(0);
        out.send_plan(insert_plan(2, None), vec![TrackId(4)]);
        inbox.deliver(&mut tx);
        let sent = drain(&mut rx);
        assert_eq!(params(&sent), vec![(0, -12.0)]);
        assert!(kinds(&sent).is_empty());
        // Und nur einmal.
        inbox.deliver(&mut tx);
        assert!(params(&drain(&mut rx)).is_empty());
    }

    #[test]
    fn a_plan_that_keeps_the_insert_lane_sends_no_value() {
        let (out, mut inbox, mut tx, mut rx) = with_insert_lane(0);
        out.send_plan(insert_plan(2, Some(0)), vec![TrackId(4)]);
        inbox.deliver(&mut tx);
        assert!(params(&drain(&mut rx)).is_empty());
    }

    #[test]
    fn a_removed_lane_without_a_known_fixed_value_brings_the_start_value_back() {
        let (out, mut inbox, mut tx, mut rx) = with_insert_lane(1);
        out.send_plan(insert_plan(2, None), vec![TrackId(4)]);
        inbox.deliver(&mut tx);
        let sent = drain(&mut rx);
        // Dieselbe Instanz, der Startwert der Rückstellzeit.
        assert!(kinds(&sent).is_empty());
        assert_eq!(params(&sent), vec![(1, 100.0)]);
    }

    #[test]
    fn the_master_lane_is_known_until_its_removal_or_a_new_engine() {
        let (out, mut inbox) = plan_channel();
        let (mut tx, mut rx) = queue(48_000.0);
        let lane = PlanLane {
            id: 8,
            target: PlanTarget::MasterVolume,
            points: Box::new([PlanPoint {
                sample: 0,
                value: 0.0,
                curve: rustdaw_model::PointCurve::Linear,
            }]),
            scale: None,
        };
        assert!(!inbox.has_master_lane(), "ohne Plan");
        let mut with = plan(1);
        with.lanes.push(lane);
        out.send_plan(with, Vec::new());
        inbox.deliver(&mut tx);
        assert!(inbox.has_master_lane());
        // Der Override ändert nichts: der Fader wirkt dann in der Engine, die Brücke bleibt.
        inbox.lane_override_changed(&mut tx, 8, true);
        assert!(inbox.has_master_lane());
        inbox.lane_override_changed(&mut tx, 8, false);
        assert!(inbox.has_master_lane());
        drain(&mut rx);
        // Ein Override ohne Lane im nächsten Plan geht aus (sonst hielte er einen Platz).
        inbox.lane_override_changed(&mut tx, 8, true);
        inbox.lane_override_changed(&mut tx, 99, true);
        out.send_plan(plan(2), Vec::new());
        inbox.deliver(&mut tx);
        assert!(!inbox.has_master_lane(), "keine Lane mehr");
        let off: Vec<_> = drain(&mut rx)
            .into_iter()
            .filter(|c| matches!(c, Command::SetLaneOverride { on: false, .. }))
            .collect();
        assert_eq!(off.len(), 2, "{off:?}");
        // Eine neue Engine hat keinen Plan, also keine Lane, bis ihr Plan da ist.
        let mut with = plan(3);
        with.lanes.push(PlanLane {
            id: 8,
            target: PlanTarget::MasterVolume,
            points: Box::new([PlanPoint {
                sample: 0,
                value: 0.0,
                curve: rustdaw_model::PointCurve::Linear,
            }]),
            scale: None,
        });
        out.send_plan(with, Vec::new());
        inbox.deliver(&mut tx);
        assert!(inbox.has_master_lane());
        inbox.engine_changed(48_000);
        assert!(!inbox.has_master_lane());
    }

    #[test]
    fn overrides_go_to_a_new_engine_again() {
        let (_out, mut inbox, mut tx, _rx) = with_insert_lane(0);
        inbox.lane_override_changed(&mut tx, 5, true);
        let (mut fresh_tx, mut fresh_rx) = queue(48_000.0);
        inbox.engine_changed(48_000);
        inbox.resend_overrides(&mut fresh_tx);
        let got = drain(&mut fresh_rx);
        assert!(
            got.iter()
                .any(|c| matches!(c, Command::SetLaneOverride { lane: 5, on: true })),
            "{got:?}"
        );
    }

    #[test]
    fn held_values_wait_on_every_chain_and_only_the_last_one_counts() {
        let limiter = InsertKind::Limiter;
        let (out, mut inbox, mut tx, mut rx) = with_insert_lane(1);
        out.send_master(limiter_slot()[0].slots);
        inbox.deliver(&mut tx);
        drain(&mut rx);
        inbox.set_hold(Some(|kind, param| {
            (kind, param) == (InsertKind::Limiter, 0)
        }));
        for value in [-6.0, -3.0] {
            inbox.set_insert_param(&mut tx, TrackId(4), 0, limiter, 0, value);
            inbox.set_master_insert_param(&mut tx, 0, limiter, 0, value - 1.0);
        }
        assert!(params(&drain(&mut rx)).is_empty(), "wartet");
        // Andere Regler gehen weiter sofort durch.
        inbox.set_insert_param(&mut tx, TrackId(4), 0, limiter, 1, 50.0);
        inbox.set_master_insert_param(&mut tx, 0, limiter, 1, 60.0);
        assert_eq!(params(&drain(&mut rx)), vec![(1, 50.0), (1, 60.0)]);
        // Eine frische Instanz bekommt ihren Wert, sie hatte noch keinen anderen.
        inbox.engine_changed(48_000);
        out.send_plan(insert_plan(2, None), vec![TrackId(4)]);
        inbox.deliver(&mut tx);
        let fresh = params(&drain(&mut rx));
        assert!(
            fresh.contains(&(0, -3.0)) && fresh.contains(&(0, -4.0)),
            "{fresh:?}"
        );
        inbox.set_insert_param(&mut tx, TrackId(4), 0, limiter, 0, -9.0);
        inbox.set_master_insert_param(&mut tx, 0, limiter, 0, -10.0);
        assert!(params(&drain(&mut rx)).is_empty(), "wartet wieder");
        inbox.set_hold(None);
        inbox.deliver(&mut tx);
        assert_eq!(params(&drain(&mut rx)), vec![(0, -9.0), (0, -10.0)]);
    }

    /// Eine gelöschte Lane bringt nur ihren eigenen Regler zurück, ein zurückgehaltener Wert käme
    /// sonst mitten in der Aufnahme an.
    #[test]
    fn a_removed_lane_does_not_let_a_held_value_through() {
        let limiter = InsertKind::Limiter;
        // Die Lane führt Parameter 1, den die Oberfläche nie gesetzt hat.
        let (out, mut inbox, mut tx, mut rx) = with_insert_lane(1);
        out.send_master(limiter_slot()[0].slots);
        let mut both = insert_plan(2, Some(1));
        both.lanes.push(PlanLane {
            id: 6,
            target: PlanTarget::MasterInsert {
                slot: 0,
                param: 1,
                kind: limiter,
            },
            ..both.lanes[0].clone()
        });
        out.send_plan(both, vec![TrackId(4)]);
        inbox.deliver(&mut tx);
        inbox.set_master_insert_param(&mut tx, 0, limiter, 0, -13.0);
        drain(&mut rx);
        inbox.set_hold(Some(|_, param| param == 0));
        inbox.set_insert_param(&mut tx, TrackId(4), 0, limiter, 0, -3.0);
        inbox.set_master_insert_param(&mut tx, 0, limiter, 0, -4.0);
        out.send_plan(insert_plan(3, None), vec![TrackId(4)]);
        inbox.deliver(&mut tx);
        let sent = drain(&mut rx);
        assert!(kinds(&sent).is_empty());
        assert_eq!(params(&sent), vec![(1, 100.0); 2], "Spur und Master");
        inbox.set_hold(None);
        inbox.deliver(&mut tx);
        assert_eq!(params(&drain(&mut rx)), vec![(0, -3.0), (0, -4.0)]);
    }

    #[test]
    fn a_gone_bridge_is_reported_to_the_sender() {
        let (out, inbox) = plan_channel();
        drop(inbox);
        assert!(!out.send(plan(1)));
    }
}
