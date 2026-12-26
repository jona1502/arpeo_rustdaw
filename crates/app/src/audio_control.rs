//! Steuerung der Audio Ausgabe für die Oberfläche: setzt [`AudioDevices`] mit cpal um.
//!
//! Geräte abfragen und Streams öffnen läuft im Thread des `StreamHost`, die Oberfläche
//! fragt die Antworten bei jedem Takt ab (`poll`) und blockiert nie. Ein Anwenden baut einen
//! neuen Stream mit einer neuen Engine, erst wenn er spielt, hängt der Kern sie ein und die
//! Auswahl wird gespeichert. Scheitert es, bleiben Stream, Engine, Anzeige und Datei wie sie
//! waren.

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::Instant;

use rustdaw_ui::audio_settings::{
    AudioDevices, AudioEvent, AudioSelection, DeviceCaps, DeviceList, StreamTiming,
};
use rustdaw_ui::chrome::AudioInfo;

use crate::audio_conf::SYSTEM_DEFAULT;
use crate::audio_conf::{self, AudioConf};
use crate::bridge::{BridgeParts, EngineHandle, StallWatch, Started, start_output};
use crate::buffer_watch::{BufferWatch, SpeedWatch, Verdict, fallback_notice};
use crate::input_channels::InputChannels;
use crate::stream_host::{ConfigRange, Opened, SAFE_BUFFER, StreamPlan, step_up};
use crate::system_audio::{self, Node, SystemNodes};

/// Die Raten, die das Fenster anbietet, wenn das Gerät sie kann.
pub const STANDARD_RATES: [u32; 8] = [
    22_050, 32_000, 44_100, 48_000, 88_200, 96_000, 176_400, 192_000,
];

/// Fasst die Bereiche eines Geräts zu dem zusammen, was die Oberfläche braucht.
///
/// Ein Ausgabegerät ohne f32 Bereich fällt weg, die Bridge kann darauf nicht spielen, ebenso
/// ein Gerät ohne jeden Bereich. Raten sind die aus [`STANDARD_RATES`], die in einem Bereich
/// liegen, dazu die Rate der Voreinstellung. Der Puffer Bereich ist die Vereinigung der
/// bekannten Bereiche, ohne bekannten bleibt er `None`.
pub fn caps_from_ranges(
    name: String,
    is_default: bool,
    default_rate: Option<u32>,
    ranges: &[ConfigRange],
    output: bool,
) -> Option<DeviceCaps> {
    let used: Vec<&ConfigRange> = ranges.iter().filter(|r| r.f32 || !output).collect();
    if used.is_empty() {
        return None;
    }
    let mut channels: Vec<u16> = used.iter().map(|r| r.channels).collect();
    channels.sort_unstable();
    channels.dedup();
    let mut sample_rates: Vec<u32> = STANDARD_RATES
        .into_iter()
        .filter(|rate| {
            used.iter()
                .any(|r| (r.min_rate..=r.max_rate).contains(rate))
        })
        .collect();
    if let Some(rate) = default_rate.filter(|r| !sample_rates.contains(r)) {
        sample_rates.push(rate);
        sample_rates.sort_unstable();
    }
    let buffer = used
        .iter()
        .filter_map(|r| r.buffer)
        .reduce(|(lo, hi), (a, b)| (lo.min(a), hi.max(b)));
    Some(DeviceCaps {
        name,
        is_default,
        channels,
        sample_rates,
        default_rate,
        buffer,
        ..DeviceCaps::default()
    })
}

/// Ob die gemerkte Eingabe `saved` beim Start gegen die Geräteliste geprüft werden muss.
///
/// Nicht nötig ohne gemerkte Eingabe oder wenn sie das Standardgerät `default_input` ist, das
/// es immer gibt. Die Prüfung fragt alle Geräte ab, und ALSA öffnet dafür jedes einmal und
/// schreibt für belegte "unable to open slave" auf stderr.
pub fn input_check_needed(saved: Option<&str>, default_input: Option<&str>) -> bool {
    saved.is_some_and(|name| default_input != Some(name))
}

/// Baut die Liste für das Fenster.
///
/// Vorne steht der Systemstandard (`default_output`, die Fähigkeiten des ALSA Geräts
/// `default`), beschriftet mit dem Gerät, auf das er gerade zeigt. Dahinter die Geräte von
/// PipeWire aus `system` mit ihren Namen, sie spielen über dasselbe ALSA Gerät und haben
/// dessen Fähigkeiten. Zuletzt die ALSA Geräte als technische Einträge für "Erweitert", ohne
/// `default`, `pipewire` und `pulse`, die nur weitere Namen des Systemstandards sind, und ohne
/// `null`, das alles verwirft (cpal 0.18 listet es, cpal 0.15 nicht). Ohne PipeWire bleiben
/// Systemstandard und ALSA Geräte, mit einem Hinweis.
pub fn build_list(
    host: String,
    default_output: Option<DeviceCaps>,
    default_input: Option<DeviceCaps>,
    system: Result<SystemNodes, String>,
    alsa_outputs: Vec<DeviceCaps>,
    alsa_inputs: Vec<DeviceCaps>,
) -> DeviceList {
    let (nodes, notice) = match system {
        Ok(nodes) => (nodes, None),
        Err(reason) => (
            SystemNodes::default(),
            Some(format!(
                "PipeWire nicht abfragbar ({reason}), nur Systemstandard und ALSA Geräte"
            )),
        ),
    };
    let outputs = side(
        default_output,
        &nodes.sinks,
        nodes.default_sink.as_deref(),
        alsa_outputs,
    );
    let inputs = side(
        default_input,
        &nodes.sources,
        nodes.default_source.as_deref(),
        alsa_inputs,
    );
    DeviceList {
        host,
        outputs,
        inputs,
        midi_inputs: Vec::new(),
        notice,
    }
}

/// Eine Seite der Liste (Ausgaben oder Eingänge), siehe [`build_list`].
fn side(
    default: Option<DeviceCaps>,
    nodes: &[Node],
    default_node: Option<&str>,
    alsa: Vec<DeviceCaps>,
) -> Vec<DeviceCaps> {
    let mut out = Vec::new();
    if let Some(base) = default {
        let hardware = default_node
            .and_then(|name| nodes.iter().find(|n| n.name == name))
            .map(|n| n.label.clone());
        let label = hardware.as_ref().map_or_else(
            || "Systemstandard".to_owned(),
            |h| format!("Systemstandard ({h})"),
        );
        out.push(DeviceCaps {
            name: SYSTEM_DEFAULT.to_owned(),
            label,
            hardware,
            is_default: true,
            advanced: false,
            ..base.clone()
        });
        out.extend(nodes.iter().map(|node| DeviceCaps {
            name: system_audio::node_key(&node.name),
            label: node.label.clone(),
            hardware: None,
            is_default: false,
            advanced: false,
            ..base.clone()
        }));
    }
    out.extend(
        alsa.into_iter()
            .filter(|d| !matches!(d.name.as_str(), "default" | "pipewire" | "pulse" | "null"))
            .map(|d| DeviceCaps {
                is_default: false,
                advanced: true,
                ..d
            }),
    );
    out
}

/// Ob die Prüfung der gemerkten Eingabe `saved` alle ALSA Geräte abfragen muss. Ein PipeWire
/// Gerät findet sich ohne sie, und die Abfrage schreibt "unable to open slave" auf stderr.
pub fn input_check_scans_alsa(saved: &str) -> bool {
    system_audio::node_of(saved).is_none()
}

/// Fragt die Geräte ab: PipeWire über `pw-dump`, dazu die Fähigkeiten des ALSA Geräts
/// `default` und mit `scan_alsa` alle ALSA Geräte (siehe [`build_list`]). Läuft im Thread des
/// Hosts, beides kann dauern. Die Suche über alle ALSA Geräte öffnet jedes einmal, alsa-lib
/// schreibt dabei für belegte Geräte "unable to open slave" auf stderr.
fn enumerate(scan_alsa: bool) -> Result<DeviceList, String> {
    use crate::stream_host::{device_name, is_numeric_card_alias, ranges_of};
    use cpal::traits::{DeviceTrait, HostTrait};

    let host = cpal::default_host();
    let output_caps = |d: &cpal::Device, is_default: bool| {
        let name = device_name(d).filter(|n| !is_numeric_card_alias(n))?;
        let ranges = ranges_of(d.supported_output_configs().ok()?);
        let default_rate = d.default_output_config().ok().map(|c| c.sample_rate());
        caps_from_ranges(name, is_default, default_rate, &ranges, true)
    };
    let input_caps = |d: &cpal::Device, is_default: bool| {
        let name = device_name(d).filter(|n| !is_numeric_card_alias(n))?;
        let ranges = ranges_of(d.supported_input_configs().ok()?);
        let default_rate = d.default_input_config().ok().map(|c| c.sample_rate());
        caps_from_ranges(name, is_default, default_rate, &ranges, false)
    };
    let default_output = host
        .default_output_device()
        .and_then(|d| output_caps(&d, true));
    let default_input = host
        .default_input_device()
        .and_then(|d| input_caps(&d, true));
    let (alsa_outputs, alsa_inputs) = if scan_alsa {
        let outputs = host
            .output_devices()
            .map_err(|e| e.to_string())?
            .filter_map(|d| output_caps(&d, false))
            .collect();
        // Ohne Eingabegeräte ist die Liste leer, das ist kein Grund, die Ausgabe zu verweigern.
        let inputs = host
            .input_devices()
            .map(|devices| devices.filter_map(|d| input_caps(&d, false)).collect())
            .unwrap_or_default();
        (outputs, inputs)
    } else {
        (Vec::new(), Vec::new())
    };
    let mut list = build_list(
        host.id().name().to_owned(),
        default_output,
        default_input,
        system_audio::query().map_err(|e| e.to_string()),
        alsa_outputs,
        alsa_inputs,
    );
    list.midi_inputs = crate::midi_input::system_ports();
    Ok(list)
}

/// Eine laufende Geräteabfrage. Eine stille meldet nur, was sie zur Prüfung der gemerkten
/// Eingabe braucht, und erzeugt kein [`AudioEvent::Devices`].
struct PendingDevices {
    reply: Receiver<Result<DeviceList, String>>,
    silent: bool,
}

/// Eine laufende Anwendung samt der Auswahl, die sie erreichen will.
struct PendingApply {
    reply: Receiver<Started>,
    selection: AudioSelection,
    /// Neustart nach einem hängenden Stream statt einer Auswahl der Oberfläche.
    restart: bool,
    /// Rückfall von diesem kleinen Puffer: er lief nicht, die Auswahl hat die nächste Stufe.
    fallback_from: Option<u32>,
}

struct State {
    current: AudioSelection,
    queue: VecDeque<AudioEvent>,
    devices: Option<PendingDevices>,
    /// Die Liste wurde verlangt, während die stille Prüfung lief. Sie folgt danach.
    list_wanted: bool,
    apply: Option<PendingApply>,
    /// Was der Ausgabestream gerade meldet, für ein Anwenden ohne neuen Stream.
    info: AudioInfo,
    /// Erkennt einen Stream, der nach einem Fehler nicht mehr rendert.
    watch: StallWatch,
    /// Prüft, ob ein kleiner Puffer (16, 32) wirklich Blöcke liefert.
    proof: BufferWatch,
    /// Prüft, dass die Engine nicht schneller rendert als die Zeit vergeht.
    speed: SpeedWatch,
}

/// Die Steuerung der Ausgabe, wie die Oberfläche sie sieht.
pub struct AudioController {
    parts: BridgeParts,
    conf_path: Option<PathBuf>,
    state: RefCell<State>,
}

impl AudioController {
    /// Neue Steuerung für die laufende Ausgabe `running`. `conf` ist die gemerkte Auswahl (von
    /// ihr kommt das Eingabegerät, das nur gemerkt wird), `conf_path` der Ort zum Speichern,
    /// `notices` sind Meldungen vom Start, die die Oberfläche zeigen soll.
    pub fn new(
        parts: BridgeParts,
        running: &Opened,
        conf: &AudioConf,
        conf_path: Option<PathBuf>,
        notices: Vec<String>,
    ) -> Self {
        // Der gemerkte MIDI Eingang verbindet beim Start, Meldungen kommen über `poll`.
        parts
            .core
            .borrow_mut()
            .set_midi_input(conf.midi_input.clone());
        let state = State {
            current: AudioSelection {
                output: Some(running.device.clone()),
                input: conf.input.clone(),
                sample_rate: Some(running.sample_rate),
                buffer: running.buffer,
                input_channels: conf.input_channels.map(|c| c.key()),
                midi_input: conf.midi_input.clone(),
            },
            queue: notices.into_iter().map(AudioEvent::Notice).collect(),
            devices: None,
            list_wanted: false,
            apply: None,
            info: AudioInfo {
                host: running.host.clone(),
                sample_rate: running.sample_rate,
                buffer: running.buffer,
            },
            watch: StallWatch::default(),
            proof: BufferWatch::default(),
            speed: SpeedWatch::default(),
        };
        let mut state = state;
        if let Some(n) = running.buffer {
            state.proof.arm(n, Instant::now(), parts.health.blocks());
            state
                .speed
                .arm(n, Instant::now(), parts.health.frames_rendered());
        }
        Self {
            parts,
            conf_path,
            state: RefCell::new(state),
        }
    }

    /// Fragt die Geräte im Hintergrund ab und prüft, ob das gemerkte Eingabegerät noch da ist.
    /// Fehlt es, gilt das Standardgerät und die Oberfläche bekommt eine Meldung.
    ///
    /// Ohne gemerkte Eingabe oder mit dem Standardgerät unterbleibt die Abfrage (siehe
    /// [`input_check_needed`]). Der Auftrag lässt dann seinen Antwortkanal fallen, das ist für
    /// eine stille Abfrage kein Fehler.
    pub fn check_saved_input(&self) {
        let Some(saved) = self.state.borrow().current.input.clone() else {
            return;
        };
        let mut state = self.state.borrow_mut();
        if state.devices.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.parts.host.run(move |_| {
            use cpal::traits::HostTrait;
            let default_in = cpal::default_host()
                .default_input_device()
                .as_ref()
                .and_then(crate::stream_host::device_name);
            if input_check_needed(Some(&saved), default_in.as_deref()) {
                let _ = tx.send(enumerate(input_check_scans_alsa(&saved)));
            }
        });
        state.devices = Some(PendingDevices {
            reply: rx,
            silent: true,
        });
    }

    fn request_list(&self) {
        let mut state = self.state.borrow_mut();
        if let Some(pending) = &state.devices {
            // Eine laufende stille Prüfung meldet keine Liste, also danach eine eigene Abfrage.
            if pending.silent {
                state.list_wanted = true;
            }
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.parts.host.run(move |_| {
            let _ = tx.send(enumerate(true));
        });
        state.devices = Some(PendingDevices {
            reply: rx,
            silent: false,
        });
    }

    /// Verarbeitet eine fertige Geräteabfrage.
    fn finish_devices(state: &mut State, silent: bool, result: Result<DeviceList, String>) {
        if let (Ok(list), Some(wanted)) = (&result, state.current.input.clone())
            && list.input(&wanted).is_none()
            && let Some(fallback) = list.default_input()
        {
            state.queue.push_back(AudioEvent::Notice(format!(
                "Eingabegerät \"{wanted}\" nicht gefunden, Standard \"{}\" gewählt",
                fallback.name
            )));
            state.current.input = Some(fallback.name.clone());
        }
        if !silent {
            state.queue.push_back(AudioEvent::Devices(result));
        }
    }

    /// Schließt einen erfolgreichen Neustart nach einem hängenden Stream ab.
    ///
    /// Die neue Engine spielt an der letzten Songposition weiter. Die Auswahl bleibt, wie sie
    /// war, und wird nicht gespeichert, die Oberfläche bekommt nur eine Meldung.
    fn complete_restart(&self, opened: Opened, handle: EngineHandle) {
        self.parts.core.borrow_mut().adopt_resuming(handle);
        self.parts.health.reset();
        self.state
            .borrow_mut()
            .queue
            .push_back(AudioEvent::Notice(format!(
                "Die Ausgabe \"{}\" hing nach einem Fehler des Treibers und wurde neu gestartet",
                opened.device
            )));
    }

    /// Öffnet die laufende Auswahl neu, wenn der Stream hängt (siehe [`StallWatch`]). Läuft
    /// schon ein Anwenden, wartet die Wache darauf.
    fn watch_stall(&self, now: Instant) {
        let mut state = self.state.borrow_mut();
        if state.apply.is_some() {
            return;
        }
        let health = &self.parts.health;
        if !state
            .watch
            .check(health.watch_armed(), health.blocks(), now)
        {
            return;
        }
        let selection = state.current.clone();
        let plan = StreamPlan {
            output: selection.output.clone(),
            sample_rate: selection.sample_rate,
            buffer: selection.buffer,
        };
        let reply = start_output(
            &self.parts.host,
            plan,
            &self.parts.core.borrow(),
            &self.parts.health,
        );
        state.apply = Some(PendingApply {
            reply,
            selection,
            restart: true,
            fallback_from: None,
        });
    }

    /// Öffnet die nächste Stufe, wenn ein kleiner Puffer nicht liefert (siehe [`BufferWatch`]).
    /// Läuft ein Anwenden, wartet die Wache darauf.
    fn watch_buffer(&self, now: Instant) {
        let mut state = self.state.borrow_mut();
        if state.apply.is_some() {
            return;
        }
        let blocks = self.parts.health.blocks();
        let mut verdict = state.proof.check(now, blocks);
        if verdict == Verdict::Waiting {
            let rate = state.info.sample_rate;
            verdict = state
                .speed
                .check(now, self.parts.health.frames_rendered(), rate);
        }
        if let Verdict::Failed(failed) = verdict {
            let current = state.current.clone();
            self.start_fallback(&mut state, current, failed);
        }
    }

    /// Öffnet `selection` mit der Stufe über `failed`. Ohne weitere Stufe bleibt es bei einer
    /// Meldung.
    fn start_fallback(&self, state: &mut State, selection: AudioSelection, failed: u32) {
        let Some(next) = step_up(failed) else {
            return;
        };
        let selection = AudioSelection {
            buffer: Some(next),
            ..selection
        };
        let plan = StreamPlan {
            output: selection.output.clone(),
            sample_rate: selection.sample_rate,
            buffer: selection.buffer,
        };
        let reply = start_output(
            &self.parts.host,
            plan,
            &self.parts.core.borrow(),
            &self.parts.health,
        );
        state.apply = Some(PendingApply {
            reply,
            selection,
            restart: false,
            fallback_from: Some(failed),
        });
    }

    /// Schließt ein erfolgreiches Anwenden ab: neue Engine einhängen, Zähler zurücksetzen,
    /// Auswahl merken und speichern, und der Oberfläche melden, was jetzt läuft.
    fn complete_apply(&self, wanted: AudioSelection, opened: Opened, handle: EngineHandle) {
        self.parts.core.borrow_mut().adopt(handle);
        self.parts.health.reset();
        let selection = AudioSelection {
            output: Some(opened.device.clone()),
            input: wanted.input,
            sample_rate: Some(opened.sample_rate),
            buffer: opened.buffer,
            input_channels: wanted.input_channels,
            midi_input: wanted.midi_input,
        };
        self.parts
            .core
            .borrow_mut()
            .set_output_buffer(opened.buffer);
        let info = AudioInfo {
            host: opened.host,
            sample_rate: opened.sample_rate,
            buffer: opened.buffer,
        };
        if let Some(n) = opened.buffer {
            self.state
                .borrow_mut()
                .proof
                .arm(n, Instant::now(), self.parts.health.blocks());
            self.state.borrow_mut().speed.arm(
                n,
                Instant::now(),
                self.parts.health.frames_rendered(),
            );
        }
        self.commit(selection, info);
    }

    /// Merkt die Auswahl: Eingang und Kanäle an den Kern, Datei speichern, der Oberfläche
    /// melden, was jetzt läuft.
    fn commit(&self, selection: AudioSelection, info: AudioInfo) {
        let channels = selection
            .input_channels
            .as_deref()
            .and_then(InputChannels::from_key);
        let mut state = self.state.borrow_mut();
        state.current = selection.clone();
        state.info = info.clone();
        self.parts
            .core
            .borrow_mut()
            .set_record_input(selection.input.clone());
        self.parts
            .core
            .borrow_mut()
            .set_midi_input(selection.midi_input.clone());
        self.parts.core.borrow_mut().set_record_channels(channels);
        if let Some(path) = &self.conf_path {
            let conf = AudioConf {
                output: selection.output.clone(),
                input: selection.input.clone(),
                sample_rate: selection.sample_rate,
                buffer: selection.buffer,
                input_channels: channels,
                midi_input: selection.midi_input.clone(),
            };
            if let Err(err) = audio_conf::save(path, &conf) {
                state.queue.push_back(AudioEvent::Notice(format!(
                    "Auswahl nicht gespeichert: {err}"
                )));
            }
        }
        state
            .queue
            .push_back(AudioEvent::Applied { selection, info });
    }
}

impl AudioDevices for AudioController {
    fn request_devices(&self) {
        self.request_list();
    }

    fn apply(&self, selection: &AudioSelection) {
        let mut state = self.state.borrow_mut();
        if state.apply.is_some() {
            state.queue.push_back(AudioEvent::Failed(
                "Die vorherige Änderung läuft noch".to_owned(),
            ));
            return;
        }
        // Eingabegerät und Kanalwahl gehören nicht zum Ausgabestream: ändert sich nur das,
        // läuft die Ausgabe weiter und das Mithören öffnet sich über den Kern neu.
        if selection.output == state.current.output
            && selection.sample_rate == state.current.sample_rate
            && selection.buffer == state.current.buffer
        {
            let info = state.info.clone();
            drop(state);
            self.commit(selection.clone(), info);
            return;
        }
        state.proof.disarm();
        state.speed.disarm();
        let plan = StreamPlan {
            output: selection.output.clone(),
            sample_rate: selection.sample_rate,
            buffer: selection.buffer,
        };
        let reply = start_output(
            &self.parts.host,
            plan,
            &self.parts.core.borrow(),
            &self.parts.health,
        );
        state.apply = Some(PendingApply {
            reply,
            selection: selection.clone(),
            restart: false,
            fallback_from: None,
        });
    }

    fn poll(&self, sink: &mut dyn FnMut(AudioEvent)) {
        self.poll_at(Instant::now(), sink);
    }

    fn current(&self) -> AudioSelection {
        self.state.borrow().current.clone()
    }

    fn dropouts(&self) -> Option<u32> {
        Some(self.parts.health.dropouts())
    }

    fn timing(&self) -> Option<StreamTiming> {
        let health = &self.parts.health;
        Some(StreamTiming {
            block: health.block_frames(),
            output_delay: health.output_delay(),
        })
    }
}

impl AudioController {
    /// [`AudioDevices::poll`] zum Zeitpunkt `now`.
    fn poll_at(&self, now: Instant, sink: &mut dyn FnMut(AudioEvent)) {
        self.watch_stall(now);
        self.watch_buffer(now);
        let finished_devices = {
            let state = self.state.borrow();
            match state
                .devices
                .as_ref()
                .map(|p| (p.reply.try_recv(), p.silent))
            {
                Some((Ok(result), silent)) => Some((result, silent)),
                Some((Err(TryRecvError::Disconnected), silent)) => Some((
                    Err("der Audio Thread ist nicht erreichbar".to_owned()),
                    silent,
                )),
                _ => None,
            }
        };
        if let Some((result, silent)) = finished_devices {
            let list_wanted = {
                let mut state = self.state.borrow_mut();
                state.devices = None;
                Self::finish_devices(&mut state, silent, result);
                std::mem::take(&mut state.list_wanted)
            };
            if list_wanted {
                self.request_list();
            }
        }
        let finished_apply = {
            let state = self.state.borrow();
            state.apply.as_ref().map(|p| p.reply.try_recv())
        };
        let restart = self
            .state
            .borrow()
            .apply
            .as_ref()
            .is_some_and(|p| p.restart);
        let fallback_from = self
            .state
            .borrow()
            .apply
            .as_ref()
            .and_then(|p| p.fallback_from);
        let failed_selection = self
            .state
            .borrow()
            .apply
            .as_ref()
            .map(|p| p.selection.clone());
        let failure = match finished_apply {
            Some(Ok(Ok((opened, handle)))) => {
                let wanted = self
                    .state
                    .borrow_mut()
                    .apply
                    .take()
                    .map(|p| p.selection)
                    .unwrap_or_default();
                if restart {
                    self.complete_restart(opened, handle);
                } else {
                    self.complete_apply(wanted, opened, handle);
                    // Erst kopieren: eine Leihe im `if let` hielte bis zum Ende des Blocks.
                    let now_open = self.state.borrow().current.buffer;
                    if let (Some(failed), Some(now_open)) = (fallback_from, now_open) {
                        self.state
                            .borrow_mut()
                            .queue
                            .push_back(AudioEvent::Notice(fallback_notice(failed, now_open)));
                    }
                }
                None
            }
            Some(Ok(Err(message))) => Some(message),
            Some(Err(TryRecvError::Disconnected)) => {
                Some("der Audio Thread ist nicht erreichbar".to_owned())
            }
            Some(Err(TryRecvError::Empty)) | None => None,
        };
        if let Some(message) = failure {
            let mut state = self.state.borrow_mut();
            state.apply = None;
            // Ein kleiner Puffer, den das Gerät schon beim Öffnen ablehnt, fällt wie ein
            // stummer eine Stufe zurück, statt die Wahl scheitern zu lassen.
            let retry = failed_selection
                .filter(|_| !restart)
                .and_then(|sel| sel.buffer.filter(|&n| n < SAFE_BUFFER).map(|n| (sel, n)));
            let event = if let Some((sel, n)) = retry {
                self.start_fallback(&mut state, sel, n);
                None
            } else if restart {
                // Kein Fehler des Fensters: die Oberfläche hat nichts angewendet. Die Wache
                // versucht es nach der nächsten Frist wieder.
                let device = state.current.output.clone().unwrap_or_default();
                Some(AudioEvent::Notice(format!(
                    "Die Ausgabe \"{device}\" hängt und ließ sich nicht neu starten ({message})"
                )))
            } else {
                Some(AudioEvent::Failed(message))
            };
            state.queue.extend(event);
        }
        // Verlust und Rückkehr des MIDI Ports und wartende Latenzen kommen als Meldung.
        let notices = {
            let mut core = self.parts.core.borrow_mut();
            core.poll_midi(now);
            let mut notices = core.take_midi_status();
            notices.extend(core.take_latency_hint());
            notices
        };
        self.state
            .borrow_mut()
            .queue
            .extend(notices.into_iter().map(AudioEvent::Notice));
        // Erst herausnehmen, damit `sink` die Steuerung wieder aufrufen darf.
        let events: Vec<AudioEvent> = self.state.borrow_mut().queue.drain(..).collect();
        for event in events {
            sink(event);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bridge::{BridgeCore, StreamHealth, new_engine};
    use crate::stream_host::StreamHost;
    use rustdaw_model::TrackId;
    use rustdaw_protocol::Command;
    use std::rc::Rc;
    use std::sync::Arc;
    use std::time::Duration;

    fn range(
        channels: u16,
        min: u32,
        max: u32,
        f32: bool,
        buffer: Option<(u32, u32)>,
    ) -> ConfigRange {
        ConfigRange {
            channels,
            min_rate: min,
            max_rate: max,
            f32,
            buffer,
        }
    }

    // Geräte aus Bereichen

    #[test]
    fn rates_are_the_standard_ones_inside_a_range_plus_the_default() {
        let r = [range(2, 44_100, 48_000, true, None)];
        let c = caps_from_ranges("X".into(), true, Some(48_000), &r, true).unwrap();
        assert_eq!(c.sample_rates, [44_100, 48_000]);
        assert!(c.is_default);
        let c = caps_from_ranges("X".into(), false, Some(50_000), &r, true).unwrap();
        assert_eq!(c.sample_rates, [44_100, 48_000, 50_000]);
        assert_eq!(c.default_rate, Some(50_000));
    }

    #[test]
    fn an_output_without_f32_is_dropped_but_an_input_keeps_every_format() {
        let r = [range(2, 44_100, 48_000, false, None)];
        assert!(caps_from_ranges("X".into(), false, None, &r, true).is_none());
        assert!(caps_from_ranges("X".into(), false, None, &r, false).is_some());
        assert!(caps_from_ranges("X".into(), false, None, &[], true).is_none());
    }

    #[test]
    fn channels_are_sorted_and_unique() {
        let r = [
            range(8, 48_000, 48_000, true, None),
            range(2, 48_000, 48_000, true, None),
            range(2, 44_100, 44_100, true, None),
        ];
        let c = caps_from_ranges("X".into(), false, None, &r, true).unwrap();
        assert_eq!(c.channels, [2, 8]);
        assert_eq!(c.sample_rates, [44_100, 48_000]);
    }

    #[test]
    fn the_buffer_range_is_the_union_of_the_known_ranges() {
        let r = [
            range(2, 48_000, 48_000, true, Some((64, 512))),
            range(6, 48_000, 48_000, true, Some((128, 4096))),
            range(8, 48_000, 48_000, true, None),
        ];
        let c = caps_from_ranges("X".into(), false, None, &r, true).unwrap();
        assert_eq!(c.buffer, Some((64, 4096)));
        let unknown = [range(2, 48_000, 48_000, true, None)];
        let c = caps_from_ranges("X".into(), false, None, &unknown, true).unwrap();
        assert_eq!(c.buffer, None);
    }

    #[test]
    fn no_saved_input_or_the_default_input_needs_no_check() {
        assert!(!input_check_needed(None, Some("default")));
        assert!(!input_check_needed(None, None));
        assert!(!input_check_needed(Some("default"), Some("default")));
    }

    #[test]
    fn another_saved_input_is_checked() {
        assert!(input_check_needed(Some("pipewire"), Some("default")));
        assert!(input_check_needed(Some("default"), None));
    }

    // Anwenden

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("arpeo-control-{}-{name}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn running() -> Opened {
        Opened {
            host: "ALSA".into(),
            device: "Intern".into(),
            sample_rate: 48_000,
            channels: 2,
            buffer: Some(128),
        }
    }

    /// Steuerung über einem Kern mit der "alten" Engine, die der Test selbst rendert.
    fn controller(
        path: Option<PathBuf>,
    ) -> (
        AudioController,
        Rc<RefCell<BridgeCore>>,
        rustdaw_engine::Engine,
    ) {
        let (mut core, old) = BridgeCore::demo(48_000.0);
        // Kick auf Step 0, damit die alte Engine hörbar bleibt. Der Start ist sonst leer.
        core.send(Command::ToggleStep {
            track: rustdaw_model::TrackId(0),
            step: 0,
        });
        let core = Rc::new(RefCell::new(core));
        let parts = BridgeParts {
            core: Rc::clone(&core),
            health: Arc::new(StreamHealth::default()),
            host: Rc::new(StreamHost::spawn()),
        };
        let conf = AudioConf {
            input: Some("Mikro".into()),
            input_channels: Some(crate::input_channels::InputChannels::Stereo(2)),
            ..AudioConf::default()
        };
        (
            AudioController::new(parts, &running(), &conf, path, Vec::new()),
            core,
            old,
        )
    }

    fn drain(c: &AudioController) -> Vec<AudioEvent> {
        let mut got = Vec::new();
        c.poll(&mut |e| got.push(e));
        got
    }

    /// Fragt ab, bis Ereignisse da sind, höchstens fünf Sekunden.
    fn wait(c: &AudioController) -> Vec<AudioEvent> {
        let end = Instant::now() + Duration::from_secs(5);
        loop {
            let got = drain(c);
            if !got.is_empty() || Instant::now() > end {
                return got;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn the_start_state_is_what_runs_plus_the_saved_input() {
        let (c, _core, _old) = controller(None);
        assert_eq!(
            c.current(),
            AudioSelection {
                output: Some("Intern".into()),
                input: Some("Mikro".into()),
                sample_rate: Some(48_000),
                buffer: Some(128),
                input_channels: Some("stereo3".into()),
                midi_input: None,
            }
        );
        assert_eq!(c.dropouts(), Some(0));
    }

    #[test]
    fn timing_reports_what_the_callback_measured() {
        let (c, _core, _old) = controller(None);
        assert_eq!(c.timing(), Some(StreamTiming::default()));
        c.parts
            .health
            .note_block(256, Some(Duration::from_micros(6_890)));
        assert_eq!(
            c.timing(),
            Some(StreamTiming {
                block: Some(256),
                output_delay: Some(Duration::from_micros(6_890)),
            })
        );
    }

    #[test]
    fn start_notices_reach_the_window() {
        let (core, _old) = BridgeCore::demo(48_000.0);
        let parts = BridgeParts {
            core: Rc::new(RefCell::new(core)),
            health: Arc::default(),
            host: Rc::new(StreamHost::spawn()),
        };
        let c = AudioController::new(
            parts,
            &running(),
            &AudioConf::default(),
            None,
            vec!["Gerät fehlt".into()],
        );
        assert_eq!(drain(&c), [AudioEvent::Notice("Gerät fehlt".into())]);
    }

    #[test]
    fn a_failed_apply_keeps_the_stream_the_engine_the_state_and_the_file() {
        let dir = TempDir::new("fail");
        let path = dir.0.join("audio.conf");
        let (c, core, mut old) = controller(Some(path.clone()));
        let before = c.current();
        c.apply(&AudioSelection {
            output: Some("gibt-es-bestimmt-nicht".into()),
            sample_rate: Some(96_000),
            ..before.clone()
        });
        let events = wait(&c);
        let [AudioEvent::Failed(message)] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert!(message.contains("gibt-es-bestimmt-nicht"), "{message}");
        assert_eq!(c.current(), before);
        assert!(!path.exists(), "gescheitert wird nichts gespeichert");
        // Die alte Engine bekommt weiter die Befehle der Oberfläche.
        core.borrow_mut().send(Command::Play);
        // Der Master Begrenzer verspaetet den Ausgang um seine Latenz.
        let mut out = vec![0.0f32; 2 * (old.latency_samples() + 64)];
        old.render(&mut out);
        assert!(out.iter().any(|s| s.abs() > 0.1));
        // Und das nächste Anwenden ist wieder möglich.
        c.apply(&before);
        assert!(!wait(&c).is_empty());
    }

    #[test]
    fn a_finished_fallback_reports_the_new_buffer_without_a_double_borrow() {
        let (c, _core, _old) = controller(None);
        let (_fresh, handle) = new_engine(48_000.0);
        let opened = Opened {
            host: "ALSA".into(),
            device: "Intern".into(),
            sample_rate: 48_000,
            channels: 2,
            buffer: Some(32),
        };
        let (reply, started) = std::sync::mpsc::channel();
        reply.send(Ok((opened, handle))).unwrap();
        let selection = AudioSelection {
            buffer: Some(32),
            ..c.current()
        };
        c.state.borrow_mut().apply = Some(PendingApply {
            reply: started,
            selection,
            restart: false,
            fallback_from: Some(16),
        });
        let events = drain(&c);
        assert!(
            events.iter().any(|e| matches!(e, AudioEvent::Notice(_))),
            "{events:?}"
        );
        assert_eq!(c.current().buffer, Some(32));
    }

    #[test]
    fn a_second_apply_while_one_runs_is_refused() {
        let (c, _core, _old) = controller(None);
        let wish = AudioSelection {
            output: Some("nein".into()),
            ..c.current()
        };
        c.apply(&wish);
        c.apply(&wish);
        let events = wait(&c);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AudioEvent::Failed(m) if m.contains("läuft noch"))),
            "{events:?}"
        );
    }

    #[test]
    fn a_finished_apply_swaps_the_engine_resets_the_counters_saves_and_reports() {
        let dir = TempDir::new("ok");
        let path = dir.0.join("sub").join("audio.conf");
        let (c, core, mut old) = controller(Some(path.clone()));
        c.parts.health.mark_overrun();
        let (mut fresh, handle) = new_engine(96_000.0);
        let opened = Opened {
            host: "ALSA".into(),
            device: "USB".into(),
            sample_rate: 96_000,
            channels: 2,
            buffer: Some(256),
        };
        let wanted = AudioSelection {
            output: Some("USB".into()),
            input: Some("Line".into()),
            sample_rate: Some(96_000),
            buffer: Some(256),
            input_channels: Some("mono2".into()),
            midi_input: None,
        };
        c.complete_apply(wanted.clone(), opened, handle);

        let events = drain(&c);
        let [AudioEvent::Applied { selection, info }] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert_eq!(*selection, wanted);
        assert_eq!(
            (info.host.as_str(), info.sample_rate, info.buffer),
            ("ALSA", 96_000, Some(256))
        );
        assert_eq!(c.current(), wanted);
        assert_eq!(c.dropouts(), Some(0));
        let saved = audio_conf::load(&path);
        assert!(saved.warnings.is_empty());
        assert_eq!(saved.conf.output.as_deref(), Some("USB"));
        assert_eq!(saved.conf.input.as_deref(), Some("Line"));
        assert_eq!(saved.conf.sample_rate, Some(96_000));
        assert_eq!(saved.conf.buffer, Some(256));
        let mono2 = Some(crate::input_channels::InputChannels::Mono(1));
        assert_eq!(saved.conf.input_channels, mono2);
        assert_eq!(core.borrow().record_channels(), mono2);
        // Befehle gehen jetzt an die neue Engine, nicht mehr an die alte.
        core.borrow_mut().send(Command::ToggleStep {
            track: TrackId(2),
            step: 1,
        });
        let mut out = vec![0.0f32; 2];
        old.render(&mut out);
        fresh.render(&mut out);
        assert!(!old.pattern_snapshot()[2][1]);
        assert!(fresh.pattern_snapshot()[2][1]);
    }

    #[test]
    fn a_new_input_choice_applies_at_once_without_restarting_the_output() {
        let dir = TempDir::new("input-only");
        let path = dir.0.join("audio.conf");
        let (c, core, _old) = controller(Some(path.clone()));
        let before = c.current();
        let wanted = AudioSelection {
            input: Some("Line".into()),
            input_channels: Some("mono2".into()),
            midi_input: None,
            ..before.clone()
        };
        c.apply(&wanted);
        assert!(
            c.state.borrow().apply.is_none(),
            "kein neuer Ausgabestream für eine reine Eingangswahl"
        );
        let events = drain(&c);
        let [AudioEvent::Applied { selection, info }] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert_eq!(*selection, wanted);
        assert_eq!(
            (info.host.as_str(), info.sample_rate, info.buffer),
            ("ALSA", 48_000, Some(128))
        );
        assert_eq!(c.current(), wanted);
        assert_eq!(core.borrow().record_input(), Some("Line"));
        let mono2 = Some(crate::input_channels::InputChannels::Mono(1));
        assert_eq!(core.borrow().record_channels(), mono2);
        let saved = audio_conf::load(&path);
        assert_eq!(saved.conf.input.as_deref(), Some("Line"));
        assert_eq!(saved.conf.input_channels, mono2);
        assert_eq!(
            saved.conf.output.as_deref(),
            Some("Intern"),
            "der Ausgang bleibt"
        );
    }

    #[test]
    fn a_new_midi_choice_applies_at_once_is_saved_and_reports_a_missing_port() {
        let dir = TempDir::new("midi-only");
        let path = dir.0.join("audio.conf");
        let (c, core, _old) = controller(Some(path.clone()));
        let wanted = AudioSelection {
            midi_input: Some("Keys".into()),
            ..c.current()
        };
        c.apply(&wanted);
        assert!(c.state.borrow().apply.is_none(), "kein neuer Ausgabestream");
        let events = drain(&c);
        assert!(
            matches!(events.first(), Some(AudioEvent::Applied { selection, .. }) if *selection == wanted),
            "{events:?}"
        );
        // Das Testgerät hat keine MIDI Ports: die Wahl bleibt, die Meldung sagt es.
        assert!(
            events.contains(&AudioEvent::Notice(
                "MIDI Eingang nicht gefunden: Keys".to_owned()
            )),
            "{events:?}"
        );
        assert_eq!(core.borrow().midi_input(), Some("Keys"));
        assert_eq!(
            audio_conf::load(&path).conf.midi_input.as_deref(),
            Some("Keys")
        );
        // Aus: Eingang zu, Datei leer.
        c.apply(&AudioSelection {
            midi_input: None,
            ..wanted
        });
        drain(&c);
        assert_eq!(core.borrow().midi_input(), None);
        assert_eq!(audio_conf::load(&path).conf.midi_input, None);
    }

    #[test]
    fn a_save_that_fails_is_reported_but_the_new_output_still_counts() {
        let dir = TempDir::new("nosave");
        // Unter einer Datei lässt sich kein Ordner anlegen.
        let blocker = dir.0.join("datei");
        std::fs::write(&blocker, "x").unwrap();
        let (c, _core, _old) = controller(Some(blocker.join("audio.conf")));
        let (_fresh, handle) = new_engine(48_000.0);
        c.complete_apply(c.current(), running(), handle);
        let events = drain(&c);
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AudioEvent::Notice(m) if m.contains("nicht gespeichert"))),
            "{events:?}"
        );
        assert!(
            events
                .iter()
                .any(|e| matches!(e, AudioEvent::Applied { .. }))
        );
    }

    fn caps_named(name: &str, rates: &[u32]) -> DeviceCaps {
        DeviceCaps {
            name: name.into(),
            channels: vec![2],
            sample_rates: rates.to_vec(),
            default_rate: Some(48_000),
            buffer: Some((32, 8192)),
            ..DeviceCaps::default()
        }
    }

    fn nodes() -> SystemNodes {
        use crate::system_audio::Node;
        let node = |name: &str, label: &str| Node {
            name: name.into(),
            label: label.into(),
        };
        SystemNodes {
            sinks: vec![
                node("alsa_output.hdmi", "HDMI Digitales Stereo"),
                node("alsa_output.usb-Volt", "Volt 1 Analoges Stereo"),
            ],
            sources: vec![node("alsa_input.usb-Volt", "Volt 1 Analoges Stereo")],
            default_sink: Some("alsa_output.usb-Volt".into()),
            default_source: Some("alsa_input.usb-Volt".into()),
        }
    }

    fn alsa_outputs() -> Vec<DeviceCaps> {
        ["pipewire", "pulse", "default", "sysdefault:CARD=Generic"]
            .into_iter()
            .map(|n| DeviceCaps {
                is_default: n == "default",
                ..caps_named(n, &[44_100, 48_000])
            })
            .collect()
    }

    #[test]
    fn the_list_starts_with_the_system_default_named_after_its_device() {
        let list = build_list(
            "ALSA".into(),
            Some(caps_named("default", &[44_100, 48_000, 96_000])),
            Some(caps_named("default", &[48_000])),
            Ok(nodes()),
            alsa_outputs(),
            vec![caps_named("front:CARD=C960,DEV=0", &[48_000])],
        );
        let first = &list.outputs[0];
        assert_eq!(first.name, "default");
        assert_eq!(first.label, "Systemstandard (Volt 1 Analoges Stereo)");
        assert_eq!(first.hardware.as_deref(), Some("Volt 1 Analoges Stereo"));
        assert!(first.is_default && !first.advanced);
        assert_eq!(
            list.default_output().map(|d| d.name.as_str()),
            Some("default")
        );
        assert_eq!(
            list.inputs[0].label,
            "Systemstandard (Volt 1 Analoges Stereo)"
        );
        assert_eq!(list.notice, None);
    }

    #[test]
    fn pipewire_devices_follow_with_their_names_and_the_caps_of_the_default() {
        let default = caps_named("default", &[44_100, 48_000, 96_000]);
        let list = build_list(
            "ALSA".into(),
            Some(default.clone()),
            Some(caps_named("default", &[48_000])),
            Ok(nodes()),
            Vec::new(),
            Vec::new(),
        );
        let named: Vec<(&str, &str)> = list.outputs[1..]
            .iter()
            .map(|d| (d.name.as_str(), d.label.as_str()))
            .collect();
        assert_eq!(
            named,
            [
                ("pw-node:alsa_output.hdmi", "HDMI Digitales Stereo"),
                ("pw-node:alsa_output.usb-Volt", "Volt 1 Analoges Stereo"),
            ]
        );
        for d in &list.outputs[1..] {
            assert!(!d.is_default && !d.advanced);
            assert_eq!(d.sample_rates, default.sample_rates);
            assert_eq!(d.buffer, default.buffer);
        }
        assert_eq!(list.inputs[1].name, "pw-node:alsa_input.usb-Volt");
    }

    #[test]
    fn alsa_devices_come_last_as_advanced_without_the_aliases_of_the_default() {
        let list = build_list(
            "ALSA".into(),
            Some(caps_named("default", &[48_000])),
            Some(caps_named("default", &[48_000])),
            Ok(nodes()),
            alsa_outputs(),
            vec![caps_named("front:CARD=C960,DEV=0", &[48_000])],
        );
        let advanced: Vec<&str> = list
            .outputs
            .iter()
            .filter(|d| d.advanced)
            .map(|d| d.name.as_str())
            .collect();
        assert_eq!(advanced, ["sysdefault:CARD=Generic"]);
        assert!(
            list.outputs
                .last()
                .is_some_and(|d| d.advanced && !d.is_default)
        );
        assert_eq!(
            list.outputs.iter().filter(|d| d.name == "default").count(),
            1
        );
        assert!(list.inputs.last().is_some_and(|d| d.advanced));
    }

    #[test]
    fn without_pipewire_the_default_and_alsa_remain_with_a_notice() {
        let list = build_list(
            "ALSA".into(),
            Some(caps_named("default", &[48_000])),
            None,
            Err("pw-dump nicht gefunden".into()),
            alsa_outputs(),
            Vec::new(),
        );
        assert_eq!(list.outputs[0].label, "Systemstandard");
        assert_eq!(list.outputs[0].hardware, None);
        assert_eq!(list.outputs.len(), 2);
        assert!(list.inputs.is_empty());
        let notice = list.notice.expect("Hinweis");
        assert!(notice.contains("pw-dump nicht gefunden"), "{notice}");
    }

    #[test]
    fn a_default_sink_pipewire_does_not_list_leaves_the_plain_label() {
        let mut system = nodes();
        system.default_sink = Some("weg".into());
        system.default_source = None;
        let list = build_list(
            "ALSA".into(),
            Some(caps_named("default", &[48_000])),
            Some(caps_named("default", &[48_000])),
            Ok(system),
            Vec::new(),
            Vec::new(),
        );
        assert_eq!(list.outputs[0].label, "Systemstandard");
        assert_eq!(list.inputs[0].label, "Systemstandard");
    }

    #[test]
    fn only_an_alsa_input_needs_the_alsa_scan() {
        assert!(!input_check_scans_alsa("pw-node:alsa_input.usb-Volt"));
        assert!(input_check_scans_alsa("front:CARD=C960,DEV=0"));
    }

    fn list(inputs: &[(&str, bool)]) -> DeviceList {
        let caps = |n: &str, d: bool| DeviceCaps {
            name: n.into(),
            is_default: d,
            channels: vec![2],
            sample_rates: vec![48_000],
            default_rate: Some(48_000),
            buffer: None,
            ..DeviceCaps::default()
        };
        DeviceList {
            host: "ALSA".into(),
            outputs: vec![caps("Intern", true)],
            inputs: inputs.iter().map(|(n, d)| caps(n, *d)).collect(),
            midi_inputs: Vec::new(),
            notice: None,
        }
    }

    #[test]
    fn a_saved_input_that_is_gone_becomes_the_default_with_a_notice() {
        let (c, _core, _old) = controller(None);
        {
            let mut state = c.state.borrow_mut();
            AudioController::finish_devices(&mut state, true, Ok(list(&[("Eingebaut", true)])));
        }
        assert_eq!(c.current().input.as_deref(), Some("Eingebaut"));
        let events = drain(&c);
        assert_eq!(events.len(), 1, "eine stille Abfrage meldet keine Liste");
        assert!(matches!(&events[0], AudioEvent::Notice(m) if m.contains("Mikro")));
    }

    #[test]
    fn a_list_request_during_the_silent_check_is_answered_after_it() {
        let (c, _core, _old) = controller(None);
        let (tx, rx) = std::sync::mpsc::channel();
        c.state.borrow_mut().devices = Some(PendingDevices {
            reply: rx,
            silent: true,
        });
        c.request_devices();
        // Die stille Prüfung endet ohne Antwort, wie beim Standardgerät.
        drop(tx);
        assert!(drain(&c).is_empty());
        let state = c.state.borrow();
        let pending = state
            .devices
            .as_ref()
            .expect("die Liste wird jetzt abgefragt");
        assert!(!pending.silent);
    }

    #[test]
    fn a_saved_input_that_exists_is_kept_and_a_visible_query_reports_the_list() {
        let (c, _core, _old) = controller(None);
        {
            let mut state = c.state.borrow_mut();
            AudioController::finish_devices(
                &mut state,
                false,
                Ok(list(&[("Mikro", false), ("Eingebaut", true)])),
            );
        }
        assert_eq!(c.current().input.as_deref(), Some("Mikro"));
        let events = drain(&c);
        assert!(matches!(events.as_slice(), [AudioEvent::Devices(Ok(_))]));
    }

    // Hängender Stream

    /// Die Antwort auf den Neustart. Der Thread dafür kann schon fertig sein, bevor der Aufruf
    /// zurückkehrt, der ihn startet, dann steht sie in `got`.
    fn answer(c: &AudioController, got: Vec<AudioEvent>) -> Vec<AudioEvent> {
        if got.is_empty() { wait(c) } else { got }
    }

    #[test]
    fn a_stalled_stream_is_restarted_with_the_running_selection() {
        let (c, _core, _old) = controller(None);
        c.parts
            .health
            .mark_fault(crate::bridge::StreamFault::Driver);
        let t0 = Instant::now();
        let mut got = Vec::new();
        c.poll_at(t0, &mut |e| got.push(e));
        assert!(got.is_empty(), "noch keine Frist um");
        c.poll_at(t0 + crate::bridge::STALL_TIMEOUT, &mut |e| got.push(e));
        // "Intern" gibt es nicht: der Neustart scheitert und sagt es, ohne Fenster Fehler.
        let events = answer(&c, got);
        let [AudioEvent::Notice(message)] = events.as_slice() else {
            panic!("{events:?}");
        };
        assert!(message.contains("Intern"), "{message}");
        assert_eq!(c.current().output.as_deref(), Some("Intern"));
    }

    #[test]
    fn a_stream_stuck_in_xruns_is_restarted() {
        let (c, _core, _old) = controller(None);
        c.parts.health.mark_issue(crate::bridge::StreamIssue::Xrun);
        let t0 = Instant::now();
        let mut got = Vec::new();
        c.poll_at(t0, &mut |e| got.push(e));
        assert!(got.is_empty(), "noch keine Frist um");
        c.poll_at(t0 + crate::bridge::STALL_TIMEOUT, &mut |e| got.push(e));
        let events = answer(&c, got);
        assert!(
            matches!(events.as_slice(), [AudioEvent::Notice(m)] if m.contains("Intern")),
            "{events:?}"
        );
    }

    #[test]
    fn the_alsa_null_device_is_not_listed() {
        let mut outputs = alsa_outputs();
        outputs.push(caps_named("null", &[48_000]));
        let list = build_list(
            "ALSA".into(),
            Some(caps_named("default", &[48_000])),
            None,
            Ok(nodes()),
            outputs,
            vec![caps_named("null", &[48_000])],
        );
        assert!(list.outputs.iter().all(|d| d.name != "null"));
        assert!(list.inputs.iter().all(|d| d.name != "null"));
        assert!(
            list.outputs
                .iter()
                .any(|d| d.name == "sysdefault:CARD=Generic")
        );
    }

    #[test]
    fn a_stream_that_still_renders_is_not_restarted() {
        let (c, _core, _old) = controller(None);
        c.parts
            .health
            .mark_fault(crate::bridge::StreamFault::Driver);
        let t0 = Instant::now();
        let mut got = Vec::new();
        c.poll_at(t0, &mut |e| got.push(e));
        c.parts.health.note_block(64, None);
        c.poll_at(t0 + crate::bridge::STALL_TIMEOUT, &mut |e| got.push(e));
        assert!(got.is_empty());
        assert!(c.state.borrow().apply.is_none(), "kein Neustart unterwegs");
    }

    #[test]
    fn a_finished_restart_swaps_the_engine_without_saving() {
        let dir = TempDir::new("restart");
        let path = dir.0.join("audio.conf");
        let (c, core, _old) = controller(Some(path.clone()));
        let (mut fresh, handle) = new_engine(48_000.0);
        c.complete_restart(running(), handle);
        let events = drain(&c);
        assert!(
            matches!(events.as_slice(), [AudioEvent::Notice(m)] if m.contains("neu gestartet")),
            "{events:?}"
        );
        assert!(!path.exists(), "ein Neustart ändert die Auswahl nicht");
        core.borrow_mut().send(Command::ToggleStep {
            track: TrackId(1),
            step: 3,
        });
        let mut out = vec![0.0f32; 2];
        fresh.render(&mut out);
        assert!(
            fresh.pattern_snapshot()[1][3],
            "Befehle gehen an die neue Engine"
        );
    }
}
