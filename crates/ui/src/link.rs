//! Die Verbindung der Oberfläche zur Engine.
//!
//! Die Oberfläche kennt die Engine nicht. Sie schickt nur [`Command`] und liest nur [`Event`].
//! Wer die Engine tatsächlich betreibt (cpal Stream, Ringpuffer, Offline Render), steckt
//! hinter [`EngineLink`] und wird von außen eingespeist, siehe [`crate::run`].

use rustdaw_protocol::{Command, Event};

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
    }

    /// Sammelt gesendete Befehle und liefert vorgegebene Ereignisse.
    ///
    /// Klone teilen sich den Zustand. So bleibt ein Klon im Test, während das Original als
    /// `Box<dyn EngineLink>` in die Oberfläche wandert.
    #[derive(Clone, Default)]
    pub(crate) struct RecordingLink(Rc<RefCell<Inner>>);

    impl RecordingLink {
        pub(crate) fn new() -> Self {
            let _ = Rc::clone(&Self::default().0);
            todo!()
        }

        /// Alle bisher gesendeten Befehle in Reihenfolge.
        pub(crate) fn sent(&self) -> Vec<Command> {
            let _ = &self.0.borrow().sent;
            todo!()
        }

        /// Stellt ein Ereignis für den nächsten `poll` bereit.
        pub(crate) fn push_event(&self, _event: Event) {
            let _ = &self.0.borrow().queued;
            todo!()
        }
    }

    impl EngineLink for RecordingLink {
        fn send(&mut self, _cmd: Command) {
            todo!()
        }

        fn poll(&mut self, _sink: &mut dyn FnMut(Event)) {
            todo!()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::TrackId;

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
