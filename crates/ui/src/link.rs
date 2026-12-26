//! Die Verbindung der Oberfläche zur Engine.
//!
//! Die Oberfläche kennt die Engine nicht. Sie schickt nur [`Command`] und liest nur [`Event`].
//! Wer die Engine tatsächlich betreibt (cpal Stream, Ringpuffer, Offline Render), steckt
//! hinter [`EngineLink`] und wird von außen eingespeist, siehe [`crate::run`].

use std::path::PathBuf;

use rustdaw_model::{InputChannels, KeyMode, ParamId, Tick, TrackId};
use rustdaw_protocol::{Command, Event};

use crate::fx_params::FxKind;
use crate::midi_learn::{ControlMove, MidiControl};
use crate::popup::effect_logic::InsertOwner;

/// Reserviert für die Master Lautstärke: `Command::SetParam` mit diesem Parameter trägt als
/// `value` die lineare Verstärkung von 0.0 (stumm) bis 2.0 (+6 dB). Das Protokoll hat noch
/// keinen Master Parameter, die Anwendung im Audio Pfad folgt in der Bridge.
pub const MASTER_VOLUME: ParamId = ParamId(u32::MAX - 1);

/// Was die Oberfläche mit einer fertigen Datei tut.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Landing {
    /// Die eine Datei auf jede scharfe Audio Spur legen, ab `start` (ADR 0027).
    Armed,
    /// Je Spur ihre eigene Datei, alle ab `start` (Eingang je Spur, ADR 0027). Der Pfad der
    /// [`Recorded`] ist der der ersten Datei.
    Tracks(Vec<TrackFile>),
    /// Auf eine neue Audio Spur dieses Namens legen, sodass der Clip bei `start` endet (der
    /// Audio Logger bei laufender Wiedergabe, ADR 0030).
    NewTrackEnding(String),
    /// Auf eine neue Audio Spur dieses Namens legen, sodass der Clip bei `start` beginnt (die
    /// Aufnahme des Masters, ADR 0030).
    NewTrackStarting(String),
    /// Nur sichern und den Pfad melden.
    SavedOnly,
}

/// Eine Spur, die aufnehmen soll (ADR 0027, Nachtrag Eingang je Spur).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordTrack {
    /// Die Spur.
    pub track: TrackId,
    /// Name der Spur, daraus wird der Name der Datei und des Clips.
    pub name: String,
    /// Eingang der Spur, `None` nimmt die globale Wahl.
    pub input: Option<InputChannels>,
    /// Kleinste laufende Nummer, die im Projekt noch frei ist.
    pub number: u32,
}

/// Eine Spur, deren Eingang gerade gebraucht wird: sie ist scharf oder wird mitgehört.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputRoute {
    /// Index in `Project::tracks`, wie bei [`EngineLink::set_monitor`].
    pub index: usize,
    /// Die Spur.
    pub track: TrackId,
    /// Eingang der Spur, `None` nimmt die globale Wahl.
    pub input: Option<InputChannels>,
}

/// Die aufgenommene Datei einer Spur.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackFile {
    /// Die Spur.
    pub track: TrackId,
    /// Die Datei.
    pub path: PathBuf,
    /// Name des Clips, etwa "Lead Vocal 03".
    pub name: String,
    /// Was am Eingang ankam.
    pub heard: Heard,
}

/// Was während einer Aufnahme am Eingang ankam.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Heard {
    /// Signal, nichts Auffälliges.
    #[default]
    Signal,
    /// Die ganze Zeit kein Signal.
    Silence,
    /// Eine Stereo Aufnahme, bei der über Sekunden nur eine Seite etwas hatte.
    OneSide {
        /// Die belegte Seite, 0 links, 1 rechts.
        side: u16,
        /// Der Eingang dieser Seite als Mono Wahl.
        input: InputChannels,
    },
}

/// Die Eingänge des gewählten Geräts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InputPorts {
    /// Zahl der Eingänge.
    pub count: u16,
    /// Namen der Eingänge, soweit das Gerät welche nennt, sonst leer.
    pub names: Vec<String>,
    /// Die globale Wahl, wie sie auf diesem Gerät gilt.
    pub global: InputChannels,
}

/// Spitzenpegel am Eingang einer Spur seit dem letzten Abruf, linear.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InputPeak {
    /// Die Spur.
    pub track: TrackId,
    /// Links.
    pub left: f32,
    /// Rechts, bei einem Mono Eingang gleich links.
    pub right: f32,
}

/// Eine beendete Aufnahme (ADR 0027): die WAV Datei und wo sie beginnt.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recorded {
    /// Die geschriebene Datei, oder `None`, wenn die Aufnahme scheiterte.
    pub path: Option<PathBuf>,
    /// Songposition beim Start der Aufnahme.
    pub start: Tick,
    /// Um wie viele Mikrosekunden der Clip früher beginnen soll (Latenzausgleich, ADR 0027).
    pub lead_micros: u64,
    /// So viele Mikrosekunden der Datei entstanden, bevor die Songposition lief (Vorzähler,
    /// Laden). `None`: sie lief während der Aufnahme nie, die Datei hat keinen Platz im Song.
    pub wait_micros: Option<u64>,
    /// Verlorene Samples (Ring voll) oder der Fehlertext.
    pub note: Option<String>,
    /// Was mit der Datei geschieht.
    pub landing: Landing,
}

/// Neue Spitzenwerte der laufenden Aufnahme für die Live Anzeige (ADR 0027, Nachtrag Live Clip).
/// Nur Anzeige: nichts davon gelangt ins Projekt.
#[derive(Clone, Debug, PartialEq)]
pub struct LiveTake {
    /// Die Spur, `None` für alle scharfen Audio Spuren.
    pub track: Option<TrackId>,
    /// Songposition des ersten Eingabe Callbacks (ohne Latenzausgleich).
    pub start: Tick,
    /// Um so viele Mikrosekunden beginnt der Clip früher (Latenzausgleich).
    pub lead_micros: u64,
    /// Wie [`Recorded::wait_micros`], `None`, solange die Position noch nicht lief.
    pub wait_micros: Option<u64>,
    /// Sample Rate der Datei.
    pub sample_rate: u32,
    /// Frames je Spitzenpaar.
    pub frames_per_peak: u32,
    /// Die neuen Paare (Minimum, Maximum) seit dem letzten Abruf.
    pub peaks: Vec<(f32, f32)>,
    /// Paare, die verloren gingen (die Anzeige füllt sie mit Stille, damit der Rest an seinem
    /// Platz bleibt).
    pub lost: u64,
}

/// Was die Tonhöhen Korrektur in einem Insert Platz gerade hört und tut (ADR 0070). Nur
/// Anzeige: nichts davon gelangt ins Projekt.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PitchFrame {
    /// Der laufende Ton, `None` in Pausen und bei stimmlosen Lauten.
    pub tone: Option<ToneFrame>,
    /// Erkannte Tonart als Grundton (0 ist C) und Geschlecht, `None`, solange keine feststeht.
    /// Sie bleibt in Pausen stehen.
    pub key: Option<(u8, KeyMode)>,
    /// Sicherheit der erkannten Tonart, 0 bis 1.
    pub certainty: f32,
    /// Erlaubte Noten, Bit 0 ist C, Bit 11 ist H.
    pub notes: u16,
}

/// Ein gesungener Ton und seine Korrektur, Teil von [`PitchFrame`].
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ToneFrame {
    /// Gesungene Tonhöhe in Halbtönen (MIDI, 69 ist das A mit 440 Hz).
    pub pitch: f32,
    /// Zielnote in Halbtönen.
    pub target: f32,
    /// Was die Korrektur gerade hinzugibt, in Cent. Gesungen plus Korrektur ist der Ausgang.
    pub cents: f32,
}

/// Ein Bild der Spektrum Anzeige eines Insert Platzes (ADR 0050). Nur Anzeige: nichts davon
/// gelangt ins Projekt.
#[derive(Clone, Debug, PartialEq)]
pub struct SpectrumFrame {
    /// Rate der Engine in Hz.
    pub sample_rate: f32,
    /// Pegel in dBFS je FFT Bin (0 Hz bis Nyquist) am Eingang des Platzes.
    pub pre_db: Vec<f32>,
    /// Pegel in dBFS je FFT Bin am Ausgang des Platzes.
    pub post_db: Vec<f32>,
}

/// Eine live gespielte Note fuer das Instrument einer Spur (ADR 0045). `track` ist der Index der
/// Spur in `Project::tracks`, wie bei [`EngineLink::set_monitor`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LiveMsg {
    /// Note beginnt, Anschlag 1 bis 127.
    On {
        /// Index der Spur.
        track: usize,
        /// MIDI Tonhöhe.
        pitch: u8,
        /// Anschlagstärke.
        velocity: u8,
    },
    /// Note endet.
    Off {
        /// Index der Spur.
        track: usize,
        /// MIDI Tonhöhe.
        pitch: u8,
    },
    /// Alle Stimmen der Spur klingen aus.
    AllOff {
        /// Index der Spur.
        track: usize,
    },
}

/// Zweiseitiger Kanal zwischen Oberfläche und Engine.
///
/// Beide Methoden laufen im Oberflächen Thread und dürfen nicht blockieren. Das Ziel ist ein
/// lock freier Ringpuffer, der Audio Thread selbst kommt hier nie vor.
pub trait EngineLink: 'static {
    /// Schickt einen Befehl an die Engine. Ist die Engine weg oder der Puffer voll, geht der
    /// Befehl verloren, die Oberfläche merkt das am ausbleibenden [`Event`].
    fn send(&mut self, cmd: Command);

    /// Übergibt alle seit dem letzten Aufruf angefallenen Ereignisse der Reihe nach an
    /// `sink`. Ohne neue Ereignisse wird `sink` nicht aufgerufen.
    fn poll(&mut self, sink: &mut dyn FnMut(Event));

    /// Beginnt die Aufnahme vom Eingabegerät (ADR 0027), je Spur in `tracks` eine Datei von ihrem
    /// Eingang. Die Startposition liest die Engine in diesem Moment. Wer nicht aufnehmen kann,
    /// ignoriert es (Voreinstellung).
    fn start_recording(&mut self, tracks: Vec<RecordTrack>) {
        let _ = tracks;
    }

    /// Beginnt die Aufnahme des Masters statt des Eingangs (Resampling, ADR 0030). Die Datei
    /// kommt über [`Self::take_recordings`] mit [`Landing::NewTrackStarting`], beendet wird mit
    /// [`Self::stop_recording`]. Wer das nicht kann, ignoriert es (Voreinstellung).
    fn start_master_recording(&mut self) {}

    /// Beendet die Aufnahme. Die fertige Datei kommt später über [`Self::take_recordings`].
    fn stop_recording(&mut self) {}

    /// Ob Play geschickt ist, die Songposition aber noch steht (Vorzähler).
    fn position_held(&self) -> bool {
        false
    }

    /// Ob das nächste Play aus dem Stand erst den Vorzähler zählt, den der Plan mitbringt. Gilt
    /// für jedes folgende Play bis zum nächsten Aufruf. Wer keinen hat, ignoriert es
    /// (Voreinstellung).
    fn set_count_in(&mut self, _on: bool) {}

    /// Die Zahl des Vorzählers, die gerade erklingt (3, 2, 1), `None` ohne Vorzähler.
    fn count_in_beat(&self) -> Option<u32> {
        None
    }

    /// Die seit dem letzten Aufruf neu berechneten Spitzen der laufenden Aufnahme, je Spur eine,
    /// leer ohne Aufnahme oder bevor der erste Block ankam. Wer sie nicht liefert, ignoriert es
    /// (Voreinstellung).
    fn poll_live_takes(&mut self) -> Vec<LiveTake> {
        Vec::new()
    }

    /// Wählt den Insert Platz, dessen Spektrum ein EQ Fenster zeigt, `None` schaltet den Abgriff
    /// der Engine aus. Die Oberfläche ruft es nur bei einer Änderung auf und nur, solange ein
    /// EQ Fenster offen ist. Wer kein Spektrum liefert, ignoriert es (Voreinstellung).
    fn set_analyzer(&mut self, target: Option<(InsertOwner, usize)>) {
        let _ = target;
    }

    /// Das neue Spektrum des gewählten Platzes, `None` ohne neues Bild. Wer keines liefert,
    /// ignoriert es (Voreinstellung).
    fn poll_spectrum(&mut self) -> Option<SpectrumFrame> {
        None
    }

    /// Die Absenkung des Insert Platzes im letzten Block in dB als positive Zahl (ADR 0067). 0
    /// ohne Wiedergabe, im Bypass und bei Effekten ohne Absenkung. Wer nichts misst, ignoriert es
    /// (Voreinstellung).
    fn insert_reduction(&self, target: (InsertOwner, usize)) -> f32 {
        let _ = target;
        0.0
    }

    /// Was die Tonhöhen Korrektur im Insert Platz gerade hört (ADR 0070), `None` im Bypass
    /// und bei anderen Effekten. Wer nichts misst, ignoriert es (Voreinstellung).
    fn insert_pitch(&self, target: (InsertOwner, usize)) -> Option<PitchFrame> {
        let _ = target;
        None
    }

    /// Verzögerung des Effekts im Insert Platz in Millisekunden (ADR 0070), `None`, solange er
    /// nicht rechnet. Wer nichts misst, ignoriert es (Voreinstellung).
    fn insert_delay(&self, target: (InsertOwner, usize)) -> Option<f32> {
        let _ = target;
        None
    }

    /// Übergibt die seit dem letzten Aufruf beendeten Aufnahmen.
    fn take_recordings(&mut self) -> Vec<Recorded> {
        Vec::new()
    }

    /// Schaltet den Audio Logger auf `minutes` Mitschnitt des Masters, 0 ist aus (ADR 0030).
    /// Wer ihn nicht hat, ignoriert es (Voreinstellung).
    fn set_audio_log(&mut self, minutes: u32) {
        let _ = minutes;
    }

    /// Sichert den Mitschnitt des Audio Loggers. Die Datei kommt über [`Self::take_recordings`]
    /// zurück, mit [`Landing::NewTrackEnding`] bei laufender Wiedergabe, sonst
    /// [`Landing::SavedOnly`]. Wer keinen Logger hat, ignoriert es (Voreinstellung).
    fn save_audio_log(&mut self) {}

    /// Teilt der Engine den Schleifenbereich `[start, end)` in Ticks mit, `None` ohne Bereich.
    ///
    /// Das Protokoll trägt den Bereich bewusst nicht, [`Command::SetLoop`] schaltet nur. In der
    /// echten Engine kommt er mit dem Wiedergabeplan (ADR 0019), bis dahin ist das der Weg
    /// dorthin. Die Oberfläche ruft es nur bei einer Änderung auf. Wer keinen Bereich braucht,
    /// ignoriert es (Voreinstellung).
    fn set_loop_range(&mut self, range: Option<(Tick, Tick)>) {
        let _ = range;
    }

    /// Schaltet das Mithören des Eingangs für die Plan Spur `track` (Index in
    /// `Project::tracks`), ADR 0027. Die Oberfläche ruft es nur bei einer Änderung auf. Wer
    /// nicht monitoren kann, ignoriert es (Voreinstellung).
    fn set_monitor(&mut self, track: usize, on: bool) {
        let _ = (track, on);
    }

    /// Die Spuren, deren Eingang gebraucht wird (scharf oder mitgehört), ersetzt den vorigen
    /// Aufruf. Solange es welche gibt, ist das Eingabegerät offen und misst
    /// [`Self::take_input_peaks`]. Die Oberfläche ruft es nur bei einer Änderung auf, vor
    /// [`Self::set_monitor`]. Wer keinen Eingang hat, ignoriert es (Voreinstellung).
    fn set_inputs(&mut self, routes: &[InputRoute]) {
        let _ = routes;
    }

    /// Spitzenpegel am Eingang der Spuren aus [`Self::set_inputs`] seit dem letzten Aufruf, leer
    /// ohne offenes Gerät. Wer nichts misst, ignoriert es (Voreinstellung).
    fn take_input_peaks(&mut self) -> Vec<InputPeak> {
        Vec::new()
    }

    /// Fragt die Eingänge des gewählten Geräts neu ab, im Hintergrund.
    fn request_input_ports(&mut self) {}

    /// Die zuletzt abgefragten Eingänge, `None`, solange sie nicht bekannt sind.
    fn input_ports(&self) -> Option<InputPorts> {
        None
    }

    /// Spielt eine Live Note auf dem Instrument der Spur (Tastaturklavier, MIDI Eingang), auch
    /// bei stehendem Transport (ADR 0045). Geht bei vollem Puffer oder ohne Engine verloren. Wer
    /// keine Instrumente hat, ignoriert es (Voreinstellung).
    fn live_note(&mut self, msg: LiveMsg) {
        let _ = msg;
    }

    /// Setzt die Spur (Index in `Project::tracks`), die ein MIDI Eingang spielt, `None` ohne
    /// Ziel. Die Oberfläche ruft es bei jeder Änderung auf, der MIDI Thread liest es selbst
    /// (ADR 0045). Wer keinen MIDI Eingang hat, ignoriert es (Voreinstellung).
    fn set_live_target(&mut self, track: Option<usize>) {
        let _ = track;
    }

    /// Die Noten, die ein MIDI Eingang seit dem letzten Aufruf gespielt hat (Tonhöhe, Anschlag,
    /// 0 beim Loslassen), für den Erfassen Ring (ADR 0044). Die Engine hat sie schon bekommen.
    fn take_played_notes(&mut self) -> Vec<(u8, u8)> {
        Vec::new()
    }

    /// Die seit dem letzten Aufruf bewegten Controller, je Controller nur die letzte Stellung
    /// (ADR 0071). Es kommen nur die aus [`Self::claim_controls`].
    fn take_controls(&mut self) -> Vec<ControlMove> {
        Vec::new()
    }

    /// Ändert sich, wenn ein MIDI Eingang neu verbunden wurde. Die Regler eines anderen Geräts
    /// stehen anders, was die Oberfläche über ihre Stellung weiß, gilt dann nicht mehr.
    fn controls_epoch(&self) -> u64 {
        0
    }

    /// Diese Controller gehören ab jetzt der Oberfläche statt dem Instrument, mit `learning`
    /// vorübergehend alle. Ersetzt den vorigen Aufruf.
    fn claim_controls(&mut self, controls: &[MidiControl], learning: bool) {
        let _ = (controls, learning);
    }

    /// Teilt der Engine einen Reglerwert eines Insert Effekts mit: Spur `track`, Platz `slot`
    /// (0 ist A), Art `kind` und Parameter `index` in der Reihenfolge der Engine
    /// ([`crate::fx_params`]), `value` schon geklemmt.
    ///
    /// Das Protokoll trägt keine Insert Parameter und das Modell kennt keine (ADR 0017), Art und
    /// Bypass kommen mit dem Song Stand ([`crate::song::publish`]). Bis das Protokoll sie trägt,
    /// ist das der Weg der Werte. Die Oberfläche ruft es bei jeder Änderung eines Reglers auf,
    /// beim Zurücksetzen für jeden Parameter. Wer keine Effekte hat, ignoriert es
    /// (Voreinstellung).
    fn set_insert_param(
        &mut self,
        track: TrackId,
        slot: usize,
        kind: FxKind,
        index: usize,
        value: f32,
    ) {
        let _ = (track, slot, kind, index, value);
    }

    /// Wie [`Self::set_insert_param`] für einen Master Platz (ADR 0019, Nachtrag "Master
    /// Inserts"). Das Effektfenster der Master Plätze ruft es für jeden Regler.
    /// Wer keine Effekte hat, ignoriert es (Voreinstellung).
    fn set_master_insert_param(&mut self, slot: usize, kind: FxKind, index: usize, value: f32) {
        let _ = (slot, kind, index, value);
    }
}

#[cfg(test)]
pub(crate) use recording::RecordingLink;

/// Test Hilfsmittel, bewusst nicht öffentlich: Nur die Tests dieses Crates brauchen es, und
/// ein öffentlicher Typ wäre zusätzliche API, die niemand außerhalb nutzt.
#[cfg(test)]
mod recording {
    use super::*;
    use std::cell::RefCell;
    use std::collections::VecDeque;
    use std::rc::Rc;

    #[derive(Default)]
    struct Inner {
        sent: Vec<Command>,
        queued: VecDeque<Event>,
        loop_ranges: Vec<Option<(Tick, Tick)>>,
        monitors: Vec<(usize, bool)>,
        inputs: Vec<Vec<InputRoute>>,
        input_peaks: Vec<InputPeak>,
        ports: Option<InputPorts>,
        port_requests: usize,
        record_tracks: Vec<Vec<RecordTrack>>,
        live: Vec<LiveMsg>,
        targets: Vec<Option<usize>>,
        played: Vec<(u8, u8)>,
        controls: Vec<ControlMove>,
        claimed: Vec<MidiControl>,
        learning: bool,
        epoch: u64,
        insert_params: Vec<InsertParam>,
        master_params: Vec<(usize, FxKind, usize, f32)>,
        record_calls: Vec<&'static str>,
        order: Vec<String>,
        audio_log: Vec<u32>,
        audio_log_saves: usize,
        recorded: Vec<Recorded>,
        live_takes: VecDeque<LiveTake>,
        analyzers: Vec<Option<(InsertOwner, usize)>>,
        spectra: VecDeque<SpectrumFrame>,
        reductions: Vec<((InsertOwner, usize), f32)>,
        held: bool,
        beat: Option<u32>,
        counts_in: bool,
        counted_plays: Vec<bool>,
        pitch: Option<PitchFrame>,
        delay: Option<f32>,
    }

    /// Ein mitgeteilter Reglerwert: Spur, Platz, Art, Index, Wert.
    pub(crate) type InsertParam = (TrackId, usize, FxKind, usize, f32);

    /// Sammelt gesendete Befehle und liefert vorgegebene Ereignisse.
    ///
    /// Klone teilen sich den Zustand. So bleibt ein Klon im Test, während das Original als
    /// `Box<dyn EngineLink>` in die Oberfläche wandert.
    #[derive(Clone, Default)]
    pub(crate) struct RecordingLink(Rc<RefCell<Inner>>);

    impl RecordingLink {
        pub(crate) fn new() -> Self {
            Self::default()
        }

        /// Alle bisher gesendeten Befehle in Reihenfolge.
        pub(crate) fn sent(&self) -> Vec<Command> {
            self.0.borrow().sent.clone()
        }

        /// Alle bisher mitgeteilten Schleifenbereiche in Reihenfolge.
        pub(crate) fn loop_ranges(&self) -> Vec<Option<(Tick, Tick)>> {
            self.0.borrow().loop_ranges.clone()
        }

        /// Alle bisher mitgeteilten Reglerwerte der Inserts in Reihenfolge.
        pub(crate) fn master_params(&self) -> Vec<(usize, FxKind, usize, f32)> {
            self.0.borrow().master_params.clone()
        }

        pub(crate) fn insert_params(&self) -> Vec<InsertParam> {
            self.0.borrow().insert_params.clone()
        }

        /// Die Aufrufe von `set_analyzer` in Reihenfolge.
        pub(crate) fn analyzers(&self) -> Vec<Option<(InsertOwner, usize)>> {
            self.0.borrow().analyzers.clone()
        }

        /// Stellt ein Spektrum für `poll_spectrum` bereit.
        pub(crate) fn push_spectrum(&self, frame: SpectrumFrame) {
            self.0.borrow_mut().spectra.push_back(frame);
        }

        /// Stellt ein, was `insert_reduction` für den Platz `target` liefert.
        pub(crate) fn set_reduction(&self, target: (InsertOwner, usize), db: f32) {
            self.0.borrow_mut().reductions.push((target, db));
        }

        /// Die Aufrufe von `set_live_target` in Reihenfolge.
        pub(crate) fn targets(&self) -> Vec<Option<usize>> {
            self.0.borrow().targets.clone()
        }

        /// Stellt eine gespielte Note für `take_played_notes` bereit.
        pub(crate) fn push_played(&self, pitch: u8, velocity: u8) {
            self.0.borrow_mut().played.push((pitch, velocity));
        }

        /// Bewegt einen Controller. Wie in der app kommt er nur an, wenn die Oberfläche ihn
        /// beansprucht oder lernt.
        pub(crate) fn turn(&self, control: MidiControl, value: f32) -> bool {
            let mut inner = self.0.borrow_mut();
            let wanted = inner.learning || inner.claimed.contains(&control);
            if wanted {
                inner.controls.push(ControlMove { control, value });
            }
            wanted
        }

        /// Verbindet einen anderen MIDI Eingang.
        pub(crate) fn switch_input(&self) {
            self.0.borrow_mut().epoch += 1;
        }

        /// Die beanspruchten Controller und ob gelernt wird.
        pub(crate) fn claims(&self) -> (Vec<MidiControl>, bool) {
            let inner = self.0.borrow();
            (inner.claimed.clone(), inner.learning)
        }

        /// Die Aufrufe von `live_note` in Reihenfolge.
        pub(crate) fn live(&self) -> Vec<LiveMsg> {
            self.0.borrow().live.clone()
        }

        /// Die Aufrufe von `set_monitor` in Reihenfolge.
        pub(crate) fn monitors(&self) -> Vec<(usize, bool)> {
            self.0.borrow().monitors.clone()
        }

        /// Die Aufrufe von `set_inputs` in Reihenfolge.
        pub(crate) fn inputs(&self) -> Vec<Vec<InputRoute>> {
            self.0.borrow().inputs.clone()
        }

        /// Stellt Pegel für `take_input_peaks` bereit.
        pub(crate) fn push_input_peak(&self, peak: InputPeak) {
            self.0.borrow_mut().input_peaks.push(peak);
        }

        /// Was `input_ports` liefert.
        pub(crate) fn set_input_ports(&self, ports: Option<InputPorts>) {
            self.0.borrow_mut().ports = ports;
        }

        /// Wie oft die Eingänge abgefragt wurden.
        pub(crate) fn port_requests(&self) -> usize {
            self.0.borrow().port_requests
        }

        /// Die Spuren je Aufruf von `start_recording`.
        pub(crate) fn record_tracks(&self) -> Vec<Vec<RecordTrack>> {
            self.0.borrow().record_tracks.clone()
        }

        /// Die Aufrufe von `start_recording` und `stop_recording` in Reihenfolge.
        pub(crate) fn record_calls(&self) -> Vec<&'static str> {
            self.0.borrow().record_calls.clone()
        }

        /// Befehle und `stop_recording` in der Reihenfolge, in der sie ankamen.
        pub(crate) fn order(&self) -> Vec<String> {
            self.0.borrow().order.clone()
        }

        /// Die mitgeteilten Längen des Audio Loggers in Reihenfolge.
        pub(crate) fn audio_log(&self) -> Vec<u32> {
            self.0.borrow().audio_log.clone()
        }

        /// Wie oft "Letzte Minuten sichern" ankam.
        pub(crate) fn audio_log_saves(&self) -> usize {
            self.0.borrow().audio_log_saves
        }

        /// Stellt eine beendete Aufnahme für `take_recordings` bereit.
        pub(crate) fn push_recorded(&self, recorded: Recorded) {
            self.0.borrow_mut().recorded.push(recorded);
        }

        /// Stellt Spitzen der laufenden Aufnahme für `poll_live_takes` bereit.
        pub(crate) fn push_live_take(&self, take: LiveTake) {
            self.0.borrow_mut().live_takes.push_back(take);
        }

        /// Ob die Position trotz Play noch stehen soll (Vorzähler).
        pub(crate) fn set_position_held(&self, held: bool) {
            self.0.borrow_mut().held = held;
        }

        /// Die Zahl des Vorzählers, die `count_in_beat` meldet.
        pub(crate) fn set_count_in_beat(&self, beat: Option<u32>) {
            self.0.borrow_mut().beat = beat;
        }

        /// Je Play, ob es zählen sollte.
        pub(crate) fn counted_plays(&self) -> Vec<bool> {
            self.0.borrow().counted_plays.clone()
        }

        /// Was `insert_pitch` für jeden Platz liefert.
        pub(crate) fn set_pitch(&self, frame: Option<PitchFrame>) {
            self.0.borrow_mut().pitch = frame;
        }

        /// Was `insert_delay` für jeden Platz liefert.
        pub(crate) fn set_delay(&self, ms: Option<f32>) {
            self.0.borrow_mut().delay = ms;
        }

        /// Stellt ein Ereignis für den nächsten `poll` bereit.
        pub(crate) fn push_event(&self, event: Event) {
            self.0.borrow_mut().queued.push_back(event);
        }
    }

    impl EngineLink for RecordingLink {
        fn send(&mut self, cmd: Command) {
            let mut inner = self.0.borrow_mut();
            inner.order.push(format!("{cmd:?}"));
            if cmd == Command::Play {
                let counts = inner.counts_in;
                inner.counted_plays.push(counts);
            }
            inner.sent.push(cmd);
        }

        fn set_loop_range(&mut self, range: Option<(Tick, Tick)>) {
            self.0.borrow_mut().loop_ranges.push(range);
        }

        fn set_monitor(&mut self, track: usize, on: bool) {
            self.0.borrow_mut().monitors.push((track, on));
        }

        fn set_inputs(&mut self, routes: &[InputRoute]) {
            self.0.borrow_mut().inputs.push(routes.to_vec());
        }

        fn take_input_peaks(&mut self) -> Vec<InputPeak> {
            std::mem::take(&mut self.0.borrow_mut().input_peaks)
        }

        fn request_input_ports(&mut self) {
            self.0.borrow_mut().port_requests += 1;
        }

        fn input_ports(&self) -> Option<InputPorts> {
            self.0.borrow().ports.clone()
        }

        fn live_note(&mut self, msg: LiveMsg) {
            self.0.borrow_mut().live.push(msg);
        }

        fn set_live_target(&mut self, track: Option<usize>) {
            self.0.borrow_mut().targets.push(track);
        }

        fn take_played_notes(&mut self) -> Vec<(u8, u8)> {
            std::mem::take(&mut self.0.borrow_mut().played)
        }

        fn take_controls(&mut self) -> Vec<ControlMove> {
            std::mem::take(&mut self.0.borrow_mut().controls)
        }

        fn controls_epoch(&self) -> u64 {
            self.0.borrow().epoch
        }

        fn claim_controls(&mut self, controls: &[MidiControl], learning: bool) {
            let mut inner = self.0.borrow_mut();
            inner.claimed = controls.to_vec();
            inner.learning = learning;
        }

        fn start_recording(&mut self, tracks: Vec<RecordTrack>) {
            let mut inner = self.0.borrow_mut();
            inner.record_calls.push("start");
            inner.record_tracks.push(tracks);
        }

        fn start_master_recording(&mut self) {
            self.0.borrow_mut().record_calls.push("start_master");
        }

        fn stop_recording(&mut self) {
            let mut inner = self.0.borrow_mut();
            inner.order.push("stop_recording".into());
            inner.record_calls.push("stop");
        }

        fn poll_live_takes(&mut self) -> Vec<LiveTake> {
            self.0.borrow_mut().live_takes.drain(..).collect()
        }

        fn set_analyzer(&mut self, target: Option<(InsertOwner, usize)>) {
            self.0.borrow_mut().analyzers.push(target);
        }

        fn poll_spectrum(&mut self) -> Option<SpectrumFrame> {
            self.0.borrow_mut().spectra.pop_front()
        }

        fn insert_pitch(&self, _: (InsertOwner, usize)) -> Option<PitchFrame> {
            self.0.borrow().pitch
        }

        fn insert_delay(&self, _: (InsertOwner, usize)) -> Option<f32> {
            self.0.borrow().delay
        }

        fn insert_reduction(&self, target: (InsertOwner, usize)) -> f32 {
            let inner = self.0.borrow();
            let mut set = inner.reductions.iter().rev();
            set.find(|(t, _)| *t == target).map_or(0.0, |(_, db)| *db)
        }

        fn position_held(&self) -> bool {
            self.0.borrow().held
        }

        fn set_count_in(&mut self, on: bool) {
            self.0.borrow_mut().counts_in = on;
        }

        fn count_in_beat(&self) -> Option<u32> {
            self.0.borrow().beat
        }

        fn take_recordings(&mut self) -> Vec<Recorded> {
            std::mem::take(&mut self.0.borrow_mut().recorded)
        }

        fn set_audio_log(&mut self, minutes: u32) {
            self.0.borrow_mut().audio_log.push(minutes);
        }

        fn save_audio_log(&mut self) {
            self.0.borrow_mut().audio_log_saves += 1;
        }

        fn set_insert_param(
            &mut self,
            track: TrackId,
            slot: usize,
            kind: FxKind,
            index: usize,
            value: f32,
        ) {
            self.0
                .borrow_mut()
                .insert_params
                .push((track, slot, kind, index, value));
        }

        fn set_master_insert_param(&mut self, slot: usize, kind: FxKind, index: usize, value: f32) {
            self.0
                .borrow_mut()
                .master_params
                .push((slot, kind, index, value));
        }

        fn poll(&mut self, sink: &mut dyn FnMut(Event)) {
            // Erst herausnehmen, dann liefern: der Sink darf die Verbindung wieder nutzen.
            let events: Vec<Event> = self.0.borrow_mut().queued.drain(..).collect();
            for event in events {
                sink(event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::TrackId;

    #[test]
    fn recording_link_collects_sent_commands_in_order() {
        let probe = RecordingLink::new();
        let mut link: Box<dyn EngineLink> = Box::new(probe.clone());
        link.send(Command::Play);
        link.send(Command::ToggleStep {
            track: TrackId(1),
            step: 3,
        });
        assert_eq!(
            probe.sent(),
            vec![
                Command::Play,
                Command::ToggleStep {
                    track: TrackId(1),
                    step: 3
                }
            ]
        );
    }

    #[test]
    fn recording_link_delivers_queued_events_once_and_in_order() {
        let probe = RecordingLink::new();
        let mut link = probe.clone();
        probe.push_event(Event::Playhead { step: 1 });
        probe.push_event(Event::Playhead { step: 2 });

        let mut got = Vec::new();
        link.poll(&mut |e| got.push(e));
        assert_eq!(
            got,
            vec![Event::Playhead { step: 1 }, Event::Playhead { step: 2 }]
        );

        link.poll(&mut |e| got.push(e));
        assert_eq!(got.len(), 2, "second poll must not repeat events");
    }
}
