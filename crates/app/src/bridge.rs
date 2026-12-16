//! Brücke zwischen den Protokolltypen der Oberfläche und der heutigen Engine.
//!
//! Die Engine spricht noch ihr eigenes `engine::Command` über `std::sync::mpsc` und liefert
//! keine Pegel. Bis Spur A sie auf `rustdaw-protocol` und rtrb umstellt, übersetzt dieses
//! Modul in beide Richtungen und misst die Pegel selbst im Audio Callback.
//!
//! Der Kern (`translate`, `block_levels`, `render_block`, [`BridgeCore`]) braucht weder cpal
//! noch die Oberfläche und ist deshalb ohne Soundkarte testbar.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicU32, AtomicUsize};
use std::sync::mpsc::Sender;

use rustdaw_engine::{Command as EngineCommand, Engine, demo_engine};
use rustdaw_protocol::{Command, Event, Level};

/// Kleinstes Tempo, das die Engine annimmt.
pub const BPM_MIN: f32 = 20.0;
/// Größtes Tempo, das die Engine annimmt.
pub const BPM_MAX: f32 = 400.0;
/// Tempo, mit dem die Engine startet (`Engine::new` kennt keinen Zugriff darauf).
pub const ENGINE_DEFAULT_BPM: f32 = 120.0;
/// Frames, die der Zwischenpuffer für Geräte mit anderer Kanalzahl als 2 fasst.
pub const SCRATCH_FRAMES: usize = 1024;
/// Länge des Zwischenpuffers in Samples (Stereo).
pub const SCRATCH_LEN: usize = 2 * SCRATCH_FRAMES;

/// Übersetzt einen Befehl der Oberfläche in den der Engine.
///
/// `None`, wenn die Engine dazu nichts versteht oder der Wert unbrauchbar ist.
pub fn translate(_cmd: Command) -> Option<EngineCommand> {
    todo!()
}

/// Peak und RMS je Kanal eines interleaved Stereo Blocks: `(peak_l, peak_r, rms_l, rms_r)`.
///
/// Linear, nie negativ. Ein leerer Block und nicht endliche Samples ergeben 0.
pub fn block_levels(_buf: &[f32]) -> (f32, f32, f32, f32) {
    todo!()
}

/// Pegel vom Audio Thread zur Oberfläche, nur über Atomics.
#[derive(Debug, Default)]
pub struct LevelMeter {
    peak_l: AtomicU32,
    peak_r: AtomicU32,
    rms_l: AtomicU32,
    rms_r: AtomicU32,
}

impl LevelMeter {
    /// Misst einen Block und hält Peaks bis zum nächsten [`LevelMeter::take`].
    pub fn publish(&self, _buf: &[f32]) {
        let _ = (&self.peak_l, &self.peak_r, &self.rms_l, &self.rms_r);
        todo!()
    }

    /// Liest die Pegel und setzt die Peaks zurück.
    pub fn take(&self) -> Level {
        todo!()
    }
}

/// Der Inhalt des Audio Callbacks: rendert `data` und misst den Pegel.
pub fn render_block(
    _engine: &mut Engine,
    _scratch: &mut [f32; SCRATCH_LEN],
    _data: &mut [f32],
    _channels: usize,
    _meter: &LevelMeter,
) {
    todo!()
}

/// Zustand der Brücke ohne cpal.
pub struct BridgeCore {
    tx: Sender<EngineCommand>,
    playhead: Arc<AtomicUsize>,
    meter: Arc<LevelMeter>,
    playing: bool,
    bpm: f32,
    last_playhead: usize,
    pending: VecDeque<Event>,
}

impl BridgeCore {
    /// Kern samt Demo Engine, die der Aufrufer in den Audio Thread bringt.
    pub fn demo(_sample_rate: f32) -> (Self, Engine) {
        let (engine, tx) = demo_engine(_sample_rate);
        let _ = Self {
            playhead: engine.playhead(),
            tx,
            meter: Arc::default(),
            playing: false,
            bpm: ENGINE_DEFAULT_BPM,
            last_playhead: 0,
            pending: VecDeque::new(),
        };
        todo!()
    }

    /// Der Pegelspeicher, den der Audio Callback füllt.
    pub fn meter(&self) -> Arc<LevelMeter> {
        let _ = (
            &self.tx,
            &self.playhead,
            &self.meter,
            self.playing,
            self.bpm,
        );
        let _ = (self.last_playhead, &self.pending);
        todo!()
    }

    /// Nimmt einen Befehl der Oberfläche entgegen.
    pub fn send(&mut self, _cmd: Command) {
        todo!()
    }

    /// Übergibt anstehende Ereignisse, dann Playhead bei Änderung, dann den Pegel.
    pub fn poll(&mut self, _sink: &mut dyn FnMut(Event)) {
        todo!()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{ParamId, TrackId};
    use rustdaw_protocol::MeterTarget;

    const SR: f32 = 48_000.0;

    fn close(a: f32, b: f32) -> bool {
        (a - b).abs() < 1e-5
    }

    fn events(core: &mut BridgeCore) -> Vec<Event> {
        let mut got = Vec::new();
        core.poll(&mut |e| got.push(e));
        got
    }

    fn master_level(events: &[Event]) -> Level {
        events
            .iter()
            .find_map(|e| match e {
                Event::Level {
                    target: MeterTarget::Master,
                    level,
                } => Some(*level),
                _ => None,
            })
            .expect("poll must report a master level")
    }

    // translate

    #[test]
    #[ignore = "implemented in next commit"]
    fn translate_passes_play_and_stop_through() {
        assert!(matches!(
            translate(Command::Play),
            Some(EngineCommand::Play)
        ));
        assert!(matches!(
            translate(Command::Stop),
            Some(EngineCommand::Stop)
        ));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn translate_maps_tempo_to_set_bpm_within_20_and_400() {
        for (asked, sent) in [(133.0, 133.0), (5.0, 20.0), (1000.0, 400.0)] {
            match translate(Command::SetTempo { bpm: asked }) {
                Some(EngineCommand::SetBpm(b)) => assert!(close(b, sent), "{asked} -> {b}"),
                other => panic!("unexpected {other:?}"),
            }
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn translate_drops_non_finite_tempo() {
        assert!(translate(Command::SetTempo { bpm: f32::NAN }).is_none());
        assert!(translate(Command::SetTempo { bpm: f32::INFINITY }).is_none());
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn translate_maps_toggle_step_to_usize_indices() {
        let cmd = Command::ToggleStep {
            track: TrackId(2),
            step: 15,
        };
        assert!(matches!(
            translate(cmd),
            Some(EngineCommand::ToggleStep { track: 2, step: 15 })
        ));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn translate_ignores_set_param_for_now() {
        let cmd = Command::SetParam {
            param: ParamId(1),
            value: 0.5,
        };
        assert!(translate(cmd).is_none());
    }

    // block_levels

    #[test]
    #[ignore = "implemented in next commit"]
    fn block_levels_of_silence_are_zero() {
        assert_eq!(block_levels(&[0.0; 64]), (0.0, 0.0, 0.0, 0.0));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn block_levels_of_a_square_wave_of_0_5() {
        let buf: Vec<f32> = (0..64)
            .flat_map(|i| {
                let v = if i % 2 == 0 { 0.5 } else { -0.5 };
                [v, v]
            })
            .collect();
        let (pl, pr, rl, rr) = block_levels(&buf);
        for v in [pl, pr, rl, rr] {
            assert!(close(v, 0.5), "{v}");
        }
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn block_levels_keep_unequal_channels_apart() {
        // links Gleichspannung 1.0, rechts abwechselnd 0.25 und 0
        let buf = [1.0, 0.25, 1.0, 0.0, 1.0, 0.25, 1.0, 0.0];
        let (pl, pr, rl, rr) = block_levels(&buf);
        assert!(close(pl, 1.0));
        assert!(close(pr, 0.25));
        assert!(close(rl, 1.0));
        // sqrt((0.0625 + 0 + 0.0625 + 0) / 4)
        assert!(close(rr, 0.176_776_7), "{rr}");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn block_levels_of_an_empty_buffer_are_zero_and_do_not_panic() {
        assert_eq!(block_levels(&[]), (0.0, 0.0, 0.0, 0.0));
        assert_eq!(block_levels(&[0.9]), (0.0, 0.0, 0.0, 0.0), "no full frame");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn block_levels_ignore_non_finite_samples() {
        let (pl, pr, rl, rr) = block_levels(&[f32::NAN, f32::INFINITY, 0.5, -0.5]);
        for v in [pl, pr, rl, rr] {
            assert!(v.is_finite() && v >= 0.0, "{v}");
        }
        assert!(close(pl, 0.5));
        assert!(close(pr, 0.5));
    }

    // LevelMeter

    #[test]
    #[ignore = "implemented in next commit"]
    fn level_meter_keeps_the_maximum_peak_until_taken() {
        let m = LevelMeter::default();
        m.publish(&[0.2, 0.1, 0.2, 0.1]);
        m.publish(&[0.8, 0.4, 0.8, 0.4]);
        m.publish(&[0.1, 0.1, 0.1, 0.1]);
        let level = m.take();
        assert!(close(level.peak_l, 0.8));
        assert!(close(level.peak_r, 0.4));
        assert!(close(level.rms_l, 0.1), "rms is the latest block");
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn level_meter_take_resets_peaks_but_keeps_the_last_rms() {
        let m = LevelMeter::default();
        m.publish(&[0.5, 0.5, 0.5, 0.5]);
        let _ = m.take();
        let again = m.take();
        assert_eq!(again.peak_l, 0.0);
        assert_eq!(again.peak_r, 0.0);
        assert!(close(again.rms_l, 0.5));
    }

    // BridgeCore

    #[test]
    #[ignore = "implemented in next commit"]
    fn play_stop_and_tempo_are_confirmed_by_transport_events() {
        let (mut core, _engine) = BridgeCore::demo(SR);
        core.send(Command::Play);
        core.send(Command::SetTempo { bpm: 140.0 });
        core.send(Command::Stop);
        core.send(Command::SetTempo { bpm: 9999.0 });
        let transports: Vec<Event> = events(&mut core)
            .into_iter()
            .filter(|e| matches!(e, Event::Transport { .. }))
            .collect();
        assert_eq!(
            transports,
            vec![
                Event::Transport {
                    playing: true,
                    bpm: 120.0
                },
                Event::Transport {
                    playing: true,
                    bpm: 140.0
                },
                Event::Transport {
                    playing: false,
                    bpm: 140.0
                },
                Event::Transport {
                    playing: false,
                    bpm: 400.0
                },
            ]
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn set_param_and_bad_tempo_leave_the_state_alone() {
        let (mut core, _engine) = BridgeCore::demo(SR);
        core.send(Command::SetParam {
            param: ParamId(0),
            value: 1.0,
        });
        core.send(Command::SetTempo { bpm: f32::NAN });
        assert!(
            events(&mut core)
                .iter()
                .all(|e| !matches!(e, Event::Transport { playing: true, .. })),
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn sending_to_a_gone_engine_does_not_panic() {
        let (mut core, engine) = BridgeCore::demo(SR);
        drop(engine);
        core.send(Command::Play);
        core.send(Command::ToggleStep {
            track: TrackId(0),
            step: 1,
        });
        // Der Zustand der Brücke gilt trotzdem, die Oberfläche bleibt bedienbar.
        assert!(
            events(&mut core)
                .iter()
                .any(|e| matches!(e, Event::Transport { playing: true, .. }))
        );
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn poll_reports_a_level_every_time_and_the_playhead_only_on_change() {
        let (mut core, _engine) = BridgeCore::demo(SR);
        let first = events(&mut core);
        let second = events(&mut core);
        assert_eq!(master_level(&first).peak_l, 0.0);
        assert_eq!(master_level(&second).peak_l, 0.0);
        assert!(
            !first
                .iter()
                .chain(&second)
                .any(|e| matches!(e, Event::Playhead { .. })),
            "playhead did not move"
        );
    }

    // Engine und Brücke zusammen, ohne Soundkarte

    #[test]
    #[ignore = "implemented in next commit"]
    fn play_makes_the_first_block_audible_on_the_master_meter() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let meter = core.meter();
        let mut scratch = [0.0; SCRATCH_LEN];
        let mut block = vec![0.0f32; 2 * 512];

        core.send(Command::Play);
        render_block(&mut engine, &mut scratch, &mut block, 2, &meter);

        let got = events(&mut core);
        let level = master_level(&got);
        assert!(level.peak_l > 0.1, "{level:?}");
        assert!(level.peak_r > 0.1, "{level:?}");
        assert!(level.rms_l > 0.0);
        assert!(got.contains(&Event::Transport {
            playing: true,
            bpm: 120.0
        }));
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn a_stopped_engine_stays_silent() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let meter = core.meter();
        let mut scratch = [0.0; SCRATCH_LEN];
        let mut block = vec![0.0f32; 2 * 512];
        render_block(&mut engine, &mut scratch, &mut block, 2, &meter);
        let level = master_level(&events(&mut core));
        assert_eq!(level.peak_l, 0.0);
        assert_eq!(level.rms_l, 0.0);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn toggle_step_reaches_the_engine() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let meter = core.meter();
        let mut scratch = [0.0; SCRATCH_LEN];
        let mut block = vec![0.0f32; 2 * 64];
        assert!(!engine.pattern_snapshot()[0][1]);
        core.send(Command::ToggleStep {
            track: TrackId(0),
            step: 1,
        });
        render_block(&mut engine, &mut scratch, &mut block, 2, &meter);
        assert!(engine.pattern_snapshot()[0][1]);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn more_channels_get_left_and_right_and_silence_and_are_measured_on_the_stereo_mix() {
        let (mut core, mut engine) = BridgeCore::demo(SR);
        let meter = core.meter();
        let mut scratch = [0.0; SCRATCH_LEN];
        let channels = 6;
        // Mehr Frames als in den Zwischenpuffer passen, damit die Aufteilung laufen muss.
        let frames = SCRATCH_FRAMES + 100;
        let mut block = vec![9.0f32; channels * frames];

        core.send(Command::Play);
        render_block(&mut engine, &mut scratch, &mut block, channels, &meter);

        let mut loudest = 0.0f32;
        for f in block.chunks_exact(channels) {
            loudest = loudest.max(f[0].abs());
            assert!(f[2..].iter().all(|&x| x == 0.0), "unused channels are zero");
        }
        assert!(loudest > 0.1);
        assert!(master_level(&events(&mut core)).peak_l > 0.1);
    }

    #[test]
    #[ignore = "implemented in next commit"]
    fn degenerate_channel_counts_and_empty_blocks_do_not_panic() {
        let (core, mut engine) = BridgeCore::demo(SR);
        let meter = core.meter();
        let mut scratch = [0.0; SCRATCH_LEN];
        render_block(&mut engine, &mut scratch, &mut [], 2, &meter);
        render_block(&mut engine, &mut scratch, &mut [], 8, &meter);
        render_block(&mut engine, &mut scratch, &mut [0.0; 16], 0, &meter);
        render_block(&mut engine, &mut scratch, &mut [0.0; 16], 1, &meter);
        render_block(&mut engine, &mut scratch, &mut [0.0; 7], 2, &meter);
    }
}
