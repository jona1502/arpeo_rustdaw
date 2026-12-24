//! MIDI Eingang: ein Keyboard spielt das Instrument der Ziel Spur (ADR 0045).
//!
//! `midir` ruft seinen Callback in einem eigenen Thread, der Audio Thread kommt nicht vor. Der
//! Callback liest Noten, "alle Noten aus" und die Regler der Tastatur, legt sie über denselben
//! [`LiveSlot`] wie das Tastaturklavier in den Live Noten Ring der Engine und meldet sie der
//! Oberfläche für den Erfassen Ring (ADR 0044). Das Ziel setzt die Oberfläche in einen Atomic.
//!
//! Regler, die einem Regler der Oberfläche zugewiesen sind, gehen statt an das Instrument in die
//! [`ControlSurface`] (ADR 0071).
//!
//! Der [`MidiHub`] gehört dem Oberflächen Thread: er öffnet und schließt den gewählten Port, sieht
//! alle paar Sekunden nach, ob er noch da ist, meldet Verlust und Rückkehr als Text für die
//! Statuszeile und verbindet bei Rückkehr neu. Der Zugriff auf das Gerät steckt hinter
//! [`MidiBackend`], Tests nehmen einen falschen Port und öffnen nie ein echtes Gerät.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, sync_channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use rustdaw_engine::LiveNote;

use crate::bridge::{LiveSlot, push_live};
use crate::midi_surface::ControlSurface;

/// Wert von [`MidiHub::set_target`] ohne Ziel.
pub const NO_TARGET: usize = usize::MAX;

/// So oft sieht der Hub nach, ob der Port noch da ist.
const CHECK_EVERY: Duration = Duration::from_secs(2);

/// Ereignisse, die der Oberfläche gemeldet werden können, bevor sie sie holt.
const PLAYED_CAPACITY: usize = 4096;

/// Was von einer MIDI Nachricht ankommt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidiMsg {
    /// Note beginnt, Anschlag 1 bis 127.
    On {
        /// Tonhöhe.
        pitch: u8,
        /// Anschlag.
        velocity: u8,
    },
    /// Note endet (auch Note Ein mit Anschlag 0).
    Off {
        /// Tonhöhe.
        pitch: u8,
    },
    /// Controller 123 oder 120: alle Stimmen enden.
    AllOff,
    /// Ein Regler der Tastatur.
    Control {
        /// MIDI Controller 0 bis 119 und 121, `PRESSURE` oder `PITCH`.
        number: u8,
        /// 0 bis 127, beim Pitch Rad 0 bis 16383.
        value: u16,
    },
}

/// Druck auf die ganze Tastatur, siehe [`rustdaw_engine::ExternalControl`].
const PRESSURE: u8 = 128;
/// Das Pitch Rad.
pub const PITCH: u8 = 129;
/// Regler, die eine Spur nicht verstellt behalten darf, mit ihrer Ruhelage: Pitch, Druck,
/// Modulation und Haltepedal.
const REST: [(u8, u16); 4] = [(PITCH, 8192), (PRESSURE, 0), (1, 0), (64, 0)];

/// Liest eine MIDI Nachricht. Alles außer Noten, "alle Noten aus", Reglern, Pitch Rad und Druck
/// ist `None`, ebenso kaputte oder abgeschnittene Nachrichten.
pub fn parse(bytes: &[u8]) -> Option<MidiMsg> {
    let (&status, data) = bytes.split_first()?;
    let (a, b) = match data {
        [a] if status & 0xF0 == 0xD0 && *a < 0x80 => {
            return Some(MidiMsg::Control {
                number: PRESSURE,
                value: u16::from(*a),
            });
        }
        [a, b] if *a < 0x80 && *b < 0x80 => (*a, *b),
        _ => return None,
    };
    match status & 0xF0 {
        0x90 if b > 0 => Some(MidiMsg::On {
            pitch: a,
            velocity: b,
        }),
        0x90 | 0x80 => Some(MidiMsg::Off { pitch: a }),
        0xB0 if a == 123 || a == 120 => Some(MidiMsg::AllOff),
        // Darüber stehen Betriebsarten, keine Regler. 121 stellt alle Regler zurück.
        0xB0 if a <= 121 => Some(MidiMsg::Control {
            number: a,
            value: u16::from(b),
        }),
        0xE0 => Some(MidiMsg::Control {
            number: PITCH,
            value: u16::from(b) << 7 | u16::from(a),
        }),
        _ => None,
    }
}

/// Der Name eines Ports ohne die Adresse am Ende ("20:0"), die ALSA bei jedem Anstecken neu
/// vergibt. So findet die Wahl den Port wieder.
pub fn stable_name(name: &str) -> &str {
    let Some((head, tail)) = name.rsplit_once(' ') else {
        return name;
    };
    let is_addr = tail.split_once(':').is_some_and(|(c, p)| {
        !c.is_empty()
            && !p.is_empty()
            && [c, p].iter().all(|s| s.bytes().all(|b| b.is_ascii_digit()))
    });
    if is_addr { head } else { name }
}

/// Der Callback eines Ports: bekommt die Bytes jeder Nachricht.
pub type OnMessage = Box<dyn FnMut(&[u8]) + Send>;

/// Der Zugang zu den MIDI Ports des Systems.
pub trait MidiBackend {
    /// Die Namen der Eingangs Ports, wie das System sie nennt.
    fn ports(&self) -> Vec<String>;

    /// Öffnet den Port `port` (ein Name aus [`Self::ports`]). `on_message` bekommt jede
    /// Nachricht im Thread des Backends. Die Verbindung hält, bis sie fallen gelassen wird.
    fn connect(&self, port: &str, on_message: OnMessage) -> Result<Box<dyn Connection>, String>;
}

/// Eine offene Verbindung, beim Fallenlassen geschlossen.
pub trait Connection {}

/// Ohne MIDI System: keine Ports.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoMidi;

impl MidiBackend for NoMidi {
    fn ports(&self) -> Vec<String> {
        Vec::new()
    }

    fn connect(&self, _port: &str, _on_message: OnMessage) -> Result<Box<dyn Connection>, String> {
        Err("kein MIDI System".to_owned())
    }
}

/// Verteilt die Nachrichten eines Ports: an die Engine, mit dem Ziel der Oberfläche, und an die
/// Oberfläche selbst.
pub struct MidiRouter {
    slot: LiveSlot,
    target: Arc<AtomicUsize>,
    played: SyncSender<(u8, u8)>,
    /// Die Spur, die zuletzt Noten bekam.
    last: Option<usize>,
    /// Welche Regler aus [`REST`] dort nicht in Ruhe sind.
    turned: [bool; REST.len()],
    /// Die zugewiesenen Regler der Oberfläche.
    surface: Arc<ControlSurface>,
}

impl MidiRouter {
    /// Router, der in `slot` schreibt, das Ziel aus `target` liest und gespielte Noten
    /// (Tonhöhe, Anschlag, 0 beim Loslassen) in `played` meldet.
    pub fn new(slot: LiveSlot, target: Arc<AtomicUsize>, played: SyncSender<(u8, u8)>) -> Self {
        Self {
            slot,
            target,
            played,
            last: None,
            turned: [false; REST.len()],
            surface: Arc::default(),
        }
    }

    /// Lässt zugewiesene Regler nach `surface` gehen.
    #[must_use]
    pub fn with_surface(mut self, surface: Arc<ControlSurface>) -> Self {
        self.surface = surface;
        self
    }

    /// Die Ereignisse für die Engine zu dieser Nachricht. Wechselt das Ziel, klingt zuerst die
    /// alte Spur aus. Ohne Ziel bekommt die Engine nichts.
    pub fn route(&mut self, msg: MidiMsg) -> Vec<LiveNote> {
        let target = self.target.load(Ordering::Relaxed);
        let target = (target != NO_TARGET).then_some(target);
        let mut out = Vec::new();
        if target != self.last {
            out.extend(self.release());
            self.last = target;
        }
        let Some(track) = target else {
            return out;
        };
        out.push(match msg {
            MidiMsg::On { pitch, velocity } => LiveNote::on(track, pitch, velocity),
            MidiMsg::Off { pitch } => LiveNote::off(track, pitch),
            MidiMsg::AllOff => LiveNote::all_off(track),
            MidiMsg::Control { number, value } => {
                for (turned, rest) in self.turned.iter_mut().zip(REST) {
                    if rest.0 == number {
                        *turned = rest.1 != value;
                    }
                }
                LiveNote::control(track, number, value)
            }
        });
        out
    }

    /// Das Ausklingen der zuletzt gespielten Spur, einmal (Port weg, Eingang aus). Verstellte
    /// Räder und Pedale gehen dort in Ruhe, sonst bliebe die Spur verstimmt.
    pub fn release(&mut self) -> Vec<LiveNote> {
        let turned = std::mem::take(&mut self.turned);
        let Some(track) = self.last.take() else {
            return Vec::new();
        };
        let rest = REST.iter().zip(turned).filter(|(_, turned)| *turned);
        std::iter::once(LiveNote::all_off(track))
            .chain(rest.map(|(&(number, value), _)| LiveNote::control(track, number, value)))
            .collect()
    }

    /// Der Regler `number` gehört jetzt der Oberfläche: steht er beim Instrument noch verstellt,
    /// geht er dort in Ruhe, sonst hielte ein Pedal ewig.
    fn hand_over(&mut self, number: u8) -> Option<LiveNote> {
        let i = REST.iter().position(|rest| rest.0 == number)?;
        let turned = std::mem::take(&mut self.turned[i]);
        let track = self.last.filter(|_| turned)?;
        Some(LiveNote::control(track, number, REST[i].1))
    }

    /// Eine Nachricht aus dem Callback des Ports.
    fn handle(&mut self, bytes: &[u8]) {
        let Some(msg) = parse(bytes) else {
            return;
        };
        if let MidiMsg::Control { number, value } = msg
            && self.surface.offer((bytes[0] & 0x0F, number), value)
        {
            if let Some(note) = self.hand_over(number) {
                push_live(&self.slot, note);
            }
            return;
        }
        // Voll heißt: die Oberfläche holt nicht ab. Dann geht nur die Erfassung verloren.
        match msg {
            MidiMsg::On { pitch, velocity } => {
                let _ = self.played.try_send((pitch, velocity));
            }
            MidiMsg::Off { pitch } => {
                let _ = self.played.try_send((pitch, 0));
            }
            MidiMsg::AllOff | MidiMsg::Control { .. } => {}
        }
        for note in self.route(msg) {
            push_live(&self.slot, note);
        }
    }

    fn push_release(&mut self) {
        for note in self.release() {
            push_live(&self.slot, note);
        }
    }
}

/// Eine offene Verbindung samt dem, was der Hub dazu braucht.
struct Active {
    /// Der Router des Callbacks, für das Ausklingen beim Trennen.
    router: Arc<Mutex<MidiRouter>>,
    _conn: Box<dyn Connection>,
}

/// Wo der gewählte Port steht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// Nichts gewählt.
    Off,
    /// Verbunden.
    Connected,
    /// Gewählt, aber nicht da: der Hub sieht regelmäßig nach.
    Waiting,
}

/// Wahl, Verbindung und Überwachung des MIDI Eingangs, im Oberflächen Thread.
pub struct MidiHub {
    backend: Box<dyn MidiBackend>,
    slot: LiveSlot,
    target: Arc<AtomicUsize>,
    wanted: Option<String>,
    state: State,
    active: Option<Active>,
    played_tx: SyncSender<(u8, u8)>,
    played_rx: Receiver<(u8, u8)>,
    surface: Arc<ControlSurface>,
    status: Vec<String>,
    last_check: Instant,
}

impl MidiHub {
    /// Neuer Hub ohne Wahl. Die Noten gehen in den Ring hinter `slot`.
    pub fn new(backend: Box<dyn MidiBackend>, slot: LiveSlot) -> Self {
        let (played_tx, played_rx) = sync_channel(PLAYED_CAPACITY);
        Self {
            backend,
            slot,
            target: Arc::new(AtomicUsize::new(NO_TARGET)),
            wanted: None,
            state: State::Off,
            active: None,
            played_tx,
            played_rx,
            surface: Arc::default(),
            status: Vec::new(),
            last_check: Instant::now(),
        }
    }

    /// Die Plätze der zugewiesenen Regler.
    pub fn surface(&self) -> &Arc<ControlSurface> {
        &self.surface
    }

    /// Nimmt die Plätze eines anderen Hubs mit, vor dem Verbinden.
    #[must_use]
    pub fn with_surface(mut self, surface: Arc<ControlSurface>) -> Self {
        self.surface = surface;
        self
    }

    /// Die Namen der Ports ohne Adresse und ohne Doppelte, für die Auswahl.
    pub fn list(&self) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        for port in self.backend.ports() {
            let name = stable_name(&port);
            if !out.iter().any(|n| n == name) {
                out.push(name.to_owned());
            }
        }
        out
    }

    /// Der gewählte Port, `None` ist aus.
    pub fn input(&self) -> Option<&str> {
        self.wanted.as_deref()
    }

    /// Setzt die Spur (Index der Plan Spur), die Noten des Eingangs spielen. `None` ohne Ziel.
    pub fn set_target(&self, track: Option<usize>) {
        self.target
            .store(track.unwrap_or(NO_TARGET), Ordering::Relaxed);
    }

    /// Wählt den Port oder `None` für aus. Ein neuer Port ersetzt den alten.
    pub fn set_input(&mut self, name: Option<String>) {
        if name == self.wanted && self.state != State::Waiting {
            return;
        }
        let was_on = self.wanted.is_some();
        self.disconnect();
        self.wanted = name;
        self.last_check = Instant::now();
        match self.wanted.clone() {
            None => {
                self.state = State::Off;
                if was_on {
                    self.status.push("MIDI Eingang aus".to_owned());
                }
            }
            Some(name) => self.connect(&name, true),
        }
    }

    /// Sieht nach, ob der gewählte Port noch da ist (höchstens alle paar Sekunden). Ein
    /// verschwundener Port wird getrennt und gemeldet, ein zurückgekehrter neu verbunden.
    pub fn poll(&mut self, now: Instant) {
        let Some(name) = self.wanted.clone() else {
            return;
        };
        if now.saturating_duration_since(self.last_check) < CHECK_EVERY {
            return;
        }
        self.last_check = now;
        let present = self.find(&name).is_some();
        match (self.state, present) {
            (State::Connected, false) => {
                self.disconnect();
                self.state = State::Waiting;
                self.status.push(format!("MIDI Eingang getrennt: {name}"));
            }
            (State::Waiting, true) => self.connect(&name, false),
            _ => {}
        }
    }

    /// Die seit dem letzten Aufruf gespielten Noten (Tonhöhe, Anschlag, 0 beim Loslassen),
    /// für den Erfassen Ring der Oberfläche.
    pub fn take_played(&mut self) -> Vec<(u8, u8)> {
        let mut out = Vec::new();
        while let Ok(note) = self.played_rx.try_recv() {
            out.push(note);
        }
        out
    }

    /// Die Meldungen für die Statuszeile seit dem letzten Aufruf, älteste zuerst.
    pub fn take_status(&mut self) -> Vec<String> {
        std::mem::take(&mut self.status)
    }

    /// Der volle Name des Ports mit dem stabilen Namen `name`.
    fn find(&self, name: &str) -> Option<String> {
        self.backend
            .ports()
            .into_iter()
            .find(|p| stable_name(p) == name)
    }

    /// Öffnet den Port. `report_missing`: fehlt er, kommt eine Meldung (beim Wählen, nicht bei
    /// jeder Prüfung).
    fn connect(&mut self, name: &str, report_missing: bool) {
        let Some(full) = self.find(name) else {
            self.state = State::Waiting;
            if report_missing {
                self.status
                    .push(format!("MIDI Eingang nicht gefunden: {name}"));
            }
            return;
        };
        self.surface.restart();
        let router = MidiRouter::new(
            Arc::clone(&self.slot),
            Arc::clone(&self.target),
            self.played_tx.clone(),
        )
        .with_surface(Arc::clone(&self.surface));
        let router = Arc::new(Mutex::new(router));
        let callback = {
            let router = Arc::clone(&router);
            Box::new(move |bytes: &[u8]| {
                if let Ok(mut router) = router.lock() {
                    router.handle(bytes);
                }
            })
        };
        match self.backend.connect(&full, callback) {
            Ok(conn) => {
                self.state = State::Connected;
                self.active = Some(Active {
                    router,
                    _conn: conn,
                });
                self.status.push(format!("MIDI Eingang verbunden: {name}"));
            }
            Err(err) => {
                self.state = State::Waiting;
                self.status
                    .push(format!("MIDI Eingang nicht geöffnet: {name} ({err})"));
            }
        }
    }

    /// Schließt die Verbindung und lässt gehaltene Noten ausklingen.
    fn disconnect(&mut self) {
        // Die Verbindung schließt beim Fallenlassen von `active`.
        if let Some(active) = self.active.take()
            && let Ok(mut router) = active.router.lock()
        {
            router.push_release();
        }
    }
}

impl Drop for MidiHub {
    fn drop(&mut self) {
        self.disconnect();
    }
}

/// Der Zugang über `midir` (ALSA). Jeder Aufruf legt einen eigenen Client an, `midir` verbraucht
/// ihn beim Verbinden.
#[cfg(feature = "audio")]
#[derive(Debug, Default, Clone, Copy)]
pub struct MidirBackend;

#[cfg(feature = "audio")]
const CLIENT_NAME: &str = "Arpeo";

#[cfg(feature = "audio")]
struct MidirConnection(#[allow(dead_code)] midir::MidiInputConnection<()>);

#[cfg(feature = "audio")]
impl Connection for MidirConnection {}

#[cfg(feature = "audio")]
impl MidiBackend for MidirBackend {
    fn ports(&self) -> Vec<String> {
        let Ok(input) = midir::MidiInput::new(CLIENT_NAME) else {
            return Vec::new();
        };
        input
            .ports()
            .iter()
            .filter_map(|p| input.port_name(p).ok())
            .collect()
    }

    fn connect(
        &self,
        port: &str,
        mut on_message: OnMessage,
    ) -> Result<Box<dyn Connection>, String> {
        let input = midir::MidiInput::new(CLIENT_NAME).map_err(|e| e.to_string())?;
        let found = input
            .ports()
            .into_iter()
            .find(|p| input.port_name(p).is_ok_and(|n| n == port))
            .ok_or_else(|| "Port nicht gefunden".to_owned())?;
        let conn = input
            .connect(
                &found,
                "Arpeo Eingang",
                move |_us, bytes, _| on_message(bytes),
                (),
            )
            .map_err(|e| e.to_string())?;
        Ok(Box::new(MidirConnection(conn)))
    }
}

/// Die Namen der MIDI Eingänge des Systems für die Geräteliste, ohne Adresse. In Tests leer: sie
/// öffnen kein echtes Gerät.
#[cfg(all(feature = "audio", not(test)))]
pub fn system_ports() -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for port in MidirBackend.ports() {
        let name = stable_name(&port);
        if !out.iter().any(|n| n == name) {
            out.push(name.to_owned());
        }
    }
    out
}

/// In Tests gibt es keine MIDI Geräte.
#[cfg(all(feature = "audio", test))]
pub fn system_ports() -> Vec<String> {
    Vec::new()
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_engine::{LiveKind, demo_engine};
    use std::sync::Mutex;
    use std::sync::atomic::AtomicBool;

    type Sink = Arc<Mutex<Option<OnMessage>>>;

    /// Ein falscher Port: kein Geraet, die Nachrichten schiebt der Test selbst hinein.
    #[derive(Clone, Default)]
    struct Fake {
        ports: Arc<Mutex<Vec<String>>>,
        sink: Sink,
        opened: Arc<Mutex<Vec<String>>>,
        refuse: Arc<AtomicBool>,
    }

    struct FakeConn(Sink);

    impl Connection for FakeConn {}

    impl Drop for FakeConn {
        fn drop(&mut self) {
            *self.0.lock().unwrap() = None;
        }
    }

    impl Fake {
        fn with_ports(ports: &[&str]) -> Self {
            let f = Self::default();
            f.set_ports(ports);
            f
        }

        fn set_ports(&self, ports: &[&str]) {
            *self.ports.lock().unwrap() = ports.iter().map(|p| (*p).to_owned()).collect();
        }

        /// Schickt Bytes durch den offenen Port. `false`, wenn keiner offen ist.
        fn send(&self, bytes: &[u8]) -> bool {
            match self.sink.lock().unwrap().as_mut() {
                Some(f) => {
                    f(bytes);
                    true
                }
                None => false,
            }
        }

        fn is_open(&self) -> bool {
            self.sink.lock().unwrap().is_some()
        }
    }

    impl MidiBackend for Fake {
        fn ports(&self) -> Vec<String> {
            self.ports.lock().unwrap().clone()
        }

        fn connect(
            &self,
            port: &str,
            on_message: OnMessage,
        ) -> Result<Box<dyn Connection>, String> {
            if self.refuse.load(Ordering::Relaxed) || !self.ports().iter().any(|p| p == port) {
                return Err("Port nicht erreichbar".into());
            }
            self.opened.lock().unwrap().push(port.to_owned());
            *self.sink.lock().unwrap() = Some(on_message);
            Ok(Box::new(FakeConn(Arc::clone(&self.sink))))
        }
    }

    /// Hub mit falschem Port und der Schreibseite des Rings einer echten Engine, dazu der Leser
    /// des Rings ueber eine Engine, die rendert.
    fn hub(fake: &Fake) -> (MidiHub, LiveSlot, rustdaw_engine::Engine) {
        let (mut engine, _tx) = demo_engine(48_000.0);
        let slot: LiveSlot = Arc::default();
        *slot.lock().unwrap() = engine.take_live_notes();
        (
            MidiHub::new(Box::new(fake.clone()), Arc::clone(&slot)),
            slot,
            engine,
        )
    }

    #[test]
    fn midi_bytes_become_notes() {
        assert_eq!(
            parse(&[0x90, 60, 100]),
            Some(MidiMsg::On {
                pitch: 60,
                velocity: 100
            })
        );
        assert_eq!(
            parse(&[0x93, 60, 100]),
            parse(&[0x90, 60, 100]),
            "jeder Kanal"
        );
        assert_eq!(parse(&[0x90, 60, 0]), Some(MidiMsg::Off { pitch: 60 }));
        assert_eq!(parse(&[0x80, 60, 64]), Some(MidiMsg::Off { pitch: 60 }));
        assert_eq!(parse(&[0xB0, 123, 0]), Some(MidiMsg::AllOff));
        assert_eq!(parse(&[0xB2, 120, 0]), Some(MidiMsg::AllOff));
    }

    #[test]
    fn everything_else_is_dropped() {
        assert_eq!(parse(&[]), None);
        let control = |number, value| Some(MidiMsg::Control { number, value });
        assert_eq!(parse(&[0xB0, 64, 127]), control(64, 127), "Sustain");
        assert_eq!(parse(&[0xB3, 1, 5]), control(1, 5), "Modulation");
        assert_eq!(parse(&[0xE0, 0, 64]), control(129, 8192), "Pitch Rad");
        assert_eq!(parse(&[0xE0, 127, 127]), control(129, 16383));
        assert_eq!(parse(&[0xD0, 9]), control(128, 9), "Druck");
        assert_eq!(parse(&[0xD0, 9, 9]), None);
        assert_eq!(parse(&[0xE0, 0]), None);
        assert_eq!(parse(&[0xB0, 126, 0]), None, "Betriebsarten");
        assert_eq!(parse(&[0xC0, 1]), None, "Programmwechsel");
        assert_eq!(parse(&[0xF8]), None, "Takt");
        assert_eq!(parse(&[0x90, 60]), None, "abgeschnitten");
        assert_eq!(parse(&[0x90, 200, 100]), None, "Datenbyte mit Statusbit");
        assert_eq!(parse(&[60, 100, 100]), None, "ohne Status");
    }

    #[test]
    fn the_stable_name_drops_the_alsa_address() {
        assert_eq!(
            stable_name("Keystation 49:Keystation 49 MIDI 1 20:0"),
            "Keystation 49:Keystation 49 MIDI 1"
        );
        assert_eq!(
            stable_name("Midi Through:Midi Through Port-0 14:0"),
            "Midi Through:Midi Through Port-0"
        );
        assert_eq!(stable_name("Plain"), "Plain");
        assert_eq!(stable_name("Pad 3"), "Pad 3");
    }

    #[test]
    fn a_chosen_port_plays_into_the_ring_and_reports_the_notes() {
        let fake = Fake::with_ports(&["Keys:Keys MIDI 1 20:0"]);
        let (mut hub, _slot, mut engine) = hub(&fake);
        hub.set_target(Some(2));
        hub.set_input(Some("Keys:Keys MIDI 1".into()));
        assert!(fake.is_open());
        assert_eq!(
            fake.opened.lock().unwrap().as_slice(),
            ["Keys:Keys MIDI 1 20:0"]
        );
        assert!(fake.send(&[0x90, 64, 90]));
        assert!(fake.send(&[0x80, 64, 0]));
        assert_eq!(hub.take_played(), [(64, 90), (64, 0)]);
        assert_eq!(hub.take_played(), [], "nur einmal");
        let mut out = vec![0.0f32; 2 * 64];
        engine.render(&mut out); // leert den Ring ohne Plan, ohne Absturz
        assert_eq!(
            hub.take_status(),
            ["MIDI Eingang verbunden: Keys:Keys MIDI 1"]
        );
    }

    #[test]
    fn the_router_follows_the_target_and_releases_the_old_one() {
        let (mut engine, _tx) = demo_engine(48_000.0);
        let slot: LiveSlot = Arc::default();
        *slot.lock().unwrap() = engine.take_live_notes();
        let target = Arc::new(AtomicUsize::new(NO_TARGET));
        let (tx, _rx) = std::sync::mpsc::sync_channel(16);
        let mut r = MidiRouter::new(Arc::clone(&slot), Arc::clone(&target), tx);
        // Ohne Ziel kein Ereignis fuer die Engine.
        assert!(
            r.route(MidiMsg::On {
                pitch: 60,
                velocity: 100
            })
            .is_empty()
        );
        target.store(1, Ordering::Relaxed);
        assert_eq!(
            r.route(MidiMsg::On {
                pitch: 60,
                velocity: 100
            }),
            [LiveNote::on(1, 60, 100)]
        );
        target.store(3, Ordering::Relaxed);
        let moved = r.route(MidiMsg::On {
            pitch: 62,
            velocity: 80,
        });
        assert_eq!(moved, [LiveNote::all_off(1), LiveNote::on(3, 62, 80)]);
        assert_eq!(r.route(MidiMsg::Off { pitch: 62 }), [LiveNote::off(3, 62)]);
        assert_eq!(r.route(MidiMsg::AllOff), [LiveNote::all_off(3)]);
        assert_eq!(r.release(), [LiveNote::all_off(3)]);
        assert!(r.release().is_empty());
        assert_eq!(moved[1].kind, LiveKind::On);
    }

    #[test]
    fn a_track_left_with_a_turned_wheel_gets_it_back_to_rest() {
        let target = Arc::new(AtomicUsize::new(1));
        let (tx, rx) = std::sync::mpsc::sync_channel(16);
        let mut r = MidiRouter::new(LiveSlot::default(), Arc::clone(&target), tx);
        let turn = |number, value| MidiMsg::Control { number, value };
        assert_eq!(r.route(turn(129, 0)), [LiveNote::control(1, 129, 0)]);
        r.route(turn(1, 90));
        r.route(turn(128, 50));
        r.route(turn(64, 127));
        r.route(turn(64, 0));
        r.route(turn(7, 100)); // Lautstärke hat keine Ruhelage
        target.store(2, Ordering::Relaxed);
        assert_eq!(
            r.route(turn(1, 91)),
            [
                LiveNote::all_off(1),
                LiveNote::control(1, 129, 8192),
                LiveNote::control(1, 128, 0),
                LiveNote::control(1, 1, 0),
                LiveNote::control(2, 1, 91),
            ]
        );
        assert_eq!(
            r.release(),
            [LiveNote::all_off(2), LiveNote::control(2, 1, 0)]
        );
        r.handle(&[0xE0, 0, 0]);
        assert!(rx.try_recv().is_err(), "kein Ton für das Erfassen");
    }

    #[test]
    fn an_assigned_controller_leaves_the_instrument_and_rests_there() {
        let target = Arc::new(AtomicUsize::new(1));
        let (tx, _rx) = std::sync::mpsc::sync_channel(16);
        let surface = Arc::new(ControlSurface::default());
        let mut r =
            MidiRouter::new(LiveSlot::default(), target, tx).with_surface(Arc::clone(&surface));
        r.handle(&[0xB0, 64, 127]);
        r.handle(&[0xB0, 1, 9]);
        assert!(surface.take().is_empty(), "nicht zugewiesen");
        assert_eq!(r.turned, [false, false, true, true]);
        surface.claim(&[(0, 64)], false);
        assert_eq!(r.hand_over(64), Some(LiveNote::control(1, 64, 0)));
        assert_eq!(r.hand_over(64), None, "nur einmal");
        assert_eq!(r.hand_over(7), None, "keine Ruhelage");
        r.handle(&[0xB0, 64, 127]);
        r.handle(&[0xB1, 64, 127]);
        assert_eq!(surface.take(), [((0, 64), 1.0)]);
        assert_eq!(
            r.turned,
            [false, false, true, true],
            "Kanal 2 spielt weiter"
        );
    }

    /// Ein Instrument auf Spur 0, das nur die Regler merkt, die aus dem Ring kommen.
    struct Wheels(Arc<Mutex<Vec<(u8, u16)>>>);

    impl rustdaw_engine::ExternalFx for Wheels {
        fn token(&self) -> u64 {
            7
        }
        fn latency_samples(&self) -> usize {
            0
        }
        fn takes_notes(&self) -> bool {
            true
        }
        fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
        fn note(&mut self, _note: rustdaw_engine::ExternalNote) {}
        fn control(&mut self, control: rustdaw_engine::ExternalControl) {
            self.0.lock().unwrap().push((control.number, control.value));
        }
        fn all_notes_off(&mut self) {}
        fn set_param(&mut self, _id: u32, _value: f32) -> bool {
            false
        }
        fn set_transport(&mut self, _transport: rustdaw_engine::ExternalTransport) {}
    }

    #[test]
    fn the_rest_position_reaches_the_instrument_through_the_ring() {
        use rustdaw_engine::{InsertTarget, Plan, PlanTrack, TempoTable};
        let mut plan = Plan::new(1, 48_000);
        plan.tempo = TempoTable::constant(25.0);
        plan.tracks = vec![PlanTrack {
            inserts: Some(3),
            ..PlanTrack::default()
        }];
        let seen = Arc::new(Mutex::new(Vec::new()));
        let wheels = Box::new(Wheels(Arc::clone(&seen)));
        let (mut engine, mut commands) = demo_engine(48_000.0);
        assert!(commands.set_plan(Box::new(plan)).is_ok());
        let target = InsertTarget::Plan(3);
        assert!(commands.install_external(target, 0, wheels).is_ok());
        engine.render(&mut []);
        let mut out = vec![0.0f32; 2 * 64];
        let slot: LiveSlot = Arc::default();
        *slot.lock().unwrap() = engine.take_live_notes();
        let (tx, _rx) = std::sync::mpsc::sync_channel(16);
        let surface = Arc::new(ControlSurface::default());
        let mut r = MidiRouter::new(slot, Arc::new(AtomicUsize::new(0)), tx)
            .with_surface(Arc::clone(&surface));
        r.handle(&[0xB0, 64, 127]);
        surface.claim(&[(0, 64)], false);
        r.handle(&[0xB0, 64, 90]);
        r.handle(&[0xB0, 64, 80]);
        engine.render(&mut out);
        assert_eq!(*seen.lock().unwrap(), [(64, 127), (64, 0)]);
    }

    #[test]
    fn a_reconnected_port_keeps_the_assignments() {
        let fake = Fake::with_ports(&["Keys 20:0"]);
        let (hub, slot, _engine) = hub(&fake);
        hub.surface().claim(&[(2, 21)], false);
        let surface = Arc::clone(hub.surface());
        let mut hub = MidiHub::new(Box::new(fake.clone()), slot).with_surface(surface);
        hub.set_input(Some("Keys".into()));
        assert!(fake.send(&[0xB2, 21, 0]));
        assert_eq!(hub.surface().take(), [((2, 21), 0.0)]);
        let epoch = hub.surface().epoch();
        assert!(fake.send(&[0xB2, 21, 9]));
        hub.set_input(None);
        hub.set_input(Some("Keys".into()));
        assert_ne!(hub.surface().epoch(), epoch);
        assert!(hub.surface().take().is_empty(), "Wert des alten Eingangs");
        assert!(fake.send(&[0xB2, 21, 127]));
        assert_eq!(hub.surface().take(), [((2, 21), 1.0)]);
    }

    #[test]
    fn no_choice_closes_the_port_and_releases_the_voices() {
        let fake = Fake::with_ports(&["Keys 20:0"]);
        let (mut hub, slot, _engine) = hub(&fake);
        hub.set_target(Some(0));
        hub.set_input(Some("Keys".into()));
        fake.send(&[0x90, 60, 100]);
        hub.set_input(None);
        assert!(!fake.is_open());
        assert!(!fake.send(&[0x90, 60, 100]), "zu");
        assert!(hub.take_status().iter().any(|s| s.contains("aus")));
        // Wer nichts gewaehlt hat, bekommt auch beim Pruefen keinen Port.
        hub.poll(Instant::now() + Duration::from_secs(60));
        assert!(!fake.is_open());
        drop(slot);
    }

    #[test]
    fn a_missing_port_is_reported_and_reconnected_when_it_returns() {
        let fake = Fake::with_ports(&[]);
        let (mut hub, _slot, _engine) = hub(&fake);
        let t0 = Instant::now();
        hub.set_input(Some("Keys".into()));
        assert!(!fake.is_open());
        assert_eq!(hub.take_status(), ["MIDI Eingang nicht gefunden: Keys"]);
        // Der Port erscheint: die naechste Pruefung verbindet.
        fake.set_ports(&["Keys 20:0"]);
        hub.poll(t0 + Duration::from_secs(3));
        assert!(fake.is_open());
        assert_eq!(hub.take_status(), ["MIDI Eingang verbunden: Keys"]);
        // Der Port verschwindet: getrennt, einmal gemeldet, die Wahl bleibt.
        fake.set_ports(&[]);
        hub.poll(t0 + Duration::from_secs(6));
        assert!(!fake.is_open());
        assert_eq!(hub.take_status(), ["MIDI Eingang getrennt: Keys"]);
        hub.poll(t0 + Duration::from_secs(9));
        assert!(hub.take_status().is_empty(), "nicht noch einmal");
        assert_eq!(hub.input(), Some("Keys"));
        // Und er kommt wieder.
        fake.set_ports(&["Keys 21:0"]);
        hub.poll(t0 + Duration::from_secs(12));
        assert!(fake.is_open());
    }

    #[test]
    fn a_port_that_refuses_is_reported_without_panicking() {
        let fake = Fake::with_ports(&["Keys 20:0"]);
        fake.refuse.store(true, Ordering::Relaxed);
        let (mut hub, _slot, _engine) = hub(&fake);
        hub.set_input(Some("Keys".into()));
        let status = hub.take_status();
        assert_eq!(status.len(), 1);
        assert!(
            status[0].starts_with("MIDI Eingang nicht geöffnet: Keys"),
            "{status:?}"
        );
    }

    #[test]
    fn the_port_check_waits_between_looks() {
        let fake = Fake::with_ports(&["Keys 20:0"]);
        let (mut hub, _slot, _engine) = hub(&fake);
        let t0 = Instant::now();
        hub.set_input(Some("Keys".into()));
        hub.take_status();
        fake.set_ports(&[]);
        hub.poll(t0 + Duration::from_millis(100));
        assert!(fake.is_open(), "zu frueh geprueft");
        hub.poll(t0 + Duration::from_secs(5));
        assert!(!fake.is_open());
    }

    #[test]
    fn the_list_shows_stable_names_without_doubles() {
        let fake = Fake::with_ports(&["A 20:0", "B 24:0", "A 21:0"]);
        let (hub, _slot, _engine) = hub(&fake);
        assert_eq!(hub.list(), ["A", "B"]);
    }
}
