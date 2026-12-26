//! Steuerkanal zwischen DAW und Plugin Prozess (ADR 0023, Stufe 2).
//!
//! Ein Unix Socket, zeilenweise Text wie `record`, nur außerhalb des Audio Threads. Die DAW
//! schickt eine [`Request`], der Host antwortet mit einer oder mehreren [`Reply`] Zeilen. Gleich
//! nach dem Start meldet der Host einmal [`Reply::Ready`], [`Reply::Unsupported`] oder
//! [`Reply::Error`].
//!
//! Alles, was vom Host kommt, ist fremde Eingabe: Zeilen sind auf [`MAX_LINE`] Bytes begrenzt,
//! Zahlen müssen endlich sein und in ihren Grenzen liegen, sonst ist die Zeile ein
//! Protokollfehler.

use std::io::{self, BufRead};

use crate::record::{escape, unescape};

/// So viele Ausgänge eines Plugins neben dem Haupt Ausgang werden bedient.
pub const EXTRA_OUTPUTS: u32 = 15;
/// Nummer in [`crate::client::Control::number`]: Druck auf die ganze Tastatur (Channel Pressure).
pub const CONTROL_PRESSURE: u8 = 128;
/// Nummer in [`crate::client::Control::number`]: das Pitch Rad.
pub const CONTROL_PITCH: u8 = 129;

/// Längste Zeile in Bytes, ohne Zeilenende.
pub const MAX_LINE: usize = 4096;
/// Höchstens so viele Parameter je Plugin werden übertragen.
pub const MAX_PARAMS: usize = 16_384;
/// Höchstens so viele Presets je Plugin werden übertragen.
pub const MAX_PRESETS: usize = 4096;
/// Längster Name eines Presets in Zeichen, der Rest fällt weg.
pub const MAX_PRESET_NAME: usize = 120;
/// Höchste Latenz in Frames, die angenommen wird (etwa 22 Sekunden bei 48 kHz).
pub const MAX_LATENCY: u32 = 1 << 20;

/// Größter Zustand eines Plugins in Bytes (`clap.state`), der übertragen wird. Sampler mit
/// eingebetteten Samples brauchen viel, ohne Grenze könnte ein Plugin die DAW sprengen.
pub const MAX_STATE: usize = 64 << 20;

/// Ein Parameter eines Plugins, aus der Erweiterung `clap.params`.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    /// Stabile ID des Parameters.
    pub id: u32,
    /// Anzeigename.
    pub name: String,
    /// Kleinster Wert.
    pub min: f64,
    /// Größter Wert.
    pub max: f64,
    /// Standardwert.
    pub default: f64,
    /// Aktueller Wert, wie ihn das Plugin meldet.
    pub value: f64,
    /// Nur ganze Werte.
    pub stepped: bool,
    /// Nicht zum Verstellen gedacht: versteckt oder nur zum Lesen.
    pub hidden: bool,
    /// Darf von einer Automation geführt werden.
    pub automatable: bool,
    /// Aktueller Wert als Text des Plugins, leer wenn es keinen liefert.
    pub text: String,
}

/// Was der Host nach dem Laden über das Plugin weiß.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Caps {
    /// Hat ein eigenes Fenster, das hier geöffnet werden kann.
    pub gui: bool,
    /// Nimmt Noten an.
    pub notes: bool,
    /// Kann seinen Zustand sichern.
    pub state: bool,
    /// Hat einen Eingang für den Sidechain.
    pub sidechain: bool,
    /// Ausgänge neben dem Haupt Ausgang, höchstens [`EXTRA_OUTPUTS`].
    pub outputs: u8,
}

/// Laufender Stand einer Instanz.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Status {
    /// Latenz in Frames.
    pub latency: u32,
    /// Ob das Fenster offen ist.
    pub gui_open: bool,
    /// Ob sich der Zustand seit der letzten Abfrage geändert hat.
    pub changed: bool,
}

/// Nachricht der DAW an den Host.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    /// Liste der Parameter, Antwort [`Reply::Param`] Zeilen und [`Reply::End`].
    Params,
    /// Setzt einen Parameter ab dem nächsten Block, Antwort [`Reply::Ok`] oder [`Reply::Error`].
    Set {
        /// ID des Parameters.
        id: u32,
        /// Neuer Wert.
        value: f64,
    },
    /// Latenz des Plugins, Antwort [`Reply::Latency`].
    Latency,
    /// Laufender Stand, Antwort [`Reply::Status`].
    Status,
    /// Zustand sichern, Antwort [`Reply::State`] und direkt danach so viele rohe Bytes.
    SaveState,
    /// Zustand laden. Direkt nach der Zeile folgen so viele rohe Bytes. Antwort [`Reply::Ok`]
    /// oder [`Reply::Error`].
    LoadState(usize),
    /// Öffnet das Fenster des Plugins mit diesem Titel, Antwort [`Reply::Ok`] oder
    /// [`Reply::Error`].
    OpenGui(String),
    /// Schließt das Fenster, Antwort [`Reply::Ok`].
    CloseGui,
    /// Liste der Presets, Antwort [`Reply::Preset`] Zeilen und [`Reply::End`].
    Presets,
    /// Lädt das Preset an dieser Stelle der Liste, Antwort [`Reply::Ok`] oder [`Reply::Error`].
    LoadPreset(usize),
    /// Schaltet Sidechain Eingang und weitere Ausgänge ein oder aus. Antwort [`Reply::Ok`] oder
    /// [`Reply::Error`].
    Connect {
        /// Der Sidechain Eingang.
        side: bool,
        /// Alle weiteren Ausgänge.
        outputs: bool,
    },
    /// Beendet den Host, Antwort [`Reply::Bye`].
    Shutdown,
}

impl Request {
    /// Die Zeile ohne Zeilenende.
    pub fn encode(&self) -> String {
        match self {
            Self::Params => "params".into(),
            Self::Set { id, value } => format!("set {id} {value}"),
            Self::Latency => "latency".into(),
            Self::Status => "status".into(),
            Self::SaveState => "save".into(),
            Self::LoadState(len) => format!("load {len}"),
            Self::OpenGui(title) => format!("open {}", escape(title)),
            Self::CloseGui => "close".into(),
            Self::Presets => "presets".into(),
            Self::LoadPreset(index) => format!("preset {index}"),
            Self::Connect { side, outputs } => {
                format!("connect {} {}", u8::from(*side), u8::from(*outputs))
            }
            Self::Shutdown => "shutdown".into(),
        }
    }

    /// Liest eine Zeile aus [`Request::encode`].
    pub fn parse(line: &str) -> Option<Self> {
        if let Some(title) = line.strip_prefix("open ") {
            return Some(Self::OpenGui(unescape(title)?));
        }
        let mut parts = line.split(' ');
        let request = match parts.next()? {
            "params" => Self::Params,
            "set" => Self::Set {
                id: parts.next()?.parse().ok()?,
                value: finite(parts.next()?)?,
            },
            "latency" => Self::Latency,
            "status" => Self::Status,
            "save" => Self::SaveState,
            "load" => Self::LoadState(state_len(parts.next()?)?),
            "close" => Self::CloseGui,
            "presets" => Self::Presets,
            "preset" => Self::LoadPreset(parts.next()?.parse().ok()?),
            "connect" => Self::Connect {
                side: flag(parts.next()?)?,
                outputs: flag(parts.next()?)?,
            },
            "shutdown" => Self::Shutdown,
            _ => return None,
        };
        parts.next().is_none().then_some(request)
    }
}

/// Nachricht des Hosts an die DAW.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    /// Start gelungen, das Plugin verarbeitet ab jetzt Blöcke.
    Ready {
        /// Kanäle je Richtung.
        channels: u32,
        /// Latenz in Frames.
        latency: u32,
        /// Was das Plugin kann.
        caps: Caps,
    },
    /// Das Plugin passt nicht, etwa weil es keinen Audio Ausgang hat.
    Unsupported(String),
    /// Fehler, beim Start oder auf eine Anfrage.
    Error(String),
    /// Ein Parameter.
    Param(ParamInfo),
    /// Der Name eines Presets.
    Preset(String),
    /// Ende einer Liste.
    End,
    /// Anfrage ausgeführt.
    Ok,
    /// Latenz in Frames.
    Latency(u32),
    /// Laufender Stand.
    Status(Status),
    /// Zustand, direkt nach der Zeile folgen so viele rohe Bytes.
    State(usize),
    /// Der Host endet gleich.
    Bye,
}

impl Reply {
    /// Die Zeile ohne Zeilenende.
    pub fn encode(&self) -> String {
        match self {
            Self::Ready {
                channels,
                latency,
                caps,
            } => format!(
                "ready {channels} {latency} {} {} {} {} {}",
                u8::from(caps.gui),
                u8::from(caps.notes),
                u8::from(caps.state),
                u8::from(caps.sidechain),
                caps.outputs
            ),
            Self::Unsupported(text) => format!("unsupported {}", escape(text)),
            Self::Error(text) => format!("error {}", escape(text)),
            Self::Param(p) => format!(
                "param {} {} {} {} {} {} {} {} {}\t{}",
                p.id,
                p.min,
                p.max,
                p.default,
                p.value,
                u8::from(p.stepped),
                u8::from(p.hidden),
                u8::from(p.automatable),
                escape(&p.name.replace('\t', " ")),
                escape(&p.text)
            ),
            Self::Preset(name) => format!("preset {}", escape(name)),
            Self::End => "end".into(),
            Self::Ok => "ok".into(),
            Self::Latency(n) => format!("latency {n}"),
            Self::Status(s) => format!(
                "status {} {} {}",
                s.latency,
                u8::from(s.gui_open),
                u8::from(s.changed)
            ),
            Self::State(len) => format!("state {len}"),
            Self::Bye => "bye".into(),
        }
    }

    /// Liest eine Zeile aus [`Reply::encode`] und prüft die Zahlen.
    pub fn parse(line: &str) -> Option<Self> {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let reply = match word {
            "ready" => {
                let [channels, latency, gui, notes, state, sidechain, outputs] = fields(rest)?;
                Self::Ready {
                    channels: channels.parse().ok()?,
                    latency: latency_value(latency)?,
                    caps: Caps {
                        gui: flag(gui)?,
                        notes: flag(notes)?,
                        state: flag(state)?,
                        sidechain: flag(sidechain)?,
                        outputs: outputs
                            .parse()
                            .ok()
                            .filter(|&n| u32::from(n) <= EXTRA_OUTPUTS)?,
                    },
                }
            }
            "unsupported" => Self::Unsupported(unescape(rest)?),
            "error" => Self::Error(unescape(rest)?),
            "param" => Self::Param(parse_param(rest)?),
            "preset" => Self::Preset(unescape(rest)?),
            "end" if rest.is_empty() => Self::End,
            "ok" if rest.is_empty() => Self::Ok,
            "latency" => Self::Latency(latency_value(rest)?),
            "status" => {
                let [latency, gui_open, changed] = fields(rest)?;
                Self::Status(Status {
                    latency: latency_value(latency)?,
                    gui_open: flag(gui_open)?,
                    changed: flag(changed)?,
                })
            }
            "state" => Self::State(state_len(rest)?),
            "bye" if rest.is_empty() => Self::Bye,
            _ => return None,
        };
        Some(reply)
    }
}

fn finite(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

/// Genau `N` Wörter, durch einzelne Leerzeichen getrennt.
fn fields<const N: usize>(text: &str) -> Option<[&str; N]> {
    let words: Vec<_> = text.split(' ').take(N + 1).collect();
    words.try_into().ok()
}

fn flag(text: &str) -> Option<bool> {
    match text {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn state_len(text: &str) -> Option<usize> {
    text.parse().ok().filter(|&n| n <= MAX_STATE)
}

fn latency_value(text: &str) -> Option<u32> {
    text.parse().ok().filter(|&n| n <= MAX_LATENCY)
}

fn parse_param(text: &str) -> Option<ParamInfo> {
    let mut parts = text.splitn(9, ' ');
    let id = parts.next()?.parse().ok()?;
    let min = finite(parts.next()?)?;
    let max = finite(parts.next()?)?;
    let default = finite(parts.next()?)?;
    let value = finite(parts.next()?)?;
    let stepped = flag(parts.next()?)?;
    let hidden = flag(parts.next()?)?;
    let automatable = flag(parts.next()?)?;
    let (name, shown) = parts.next()?.split_once('\t')?;
    let (name, shown) = (unescape(name)?, unescape(shown)?);
    (min <= max).then_some(ParamInfo {
        id,
        name,
        min,
        max,
        default,
        value,
        stepped,
        hidden,
        automatable,
        text: shown,
    })
}

/// Liest eine Zeile ohne Zeilenende, höchstens [`MAX_LINE`] Bytes. `Ok(None)` am Ende des
/// Kanals, ein Fehler bei einer zu langen Zeile oder ungültigem UTF-8.
pub fn read_line(reader: &mut impl BufRead) -> io::Result<Option<String>> {
    let mut buf = Vec::new();
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return if buf.is_empty() {
                Ok(None)
            } else {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "Zeile ohne Ende",
                ))
            };
        }
        let (chunk, found) = match available.iter().position(|&b| b == b'\n') {
            Some(i) => (&available[..i], Some(i + 1)),
            None => (available, None),
        };
        if buf.len() + chunk.len() > MAX_LINE {
            return Err(io::Error::new(io::ErrorKind::InvalidData, "Zeile zu lang"));
        }
        buf.extend_from_slice(chunk);
        let used = found.unwrap_or(chunk.len());
        reader.consume(used);
        if found.is_some() {
            return String::from_utf8(buf)
                .map(Some)
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "kein UTF-8"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requests_round_trip() {
        for r in [
            Request::Params,
            Request::Set { id: 7, value: 0.25 },
            Request::Latency,
            Request::Status,
            Request::SaveState,
            Request::LoadState(MAX_STATE),
            Request::OpenGui("Spur 1: Hall\nneu".into()),
            Request::CloseGui,
            Request::Shutdown,
        ] {
            assert_eq!(Request::parse(&r.encode()), Some(r));
        }
        assert_eq!(Request::parse("set 1 NaN"), None);
        assert_eq!(Request::parse("set 1 0.5 x"), None);
        let connect = Request::Connect {
            side: true,
            outputs: false,
        };
        assert_eq!(Request::parse(&connect.encode()), Some(connect));
        assert_eq!(Request::parse("connect 1"), None);
        assert_eq!(Reply::parse("ready 2 0 1 1 1 1 16"), None, "zu viele");
        assert_eq!(Request::parse("bogus"), None);
        assert_eq!(
            Request::parse(&format!("load {}", MAX_STATE + 1)),
            None,
            "Zustand zu groß"
        );
    }

    #[test]
    fn replies_round_trip() {
        for r in [
            Reply::Ready {
                channels: 2,
                latency: 64,
                caps: Caps {
                    gui: true,
                    notes: false,
                    state: true,
                    sidechain: true,
                    outputs: 15,
                },
            },
            Reply::Status(Status {
                latency: 9,
                gui_open: true,
                changed: false,
            }),
            Reply::State(12),
            Reply::Unsupported("mono\nnur".into()),
            Reply::Error("kaputt \\ sehr".into()),
            Reply::Param(ParamInfo {
                id: 3,
                name: "Dry / Wet mix".into(),
                min: -1.5,
                max: 1e9,
                default: 0.1,
                value: 0.30000000000000004,
                stepped: true,
                hidden: false,
                automatable: true,
                text: "30 %".into(),
            }),
            Reply::End,
            Reply::Ok,
            Reply::Latency(0),
            Reply::Bye,
        ] {
            assert_eq!(Reply::parse(&r.encode()), Some(r));
        }
    }

    #[test]
    fn foreign_replies_out_of_bounds_are_rejected() {
        for line in [
            "param 1 0 1 0.5 inf 0 0 1 Gain\t",
            "param 1 2 1 1 1 0 0 1 umgekehrt\t",
            "param x 0 1 0 0 0 0 1 Gain\t",
            "param 1 0 1 0 0 0 2 1 Gain\t",
            "param 1 0 1 0 0 0 0 2 Gain\t",
            "param 1 0 1 0 0 0 0 1 ohne Text",
            "state 99999999999",
            "status 1 1",
            "status 1 1 1 1",
            "param 1 0 1 0 0",
            "latency 99999999",
            "latency -1",
            "ready 2",
            "ok extra",
            "",
            "error offen\\",
        ] {
            assert_eq!(Reply::parse(line), None, "{line:?}");
        }
    }

    #[test]
    fn lines_are_capped() {
        let mut input = io::Cursor::new(b"ok\nlatency 3\nohne ende".to_vec());
        assert_eq!(read_line(&mut input).unwrap().as_deref(), Some("ok"));
        assert_eq!(read_line(&mut input).unwrap().as_deref(), Some("latency 3"));
        assert!(read_line(&mut input).is_err());
        let mut empty = io::Cursor::new(Vec::new());
        assert_eq!(read_line(&mut empty).unwrap(), None);
        let long = vec![b'a'; MAX_LINE + 1];
        assert!(read_line(&mut io::Cursor::new(long)).is_err());
    }
}
