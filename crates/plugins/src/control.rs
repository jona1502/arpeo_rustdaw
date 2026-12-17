//! Steuerkanal zwischen DAW und Plugin Prozess (ADR 0023, Stufe 2).
//!
//! Stub bis zum nächsten Commit.

use std::io::{self, BufRead};

/// Längste Zeile in Bytes.
pub const MAX_LINE: usize = 4096;
/// Höchstens so viele Parameter je Plugin.
pub const MAX_PARAMS: usize = 16_384;
/// Höchste Latenz in Frames.
pub const MAX_LATENCY: u32 = 1 << 20;

/// Ein Parameter eines Plugins.
#[derive(Clone, Debug, PartialEq)]
pub struct ParamInfo {
    pub id: u32,
    pub name: String,
    pub min: f64,
    pub max: f64,
    pub default: f64,
    pub value: f64,
}

/// Nachricht der DAW an den Host.
#[derive(Clone, Debug, PartialEq)]
pub enum Request {
    Params,
    Set { id: u32, value: f64 },
    Latency,
    Shutdown,
}

impl Request {
    /// Stub.
    pub fn encode(&self) -> String {
        String::new()
    }

    /// Stub.
    pub fn parse(_line: &str) -> Option<Self> {
        None
    }
}

/// Nachricht des Hosts an die DAW.
#[derive(Clone, Debug, PartialEq)]
pub enum Reply {
    Ready { channels: u32, latency: u32 },
    Unsupported(String),
    Error(String),
    Param(ParamInfo),
    End,
    Ok,
    Latency(u32),
    Bye,
}

impl Reply {
    /// Stub.
    pub fn encode(&self) -> String {
        String::new()
    }

    /// Stub.
    pub fn parse(_line: &str) -> Option<Self> {
        None
    }
}

/// Stub.
pub fn read_line(_reader: &mut impl BufRead) -> io::Result<Option<String>> {
    Ok(None)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
