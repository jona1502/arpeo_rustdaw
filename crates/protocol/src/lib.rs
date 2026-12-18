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

/// Version des Protokolls, hier Version 3.
///
/// Neue Varianten in [`Command`] oder [`Event`] erhöhen den Wert. Siehe die Crate
/// Dokumentation zur Versionierung.
///
/// * Version 1: Transport, Tempo, Parameter, Steps, Playhead und Pegel (ADR 0002).
/// * Version 2: [`Command::Seek`], [`Command::SetLoop`] und [`Event::Position`] für die
///   Wiedergabe über den ganzen Song (ADR 0019). [`Event::Playhead`] bleibt für den Übergang.
/// * Version 3: [`Command::SetLaneOverride`], der Override einer Automation Lane (ADR 0040).
pub const PROTOCOL_VERSION: u32 = 3;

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
    /// Springt an eine Position im Song (ADR 0019). Läuft die Wiedergabe, geht sie von dort
    /// weiter, sonst beginnt das nächste [`Command::Play`] dort. Ein Sprung an den Anfang ist
    /// `Seek { tick: 0 }`.
    Seek {
        /// Ziel in Ticks ab Songanfang (960 pro Viertelnote). Die Engine rechnet mit der Tempo
        /// Karte ihres Wiedergabeplans in Samples um.
        tick: u64,
    },
    /// Schaltet die Schleife an oder aus (ADR 0019). Den Bereich kennt die Engine aus ihrem
    /// Wiedergabeplan, nicht aus diesem Befehl.
    SetLoop {
        /// `true` schaltet die Schleife ein.
        on: bool,
    },
    /// Schaltet den Override einer Automation Lane an oder aus (ADR 0040). Solange er an ist,
    /// ignoriert die Engine die Lane und folgt dem Live Wert des Ziels (Regler, Pan, Mute, Send,
    /// Effekt Parameter über die vorhandenen Befehle). Mit `on: false` gleitet sie in rund
    /// 50 ms vom Live Wert zur Kurve zurück. Die Modus Logik (Touch, Latch, Write) liegt in der
    /// Oberfläche, dieser eine Befehl gilt für alle Modi. Die Lane kennt die Engine an ihrer
    /// Kennung (`LaneId` des Modells), ein Override überlebt einen Wechsel des Plans, solange die
    /// Lane darin vorkommt. Eine unbekannte Kennung ist wirkungslos.
    SetLaneOverride {
        /// Kennung der Lane (`LaneId::0` aus `rustdaw_model`).
        lane: u32,
        /// `true` schaltet den Override ein, `false` aus.
        on: bool,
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
    /// Aktueller Step des Testmusters der Engine (16 Steps, ein Takt in Endlosschleife).
    ///
    /// Bleibt für den Übergang, solange die Beat Seite das Testmuster nutzt, und entfällt mit
    /// ADR 0016. Die Position im Song meldet [`Event::Position`].
    Playhead {
        /// Index des Steps, von 0 an.
        step: u16,
    },
    /// Position der Wiedergabe im Song (ADR 0019). Die Engine meldet sie etwa 60 mal pro
    /// Sekunde, solange sie spielt, und nach [`Command::Stop`] und [`Command::Seek`].
    Position {
        /// Position in Ticks ab Songanfang (960 pro Viertelnote).
        tick: u64,
        /// Kennung des Wiedergabeplans, zu dessen Tempo Karte der Wert gehört. 0 heißt: kein
        /// Plan.
        plan: u32,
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

    #[test]
    fn protocol_version_is_3() {
        assert_eq!(PROTOCOL_VERSION, 3);
    }

    #[test]
    fn lane_override_compares_by_value_and_stays_copy() {
        let on = Command::SetLaneOverride { lane: 7, on: true };
        let copied = on;
        assert_eq!(on, copied);
        assert_ne!(on, Command::SetLaneOverride { lane: 7, on: false });
        assert_ne!(on, Command::SetLaneOverride { lane: 8, on: true });
        assert_ne!(on, Command::Stop);
        // Die volle Breite der Kennung passt.
        assert_eq!(
            Command::SetLaneOverride {
                lane: u32::MAX,
                on: false
            },
            Command::SetLaneOverride {
                lane: u32::MAX,
                on: false
            }
        );
        assert!(std::mem::size_of::<Command>() <= 16);
    }

    #[test]
    fn seek_and_set_loop_compare_by_value() {
        assert_eq!(Command::Seek { tick: 3840 }, Command::Seek { tick: 3840 });
        assert_ne!(Command::Seek { tick: 0 }, Command::Seek { tick: 1 });
        // Die volle Breite passt, auch weit hinter jedem realistischen Song.
        assert_eq!(
            Command::Seek { tick: u64::MAX },
            Command::Seek { tick: u64::MAX }
        );
        assert_eq!(Command::SetLoop { on: true }, Command::SetLoop { on: true });
        assert_ne!(
            Command::SetLoop { on: true },
            Command::SetLoop { on: false }
        );
        assert_ne!(Command::Seek { tick: 0 }, Command::Stop);
    }

    #[test]
    fn position_carries_tick_and_plan() {
        let event = Event::Position {
            tick: 7 * 3840 + 960,
            plan: 3,
        };
        match event {
            Event::Position { tick, plan } => {
                assert_eq!(tick, 7 * 3840 + 960);
                assert_eq!(plan, 3);
            }
            other => panic!("unerwartetes Ereignis: {other:?}"),
        }
        assert_ne!(
            Event::Position { tick: 1, plan: 0 },
            Event::Position { tick: 1, plan: 1 }
        );
        assert_ne!(
            Event::Position { tick: 0, plan: 0 },
            Event::Playhead { step: 0 }
        );
    }

    #[test]
    fn new_variants_stay_copy_and_small() {
        // Größe und `!needs_drop` gelten für das ganze Enum, hier zur Sicherheit noch einmal
        // ausdrücklich mit den neuen Varianten als Werte.
        let commands = [
            Command::Seek { tick: u64::MAX },
            Command::SetLoop { on: true },
        ];
        let copied = commands;
        assert_eq!(commands, copied);
        let position = Event::Position {
            tick: u64::MAX,
            plan: u32::MAX,
        };
        let copied = position;
        assert_eq!(position, copied);
        assert!(std::mem::size_of::<Command>() <= 16);
        assert!(std::mem::size_of::<Event>() <= 24);
    }
}
