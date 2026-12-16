//! Die Verbindung der Oberfläche zur Engine.
//!
//! Die Oberfläche kennt die Engine nicht. Sie schickt nur [`Command`] und liest nur [`Event`].
//! Wer die Engine tatsächlich betreibt (cpal Stream, Ringpuffer, Offline Render), steckt
//! hinter [`EngineLink`] und wird von außen eingespeist, siehe [`crate::run`].

use rustdaw_model::{ParamId, Tick};
use rustdaw_protocol::{Command, Event};

/// Reserviert für die Master Lautstärke: `Command::SetParam` mit diesem Parameter trägt als
/// `value` die lineare Verstärkung von 0.0 (stumm) bis 2.0 (+6 dB). Das Protokoll hat noch
/// keinen Master Parameter, die Anwendung im Audio Pfad folgt in der Bridge.
pub const MASTER_VOLUME: ParamId = ParamId(u32::MAX - 1);

/// Zweiseitiger Kanal zwischen Oberfläche und Engine.
///
/// Beide Methoden laufen im Oberflächen Thread und dürfen nicht blockieren. Das Ziel ist ein
/// lock freier Ringpuffer, der Audio Thread selbst kommt hier nie vor.
pub trait EngineLink: 'static {
    /// Schickt einen Befehl an die Engine. Ist die Engine weg oder der Puffer voll, geht der
    /// Befehl verloren, die Oberfläche merkt das am ausbleibenden [`Event`].
    fn send(&mut self, cmd: Command);

    /// Übergibt alle seit dem letzten Aufruf angefallenen Ereignisse der Reihe nach an
    /// `sink`. Ohne neue Ereignisse wird `sink` nicht aufgerufen.
    fn poll(&mut self, sink: &mut dyn FnMut(Event));

    /// Teilt der Engine den Schleifenbereich `[start, end)` in Ticks mit, `None` ohne Bereich.
    ///
    /// Das Protokoll trägt den Bereich bewusst nicht, [`Command::SetLoop`] schaltet nur. In der
    /// echten Engine kommt er mit dem Wiedergabeplan (ADR 0019), bis dahin ist das der Weg
    /// dorthin. Die Oberfläche ruft es nur bei einer Änderung auf. Wer keinen Bereich braucht,
    /// ignoriert es (Voreinstellung).
    fn set_loop_range(&mut self, range: Option<(Tick, Tick)>) {
        let _ = range;
    }
}

#[cfg(test)]
pub(crate) use recording::RecordingLink;

/// Test Hilfsmittel, bewusst nicht öffentlich: Nur die Tests dieses Crates brauchen es, und
/// ein öffentlicher Typ wäre zusätzliche API, die niemand außerhalb nutzt.
#[cfg(test)]
mod recording {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    #[derive(Default)]
    struct Inner {
        sent: Vec<Command>,
        queued: VecDeque<Event>,
        loop_ranges: Vec<Option<(Tick, Tick)>>,
    }

    /// Sammelt gesendete Befehle und liefert vorgegebene Ereignisse.
    ///
    /// Klone teilen sich den Zustand. So bleibt ein Klon im Test, während das Original als
    /// `Box<dyn EngineLink>` in die Oberfläche wandert.
    #[derive(Clone, Default)]
    pub(crate) struct RecordingLink(Rc<RefCell<Inner>>);

    impl RecordingLink {
        pub(crate) fn new() -> Self {
            Self::default()
        }

        /// Alle bisher gesendeten Befehle in Reihenfolge.
        pub(crate) fn sent(&self) -> Vec<Command> {
            self.0.borrow().sent.clone()
        }

        /// Alle bisher mitgeteilten Schleifenbereiche in Reihenfolge.
        pub(crate) fn loop_ranges(&self) -> Vec<Option<(Tick, Tick)>> {
            self.0.borrow().loop_ranges.clone()
        }

        /// Stellt ein Ereignis für den nächsten `poll` bereit.
        pub(crate) fn push_event(&self, event: Event) {
            self.0.borrow_mut().queued.push_back(event);
        }
    }

    impl EngineLink for RecordingLink {
        fn send(&mut self, cmd: Command) {
            self.0.borrow_mut().sent.push(cmd);
        }

        fn set_loop_range(&mut self, range: Option<(Tick, Tick)>) {
            self.0.borrow_mut().loop_ranges.push(range);
        }

        fn poll(&mut self, sink: &mut dyn FnMut(Event)) {
            // Erst herausnehmen, dann liefern: der Sink darf die Verbindung wieder nutzen.
            let events: Vec<Event> = self.0.borrow_mut().queued.drain(..).collect();
            for event in events {
                sink(event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::TrackId;

    #[test]
    fn recording_link_collects_sent_commands_in_order() {
        let probe = RecordingLink::new();
        let mut link: Box<dyn EngineLink> = Box::new(probe.clone());
        link.send(Command::Play);
        link.send(Command::ToggleStep {
            track: TrackId(1),
            step: 3,
        });
        assert_eq!(
            probe.sent(),
            vec![
                Command::Play,
                Command::ToggleStep {
                    track: TrackId(1),
                    step: 3
                }
            ]
        );
    }

    #[test]
    fn recording_link_delivers_queued_events_once_and_in_order() {
        let probe = RecordingLink::new();
        let mut link = probe.clone();
        probe.push_event(Event::Playhead { step: 1 });
        probe.push_event(Event::Playhead { step: 2 });

        let mut got = Vec::new();
        link.poll(&mut |e| got.push(e));
        assert_eq!(
            got,
            vec![Event::Playhead { step: 1 }, Event::Playhead { step: 2 }]
        );

        link.poll(&mut |e| got.push(e));
        assert_eq!(got.len(), 2, "second poll must not repeat events");
    }
}
