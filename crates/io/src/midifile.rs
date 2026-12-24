//! Standard MIDI Dateien lesen und schreiben (ADR 0069).
//!
//! Gelesen werden Format 0 und 1 mit Noten, Tempo, Taktart und Spurnamen. Was sonst in der Datei
//! steht, wird übersprungen und gezählt ([`MidiSkipped`]). Fremde Dateien sind nicht
//! vertrauenswürdig: jede Länge wird gegen den Rest der Datei geprüft, keine Angabe aus der Datei
//! bestimmt eine Allokation, und Größe, Noten, Spuren und Dauer sind begrenzt.
//!
//! Zeiten rechnet der Leser auf die Auflösung des Aufrufers um (Ticks pro Viertel).

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io::{self, Read};
use std::path::Path;

use crate::WriteError;
use crate::write::atomic;

/// Größte Datei in Bytes. Schon sehr dichte Partituren bleiben unter einem Megabyte.
pub const MAX_MIDI_BYTES: u64 = 16 * 1024 * 1024;
/// Höchstzahl der Noten einer Datei.
pub const MAX_MIDI_NOTES: usize = 200_000;
/// Höchstzahl der Spuren mit Noten, so viele kennt der Mixer der Engine.
pub const MAX_MIDI_TRACKS: usize = 128;
/// Höchstzahl der Tempo Wechsel und, getrennt gezählt, der Taktart Wechsel. Eine Tempo Rampe
/// steht in der Datei als viele kleine Stufen.
pub const MAX_MIDI_CHANGES: usize = 100_000;
/// Längste Datei in Vierteln, bei 120 BPM knapp 28 Stunden. Beim Schreiben mit höchstens
/// 1342 Ticks pro Viertel passt damit jeder Abstand in vier Byte.
pub const MAX_MIDI_QUARTERS: u64 = 200_000;
/// Längster Name in Zeichen, der Rest fällt weg.
const MAX_NAME_CHARS: usize = 128;
/// Größte Zahl, die die Datei als Länge oder Abstand ausdrücken kann.
const MAX_VARLEN: u64 = 0x0FFF_FFFF;
/// Kanal 10 (hier 9) ist nach General MIDI das Schlagzeug.
const DRUM_CHANNEL: u8 = 9;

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
pub fn read_midi(path: impl AsRef<Path>, ppq: u64) -> Result<MidiFile, MidiError> {
    let path = path.as_ref();
    // Vor dem Öffnen: eine benannte Pipe würde sonst warten, bis jemand hineinschreibt.
    if !std::fs::metadata(path)?.is_file() {
        return Err(MidiError::NotMidi);
    }
    let mut bytes = Vec::new();
    // Die gemeldete Größe kann veralten, gezählt wird beim Lesen.
    std::fs::File::open(path)?
        .take(MAX_MIDI_BYTES + 1)
        .read_to_end(&mut bytes)?;
    parse_midi(&bytes, ppq)
}

/// Schreibt `file` als Format 1, atomar wie [`crate::write_wav`]. Eine vorhandene Datei wird
/// ersetzt.
pub fn write_midi(path: impl AsRef<Path>, file: &MidiFile, ppq: u64) -> Result<(), MidiError> {
    let bytes = encode_midi(file, ppq)?;
    atomic(path.as_ref(), |tmp| {
        std::fs::write(tmp, &bytes).map_err(WriteError::Io)
    })
    .map_err(|e| match e {
        WriteError::Io(e) => MidiError::Io(e),
        other => MidiError::Io(io::Error::other(other.to_string())),
    })
}

/// Liest den Inhalt einer Datei, Zeiten in `ppq` Ticks pro Viertel.
pub fn parse_midi(bytes: &[u8], ppq: u64) -> Result<MidiFile, MidiError> {
    if bytes.len() as u64 > MAX_MIDI_BYTES {
        return Err(MidiError::TooLarge);
    }
    let mut file = Bytes(bytes);
    if file.take(4).ok() != Some(b"MThd".as_slice()) {
        return Err(MidiError::NotMidi);
    }
    let length = file.u32()?;
    let mut head = Bytes(file.take(length as usize)?);
    let (format, count, division) = (head.u16()?, head.u16()?, head.u16()?);
    if format > 1 {
        return Err(MidiError::Format(format));
    }
    if division & 0x8000 != 0 {
        return Err(MidiError::Smpte);
    }
    if division == 0 {
        return Err(MidiError::Broken("0 Ticks pro Viertel"));
    }

    let mut reader = Reader {
        division: u64::from(division),
        ppq,
        notes: 0,
        out: MidiFile::default(),
    };
    let mut tracks = Vec::new();
    while tracks.len() < usize::from(count) {
        let kind = file.take(4)?;
        let length = file.u32()?;
        let chunk = file.take(length as usize)?;
        // Unbekannte Blöcke sind laut Standard zu übergehen.
        if kind == b"MTrk" {
            tracks.push(reader.track(chunk)?);
        }
    }
    let mut out = reader.out;
    if format == 0 {
        split_channels(&mut out, tracks);
    } else {
        if tracks.first().is_some_and(|t| t.notes.is_empty()) {
            out.name = tracks.remove(0).name;
        }
        out.tracks = tracks.into_iter().map(RawTrack::whole).collect();
    }
    if out.tracks.iter().filter(|t| !t.notes.is_empty()).count() > MAX_MIDI_TRACKS {
        return Err(MidiError::TooManyTracks);
    }
    // Bei gleichem Tick gilt das spätere Ereignis der Datei: umgedreht steht es vorn und bleibt.
    out.tempos.reverse();
    out.tempos.sort_by_key(|t| t.tick);
    out.tempos.dedup_by_key(|t| t.tick);
    out.time_sigs.reverse();
    out.time_sigs.sort_by_key(|t| t.tick);
    out.time_sigs.dedup_by_key(|t| t.tick);
    Ok(out)
}

/// Format 0: je Kanal eine Spur, in der Reihenfolge der Kanäle.
fn split_channels(out: &mut MidiFile, tracks: Vec<RawTrack>) {
    let mut channels: [Vec<MidiNote>; 16] = Default::default();
    for track in tracks {
        out.name = out.name.take().or(track.name);
        for (channel, note) in track.notes {
            channels[usize::from(channel & 0x0F)].push(note);
        }
    }
    for (channel, mut notes) in (0u8..).zip(channels) {
        if !notes.is_empty() {
            notes.sort_unstable();
            out.tracks.push(MidiTrack {
                name: None,
                channel: Some(channel),
                notes,
            });
        }
    }
}

/// Der ungelesene Rest eines Blocks. Jeder Zugriff prüft die Länge.
struct Bytes<'a>(&'a [u8]);

impl<'a> Bytes<'a> {
    fn take(&mut self, n: usize) -> Result<&'a [u8], MidiError> {
        let (head, rest) = self.0.split_at_checked(n).ok_or(MidiError::Truncated)?;
        self.0 = rest;
        Ok(head)
    }

    fn u8(&mut self) -> Result<u8, MidiError> {
        let (&byte, rest) = self.0.split_first().ok_or(MidiError::Truncated)?;
        self.0 = rest;
        Ok(byte)
    }

    fn u16(&mut self) -> Result<u16, MidiError> {
        Ok(u16::from_be_bytes([self.u8()?, self.u8()?]))
    }

    fn u32(&mut self) -> Result<u32, MidiError> {
        Ok(u32::from_be_bytes([
            self.u8()?,
            self.u8()?,
            self.u8()?,
            self.u8()?,
        ]))
    }

    /// Eine Zahl mit variabler Länge, höchstens vier Byte.
    fn varlen(&mut self) -> Result<u32, MidiError> {
        let mut value = 0;
        for _ in 0..4 {
            let byte = self.u8()?;
            value = value << 7 | u32::from(byte & 0x7F);
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(MidiError::Broken("Zahl mit mehr als vier Byte"))
    }

    /// Ein Datenbyte, das oberste Bit muss frei sein.
    fn data(&mut self) -> Result<u8, MidiError> {
        match self.u8()? {
            byte @ 0..=0x7F => Ok(byte),
            _ => Err(MidiError::Broken("Status statt Datenbyte")),
        }
    }
}

/// Eine gelesene Spur, jede Note mit ihrem Kanal.
struct RawTrack {
    name: Option<String>,
    notes: Vec<(u8, MidiNote)>,
}

impl RawTrack {
    fn whole(self) -> MidiTrack {
        let first = self.notes.first().map(|&(channel, _)| channel);
        let channel = first.filter(|c| self.notes.iter().all(|(other, _)| other == c));
        let mut notes: Vec<MidiNote> = self.notes.into_iter().map(|(_, note)| note).collect();
        notes.sort_unstable();
        MidiTrack {
            name: self.name,
            channel,
            notes,
        }
    }
}

/// Eine Note der Datei in deren Ticks, `end` fehlt, solange sie klingt.
struct Sounding {
    channel: u8,
    pitch: u8,
    velocity: u8,
    start: u64,
    end: Option<u64>,
}

/// Was über alle Spuren einer Datei gesammelt wird.
struct Reader {
    division: u64,
    ppq: u64,
    notes: usize,
    out: MidiFile,
}

impl Reader {
    /// Ticks der Datei in Ticks des Aufrufers, gerundet.
    fn convert(&self, tick: u64) -> u64 {
        tick.saturating_mul(self.ppq)
            .saturating_add(self.division / 2)
            / self.division
    }

    fn in_range(&self, tick: u64) -> Result<u64, MidiError> {
        if tick > self.last_tick() {
            return Err(MidiError::TooLong);
        }
        Ok(tick)
    }

    fn last_tick(&self) -> u64 {
        self.division * MAX_MIDI_QUARTERS
    }

    /// Liest eine Spur. Jeder Durchlauf verbraucht mindestens ein Byte.
    fn track(&mut self, chunk: &[u8]) -> Result<RawTrack, MidiError> {
        let mut bytes = Bytes(chunk);
        let mut name = None;
        let mut notes: Vec<Sounding> = Vec::new();
        // Klingende Noten je Kanal und Tonhöhe: ein Aus beendet die älteste.
        let mut open: HashMap<(u8, u8), VecDeque<usize>> = HashMap::new();
        let mut running = None;
        let mut now = 0u64;
        // Ohne "Ende der Spur" gilt das Ende des Blocks.
        while !bytes.0.is_empty() {
            now = now.saturating_add(u64::from(bytes.varlen()?));
            let status = match bytes.0.first() {
                Some(&byte) if byte >= 0x80 => {
                    bytes.u8()?;
                    byte
                }
                Some(_) => running.ok_or(MidiError::Broken("Datenbyte ohne Status"))?,
                None => return Err(MidiError::Truncated),
            };
            let channel = status & 0x0F;
            // Großzügig: Meta und SysEx heben den laufenden Status nicht auf.
            if status < 0xF0 {
                running = Some(status);
            }
            match status & 0xF0 {
                0x80 | 0x90 => {
                    let (pitch, velocity) = (bytes.data()?, bytes.data()?);
                    if status & 0xF0 == 0x90 && velocity > 0 {
                        self.notes += 1;
                        if self.notes > MAX_MIDI_NOTES {
                            return Err(MidiError::TooManyNotes);
                        }
                        open.entry((channel, pitch))
                            .or_default()
                            .push_back(notes.len());
                        notes.push(Sounding {
                            channel,
                            pitch,
                            velocity,
                            start: self.in_range(now)?,
                            end: None,
                        });
                    } else if let Some(i) = open
                        .get_mut(&(channel, pitch))
                        .and_then(VecDeque::pop_front)
                        && let Some(note) = notes.get_mut(i)
                    {
                        note.end = Some(self.in_range(now)?);
                    }
                }
                0xA0 => {
                    bytes.data()?;
                    bytes.data()?;
                    self.out.skipped.pressure += 1;
                }
                0xB0 => {
                    bytes.data()?;
                    bytes.data()?;
                    self.out.skipped.controllers += 1;
                }
                0xC0 => {
                    bytes.data()?;
                    self.out.skipped.programs += 1;
                }
                0xD0 => {
                    bytes.data()?;
                    self.out.skipped.pressure += 1;
                }
                0xE0 => {
                    bytes.data()?;
                    bytes.data()?;
                    self.out.skipped.pitch_bends += 1;
                }
                _ => match status {
                    0xF0 | 0xF7 => {
                        let length = bytes.varlen()?;
                        bytes.take(length as usize)?;
                        self.out.skipped.sysex += 1;
                    }
                    0xFF => {
                        let kind = bytes.u8()?;
                        let length = bytes.varlen()?;
                        let data = bytes.take(length as usize)?;
                        match kind {
                            0x2F => break,
                            0x03 if name.is_none() => name = Some(clean_name(&decode_text(data))),
                            _ => self.meta(kind, data, now)?,
                        }
                    }
                    // Nachrichten eines Kabels, die in einer Datei nichts verloren haben.
                    _ => {
                        let length = match status {
                            0xF1 | 0xF3 => 1,
                            0xF2 => 2,
                            _ => 0,
                        };
                        bytes.take(length)?;
                        self.out.skipped.other += 1;
                    }
                },
            }
        }
        // Was am Ende noch klingt, endet mit der Spur.
        let last = now.min(self.last_tick());
        let notes = notes
            .into_iter()
            .map(|n| {
                let start = self.convert(n.start);
                let end = self.convert(n.end.unwrap_or(last));
                let note = MidiNote {
                    start,
                    pitch: n.pitch,
                    length: end.saturating_sub(start).max(1),
                    velocity: n.velocity,
                };
                (n.channel, note)
            })
            .collect();
        Ok(RawTrack {
            name: name.filter(|n| !n.is_empty()),
            notes,
        })
    }

    /// Tempo und Taktart, alles andere zählt als weggelassen.
    fn meta(&mut self, kind: u8, data: &[u8], now: u64) -> Result<(), MidiError> {
        match (kind, data) {
            (0x51, &[a, b, c]) if data != [0, 0, 0] => {
                let tick = self.convert(self.in_range(now)?);
                self.out.tempos.push(MidiTempo {
                    tick,
                    micros_per_quarter: u32::from_be_bytes([0, a, b, c]),
                });
            }
            (0x58, &[num @ 1..=u8::MAX, power @ 0..=7, ..]) => {
                let tick = self.convert(self.in_range(now)?);
                self.out.time_sigs.push(MidiTimeSig {
                    tick,
                    num,
                    den: 1 << power,
                });
            }
            _ => self.out.skipped.other += 1,
        }
        if self.out.tempos.len() > MAX_MIDI_CHANGES || self.out.time_sigs.len() > MAX_MIDI_CHANGES {
            return Err(MidiError::TooManyChanges);
        }
        Ok(())
    }
}

/// Text einer Datei: UTF-8, sonst Latin-1, wie es ältere Programme schreiben.
fn decode_text(data: &[u8]) -> String {
    // Mehr als das braucht ein Name nie, ein Zeichen hat höchstens vier Byte.
    let cut = data.get(..MAX_NAME_CHARS * 8);
    let data = cut.unwrap_or(data);
    match std::str::from_utf8(data) {
        Ok(text) => text.to_owned(),
        // Nur das letzte Zeichen ist zerschnitten, durch die Kürzung hier. Ungekürzt ist dasselbe
        // Bild ein Buchstabe in Latin-1 am Ende, etwa in "Café".
        Err(e) if cut.is_some() && e.error_len().is_none() => {
            String::from_utf8_lossy(&data[..e.valid_up_to()]).into()
        }
        Err(_) => data.iter().map(|&b| char::from(b)).collect(),
    }
}

/// Ein Name ohne Steuerzeichen und Rand, höchstens [`MAX_NAME_CHARS`] Zeichen.
fn clean_name(name: &str) -> String {
    let clean: String = name.chars().filter(|c| !c.is_control()).collect();
    let short: String = clean.trim().chars().take(MAX_NAME_CHARS).collect();
    short.trim_end().to_owned()
}

/// Der Kanal für die Spur `index`, wenn sie keinen mitbringt: reihum, ohne das Schlagzeug.
#[must_use]
pub fn default_channel(index: usize) -> u8 {
    let channel = u8::try_from(index % 15).unwrap_or(0);
    channel + u8::from(channel >= DRUM_CHANNEL)
}

/// Der Inhalt als Datei im Format 1: zuerst eine Spur mit Name, Tempo und Taktart, dann jede Spur
/// für sich. Zeiten sind in `ppq` Ticks pro Viertel.
pub fn encode_midi(file: &MidiFile, ppq: u64) -> Result<Vec<u8>, MidiError> {
    let division = u16::try_from(ppq)
        .ok()
        .filter(|d| (1..0x8000).contains(d))
        .ok_or(MidiError::Resolution(ppq))?;
    let count = u16::try_from(file.tracks.len())
        .ok()
        .and_then(|n| n.checked_add(1))
        .ok_or(MidiError::TooManyTracks)?;

    let mut out = b"MThd\0\0\0\x06\0\x01".to_vec();
    out.extend(count.to_be_bytes());
    out.extend(division.to_be_bytes());

    // Sortiert nach Tick, bei gleichem Tick die Taktart zuerst.
    let mut changes: Vec<(u64, u8, Vec<u8>)> = Vec::new();
    for sig in &file.time_sigs {
        let power = u8::try_from(sig.den.trailing_zeros().min(7)).unwrap_or(0);
        changes.push((
            sig.tick,
            0,
            vec![0xFF, 0x58, 4, sig.num.max(1), power, 24, 8],
        ));
    }
    for tempo in &file.tempos {
        let [_, a, b, c] = tempo.micros_per_quarter.clamp(1, 0xFF_FFFF).to_be_bytes();
        changes.push((tempo.tick, 1, vec![0xFF, 0x51, 3, a, b, c]));
    }
    changes.sort();
    let changes = changes.into_iter().map(|(tick, _, event)| (tick, event));
    push_track(&mut out, file.name.as_deref(), changes)?;

    for (index, track) in file.tracks.iter().enumerate() {
        let channel = track.channel.unwrap_or_else(|| default_channel(index)) & 0x0F;
        // Aus vor Ein beim selben Tick, sonst bräche ein Aus die nächste gleiche Note ab.
        let mut events: Vec<(u64, bool, u8, u8)> = Vec::with_capacity(track.notes.len() * 2);
        for note in &track.notes {
            let pitch = note.pitch.min(127);
            let end = note.start.saturating_add(note.length.max(1));
            events.push((note.start, true, pitch, note.velocity.clamp(1, 127)));
            events.push((end, false, pitch, 64));
        }
        events.sort_unstable();
        let events = events.into_iter().map(|(tick, on, pitch, velocity)| {
            let status = if on { 0x90 } else { 0x80 } | channel;
            (tick, [status, pitch, velocity])
        });
        push_track(&mut out, track.name.as_deref(), events)?;
    }
    Ok(out)
}

/// Hängt eine Spur aus Ereignissen in zeitlicher Reihenfolge an.
fn push_track(
    out: &mut Vec<u8>,
    name: Option<&str>,
    events: impl Iterator<Item = (u64, impl AsRef<[u8]>)>,
) -> Result<(), MidiError> {
    out.extend(b"MTrk\0\0\0\0");
    let body = out.len();
    let name = clean_name(name.unwrap_or_default());
    if !name.is_empty() {
        out.extend([0, 0xFF, 0x03]);
        push_varlen(out, name.len() as u64)?;
        out.extend(name.as_bytes());
    }
    let mut now = 0;
    for (tick, event) in events {
        push_varlen(out, tick.saturating_sub(now))?;
        out.extend(event.as_ref());
        now = tick;
    }
    out.extend([0, 0xFF, 0x2F, 0]);
    let length = u32::try_from(out.len() - body).map_err(|_| MidiError::TooLarge)?;
    out[body - 4..body].copy_from_slice(&length.to_be_bytes());
    Ok(())
}

/// Hängt eine Zahl mit variabler Länge an.
fn push_varlen(out: &mut Vec<u8>, value: u64) -> Result<(), MidiError> {
    if value > MAX_VARLEN {
        return Err(MidiError::TooLong);
    }
    for shift in [21, 14, 7] {
        if value >> shift != 0 {
            out.push((value >> shift & 0x7F) as u8 | 0x80);
        }
    }
    out.push((value & 0x7F) as u8);
    Ok(())
}

#[cfg(test)]
#[path = "midifile_tests.rs"]
mod tests;
