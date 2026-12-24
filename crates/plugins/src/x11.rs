//! Das wenige X11, das der Plugin Prozess braucht: ein leeres Fenster, in das ein Plugin seine
//! Oberfläche einbettet (`clap.gui` mit der API `x11`).
//!
//! CLAP Plugins unter Linux betten sich praktisch immer in ein X11 Fenster ein, auch unter
//! Wayland, dort über XWayland. Gebraucht werden Verbinden, Fenster anlegen, Titel, Größe,
//! Schließen und drei Ereignisse. Dafür genügen ein paar Nachrichten des X11 Protokolls (Kern
//! Protokoll 11.0) über den Unix Socket, ohne weitere Abhängigkeit und ohne `unsafe`.
//!
//! Läuft nur im Plugin Prozess auf dem Haupt Thread.

use std::collections::VecDeque;
use std::io::{self, Read, Write};
use std::os::fd::{AsFd, BorrowedFd};
use std::os::linux::net::SocketAddrExt;
use std::os::unix::net::{SocketAddr, UnixStream};
use std::path::PathBuf;
use std::time::Duration;

/// Frist für Antworten des X Servers.
const REPLY_TIMEOUT: Duration = Duration::from_secs(5);

// Feste Atome und Konstanten aus dem Kern Protokoll.
const ATOM_ATOM: u32 = 4;
const ATOM_STRING: u32 = 31;
const ATOM_WM_NAME: u32 = 39;
const ATOM_WM_NORMAL_HINTS: u32 = 40;
const ATOM_WM_SIZE_HINTS: u32 = 41;
const ATOM_WM_CLASS: u32 = 67;
const EVENT_DESTROY: u8 = 17;
const EVENT_CONFIGURE: u8 = 22;
const EVENT_CLIENT_MESSAGE: u8 = 33;
const EVENT_GENERIC: u8 = 35;
const STRUCTURE_NOTIFY: u32 = 0x0002_0000;

/// Was am Fenster passiert ist.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WindowEvent {
    /// Der Nutzer will schließen, oder das Fenster ist schon weg.
    Close,
    /// Neue Größe in Pixeln.
    Resized(u32, u32),
}

/// Eine Verbindung mit genau einem Fenster. Der Drop schließt beides, der Server räumt das
/// Fenster mit der Verbindung ab.
pub struct HostWindow {
    stream: UnixStream,
    /// Empfangene, noch nicht zerlegte Bytes.
    pending: Vec<u8>,
    /// Ereignisse, die beim Warten auf eine Antwort ankamen.
    events: VecDeque<[u8; 32]>,
    window: u32,
    wm_delete: u32,
    size: (u32, u32),
}

fn invalid(text: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, text.to_owned())
}

/// Nummer des Displays aus `$DISPLAY`, nur lokale (`:0`, `:1.0`, `unix:0`).
fn display_number(display: &str) -> Option<u32> {
    let (host, rest) = display.rsplit_once(':')?;
    if !(host.is_empty() || host == "unix") {
        return None;
    }
    rest.split('.').next()?.parse().ok()
}

/// Sucht in einer `.Xauthority` Datei das Cookie für ein lokales Display.
fn find_cookie(file: &[u8], display: u32) -> Option<Vec<u8>> {
    fn field<'a>(rest: &mut &'a [u8]) -> Option<&'a [u8]> {
        let (len, tail) = rest.split_at_checked(2)?;
        let len = usize::from(u16::from_be_bytes([len[0], len[1]]));
        let (value, tail) = tail.split_at_checked(len)?;
        *rest = tail;
        Some(value)
    }
    const FAMILY_LOCAL: u16 = 256;
    const FAMILY_WILD: u16 = 65_535;
    let mut rest = file;
    let wanted = display.to_string();
    while rest.len() >= 2 {
        let family = u16::from_be_bytes([rest[0], rest[1]]);
        rest = &rest[2..];
        let _address = field(&mut rest)?;
        let number = field(&mut rest)?;
        let name = field(&mut rest)?;
        let data = field(&mut rest)?;
        let local = family == FAMILY_LOCAL || family == FAMILY_WILD;
        let ours = number.is_empty() || number == wanted.as_bytes();
        if local && ours && name == b"MIT-MAGIC-COOKIE-1" {
            return Some(data.to_vec());
        }
    }
    None
}

fn cookie(display: u32) -> Option<Vec<u8>> {
    let path = std::env::var_os("XAUTHORITY")
        .map(PathBuf::from)
        .or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".Xauthority")))?;
    find_cookie(&std::fs::read(path).ok()?, display)
}

fn pad(buf: &mut Vec<u8>) {
    buf.resize(buf.len().next_multiple_of(4), 0);
}

fn push16(buf: &mut Vec<u8>, v: u16) {
    buf.extend_from_slice(&v.to_ne_bytes());
}

fn push32(buf: &mut Vec<u8>, v: u32) {
    buf.extend_from_slice(&v.to_ne_bytes());
}

fn get16(buf: &[u8], at: usize) -> io::Result<u16> {
    buf.get(at..at + 2)
        .and_then(|b| b.try_into().ok())
        .map(u16::from_ne_bytes)
        .ok_or_else(|| invalid("X11 Antwort zu kurz"))
}

fn get32(buf: &[u8], at: usize) -> io::Result<u32> {
    buf.get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map(u32::from_ne_bytes)
        .ok_or_else(|| invalid("X11 Antwort zu kurz"))
}

/// Anfang einer Anfrage: Opcode, ein Datenbyte und die Länge, die [`finish`] nachträgt.
fn begin(opcode: u8, data: u8) -> Vec<u8> {
    vec![opcode, data, 0, 0]
}

fn finish(mut request: Vec<u8>) -> Vec<u8> {
    pad(&mut request);
    let words = (request.len() / 4) as u16;
    request[2..4].copy_from_slice(&words.to_ne_bytes());
    request
}

fn clamp_size(size: (u32, u32)) -> (u32, u32) {
    (size.0.clamp(1, 16_384), size.1.clamp(1, 16_384))
}

impl HostWindow {
    /// Ob es hier einen lokalen X Server gibt (auch XWayland), nach `$DISPLAY`.
    pub fn available() -> bool {
        std::env::var("DISPLAY").is_ok_and(|d| display_number(&d).is_some())
    }

    /// Verbindet sich mit dem X Server aus `$DISPLAY` und legt ein noch unsichtbares Fenster an.
    pub fn create(title: &str, size: (u32, u32), resizable: bool) -> io::Result<Self> {
        let display = std::env::var("DISPLAY").map_err(|_| invalid("DISPLAY fehlt"))?;
        let number = display_number(&display)
            .ok_or_else(|| invalid("nur lokale X Server werden unterstützt"))?;
        let path = format!("/tmp/.X11-unix/X{number}");
        let stream = UnixStream::connect(&path).or_else(|e| {
            SocketAddr::from_abstract_name(path.as_bytes())
                .and_then(|a| UnixStream::connect_addr(&a))
                .map_err(|_| e)
        })?;
        stream.set_read_timeout(Some(REPLY_TIMEOUT))?;
        stream.set_write_timeout(Some(REPLY_TIMEOUT))?;
        let mut this = Self {
            stream,
            pending: Vec::new(),
            events: VecDeque::new(),
            window: 0,
            wm_delete: 0,
            size: clamp_size(size),
        };
        let root = this.handshake(cookie(number))?;
        this.create_window(root)?;
        this.wm_delete = this.intern("WM_DELETE_WINDOW")?;
        let protocols = this.intern("WM_PROTOCOLS")?;
        this.property(protocols, ATOM_ATOM, 32, &this.wm_delete.to_ne_bytes())?;
        this.property(ATOM_WM_CLASS, ATOM_STRING, 8, b"arpeo\0Arpeo Plugin\0")?;
        this.set_title(title)?;
        this.size_hints(resizable)?;
        Ok(this)
    }

    /// Verbindungsaufbau. Setzt die Kennung für das Fenster und liefert das Wurzelfenster.
    fn handshake(&mut self, cookie: Option<Vec<u8>>) -> io::Result<u32> {
        let (name, data): (&[u8], Vec<u8>) = match cookie {
            Some(data) => (b"MIT-MAGIC-COOKIE-1", data),
            None => (b"", Vec::new()),
        };
        let order = if cfg!(target_endian = "little") {
            b'l'
        } else {
            b'B'
        };
        let mut setup = vec![order, 0];
        for v in [11, 0, name.len() as u16, data.len() as u16, 0] {
            push16(&mut setup, v);
        }
        setup.extend_from_slice(name);
        pad(&mut setup);
        setup.extend_from_slice(&data);
        pad(&mut setup);
        self.stream.write_all(&setup)?;
        let mut head = [0u8; 8];
        self.stream.read_exact(&mut head)?;
        let mut body = vec![0u8; usize::from(get16(&head, 6)?) * 4];
        self.stream.read_exact(&mut body)?;
        if head[0] != 1 {
            let len = usize::from(head[1]).min(body.len());
            let why = String::from_utf8_lossy(&body[..len]).into_owned();
            return Err(invalid(&format!("X Server lehnt ab: {why}")));
        }
        let (base, mask) = (get32(&body, 4)?, get32(&body, 8)?);
        // Die erste freie Kennung: Basis plus das niedrigste Bit der Maske.
        self.window = base | mask.isolate_lowest_one();
        let vendor = usize::from(get16(&body, 16)?).next_multiple_of(4);
        let formats = usize::from(*body.get(21).ok_or_else(|| invalid("kein Format"))?) * 8;
        get32(&body, 32 + vendor + formats)
    }

    fn create_window(&mut self, root: u32) -> io::Result<()> {
        let mut r = begin(1, 0);
        push32(&mut r, self.window);
        push32(&mut r, root);
        for v in [0, 0, self.size.0 as u16, self.size.1 as u16, 0, 1] {
            push16(&mut r, v);
        }
        push32(&mut r, 0); // Visual des Wurzelfensters
        push32(&mut r, 0x2 | 0x800); // Hintergrund, Ereignis Maske
        push32(&mut r, 0);
        push32(&mut r, STRUCTURE_NOTIFY);
        self.send(r)
    }

    fn send(&mut self, request: Vec<u8>) -> io::Result<()> {
        self.stream.write_all(&finish(request))
    }

    fn intern(&mut self, name: &str) -> io::Result<u32> {
        let mut r = begin(16, 0);
        push16(&mut r, name.len() as u16);
        push16(&mut r, 0);
        r.extend_from_slice(name.as_bytes());
        self.send(r)?;
        loop {
            if let Some(packet) = self.take_packet()? {
                match packet[0] {
                    0 => return Err(invalid("X11 Fehler")),
                    1 => return get32(&packet, 8),
                    _ => self.events.push_back(packet),
                }
            } else {
                self.fill()?;
            }
        }
    }

    fn property(&mut self, name: u32, kind: u32, format: u8, data: &[u8]) -> io::Result<()> {
        let mut r = begin(18, 0);
        for v in [self.window, name, kind] {
            push32(&mut r, v);
        }
        r.extend_from_slice(&[format, 0, 0, 0]);
        push32(&mut r, data.len() as u32 / (u32::from(format) / 8));
        r.extend_from_slice(data);
        self.send(r)
    }

    /// Setzt den Titel.
    pub fn set_title(&mut self, title: &str) -> io::Result<()> {
        let title: String = title.chars().take(200).collect();
        let (name, utf8) = (self.intern("_NET_WM_NAME")?, self.intern("UTF8_STRING")?);
        self.property(ATOM_WM_NAME, ATOM_STRING, 8, title.as_bytes())?;
        self.property(name, utf8, 8, title.as_bytes())
    }

    /// Sagt dem Fenster Manager, ob die Größe fest ist.
    fn size_hints(&mut self, resizable: bool) -> io::Result<()> {
        let (w, h) = self.size;
        let mut hints = [0u32; 18];
        if !resizable {
            hints[0] = 16 | 32; // kleinste und größte Größe gesetzt
            (hints[5], hints[6]) = (w, h);
            (hints[7], hints[8]) = (w, h);
        }
        let bytes: Vec<u8> = hints.iter().flat_map(|v| v.to_ne_bytes()).collect();
        self.property(ATOM_WM_NORMAL_HINTS, ATOM_WM_SIZE_HINTS, 32, &bytes)
    }

    /// Zeigt das Fenster.
    pub fn show(&mut self) -> io::Result<()> {
        let mut r = begin(8, 0);
        push32(&mut r, self.window);
        self.send(r)
    }

    /// Versteckt das Fenster, ohne es zu zerstören.
    pub fn hide(&mut self) -> io::Result<()> {
        let mut r = begin(10, 0);
        push32(&mut r, self.window);
        self.send(r)
    }

    /// Ändert die Größe auf Wunsch des Plugins.
    pub fn resize(&mut self, size: (u32, u32), resizable: bool) -> io::Result<()> {
        self.size = clamp_size(size);
        self.size_hints(resizable)?;
        let mut r = begin(12, 0);
        push32(&mut r, self.window);
        push16(&mut r, 4 | 8); // Breite und Höhe
        push16(&mut r, 0);
        push32(&mut r, self.size.0);
        push32(&mut r, self.size.1);
        self.send(r)
    }

    /// Zeigt das Fenster `child` eines anderen Programmteils, der nach XEmbed im eigenen Fenster
    /// steckt, und gibt ihm die Tastatur.
    pub fn embed(&mut self, child: u32) -> io::Result<()> {
        let mut r = begin(8, 0);
        push32(&mut r, child);
        self.send(r)?;
        let xembed = self.intern("_XEMBED")?;
        // Eingebettet (mit dem eigenen Fenster als Wirt), Fenster aktiv, Tastatur beim Kind.
        for (message, data) in [(0, self.window), (1, 0), (4, 0)] {
            let mut r = begin(25, 0); // SendEvent
            push32(&mut r, child);
            push32(&mut r, 0);
            r.extend_from_slice(&[EVENT_CLIENT_MESSAGE, 32, 0, 0]);
            for v in [child, xembed, 0, message, 0, data, 0] {
                push32(&mut r, v);
            }
            self.send(r)?;
        }
        Ok(())
    }

    /// Kennung des Fensters für `set_parent`.
    pub fn id(&self) -> u32 {
        self.window
    }

    /// Ein vollständiges Paket aus dem Puffer. Alles, was dieser Client bekommt, ist 32 Byte
    /// groß, nur Antworten und erweiterte Ereignisse tragen einen Anhang.
    fn take_packet(&mut self) -> io::Result<Option<[u8; 32]>> {
        if self.pending.len() < 32 {
            return Ok(None);
        }
        let kind = self.pending[0];
        let extra = if kind == 1 || kind & 0x7f == EVENT_GENERIC {
            get32(&self.pending, 4)? as usize * 4
        } else {
            0
        };
        if extra > 1 << 20 {
            return Err(invalid("X11 Paket zu groß"));
        }
        if self.pending.len() < 32 + extra {
            return Ok(None);
        }
        let mut packet = [0u8; 32];
        packet.copy_from_slice(&self.pending[..32]);
        self.pending.drain(..32 + extra);
        Ok(Some(packet))
    }

    fn fill(&mut self) -> io::Result<()> {
        let mut buf = [0u8; 4096];
        match self.stream.read(&mut buf)? {
            0 => Err(io::ErrorKind::UnexpectedEof.into()),
            n => {
                self.pending.extend_from_slice(&buf[..n]);
                Ok(())
            }
        }
    }

    /// Ob noch Ereignisse bereitliegen, ohne dass der Socket sich meldet.
    pub fn has_buffered(&self) -> bool {
        !self.events.is_empty() || self.pending.len() >= 32
    }

    /// Verarbeitet, was der Server geschickt hat. `readable` sagt, dass der Socket Daten hat.
    /// Von mehreren Größen zählt nur die letzte. Ein Fehler heißt, die Verbindung ist weg.
    pub fn pump(&mut self, readable: bool) -> io::Result<Vec<WindowEvent>> {
        if readable {
            self.fill()?;
        }
        while let Some(packet) = self.take_packet()? {
            self.events.push_back(packet);
        }
        let mut resized = None;
        let mut out = Vec::new();
        while let Some(e) = self.events.pop_front() {
            match e[0] & 0x7f {
                EVENT_CONFIGURE if get32(&e, 8)? == self.window => {
                    let size = (u32::from(get16(&e, 20)?), u32::from(get16(&e, 22)?));
                    if size != self.size {
                        self.size = size;
                        resized = Some(size);
                    }
                }
                EVENT_CLIENT_MESSAGE if get32(&e, 12)? == self.wm_delete => {
                    out.push(WindowEvent::Close);
                }
                EVENT_DESTROY if get32(&e, 8)? == self.window => out.push(WindowEvent::Close),
                _ => {}
            }
        }
        out.extend(resized.map(|(w, h)| WindowEvent::Resized(w, h)));
        Ok(out)
    }
}

impl AsFd for HostWindow {
    fn as_fd(&self) -> BorrowedFd<'_> {
        self.stream.as_fd()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_local_displays_are_accepted() {
        assert_eq!(display_number(":0"), Some(0));
        assert_eq!(display_number(":12.1"), Some(12));
        assert_eq!(display_number("unix:3"), Some(3));
        assert_eq!(display_number("rechner:0"), None);
        assert_eq!(display_number("wayland-0"), None);
        assert_eq!(display_number(""), None);
    }

    fn entry(family: u16, number: &[u8], name: &[u8], data: &[u8]) -> Vec<u8> {
        let mut out = family.to_be_bytes().to_vec();
        for field in [b"host".as_slice(), number, name, data] {
            out.extend_from_slice(&(field.len() as u16).to_be_bytes());
            out.extend_from_slice(field);
        }
        out
    }

    #[test]
    fn the_cookie_of_the_display_is_found() {
        const MIT: &[u8] = b"MIT-MAGIC-COOKIE-1";
        let mut file = entry(0, b"1", MIT, b"tcp");
        file.extend(entry(256, b"0", MIT, b"null"));
        file.extend(entry(256, b"1", b"ANDERES", b"nein"));
        file.extend(entry(256, b"1", MIT, b"eins"));
        assert_eq!(find_cookie(&file, 1).as_deref(), Some(b"eins".as_slice()));
        assert_eq!(find_cookie(&file, 0).as_deref(), Some(b"null".as_slice()));
        assert_eq!(find_cookie(&file, 2), None);
        file.extend(entry(65_535, b"", MIT, b"alle"));
        assert_eq!(find_cookie(&file, 2).as_deref(), Some(b"alle".as_slice()));
        assert_eq!(
            find_cookie(&file[..file.len() - 1], 2),
            None,
            "abgeschnitten"
        );
    }

    #[test]
    fn requests_carry_their_length_in_words() {
        let mut r = begin(16, 0);
        r.extend_from_slice(b"abcde");
        let r = finish(r);
        assert_eq!(r.len(), 12);
        assert_eq!(get16(&r, 2).unwrap(), 3);
    }
}
