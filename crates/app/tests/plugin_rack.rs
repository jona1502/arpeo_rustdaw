//! Die Plugins eines Projekts über den echten Host Prozess, bis in die Engine und in die Datei
//! (ADR 0057). Host und Test Plugins baut der Test selbst, sie gehören zu `rustdaw-plugins`.
#![cfg(target_os = "linux")]

use std::path::PathBuf;
use std::process::Command as Process;
use std::sync::{Arc, OnceLock};
use std::time::{Duration, Instant};

use rustdaw_app::export::render::{ExportJob, Length, render};
use rustdaw_app::freeze::{insert_settings, render_track};
use rustdaw_app::insert_sync::{InsertMirror, TrackInserts};
use rustdaw_app::plugin_fx::SILENT_TOKEN;
use rustdaw_app::plugin_rack::{Health, NamedPlugin, PluginRack};
use rustdaw_engine::{Command, CommandSender, Engine, InsertKind, InsertTarget, demo_engine};
use rustdaw_model::{
    AutoLane, AutoPoint, AutoTarget, Clip, ClipContent, ClipId, LaneId, Note, PPQ, ParamId,
    PluginCables, PluginRef, PluginState, PointCurve, Project, Rgb, Slot, StateBlob, Tick, Track,
    TrackId, TrackKind,
};
use rustdaw_plugins::client::HostCommand;

const RATE: u32 = 48_000;
const GAIN: &str = "org.rustdaw.test.gain";
const SYNTH: &str = "org.rustdaw.test.synth";
/// Parameter der Test Plugins, siehe `crates/plugins/examples/test_plugins.rs`.
const LEVEL: u32 = 1;
const DELAY: u32 = 3;
const TRACK: TrackId = TrackId(4);
const OTHER: TrackId = TrackId(5);

/// Der Ordner mit Host und `examples/libtest_plugins.so`.
fn built() -> &'static PathBuf {
    static DIR: OnceLock<PathBuf> = OnceLock::new();
    DIR.get_or_init(|| {
        let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
        let out = Process::new(cargo)
            .args(["build", "--quiet", "--package", "rustdaw-plugins"])
            .args(["--bin", "rustdaw-plugin-host"])
            .args(["--example", "test_plugins", "--example", "test_vst3"])
            .args(["--message-format", "json"])
            .current_dir(env!("CARGO_MANIFEST_DIR"))
            .output()
            .expect("cargo");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        let text = String::from_utf8_lossy(&out.stdout);
        let host = text
            .lines()
            .filter_map(|l| serde_json::from_str::<serde_json::Value>(l).ok())
            .filter_map(|v| v["executable"].as_str().map(PathBuf::from))
            .find(|p| p.ends_with("rustdaw-plugin-host"))
            .expect("Host gebaut");
        host.parent().expect("Ordner").to_path_buf()
    })
}

fn rack() -> PluginRack {
    let rack = PluginRack::new(
        HostCommand::new(built().join("rustdaw-plugin-host")),
        Box::new(|_| None),
    );
    rack.set_rate(RATE);
    rack
}

fn plugin(id: &str, instance: u64) -> PluginRef {
    PluginRef {
        id: id.to_owned(),
        path: built().join("examples/libtest_plugins.so"),
        instance,
        instrument: id == SYNTH,
        cables: Default::default(),
    }
}

fn slot(reference: PluginRef) -> Slot {
    Slot::Plugin {
        name: "Test".to_owned(),
        bypass: false,
        external: Some(reference),
        sidechain: None,
    }
}

/// Eine MIDI Spur mit einer Note über zwei Takte und den Plugins in ihren Plätzen.
fn project(slots: Vec<Slot>) -> Project {
    let mut p = Project::new("t");
    let mut t = Track::new(TRACK, "Synth", Rgb(1, 2, 3), TrackKind::Midi);
    for (place, s) in t.inserts.iter_mut().zip(slots) {
        *place = s;
    }
    t.clips.push(Clip {
        id: ClipId(1),
        name: "c".to_owned(),
        start: Tick::ZERO,
        length: Tick(8 * PPQ),
        content: ClipContent::Midi {
            notes: vec![Note {
                start: Tick(PPQ),
                length: Tick(4 * PPQ),
                pitch: 69,
                velocity: 127,
            }],
        },
        offset: Tick::ZERO,
        color: None,
        comp_of: None,
    });
    p.tracks.push(t);
    p
}

fn wait(what: &str, mut done: impl FnMut() -> bool) {
    let end = Instant::now() + Duration::from_secs(20);
    while !done() {
        assert!(Instant::now() < end, "{what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn ready(rack: &PluginRack, instance: u64) {
    wait("Plugin bereit", || {
        rack.look(instance)
            .is_some_and(|l| l.health == Health::Ready)
    });
}

/// Wartet auf eine neue Instanz anstelle von `old`.
fn restarted(rack: &PluginRack, instance: u64, old: Option<InsertKind>) {
    wait("neu gestartet", || {
        let kind = rack.kind(instance);
        kind != old && kind != Some(InsertKind::External(SILENT_TOKEN))
    });
    ready(rack, instance);
}

fn value(rack: &PluginRack, instance: u64, id: u32) -> f64 {
    let look = rack.look(instance).expect("Instanz");
    look.params
        .iter()
        .find(|p| p.id == id)
        .expect("Regler")
        .value
}

/// Der Abgleich der Brücke, ohne Brücke.
struct Live {
    engine: Engine,
    tx: CommandSender,
    mirror: InsertMirror,
    project: Project,
}

impl Live {
    fn new(project: Project) -> Self {
        let (engine, tx) = demo_engine(RATE as f32);
        let mut live = Self {
            engine,
            tx,
            mirror: InsertMirror::new(),
            project,
        };
        live.mirror.set_model(live.model());
        live.plan();
        live
    }

    fn model(&self) -> Vec<TrackInserts> {
        self.project
            .tracks
            .iter()
            .map(|t| TrackInserts {
                track: t.id,
                slots: std::array::from_fn(|i| {
                    t.inserts[i]
                        .external()
                        .map(|p| (InsertKind::External(p.instance), false))
                }),
            })
            .collect()
    }

    fn plan(&mut self) {
        let mut plan = rustdaw_app::plan_build::build_plan(1, RATE, &self.project, &[], |_| None);
        let ids: Vec<TrackId> = self.project.tracks.iter().map(|t| t.id).collect();
        self.mirror.assign(&mut plan, &ids);
        assert!(self.tx.set_plan(Box::new(plan)).is_ok());
        self.mirror.delivered(&ids);
    }

    fn kind(&self) -> Option<InsertKind> {
        let chain = self.mirror.chain_of(TRACK).expect("Kette");
        self.engine.insert_kind(InsertTarget::Plan(chain), 0)
    }

    /// Gleicht ab und rendert einen Block, das lauteste Sample.
    fn step(&mut self, rack: &PluginRack) -> f32 {
        self.mirror.reconcile(&mut self.tx, Some(rack));
        let mut out = vec![0.0f32; 512];
        self.engine.render(&mut out);
        self.tx.reclaim();
        out.iter().fold(0.0, |m, v| m.max(v.abs()))
    }

    /// Spielt in Echtzeit, bis etwas klingt.
    fn sounds(&mut self, rack: &PluginRack) {
        self.tx.send(Command::Seek { tick: PPQ }).expect("Ring");
        self.tx.send(Command::Play).expect("Ring");
        wait("die Note klingt", || self.step(rack) > 0.01);
    }
}

/// Der Effekt aus `crates/plugins/examples/test_vst3.rs` in einem Bündel.
fn vst3_gain(instance: u64) -> PluginRef {
    let bundle = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("Presets.vst3");
    let dir = bundle.join(format!("Contents/{}-linux", std::env::consts::ARCH));
    std::fs::create_dir_all(&dir).expect("Ordner");
    let link = dir.join("Presets.so");
    let _ = std::fs::remove_file(&link);
    std::os::unix::fs::symlink(built().join("examples/libtest_vst3.so"), link).expect("Link");
    PluginRef {
        id: "417270656F546573744761696E000001".to_owned(),
        path: bundle,
        instance,
        instrument: false,
        cables: Default::default(),
    }
}

#[test]
fn a_preset_reaches_the_controls_and_the_state() {
    let rack = rack();
    let project = project(vec![slot(vst3_gain(1))]);
    rack.sync(&project);
    wait("Presets", || {
        rack.look(1).is_some_and(|l| l.presets.len() == 2)
    });
    let look = rack.look(1).expect("Instanz");
    assert_eq!(*look.presets, ["Leise", "Laut"]);
    assert_eq!((look.preset, value(&rack, 1, 1000)), (None, 0.5));
    rack.refresh(Duration::from_secs(5));
    let before = rack.states();
    rack.load_preset(1, 1);
    wait("Regler folgt", || value(&rack, 1, 1000) == 1.0);
    assert_eq!(rack.look(1).expect("Instanz").preset, Some(1));
    wait("Zustand gesichert", || rack.states() != before);
    rack.load_preset(1, 9);
    wait("Hinweis", || rack.look(1).is_some_and(|l| l.note.is_some()));
    assert_eq!(rack.look(1).expect("Instanz").preset, Some(1));
}

#[test]
fn an_instrument_plays_the_notes_of_its_track() {
    let rack = rack();
    let project = project(vec![slot(plugin(SYNTH, 1))]);
    rack.sync(&project);
    let mut live = Live::new(project);
    // Solange es lädt, hält ein stummes Instrument den Platz.
    live.step(&rack);
    assert!(matches!(live.kind(), Some(InsertKind::External(_))));
    ready(&rack, 1);
    live.sounds(&rack);

    // Eine neue Engine bekommt eine neue Hälfte derselben Instanz.
    let pid = rack.look(1).expect("Instanz").params;
    let (engine, tx) = demo_engine(RATE as f32);
    (live.engine, live.tx) = (engine, tx);
    live.mirror.engine_reset();
    live.plan();
    live.sounds(&rack);
    assert_eq!(
        rack.look(1).expect("Instanz").params,
        pid,
        "nicht neu geladen"
    );
}

#[test]
fn the_state_survives_removal_reload_and_the_file() {
    let rack = rack();
    let with = project(vec![slot(plugin(SYNTH, 1))]);
    rack.sync(&with);
    ready(&rack, 1);
    rack.set_param(1, LEVEL, 0.25);
    rack.refresh(Duration::from_secs(5));
    let states = rack.states();
    assert_eq!(states.len(), 1);

    let old = rack.kind(1);
    rack.reload(1);
    restarted(&rack, 1, old);
    assert_eq!(value(&rack, 1, LEVEL), 0.25);

    // Entfernt und mit Rückgängig wieder da.
    rack.sync(&project(vec![]));
    wait("beendet", || {
        rack.kind(1) == Some(InsertKind::External(SILENT_TOKEN))
    });
    rack.sync(&with);
    ready(&rack, 1);
    assert_eq!(value(&rack, 1, LEVEL), 0.25);

    // Ein anderes Projekt vergisst die alte Instanz, seine eigenen Zustände gelten.
    let other = project(vec![slot(plugin(SYNTH, 2))]);
    let state = PluginState {
        instance: 2,
        state: states[0].state.clone(),
    };
    rack.replace_states(&other, std::slice::from_ref(&state));
    rack.sync(&other);
    ready(&rack, 2);
    assert_eq!(value(&rack, 2, LEVEL), 0.25);
    assert!(rack.look(1).is_none());
    assert_eq!(rack.states(), [state]);

    // Eine Kopie beginnt mit demselben Zustand.
    let copy = plugin(SYNTH, 3);
    rack.copy_state(2, &copy);
    rack.sync(&project(vec![slot(copy)]));
    ready(&rack, 3);
    assert_eq!(value(&rack, 3, LEVEL), 0.25);
}

#[test]
fn a_rejected_state_is_kept_until_the_user_changes_something() {
    let rack = rack();
    let project = project(vec![slot(plugin(SYNTH, 1))]);
    let broken = PluginState {
        instance: 1,
        state: StateBlob::from(vec![1, 2, 3]),
    };
    rack.replace_states(&project, std::slice::from_ref(&broken));
    rack.sync(&project);
    ready(&rack, 1);
    assert!(rack.look(1).expect("Instanz").note.is_some());
    rack.refresh(Duration::from_secs(5));
    assert_eq!(
        rack.states(),
        std::slice::from_ref(&broken),
        "Speichern lässt ihn stehen"
    );
    rack.set_param(1, LEVEL, 0.25);
    rack.refresh(Duration::from_secs(5));
    assert_ne!(rack.states(), [broken]);
}

#[test]
fn a_plugin_removed_and_restored_at_once_comes_back() {
    let rack = rack();
    let with = project(vec![slot(plugin(SYNTH, 1))]);
    rack.sync(&with);
    ready(&rack, 1);
    rack.set_param(1, LEVEL, 0.25);
    let old = rack.kind(1);
    rack.sync(&project(vec![]));
    rack.sync(&with);
    restarted(&rack, 1, old);
    assert_eq!(value(&rack, 1, LEVEL), 0.25);
}

#[test]
fn an_instrument_that_fails_to_restart_leaves_silence() {
    let dir = std::env::temp_dir().join(format!("arpeo-rack-{}", std::process::id()));
    std::fs::create_dir_all(&dir).expect("Ordner");
    let path = dir.join("synth.clap");
    std::fs::copy(built().join("examples/libtest_plugins.so"), &path).expect("Kopie");
    let rack = rack();
    let reference = PluginRef {
        path,
        ..plugin(SYNTH, 1)
    };
    rack.sync(&project(vec![slot(reference)]));
    ready(&rack, 1);
    std::fs::remove_dir_all(&dir).expect("Aufräumen");
    rack.reload(1);
    wait("gemeldet", || {
        matches!(rack.look(1).map(|l| l.health), Some(Health::Failed(_)))
    });
    // Nicht die alte Kennung: deren Hälfte ist vergeben, der Platz bliebe nach einem Umbau leer
    // und das eingebaute Instrument spränge ein.
    assert_eq!(rack.kind(1), Some(InsertKind::External(SILENT_TOKEN)));
}

#[test]
fn a_new_rate_or_latency_swaps_the_instance_in_the_engine() {
    let rack = rack();
    let project = project(vec![slot(plugin(SYNTH, 1))]);
    rack.sync(&project);
    ready(&rack, 1);
    let mut live = Live::new(project);
    live.step(&rack);
    live.step(&rack);
    let first = live.kind();
    rack.set_param(1, DELAY, 32.0);
    wait("neue Latenz", || {
        live.step(&rack);
        live.kind() != first && rack.look(1).is_some_and(|l| l.latency == 32)
    });
    rack.set_param(1, LEVEL, 0.25);
    let old = rack.kind(1);
    rack.set_rate(44_100);
    restarted(&rack, 1, old);
    live.step(&rack);
    assert!(live.kind() == rack.kind(1) && live.kind() != old);
    assert_eq!(value(&rack, 1, LEVEL), 0.25, "der Zustand zieht mit");
}

#[test]
fn a_missing_plugin_reports_why_and_leaves_the_track_running() {
    let rack = rack();
    let gone = PluginRef {
        path: "/gibt/es/nicht.clap".into(),
        ..plugin(GAIN, 1)
    };
    let project = project(vec![slot(gone)]);
    rack.sync(&project);
    wait("gemeldet", || {
        matches!(rack.look(1).map(|l| l.health), Some(Health::Failed(_)))
    });
    let mut live = Live::new(project);
    live.sounds(&rack); // das eingebaute Instrument, durch den leeren Platz
    assert_eq!(live.kind(), None);
}

/// Zwei Spuren: der Synth und dahinter ein VST3 Effekt, verbunden mit `cables`.
fn with_effect(cables: PluginCables, on_synth: bool) -> Project {
    let mut effect = vst3_gain(2);
    effect.cables = Box::new(cables);
    let first = vec![slot(plugin(SYNTH, 1))];
    let mut p = project(if on_synth {
        [first, vec![slot(effect.clone())]].concat()
    } else {
        first
    });
    p.tracks[0].mute = true;
    let mut other = Track::new(OTHER, "Zweite", Rgb(1, 2, 3), TrackKind::Audio);
    if !on_synth {
        other.inserts[0] = slot(effect);
    }
    p.tracks.push(other);
    p
}

/// Der stumme Synth ist nur über das Kabel zu hören, live wie im Export.
#[test]
fn cables_reach_the_plugin_live_and_in_the_export() {
    let side = PluginCables {
        sidechain: Some(TRACK),
        ..PluginCables::default()
    };
    let mut output = PluginCables::default();
    output.set_output(0, Some(OTHER));
    for (cables, on_synth) in [(side, false), (output, true)] {
        let rack = rack();
        let without = with_effect(PluginCables::default(), on_synth);
        rack.sync(&without);
        ready(&rack, 1);
        ready(&rack, 2);
        let silent = exported(Some(&rack), &without).expect("Export");
        assert_eq!(peak(&silent), 0.0);
        // Das Kabel kommt im Betrieb dazu, das Plugin läuft weiter.
        let project = with_effect(cables, on_synth);
        rack.sync(&project);
        let mut live = Live::new(project.clone());
        live.sounds(&rack);
        let loud = exported(Some(&rack), &project).expect("Export");
        assert!(peak(&loud) > 0.02, "{}", peak(&loud));
        // Auch nach einem Neustart des Plugins.
        let old = rack.kind(2);
        rack.reload(2);
        restarted(&rack, 2, old);
        live.sounds(&rack);
    }
}

/// Lehnt das Plugin die Ausgänge ab, spielt es live ohne sie weiter, und der Export auch.
#[test]
fn a_refused_cable_does_not_stop_the_export() {
    let mut output = PluginCables::default();
    output.set_output(0, Some(OTHER));
    let rack = rack();
    let mut project = with_effect(PluginCables::default(), true);
    project.tracks[0].mute = false;
    rack.sync(&project);
    ready(&rack, 1);
    ready(&rack, 2);
    // In der höchsten Stufe gibt es keinen weiteren Ausgang.
    rack.set_param(2, 7, 3.0);
    wait("Stufe", || rack.look(2).is_some_and(|l| l.latency == 300));
    rack.refresh(Duration::from_secs(5));
    let plain = exported(Some(&rack), &project).expect("ohne Kabel");
    assert_eq!(rack.take_refusals(), Vec::<String>::new());
    if let Slot::Plugin {
        external: Some(plugin),
        ..
    } = &mut project.tracks[0].inserts[1]
    {
        *plugin.cables = output;
    }
    let wired = exported(Some(&rack), &project).expect("mit abgelehntem Kabel");
    assert!(peak(&plain) > 0.02);
    assert!((peak(&wired) - peak(&plain)).abs() < 1e-3);
    let refused = rack.take_refusals();
    assert_eq!(refused.len(), 1, "{refused:?}");
    assert!(refused[0].contains("Ausgänge"), "{refused:?}");
    assert!(rack.take_refusals().is_empty(), "einmal gemeldet");
}

fn exported(rack: Option<&PluginRack>, project: &Project) -> Result<Vec<f32>, String> {
    let plugin = NamedPlugin::of(&project.tracks[0].inserts[0]).expect("Plugin");
    let settings = |t: &Track| insert_settings(project, t.id, |_, _| None).expect("Plätze");
    let inserts: Vec<_> = project.tracks.iter().map(|t| (t.id, settings(t))).collect();
    assert_eq!(inserts[0].1[0].plugin.as_ref(), Some(&plugin));
    let job = ExportJob {
        project,
        assets: &[],
        sample_rate: RATE,
        inserts: &inserts,
        master_inserts: &[],
        master_gain: 1.0,
        rack,
    };
    render(
        &job,
        None,
        (0, 4 * u64::from(RATE)),
        Length::Exact(4 * RATE as usize),
        &mut |_| None,
        &|_| true,
    )
    .map(|b| b.left)
    .map_err(|e| e.to_string())
}

fn peak(x: &[f32]) -> f32 {
    x.iter().fold(0.0, |m, v| m.max(v.abs()))
}

#[test]
fn export_and_freeze_render_the_plugin_with_its_state() {
    let rack = Arc::new(rack());
    let project = project(vec![slot(plugin(SYNTH, 1))]);
    rack.sync(&project);
    ready(&rack, 1);
    let loud = exported(Some(&rack), &project).expect("Export");
    // 120 BPM: die Note beginnt nach einer halben Sekunde und endet nach zweieinhalb.
    let half = RATE as usize / 2;
    assert_eq!(peak(&loud[..half - 1]), 0.0);
    assert!(peak(&loud[half..2 * half]) > 0.05);
    let level = value(&rack, 1, LEVEL);
    rack.set_param(1, LEVEL, level * 0.5);
    rack.refresh(Duration::from_secs(5));
    let soft = exported(Some(&rack), &project).expect("Export");
    let ratio = peak(&soft) / peak(&loud);
    assert!((ratio - 0.5).abs() < 0.02, "{ratio}");

    let inserts = insert_settings(&project, TRACK, |_, _| None).expect("Plätze");
    let frozen = render_track(
        &project,
        TRACK,
        RATE,
        &[],
        (&inserts, Some(&rack)),
        |_| None,
        &|_| {},
    )
    .expect("Einfrieren");
    assert!(peak(&frozen.left) > 0.01 && peak(&frozen.right) > 0.01);

    assert!(exported(None, &project).is_err(), "ohne Rack kein Export");
}

/// Eine Lane führt den Regler des Plugins, auch im Export: leise in der ersten Hälfte der Note,
/// laut in der zweiten.
#[test]
fn a_lane_automates_a_plugin_parameter() {
    let rack = Arc::new(rack());
    let mut project = project(vec![slot(plugin(SYNTH, 1))]);
    let target = AutoTarget::Insert {
        track: TRACK,
        slot: 0,
        param: ParamId(LEVEL),
    };
    let mut lane = AutoLane::new(LaneId(1), target);
    for (tick, value) in [(0, 0.1), (3 * PPQ, 0.8)] {
        lane.insert_point(AutoPoint {
            tick: Tick(tick),
            value,
            curve: PointCurve::Hold,
        });
    }
    project.tracks[0].lanes.push(lane);
    // Rechts gibt der Test Synthesizer die Songposition aus. Ganz links stört sie den Pegel nicht.
    project.tracks[0].pan = -1.0;
    rack.sync(&project);
    ready(&rack, 1);
    let out = exported(Some(&rack), &project).expect("Export");
    let beat = RATE as usize / 2;
    let (soft, loud) = (
        peak(&out[beat + 512..3 * beat - 512]),
        peak(&out[3 * beat + 512..5 * beat - 512]),
    );
    assert!(
        soft > 0.001 && (loud / soft - 8.0).abs() < 0.2,
        "{soft} {loud}"
    );
}
