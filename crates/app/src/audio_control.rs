//! Steuerung der Audio Ausgabe für die Oberfläche: setzt [`AudioDevices`] mit cpal um.
//!
//! Geräte abfragen und Streams öffnen läuft im Thread des [`StreamHost`], die Oberfläche
//! fragt die Antworten bei jedem Takt ab (`poll`) und blockiert nie. Ein Anwenden baut einen
//! neuen Stream mit einer neuen Engine, erst wenn er spielt, hängt der Kern sie ein und die
//! Auswahl wird gespeichert. Scheitert es, bleiben Stream, Engine, Anzeige und Datei wie sie
//! waren.

#![allow(unused_imports, dead_code)] // Rumpf, die Umsetzung folgt im nächsten Commit

use std::cell::RefCell;
use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, TryRecvError};

use rustdaw_ui::audio_settings::{
    AudioDevices, AudioEvent, AudioSelection, DeviceCaps, DeviceList,
};
use rustdaw_ui::chrome::AudioInfo;

use crate::audio_conf::{self, AudioConf};
use crate::bridge::{BridgeParts, EngineHandle, Started, start_output};
use crate::stream_host::{ConfigRange, Opened, StreamPlan};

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
    let _ = (name, is_default, default_rate, ranges, output);
    None
}

/// Die Steuerung der Ausgabe, wie die Oberfläche sie sieht.
#[allow(dead_code)] // Rumpf, die Umsetzung folgt im nächsten Commit
pub struct AudioController {
    parts: BridgeParts,
    conf_path: Option<PathBuf>,
    state: RefCell<State>,
}

#[allow(dead_code)] // Rumpf, die Umsetzung folgt im nächsten Commit
struct State {
    current: AudioSelection,
    queue: VecDeque<AudioEvent>,
}

impl AudioController {
    /// Neue Steuerung für die laufende Ausgabe `running`.
    pub fn new(
        parts: BridgeParts,
        running: &Opened,
        conf: &AudioConf,
        conf_path: Option<PathBuf>,
        notices: Vec<String>,
    ) -> Self {
        let _ = (running, conf, notices);
        Self {
            parts,
            conf_path,
            state: RefCell::new(State {
                current: AudioSelection::default(),
                queue: VecDeque::new(),
            }),
        }
    }

    /// Prüft im Hintergrund, ob das gemerkte Eingabegerät noch da ist.
    pub fn check_saved_input(&self) {}

    fn finish_devices(state: &mut State, silent: bool, result: Result<DeviceList, String>) {
        let _ = (state, silent, result);
    }

    fn complete_apply(&self, wanted: AudioSelection, opened: Opened, handle: EngineHandle) {
        let _ = (wanted, opened, handle);
    }
}

impl AudioDevices for AudioController {
    fn request_devices(&self) {}

    fn apply(&self, selection: &AudioSelection) {
        let _ = (
            selection,
            start_output,
            &Receiver::<Started>::try_recv,
            TryRecvError::Empty,
        );
    }

    fn poll(&self, sink: &mut dyn FnMut(AudioEvent)) {
        let _ = sink;
    }

    fn current(&self) -> AudioSelection {
        AudioSelection::default()
    }

    fn dropouts(&self) -> Option<u32> {
        None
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
    use std::time::{Duration, Instant};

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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
    fn an_output_without_f32_is_dropped_but_an_input_keeps_every_format() {
        let r = [range(2, 44_100, 48_000, false, None)];
        assert!(caps_from_ranges("X".into(), false, None, &r, true).is_none());
        assert!(caps_from_ranges("X".into(), false, None, &r, false).is_some());
        assert!(caps_from_ranges("X".into(), false, None, &[], true).is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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

    // Anwenden

    struct TempDir(PathBuf);

    impl TempDir {
        fn new(name: &str) -> Self {
            let dir =
                std::env::temp_dir().join(format!("rustdaw-control-{}-{name}", std::process::id()));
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
        let (core, old) = BridgeCore::demo(48_000.0);
        let core = Rc::new(RefCell::new(core));
        let parts = BridgeParts {
            core: Rc::clone(&core),
            health: Arc::new(StreamHealth::default()),
            host: Rc::new(StreamHost::spawn()),
        };
        let conf = AudioConf {
            input: Some("Mikro".into()),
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
    #[ignore = "implemented in next commit"]
    fn the_start_state_is_what_runs_plus_the_saved_input() {
        let (c, _core, _old) = controller(None);
        assert_eq!(
            c.current(),
            AudioSelection {
                output: Some("Intern".into()),
                input: Some("Mikro".into()),
                sample_rate: Some(48_000),
                buffer: Some(128),
            }
        );
        assert_eq!(c.dropouts(), Some(0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
        let mut out = vec![0.0f32; 2];
        old.render(&mut out);
        assert!(out[0].abs() > 0.1);
        // Und das nächste Anwenden ist wieder möglich.
        c.apply(&before);
        assert!(!wait(&c).is_empty());
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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

    fn list(inputs: &[(&str, bool)]) -> DeviceList {
        let caps = |n: &str, d: bool| DeviceCaps {
            name: n.into(),
            is_default: d,
            channels: vec![2],
            sample_rates: vec![48_000],
            default_rate: Some(48_000),
            buffer: None,
        };
        DeviceList {
            host: "ALSA".into(),
            outputs: vec![caps("Intern", true)],
            inputs: inputs.iter().map(|(n, d)| caps(n, *d)).collect(),
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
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
    #[ignore = "implemented in next commit"]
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
}
