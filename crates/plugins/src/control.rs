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

/// Längste Zeile in Bytes, ohne Zeilenende.
pub const MAX_LINE: usize = 4096;
/// Höchstens so viele Parameter je Plugin werden übertragen.
pub const MAX_PARAMS: usize = 16_384;
/// Höchste Latenz in Frames, die angenommen wird (etwa 22 Sekunden bei 48 kHz).
pub const MAX_LATENCY: u32 = 1 << 20;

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
            Self::Shutdown => "shutdown".into(),
        }
    }

    /// Liest eine Zeile aus [`Request::encode`].
    pub fn parse(line: &str) -> Option<Self> {
        let mut parts = line.split(' ');
        let request = match parts.next()? {
            "params" => Self::Params,
            "set" => Self::Set {
                id: parts.next()?.parse().ok()?,
                value: finite(parts.next()?)?,
            },
            "latency" => Self::Latency,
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
    },
    /// Das Plugin passt nicht, etwa weil es keinen Stereo Ein und Ausgang hat.
    Unsupported(String),
    /// Fehler, beim Start oder auf eine Anfrage.
    Error(String),
    /// Ein Parameter.
    Param(ParamInfo),
    /// Ende der Parameter Liste.
    End,
    /// Anfrage ausgeführt.
    Ok,
    /// Latenz in Frames.
    Latency(u32),
    /// Der Host endet gleich.
    Bye,
}

impl Reply {
    /// Die Zeile ohne Zeilenende.
    pub fn encode(&self) -> String {
        match self {
            Self::Ready { channels, latency } => format!("ready {channels} {latency}"),
            Self::Unsupported(text) => format!("unsupported {}", escape(text)),
            Self::Error(text) => format!("error {}", escape(text)),
            Self::Param(p) => format!(
                "param {} {} {} {} {} {}",
                p.id,
                p.min,
                p.max,
                p.default,
                p.value,
                escape(&p.name)
            ),
            Self::End => "end".into(),
            Self::Ok => "ok".into(),
            Self::Latency(n) => format!("latency {n}"),
            Self::Bye => "bye".into(),
        }
    }

    /// Liest eine Zeile aus [`Reply::encode`] und prüft die Zahlen.
    pub fn parse(line: &str) -> Option<Self> {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        let reply = match word {
            "ready" => {
                let (channels, latency) = rest.split_once(' ')?;
                Self::Ready {
                    channels: channels.parse().ok()?,
                    latency: latency_value(latency)?,
                }
            }
            "unsupported" => Self::Unsupported(unescape(rest)?),
            "error" => Self::Error(unescape(rest)?),
            "param" => Self::Param(parse_param(rest)?),
            "end" if rest.is_empty() => Self::End,
            "ok" if rest.is_empty() => Self::Ok,
            "latency" => Self::Latency(latency_value(rest)?),
            "bye" if rest.is_empty() => Self::Bye,
            _ => return None,
        };
        Some(reply)
    }
}

fn finite(text: &str) -> Option<f64> {
    text.parse::<f64>().ok().filter(|v| v.is_finite())
}

fn latency_value(text: &str) -> Option<u32> {
    text.parse().ok().filter(|&n| n <= MAX_LATENCY)
}

fn parse_param(text: &str) -> Option<ParamInfo> {
    let mut parts = text.splitn(6, ' ');
    let id = parts.next()?.parse().ok()?;
    let min = finite(parts.next()?)?;
    let max = finite(parts.next()?)?;
    let default = finite(parts.next()?)?;
    let value = finite(parts.next()?)?;
    let name = unescape(parts.next()?)?;
    (min <= max).then_some(ParamInfo {
        id,
        name,
        min,
        max,
        default,
        value,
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
            Request::Shutdown,
        ] {
            assert_eq!(Request::parse(&r.encode()), Some(r));
        }
        assert_eq!(Request::parse("set 1 NaN"), None);
        assert_eq!(Request::parse("set 1 0.5 x"), None);
        assert_eq!(Request::parse("bogus"), None);
    }

    #[test]
    fn replies_round_trip() {
        for r in [
            Reply::Ready {
                channels: 2,
                latency: 64,
            },
            Reply::Unsupported("mono\nnur".into()),
            Reply::Error("kaputt \\ sehr".into()),
            Reply::Param(ParamInfo {
                id: 3,
                name: "Dry / Wet mix".into(),
                min: -1.5,
                max: 1e9,
                default: 0.1,
                value: 0.30000000000000004,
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
            "param 1 0 1 0.5 inf Gain",
            "param 1 2 1 1 1 umgekehrt",
            "param x 0 1 0 0 Gain",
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
