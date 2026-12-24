//! Effekte und Instrumente, die nicht zur Engine gehoeren: Plugins in eigenen Prozessen (ADR 0023).
//!
//! Die Engine kennt weder Prozesse noch Plugin Formate. Die app baut eine Instanz, die
//! [`ExternalFx`] erfuellt, und reicht sie mit `CommandSender::install_external` an einen Insert
//! Platz. Dort verhaelt sie sich wie jeder Effekt: Bypass mit Ueberblendung, Latenzausgleich,
//! Rueckgabe zum Freigeben ausserhalb des Audio Threads.
//!
//! **Kennung.** Jede Instanz traegt eine Zahl ([`ExternalFx::token`]), die nur einmal vergeben
//! wird. `InsertKind::External` mit dieser Zahl benennt sie. Aendert ein Plugin seine Latenz oder
//! startet es neu, baut die app eine neue Instanz mit neuer Kennung.
//!
//! **Instrumente.** Nimmt eine Instanz in der Kette einer Spur Noten an
//! ([`ExternalFx::takes_notes`]), gehen die Noten der Spur an sie statt an das eingebaute
//! Instrument (`notes`).

use crate::insert::DryDelay;

/// Stand der Wiedergabe am Anfang eines Stuecks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct ExternalTransport {
    /// Ob die Wiedergabe laeuft.
    pub playing: bool,
    /// Position in Ticks des Plans, mit Bruchteil.
    pub ticks: f64,
    /// Dauer eines Ticks in Samples, daraus folgt das Tempo.
    pub samples_per_tick: f64,
    /// Position in Sekunden.
    pub seconds: f64,
}

/// Eine Note fuer eine Instanz.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ExternalNote {
    /// Frame im naechsten Stueck.
    pub offset: u32,
    /// MIDI Tonhoehe, 0 bis 127.
    pub pitch: u8,
    /// Anschlag 0 bis 1.
    pub velocity: f32,
    /// Beginn, sonst Ende.
    pub on: bool,
}

/// Ein Regler der Tastatur fuer eine Instanz: Rad, Pedal oder Druck. Er wirkt am Anfang des naechsten
/// Stuecks, in einer Reihe mit den Noten.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExternalControl {
    /// MIDI Controller 0 bis 127, 128 Druck auf die Tastatur, 129 Pitch Rad.
    pub number: u8,
    /// 0 bis 127, beim Pitch Rad 0 bis 16383 mit 8192 in der Mitte.
    pub value: u16,
}

/// Eine fremde Instanz. Alle Methoden laufen im Audio Thread: keine Allokation, keine Sperre,
/// kein Warten ohne Frist, kein Panic. Gebaut und freigegeben wird ausserhalb.
pub trait ExternalFx: Send {
    /// Einmalige Kennung dieser Instanz.
    fn token(&self) -> u64;
    /// Verzoegerung in Frames, fest fuer die Lebenszeit der Instanz.
    fn latency_samples(&self) -> usize;
    /// Ob die Instanz ein Instrument ist und die Noten der Spur bekommt.
    fn takes_notes(&self) -> bool;
    /// Verarbeitet ein Stueck. Faellt die Instanz aus, bleibt das Signal, wie es ist (bei Latenz
    /// ebenso lang verzoegert), nie Stille oder Reste.
    fn process(&mut self, left: &mut [f32], right: &mut [f32]);
    /// Wie [`ExternalFx::process`], dazu das Signal fuer den Sidechain Eingang, so lang wie das
    /// Stueck. `None` ohne Quelle, der Eingang ist dann still. Wer keinen hat, uebergeht ihn.
    fn process_keyed(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        _key: Option<(&[f32], &[f32])>,
    ) {
        self.process(left, right);
    }
    /// Schreibt den weiteren Ausgang `output` (ab 0, der Haupt Ausgang zaehlt nicht) des letzten
    /// Stuecks nach `left` und `right`. Gibt es ihn nicht oder fiel das Stueck aus, bleibt alles,
    /// wie es ist (still).
    fn tap(&mut self, _output: usize, _left: &mut [f32], _right: &mut [f32]) {}
    /// Eine Note fuer das naechste Stueck. Kommt in der Reihenfolge der Zeit.
    fn note(&mut self, note: ExternalNote);
    /// Ein Regler der Tastatur. Wer keine kennt, uebergeht ihn.
    fn control(&mut self, _control: ExternalControl) {}
    /// Laesst alle Noten los.
    fn all_notes_off(&mut self);
    /// Setzt den Parameter `id` der Instanz ab dem naechsten Stueck, `value` normalisiert von 0 bis
    /// 1 ueber seinen Bereich. `false`, wenn der Wert gerade nicht ankommt, dann fragt die Engine
    /// mit dem naechsten Stueck wieder.
    fn set_param(&mut self, id: u32, value: f32) -> bool;
    /// Stand der Wiedergabe fuer das naechste Stueck.
    fn set_transport(&mut self, transport: ExternalTransport);
}

/// Haelt den Platz einer Instanz, die es nicht (mehr) gibt: das Signal geht unveraendert durch.
struct Absent(u64);

impl ExternalFx for Absent {
    fn token(&self) -> u64 {
        self.0
    }
    fn latency_samples(&self) -> usize {
        0
    }
    fn takes_notes(&self) -> bool {
        false
    }
    fn process(&mut self, _left: &mut [f32], _right: &mut [f32]) {}
    fn note(&mut self, _note: ExternalNote) {}
    fn all_notes_off(&mut self) {}
    fn set_param(&mut self, _id: u32, _value: f32) -> bool {
        false
    }
    fn set_transport(&mut self, _transport: ExternalTransport) {}
}

/// Eine Instanz in einem Insert Platz, mit ihrem Trockenweg und den klingenden Noten.
pub struct ExternalInsert {
    fx: Box<dyn ExternalFx>,
    pub(crate) dry: DryDelay,
    /// Tonhoehen, die gerade gehalten werden, ein Bit je Tonhoehe.
    held: u128,
}

impl ExternalInsert {
    /// Verpackt eine Instanz, hier wird allokiert (nicht im Audio Thread).
    pub(crate) fn new(fx: Box<dyn ExternalFx>) -> Self {
        let dry = DryDelay::new(fx.latency_samples());
        Self { fx, dry, held: 0 }
    }

    /// Ein Durchgang fuer eine Kennung ohne Instanz.
    pub(crate) fn absent(token: u64) -> Self {
        Self::new(Box::new(Absent(token)))
    }

    pub(crate) fn token(&self) -> u64 {
        self.fx.token()
    }

    pub(crate) fn latency_samples(&self) -> usize {
        self.fx.latency_samples()
    }

    pub(crate) fn takes_notes(&self) -> bool {
        self.fx.takes_notes()
    }

    pub(crate) fn holds_notes(&self) -> bool {
        self.held != 0
    }

    pub(crate) fn process(
        &mut self,
        left: &mut [f32],
        right: &mut [f32],
        key: Option<(&[f32], &[f32])>,
    ) {
        self.fx.process_keyed(left, right, key);
    }

    pub(crate) fn tap(&mut self, output: usize, left: &mut [f32], right: &mut [f32]) {
        self.fx.tap(output, left, right);
    }

    pub(crate) fn note(&mut self, note: ExternalNote) {
        let bit = 1u128 << (note.pitch & 127);
        if note.on {
            self.held |= bit;
        } else {
            self.held &= !bit;
        }
        self.fx.note(note);
    }

    pub(crate) fn control(&mut self, control: ExternalControl) {
        self.fx.control(control);
    }

    pub(crate) fn all_notes_off(&mut self) {
        self.held = 0;
        self.fx.all_notes_off();
    }

    pub(crate) fn set_param(&mut self, id: u32, value: f32) -> bool {
        self.fx.set_param(id, value)
    }

    pub(crate) fn set_transport(&mut self, transport: ExternalTransport) {
        self.fx.set_transport(transport);
    }
}
