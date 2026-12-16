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

use rustdaw_engine::{CommandSender, Plan};

/// Seite des Songs: schickt fertige Pläne an die Brücke. Kehrt sofort zurück.
pub struct PlanOutbox {
    tx: Sender<Box<Plan>>,
}

impl PlanOutbox {
    /// Schickt einen Plan. `false`, wenn die Brücke weg ist.
    pub fn send(&self, plan: Box<Plan>) -> bool {
        self.tx.send(plan).is_ok()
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

    #[test]
    fn a_gone_bridge_is_reported_to_the_sender() {
        let (out, inbox) = plan_channel();
        drop(inbox);
        assert!(!out.send(plan(1)));
    }
}
