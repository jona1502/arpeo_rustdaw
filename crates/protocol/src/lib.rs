//! Befehle von der Oberfläche zur Engine und Ereignisse zurück.

#![deny(missing_docs)]

/// Version des Protokolls.
pub const PROTOCOL_VERSION: u32 = 0;

/// Befehl von der Oberfläche an die Engine.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    /// Startet die Wiedergabe.
    Play,
}

/// Ereignis von der Engine an die Oberfläche.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// Aktuelle Position des Playheads.
    Playhead {
        /// Index des Steps.
        step: u16,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_copy<T: Copy>() {}

    #[test]
    #[ignore = "implemented in next commit"]
    fn protocol_version_is_1() {
        assert_eq!(PROTOCOL_VERSION, 1);
    }

    #[test]
    fn command_and_event_are_copy() {
        assert_copy::<Command>();
        assert_copy::<Event>();
    }

    #[test]
    fn command_and_event_own_no_heap() {
        assert!(!std::mem::needs_drop::<Command>());
        assert!(!std::mem::needs_drop::<Event>());
    }

    #[test]
    fn command_and_event_stay_small() {
        assert!(std::mem::size_of::<Command>() <= 16);
        assert!(std::mem::size_of::<Event>() <= 24);
    }
}
