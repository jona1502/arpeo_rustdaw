//! Befehle von der Oberfläche zur Engine und Ereignisse zurück.
//!
//! Dieses Crate ist der Vertrag zwischen Oberfläche und Engine. Es hängt nur von
//! `rustdaw-model` ab.
//!
//! # Richtung
//!
//! * [`Command`] geht von der Oberfläche zur Engine.
//! * [`Event`] geht von der Engine zur Oberfläche.
//!
//! # Echtzeit
//!
//! Beide Richtungen laufen später über lock freie Ringpuffer in und aus dem Audio Thread.
//! Deshalb gilt für [`Command`] und [`Event`]:
//!
//! * Sie sind [`Copy`] und besitzen keinen Heap, also kein `String`, `Vec` oder `Box`.
//! * Sie bleiben klein, die Tests prüfen die Größe.
//! * Werte sind einfache Zahlen und IDs aus `rustdaw-model`. Was Speicher braucht, etwa ein
//!   [`ParamDescriptor`](rustdaw_model::ParamDescriptor), gehört nicht ins Protokoll.
//!
//! # Versionierung
//!
//! [`PROTOCOL_VERSION`] zählt die Fassung des Protokolls.
//!
//! * Neue Varianten erhöhen die Version.
//! * Jede Änderung an einer bestehenden Variante ist ein Breaking Change, auch ein neues
//!   Feld oder eine andere Einheit. Sie braucht die Zustimmung beider Personen.
//! * Die Enums sind absichtlich nicht `#[non_exhaustive]`. Fehlt irgendwo im Workspace ein
//!   Match Arm für eine neue Variante, soll der Compiler das melden.

#![deny(missing_docs)]

use rustdaw_model::{ParamId, TrackId};

/// Version des Protokolls, hier Version 1.
///
/// Neue Varianten in [`Command`] oder [`Event`] erhöhen den Wert. Siehe die Crate
/// Dokumentation zur Versionierung.
pub const PROTOCOL_VERSION: u32 = 1;

/// Befehl von der Oberfläche an die Engine.
///
/// Die Engine setzt Befehle in der Reihenfolge um, in der sie ankommen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    /// Startet die Wiedergabe.
    Play,
    /// Hält die Wiedergabe an.
    Stop,
    /// Setzt das Tempo.
    SetTempo {
        /// Tempo in Schlägen pro Minute. Die Engine begrenzt den Wert selbst, heute auf 20
        /// bis 400.
        bpm: f32,
    },
    /// Setzt einen Parameter.
    SetParam {
        /// Der Parameter.
        param: ParamId,
        /// Neuer Wert in den Einheiten des Parameters, nicht normalisiert. Die Engine klemmt
        /// ihn mit dem [`ParamDescriptor`](rustdaw_model::ParamDescriptor) des Parameters.
        value: f32,
    },
    /// Schaltet einen Step im Sequencer um, an oder aus.
    ToggleStep {
        /// Die Spur.
        track: TrackId,
        /// Index des Steps, von 0 an.
        step: u16,
    },
}

/// Ziel einer Pegelmessung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MeterTarget {
    /// Die Summe aller Spuren.
    Master,
    /// Eine einzelne Spur.
    Track(TrackId),
}

/// Pegel eines Stereo Signals.
///
/// Alle Werte sind linear (Amplitude, 1.0 ist Vollaussteuerung) und ausdrücklich nicht in
/// Dezibel. Die Oberfläche rechnet bei Bedarf selbst um.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Level {
    /// Spitzenpegel links, linear.
    pub peak_l: f32,
    /// Spitzenpegel rechts, linear.
    pub peak_r: f32,
    /// Effektivwert links, linear.
    pub rms_l: f32,
    /// Effektivwert rechts, linear.
    pub rms_r: f32,
}

/// Ereignis von der Engine an die Oberfläche.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Event {
    /// Bestätigt den Zustand des Transports nach [`Command::Play`], [`Command::Stop`] und
    /// [`Command::SetTempo`].
    Transport {
        /// Ob die Wiedergabe läuft.
        playing: bool,
        /// Tempo in Schlägen pro Minute, so wie die Engine es nach dem Begrenzen nutzt.
        bpm: f32,
    },
    /// Aktuelle Position des Playheads.
    Playhead {
        /// Index des Steps, von 0 an.
        step: u16,
    },
    /// Neuer Pegel für ein Ziel.
    Level {
        /// Wessen Pegel das ist.
        target: MeterTarget,
        /// Die Messwerte, linear.
        level: Level,
    },
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_copy<T: Copy>() {}

    #[test]
    fn protocol_version_is_1() {
        assert_eq!(PROTOCOL_VERSION, 1);
    }

    #[test]
    fn all_protocol_types_are_copy() {
        assert_copy::<Command>();
        assert_copy::<Event>();
        assert_copy::<MeterTarget>();
        assert_copy::<Level>();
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

    #[test]
    fn commands_compare_by_value() {
        let toggle = Command::ToggleStep {
            track: TrackId(2),
            step: 5,
        };
        assert_eq!(toggle, toggle);
        assert_ne!(
            toggle,
            Command::ToggleStep {
                track: TrackId(2),
                step: 6,
            }
        );
        assert_ne!(Command::Play, Command::Stop);
        assert_eq!(
            Command::SetParam {
                param: ParamId(7),
                value: -6.0,
            },
            Command::SetParam {
                param: ParamId(7),
                value: -6.0,
            }
        );
        assert_ne!(
            Command::SetTempo { bpm: 120.0 },
            Command::SetTempo { bpm: 121.0 }
        );
    }

    #[test]
    fn events_carry_their_payload() {
        let level = Level {
            peak_l: 0.5,
            peak_r: 0.25,
            rms_l: 0.1,
            rms_r: 0.05,
        };
        let event = Event::Level {
            target: MeterTarget::Track(TrackId(1)),
            level,
        };
        match event {
            Event::Level { target, level: l } => {
                assert_eq!(target, MeterTarget::Track(TrackId(1)));
                assert_eq!(l, level);
            }
            other => panic!("unerwartetes Ereignis: {other:?}"),
        }
        assert_ne!(
            Event::Transport {
                playing: true,
                bpm: 120.0,
            },
            Event::Transport {
                playing: false,
                bpm: 120.0,
            }
        );
        assert_ne!(MeterTarget::Master, MeterTarget::Track(TrackId(0)));
    }
}
