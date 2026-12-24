//! Standard MIDI Dateien lesen und schreiben (ADR 0069).
//!
//! Gelesen werden Format 0 und 1 mit Noten, Tempo, Taktart und Spurnamen. Was sonst in der Datei
//! steht, wird übersprungen und gezählt ([`MidiSkipped`]). Fremde Dateien sind nicht
//! vertrauenswürdig: jede Länge wird gegen den Rest der Datei geprüft, keine Angabe aus der Datei
//! bestimmt eine Allokation, und Größe, Noten, Spuren und Dauer sind begrenzt.
//!
//! Zeiten rechnet der Leser auf die Auflösung des Aufrufers um (Ticks pro Viertel).

use std::fmt;
use std::io;
use std::path::Path;

/// Größte Datei in Bytes. Schon sehr dichte Partituren bleiben unter einem Megabyte.
pub const MAX_MIDI_BYTES: u64 = 16 * 1024 * 1024;
/// Höchstzahl der Noten einer Datei.
pub const MAX_MIDI_NOTES: usize = 200_000;
/// Höchstzahl der Spuren mit Noten, so viele kennt der Mixer der Engine.
pub const MAX_MIDI_TRACKS: usize = 128;
/// Höchstzahl der Tempo Wechsel und, getrennt gezählt, der Taktart Wechsel.
pub const MAX_MIDI_CHANGES: usize = 20_000;
/// Längste Datei in Vierteln, bei 120 BPM knapp 28 Stunden. Beim Schreiben mit höchstens
/// 1342 Ticks pro Viertel passt damit jeder Abstand in vier Byte.
pub const MAX_MIDI_QUARTERS: u64 = 200_000;
#[cfg(test)]
/// Längster Name in Zeichen, der Rest fällt weg.
const MAX_NAME_CHARS: usize = 128;
#[cfg(test)]
/// Größte Zahl, die die Datei als Länge oder Abstand ausdrücken kann.
const MAX_VARLEN: u64 = 0x0FFF_FFFF;

/// Eine Note.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct MidiNote {
    /// Beginn in Ticks ab Anfang der Datei.
    pub start: u64,
    /// Tonhöhe, 0 bis 127.
    pub pitch: u8,
    /// Länge in Ticks, mindestens 1.
    pub length: u64,
    /// Anschlagstärke, 1 bis 127.
    pub velocity: u8,
}

/// Eine Spur.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MidiTrack {
    /// Name aus der Datei.
    pub name: Option<String>,
    /// Kanal (0 bis 15), `None` wenn die Spur mehrere mischt oder keine Note hat.
    pub channel: Option<u8>,
    /// Die Noten, nach Beginn und Tonhöhe sortiert.
    pub notes: Vec<MidiNote>,
}

/// Ein Tempo ab einem Tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiTempo {
    /// Ab wann es gilt.
    pub tick: u64,
    /// Mikrosekunden pro Viertel, nie 0.
    pub micros_per_quarter: u32,
}

/// Eine Taktart ab einem Tick.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidiTimeSig {
    /// Ab wann sie gilt.
    pub tick: u64,
    /// Zähler, nie 0.
    pub num: u8,
    /// Nenner, eine Zweierpotenz.
    pub den: u8,
}

/// Wie viele Ereignisse beim Lesen weggefallen sind.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MidiSkipped {
    /// Controller (Pedal, Modulation, Lautstärke und so weiter).
    pub controllers: usize,
    /// Pitchbend.
    pub pitch_bends: usize,
    /// Aftertouch je Taste und je Kanal.
    pub pressure: usize,
    /// Programmwechsel.
    pub programs: usize,
    /// SysEx Nachrichten.
    pub sysex: usize,
    /// Texte, Marker, Tonarten und alles Unbekannte.
    pub other: usize,
}

/// Der Inhalt einer Datei, soweit rustdaw ihn kennt.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MidiFile {
    /// Name des Stücks: bei Format 0 der Spurname, bei Format 1 der Name einer ersten Spur ohne
    /// Noten.
    pub name: Option<String>,
    /// Die Spuren. Format 0 ist nach Kanälen aufgeteilt.
    pub tracks: Vec<MidiTrack>,
    /// Tempo Wechsel, nach Tick sortiert, je Tick höchstens einer.
    pub tempos: Vec<MidiTempo>,
    /// Taktart Wechsel, nach Tick sortiert, je Tick höchstens einer.
    pub time_sigs: Vec<MidiTimeSig>,
    /// Was beim Lesen wegfiel. Beim Schreiben ohne Bedeutung.
    pub skipped: MidiSkipped,
}

/// Warum eine Datei nicht gelesen oder geschrieben werden kann.
#[derive(Debug)]
pub enum MidiError {
    /// Zugriff auf die Datei gescheitert.
    Io(io::Error),
    /// Kein `MThd` am Anfang.
    NotMidi,
    /// Die Datei endet mitten in einer Angabe.
    Truncated,
    /// Ein Teil der Datei widerspricht dem Format.
    Broken(&'static str),
    /// Format 2 oder unbekannt.
    Format(u16),
    /// Die Zeiten zählen Bilder statt Viertel.
    Smpte,
    /// Mehr als [`MAX_MIDI_BYTES`].
    TooLarge,
    /// Mehr als [`MAX_MIDI_NOTES`].
    TooManyNotes,
    /// Mehr als [`MAX_MIDI_TRACKS`], beim Schreiben mehr als das Format zählt.
    TooManyTracks,
    /// Mehr als [`MAX_MIDI_CHANGES`].
    TooManyChanges,
    /// Länger als [`MAX_MIDI_QUARTERS`].
    TooLong,
    /// Die Auflösung passt nicht in den Kopf der Datei (1 bis 32767).
    Resolution(u64),
}

impl fmt::Display for MidiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(e) => write!(f, "{e}"),
            Self::NotMidi => f.write_str("keine MIDI Datei"),
            Self::Truncated => f.write_str("die MIDI Datei ist abgeschnitten"),
            Self::Broken(what) => write!(f, "die MIDI Datei ist beschädigt ({what})"),
            Self::Format(2) => f.write_str("MIDI Format 2 wird nicht unterstützt, nur 0 und 1"),
            Self::Format(n) => write!(f, "unbekanntes MIDI Format {n}"),
            Self::Smpte => f.write_str("MIDI Dateien mit SMPTE Zeitbasis werden nicht unterstützt"),
            Self::TooLarge => write!(f, "größer als {} MB", MAX_MIDI_BYTES / (1024 * 1024)),
            Self::TooManyNotes => write!(f, "mehr als {MAX_MIDI_NOTES} Noten"),
            Self::TooManyTracks => write!(f, "mehr als {MAX_MIDI_TRACKS} Spuren mit Noten"),
            Self::TooManyChanges => {
                write!(
                    f,
                    "mehr als {MAX_MIDI_CHANGES} Wechsel von Tempo oder Taktart"
                )
            }
            Self::TooLong => write!(f, "länger als {MAX_MIDI_QUARTERS} Viertel"),
            Self::Resolution(n) => write!(f, "{n} Ticks pro Viertel gehen in keine MIDI Datei"),
        }
    }
}

impl std::error::Error for MidiError {}

impl From<io::Error> for MidiError {
    fn from(e: io::Error) -> Self {
        Self::Io(e)
    }
}

/// Liest eine Datei, Zeiten in `ppq` Ticks pro Viertel. Blockiert, nie im Audio Thread rufen.
pub fn read_midi(_path: impl AsRef<Path>, ppq: u64) -> Result<MidiFile, MidiError> {
    parse_midi(&[], ppq)
}

/// Schreibt `file` als Format 1.
pub fn write_midi(_path: impl AsRef<Path>, file: &MidiFile, ppq: u64) -> Result<(), MidiError> {
    encode_midi(file, ppq).map(drop)
}

/// Liest den Inhalt einer Datei, Zeiten in `ppq` Ticks pro Viertel.
pub fn parse_midi(_bytes: &[u8], _ppq: u64) -> Result<MidiFile, MidiError> {
    Err(MidiError::NotMidi)
}

/// Der Kanal für die Spur `index`, wenn sie keinen mitbringt.
#[must_use]
pub fn default_channel(_index: usize) -> u8 {
    0
}

/// Der Inhalt als Datei im Format 1.
pub fn encode_midi(_file: &MidiFile, _ppq: u64) -> Result<Vec<u8>, MidiError> {
    Err(MidiError::NotMidi)
}

#[cfg(test)]
#[path = "midifile_tests.rs"]
mod tests;
