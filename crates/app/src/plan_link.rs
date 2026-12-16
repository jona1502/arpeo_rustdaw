//! Weg des Plans vom Thread des Songs zur Engine (ADR 0019, Schritt 5).
//!
//! Der Thread des Songs (`song_port`) besitzt den Lader und baut den Plan, der Befehlskanal der
//! Engine ([`CommandSender`]) gehört der Brücke im UI Thread und hat nur diesen einen Besitzer.
//! Dazwischen liegt ein Kanal: [`PlanOutbox`] auf der Seite des Songs, [`PlanInbox`] in der
//! Brücke. Die Brücke ruft [`PlanInbox::deliver`] in jedem Poll, das reicht den neuesten Plan mit
//! `set_plan` an die Engine und gibt zurückgekommene Pläne mit `reclaim` frei, außerhalb des Audio
//! Threads.
//!
//! In die andere Richtung meldet die Brücke über [`PlanInbox::engine_changed`] die Rate einer neu
//! eingehängten Engine. Der Thread des Songs lädt dann auf diese Rate und baut den Plan neu, denn
//! die neue Engine hat noch keinen.

use std::sync::mpsc::{self, Receiver, Sender};

use rustdaw_engine::{CommandSender, Plan, PlanTrackValue};
use rustdaw_model::TrackId;

/// Seite des Songs: schickt fertige Pläne an die Brücke. Kehrt sofort zurück.
pub struct PlanOutbox {
    tx: Sender<Box<Plan>>,
}

impl PlanOutbox {
    /// Schickt einen Plan. `false`, wenn die Brücke weg ist.
    pub fn send(&self, plan: Box<Plan>) -> bool {
        self.tx.send(plan).is_ok()
    }

    /// Schickt einen Plan mit der `TrackId` jeder Plan Spur (Index wie `Plan::tracks`), für die
    /// Pegel der Clip Spuren. Stub, folgt im nächsten Commit.
    pub fn send_plan(&self, plan: Box<Plan>, _tracks: Vec<TrackId>) -> bool {
        self.send(plan)
    }

    /// Schickt Live Werte je Plan Spur, ohne neuen Plan. Stub, folgt im nächsten Commit.
    pub fn send_live(&self, _values: Vec<(usize, PlanTrackValue)>) -> bool {
        true
    }
}

/// Seite der Brücke: nimmt Pläne an und reicht den neuesten an die Engine.
pub struct PlanInbox {
    rx: Receiver<Box<Plan>>,
    /// Ein Plan, den die Engine noch nicht angenommen hat (Ring voll).
    pending: Option<Box<Plan>>,
    /// Bekommt die Rate jeder neu eingehängten Engine.
    rate_listener: Option<Box<dyn FnMut(u32)>>,
}

/// Ein neuer Kanal für Pläne.
pub fn plan_channel() -> (PlanOutbox, PlanInbox) {
    let (tx, rx) = mpsc::channel();
    (
        PlanOutbox { tx },
        PlanInbox {
            rx,
            pending: None,
            rate_listener: None,
        },
    )
}

impl PlanInbox {
    /// Setzt den Empfänger für die Rate einer neuen Engine (siehe [`PlanInbox::engine_changed`]).
    pub fn on_engine_rate(&mut self, listener: impl FnMut(u32) + 'static) {
        self.rate_listener = Some(Box::new(listener));
    }

    /// Der neueste Plan, der angekommen und noch nicht an die Engine gegangen ist. Ältere fallen
    /// hier weg, im UI Thread.
    pub fn take(&mut self) -> Option<Box<Plan>> {
        while let Ok(plan) = self.rx.try_recv() {
            self.pending = Some(plan);
        }
        self.pending.take()
    }

    /// Reicht den neuesten Plan an die Engine und gibt zurückgekommene Pläne frei. Ist der Ring
    /// der Engine voll, bleibt der Plan für den nächsten Aufruf liegen, es sei denn, bis dahin
    /// kommt ein neuerer. Gibt die Kennung des übergebenen Plans zurück.
    pub fn deliver(&mut self, tx: &mut CommandSender) -> Option<u32> {
        let delivered = match self.take() {
            Some(plan) => {
                let id = plan.id;
                match tx.set_plan(plan) {
                    Ok(()) => Some(id),
                    Err(plan) => {
                        self.pending = Some(plan);
                        None
                    }
                }
            }
            None => None,
        };
        tx.reclaim();
        delivered
    }

    /// Die `TrackId` jeder Plan Spur des zuletzt an die Engine übergebenen Plans. Stub, folgt im
    /// nächsten Commit.
    pub fn tracks(&self) -> &[TrackId] {
        &[]
    }

    /// Meldet eine neu eingehängte Engine mit ihrer Rate an den Thread des Songs.
    pub fn engine_changed(&mut self, sample_rate: u32) {
        if let Some(listener) = &mut self.rate_listener {
            listener(sample_rate);
        }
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    fn a_gone_bridge_is_reported_to_the_sender() {
        let (out, inbox) = plan_channel();
        drop(inbox);
        assert!(!out.send(plan(1)));
    }
}
