//! Spur einfrieren (ADR 0043): rendert eine Spur offline, vor Fader und Pan.
//!
//! [`render_track`] baut aus dem Projekt einen Plan mit nur dieser Spur, schickt ihre Inserts
//! samt Reglerwerten an eine eigene Engine und rendert vom Songanfang bis zum Ende der Clips
//! und dem Ausklang der Effekte. Die Engine hat nur den Ausgang hinter Fader, Pan und
//! Master Begrenzer. Damit die Datei das Signal davor trägt, läuft die Spur doppelt, einmal mit
//! Pan ganz links (Faktor 1, rechts 0) und einmal ganz rechts, jeweils mit Pegel 1/16: der
//! linke Kanal der ersten, der rechte der zweiten Spur ergibt das Stereosignal, mal 16 (eine
//! Zweierpotenz, also ohne Rundung). Der Begrenzer greift dabei erst bei einem Signal über etwa
//! +23 dBFS vor dem Fader. Die Datei beginnt bei Tick 0 der Zeitleiste und ist daher mit den
//! Clips der Spur deckungsgleich.
//!
//! Die Rechnung steht ohne `ui` hier, damit sie ohne das Feature `gui` getestet wird. Die
//! Anbindung an die Oberfläche ([`FileFreezer`]) lädt die Dateien in den Speicher (nie als Strom,
//! ein Strom braucht den Lese Thread und die Rechenzeit ist hier egal) und schreibt eine
//! 32 Bit Float WAV Datei in `~/.local/share/arpeo/frozen/`.

use rustdaw_engine::{Command, Engine, INSERT_SLOTS, InsertKind, InsertTarget, command_queue};
use rustdaw_io::AudioBuffer;
use rustdaw_model::{AssetId, AutoLane, AutoTarget, Project, Slot, TrackId};

use crate::clip_loader::Source;
use crate::plan_build::{AssetTiming, build_plan, guides};
use crate::plugin_rack::{Connected, NamedPlugin, OfflinePlugins, PluginRack};

/// Pegel der beiden Render Spuren: 2 hoch minus 4, damit das Zurückrechnen exakt ist.
const RENDER_GAIN: f32 = 1.0 / 16.0;
/// Faktor, der [`RENDER_GAIN`] aufhebt.
const RENDER_SCALE: f32 = 16.0;
/// Blockgröße beim Rendern in Frames.
const BLOCK_FRAMES: usize = 512;
/// Längster Ausklang hinter dem Ende der Clips in Sekunden (Hall und Echo).
pub const MAX_TAIL_SECONDS: usize = 20;
/// So lange Stille hinter dem Ende der Clips beendet den Ausklang, in Sekunden.
const SILENCE_SECONDS: f32 = 0.5;
/// Ab diesem Betrag zählt ein Sample als hörbar (etwa -100 dBFS).
const AUDIBLE: f32 = 1e-5;

/// Ein belegter Insert Platz mit Reglerwerten.
#[derive(Clone, Debug, PartialEq)]
pub struct InsertSetting {
    /// Platz 0 bis 9.
    pub slot: usize,
    /// Art in der Engine.
    pub kind: InsertKind,
    /// Platz umgangen.
    pub bypass: bool,
    /// Werte aller Parameter in der Reihenfolge der Engine Indizes.
    pub values: Vec<f32>,
    /// Das Plugin des Systems, dann gelten `kind` und `values` nicht.
    pub plugin: Option<NamedPlugin>,
}

/// Die Insert Plätze der Spur aus dem Modell. `resolve(Platz, Name)` liefert die Art der Engine
/// und die Reglerwerte (Standardwerte, wo die Oberfläche keine kennt). Fehlt zu einem Namen der
/// eingebaute Effekt, ist es ein Fehler: die Spur ließe sich nicht so rendern, wie sie klingt.
pub fn insert_settings(
    project: &Project,
    track: TrackId,
    resolve: impl Fn(usize, &str) -> Option<(InsertKind, Vec<f32>)>,
) -> Result<Vec<InsertSetting>, String> {
    let t = project.track(track).ok_or("Spur nicht gefunden")?;
    let mut out = Vec::new();
    for (slot, s) in t.inserts.iter().enumerate().take(INSERT_SLOTS) {
        if let (Some(plugin), Slot::Plugin { bypass, .. }) = (NamedPlugin::of(s), s) {
            out.push(plugin.setting(slot, *bypass));
        } else if let Slot::Plugin { name, bypass, .. } = s {
            let (kind, values) = resolve(slot, name).ok_or_else(|| {
                format!("Plugin „{name}“ wird offline nicht gerendert, daher nicht einfrierbar")
            })?;
            out.push(InsertSetting {
                slot,
                kind,
                bypass: *bypass,
                values,
                plugin: None,
            });
        }
    }
    Ok(out)
}

/// Die Automation, die in die Datei gehört, für die Kopie `track` der Spur: nur die Regler ihrer
/// Effekte. Pegel, Pan, Stumm und Sends liegen hinter der Datei und wirken weiter live, hier
/// ersetzten sie sonst den Render Pegel und zählten doppelt.
fn insert_lanes(lanes: &[AutoLane], copy: TrackId) -> Vec<AutoLane> {
    lanes
        .iter()
        .filter_map(|lane| {
            let AutoTarget::Insert { slot, param, .. } = lane.target else {
                return None;
            };
            let mut lane = lane.clone();
            lane.target = AutoTarget::Insert {
                track: copy,
                slot,
                param,
            };
            Some(lane)
        })
        .collect()
}

/// Rendert die Spur `track` des Projekts vor Fader und Pan, ab Tick 0 bis zum Ende der Clips und
/// dem Ausklang der Inserts, bei der Rate `sample_rate`. `audio` liefert die Puffer der
/// Audio Clips (im Speicher, nie als Strom), `rack` die Plugins, `progress` bekommt Werte von 0 bis 1.
///
/// Ein Plan ohne Inhalt ist ein Fehler: es gäbe nichts einzufrieren.
pub fn render_track(
    project: &Project,
    track: TrackId,
    sample_rate: u32,
    assets: &[AssetTiming],
    (inserts, rack): (&[InsertSetting], Option<&PluginRack>),
    audio: impl FnMut(AssetId) -> Option<Source>,
    progress: &dyn Fn(f32),
) -> Result<AudioBuffer, String> {
    let source = project.track(track).ok_or("Spur nicht gefunden")?;
    // Ein Projekt aus zwei Kopien der Spur: Pan ganz links und ganz rechts (siehe Moduldoku).
    // Alles, was hinter der Spur liegt, entfällt, ihre Werte setzt der Plan unten.
    let mut left = source.clone();
    left.output = None;
    left.sends = Default::default();
    left.mute = false;
    left.solo = false;
    left.lanes = insert_lanes(&source.lanes, left.id);
    let mut right = left.clone();
    right.id = TrackId(left.id.0.wrapping_add(1));
    right.lanes = insert_lanes(&source.lanes, right.id);
    let mut sub = project.clone();
    sub.tracks = vec![left, right];
    sub.master_inserts = std::array::from_fn(|_| Slot::Empty);
    sub.master_lanes.clear();
    sub.loop_range = None;
    // Eingefroren wird die Zeitleiste, nicht die Reihenfolge eines Pads.
    sub.active_pad = None;
    let mut plan = build_plan(1, sample_rate, &sub, assets, audio);
    // Ein Effekt der Spur kann den Noten einer anderen folgen.
    plan.guides = guides(project, sample_rate, &plan.tempo);
    if !plan.has_content() {
        return Err("Die Spur hat nichts zu rendern".to_owned());
    }
    for (i, (pan, t)) in [-1.0f32, 1.0].into_iter().zip(&mut plan.tracks).enumerate() {
        t.gain = RENDER_GAIN;
        t.pan = pan;
        t.inserts = Some(i);
    }
    let song_end = plan.song_end.unwrap_or(0) as usize;
    let tail = MAX_TAIL_SECONDS * sample_rate as usize;
    // Die Wiedergabe springt am Songende an den Anfang, der Ausklang braucht also Platz dahinter.
    plan.song_end = Some((song_end + tail) as u64);

    let rate = sample_rate as f32;
    let (mut tx, rx) = command_queue(rate);
    let mut engine = Engine::new(rate, rx, Vec::new());
    tx.set_plan(Box::new(plan))
        .map_err(|_| "Plan Warteschlange voll".to_owned())?;
    let full = |_| "Befehlswarteschlange voll".to_owned();
    let mut plugins = OfflinePlugins::new(rack, sample_rate);
    for chain in 0..2 {
        let target = InsertTarget::Plan(chain);
        for i in inserts {
            if let Some(plugin) = &i.plugin {
                // Jede Kopie der Spur hat ihre eigene Instanz. Kabel hat sie nie, damit ließe sich die
                // Spur nicht einfrieren.
                if let Some(fx) = plugins.start(plugin, i.bypass, Connected::default())? {
                    engine.render(&mut []);
                    tx.install_external(target, i.slot, fx).map_err(full)?;
                }
                continue;
            }
            tx.send(Command::SetInsertKind {
                target,
                slot: i.slot,
                kind: Some(i.kind),
            })
            .map_err(full)?;
            for (param, value) in i.values.iter().enumerate() {
                tx.send(Command::SetInsertParam {
                    target,
                    slot: i.slot,
                    param: param as u8,
                    value: *value,
                })
                .map_err(full)?;
            }
            tx.send(Command::SetInsertBypass {
                target,
                slot: i.slot,
                bypass: i.bypass,
            })
            .map_err(full)?;
        }
    }
    // Der Master steht sonst auf 0,8. Vor dem ersten Block gesetzt springt er ohne Rampe.
    tx.send(Command::SetMaster(1.0)).map_err(full)?;
    tx.send(Command::Play).map_err(full)?;

    // Erst Plan und Befehle übernehmen, sonst fehlt die Latenz ihrer Inserts und die Datei
    // beginnt mit einer Lücke.
    engine.prepare();
    let latency = engine.latency_samples();
    let silence = (SILENCE_SECONDS * rate) as usize;
    let mut out_l: Vec<f32> = Vec::with_capacity(song_end + silence);
    let mut out_r: Vec<f32> = Vec::with_capacity(song_end + silence);
    let mut block = vec![0.0f32; 2 * BLOCK_FRAMES];
    let mut rendered = 0usize;
    // Frame der letzten hörbaren Stelle, bei dem der Ausklang endet.
    let mut last_audible = 0usize;
    let limit = song_end + tail + latency;
    while rendered < limit {
        let n = (limit - rendered).min(BLOCK_FRAMES);
        let slice = &mut block[..n * 2];
        engine.render(slice);
        for i in 0..n {
            // Die ersten `latency` Frames sind der Vorlauf der Engine.
            if rendered + i < latency {
                continue;
            }
            let (l, r) = (slice[2 * i] * RENDER_SCALE, slice[2 * i + 1] * RENDER_SCALE);
            if l.abs().max(r.abs()) > AUDIBLE {
                last_audible = out_l.len();
            }
            out_l.push(l);
            out_r.push(r);
        }
        rendered += n;
        let pos = out_l.len();
        progress((pos as f32 / song_end.max(1) as f32).min(0.99));
        if pos >= song_end && pos - song_end.max(last_audible) >= silence {
            break;
        }
    }
    plugins.check()?;
    // Hinter dem letzten hörbaren Frame ist nur Stille, aber mindestens bis zum Ende der Clips.
    let keep = (last_audible + 1).max(song_end).min(out_l.len());
    out_l.truncate(keep);
    out_r.truncate(keep);
    progress(1.0);
    Ok(AudioBuffer {
        sample_rate,
        left: out_l,
        right: out_r,
    })
}

/// Ordner der eingefrorenen Dateien: `$XDG_DATA_HOME/arpeo/frozen`, sonst
/// `~/.local/share/arpeo/frozen`.
pub fn frozen_dir(
    xdg: Option<&std::ffi::OsStr>,
    home: Option<&std::ffi::OsStr>,
) -> Option<std::path::PathBuf> {
    let absolute =
        |v: Option<&std::ffi::OsStr>| v.map(std::path::PathBuf::from).filter(|p| p.is_absolute());
    let base = absolute(xdg).or_else(|| absolute(home).map(|h| h.join(".local/share")))?;
    Some(base.join("arpeo").join("frozen"))
}

/// Zielordner: `Audio Files` der Sitzung (ADR 0051, [`crate::project_dirs`]), ohne Sitzung der
/// alte globale Ordner [`frozen_dir`] aus der Umgebung.
pub fn default_dir() -> Option<std::path::PathBuf> {
    crate::project_dirs::audio_dir_or(frozen_dir(
        std::env::var_os("XDG_DATA_HOME").as_deref(),
        std::env::var_os("HOME").as_deref(),
    ))
}

#[cfg(feature = "gui")]
pub use port::FileFreezer;

/// Die Anbindung an die Oberfläche: lädt die Dateien der Spur, rendert und schreibt die WAV.
#[cfg(feature = "gui")]
mod port {
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::time::Duration;

    use rustdaw_io::{WavFormat, write_wav};
    use rustdaw_ui::fx_params::FxKind;
    use rustdaw_ui::fx_values::defaults;
    use rustdaw_ui::song::freeze::{FreezeProgress, FreezeRequest, FrozenFile, TrackFreezer};

    use super::{default_dir, insert_settings, render_track};
    use crate::clip_loader::{ClipLoader, DEFAULT_WORKERS, LoadState};
    use crate::insert_model::insert_kind;
    use crate::plan_build::AssetTiming;
    use crate::plugin_rack::{PluginRack, REFRESH};
    use crate::stretch_file::{FALLBACK_RATE, engine_rate};

    /// So lange wartet das Einfrieren auf das Laden der Dateien einer Spur.
    const LOAD_TIMEOUT: Duration = Duration::from_secs(600);

    /// Einfrieren der Oberfläche: schreibt in den Ordner `dir` (siehe [`super::frozen_dir`]).
    #[derive(Clone)]
    pub struct FileFreezer {
        /// Fester Ordner, `None` folgt dem laufenden Projekt.
        dir: Option<PathBuf>,
        /// Die Plugins des Projekts.
        rack: Option<Arc<PluginRack>>,
    }

    impl FileFreezer {
        /// Einfrieren mit festem Ausgabeordner `dir`.
        pub fn new(dir: PathBuf) -> Self {
            Self {
                dir: Some(dir),
                rack: None,
            }
        }

        /// In den Ordner des laufenden Projekts ([`default_dir`], bei jedem Einfrieren neu
        /// gefragt), `None` ohne `HOME` und `XDG_DATA_HOME`.
        pub fn for_user() -> Option<Self> {
            default_dir().map(|_| Self {
                dir: None,
                rack: None,
            })
        }

        /// Friert auch Spuren mit Plugins aus `rack` ein.
        pub fn with_rack(mut self, rack: Arc<PluginRack>) -> Self {
            self.rack = Some(rack);
            self
        }
    }

    impl TrackFreezer for FileFreezer {
        fn freeze(
            &self,
            request: &FreezeRequest,
            progress: &FreezeProgress,
        ) -> Result<FrozenFile, String> {
            let rate = engine_rate().unwrap_or(FALLBACK_RATE);
            if let Some(rack) = &self.rack {
                rack.refresh(REFRESH);
            }
            let project = &*request.project;
            let track = project.track(request.track).ok_or("Spur nicht gefunden")?;
            let inserts = insert_settings(project, request.track, |slot, name| {
                let kind = FxKind::from_name(name)?;
                let values = request
                    .params
                    .iter()
                    .find(|p| p.slot == slot && p.kind == kind)
                    .map_or_else(|| defaults(kind), |p| p.values.clone());
                Some((insert_kind(kind), values))
            })?;

            // Gedehnte Dateien darf bis zum Ende kein Aufräumen löschen.
            let _held = crate::stretch_refs::hold(request.assets.iter().map(|a| a.path.clone()));
            // Alle Dateien der Spur ganz in den Speicher, auf die Rate der Engine.
            let mut loader = ClipLoader::new(rate, DEFAULT_WORKERS).map_err(|e| e.to_string())?;
            loader.set_stream_threshold(f64::INFINITY);
            for clip in &track.clips {
                if let rustdaw_model::ClipContent::Audio { asset, .. } = clip.content {
                    let source = request
                        .assets
                        .iter()
                        .find(|a| a.id == asset)
                        .ok_or_else(|| format!("Clip „{}“ hat keine Datei", clip.name))?;
                    loader.request(asset, &source.path);
                }
            }
            loader.wait_idle(LOAD_TIMEOUT);
            for (asset, state) in loader.states() {
                match state {
                    LoadState::Failed(why) => {
                        return Err(format!("Datei {} nicht lesbar: {why}", asset.0));
                    }
                    s if !s.is_ready() => return Err("Dateien laden zu lange".to_owned()),
                    _ => {}
                }
            }

            let timings: Vec<AssetTiming> = request
                .assets
                .iter()
                .map(|a| AssetTiming {
                    id: a.id,
                    duration_seconds: a.duration_seconds,
                    nominal_ticks: a.nominal_ticks,
                })
                .collect();
            let buffer = render_track(
                project,
                request.track,
                rate,
                &timings,
                (&inserts, self.rack.as_deref()),
                |a| loader.source(a),
                &|f| progress.set(f),
            )?;
            let dir = self
                .dir
                .clone()
                .or_else(default_dir)
                .ok_or("kein Ordner für eingefrorene Spuren")?;
            std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = dir.join(&request.file_name);
            write_wav(&path, &buffer, WavFormat::Float32).map_err(|e| e.to_string())?;
            Ok(FrozenFile {
                path,
                frames: buffer.left.len() as u64,
                sample_rate: rate,
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::offline::render_aligned;
    use crate::plan_build::tests::{add_clip, add_midi_clip, project};
    use rustdaw_engine::{ClipAudio, Plan};
    use rustdaw_model::{AutoLane, AutoPoint, AutoTarget, LaneId, ParamId, PointCurve, Tick};
    use std::sync::Arc;

    const SR: u32 = 48_000;

    /// Zwei Sekunden Audio, links und rechts verschieden, laut genug für Effekte.
    fn material() -> Arc<ClipAudio> {
        let frames = 2 * SR as usize;
        let tone = |hz: f32, i: usize| (i as f32 * hz * std::f32::consts::TAU / SR as f32).sin();
        Arc::new(ClipAudio::new(
            (0..frames).map(|i| 0.6 * tone(220.0, i)).collect(),
            (0..frames).map(|i| 0.4 * tone(330.0, i)).collect(),
        ))
    }

    fn timing() -> Vec<AssetTiming> {
        vec![AssetTiming {
            id: AssetId(1),
            duration_seconds: 2.0,
            nominal_ticks: rustdaw_model::Tick(2 * 2 * rustdaw_model::PPQ),
        }]
    }

    fn source(asset: AssetId) -> Option<Source> {
        (asset == AssetId(1)).then(|| Source::Memory(material()))
    }

    fn delay_and_eq() -> Vec<InsertSetting> {
        vec![
            InsertSetting {
                slot: 0,
                kind: InsertKind::Delay,
                bypass: false,
                // Zeit 120 ms, Rückkopplung 0.5, Mischung 0.4, kein Ping Pong, Dämpfung 8 kHz
                values: vec![120.0, 0.5, 0.4, 0.0, 8_000.0],
                plugin: None,
            },
            InsertSetting {
                slot: 3,
                kind: InsertKind::Chorus,
                bypass: false,
                values: vec![0.8, 0.5, 12.0, 0.0, 0.5, 1.0, 3.0],
                plugin: None,
            },
        ]
    }

    /// Schickt die Inserts an die Kette `chain` der Engine.
    fn send_inserts(tx: &mut rustdaw_engine::CommandSender, chain: usize, ins: &[InsertSetting]) {
        for i in ins {
            let target = InsertTarget::Plan(chain);
            tx.send(Command::SetInsertKind {
                target,
                slot: i.slot,
                kind: Some(i.kind),
            })
            .unwrap();
            for (p, v) in i.values.iter().enumerate() {
                tx.send(Command::SetInsertParam {
                    target,
                    slot: i.slot,
                    param: p as u8,
                    value: *v,
                })
                .unwrap();
            }
            tx.send(Command::SetInsertBypass {
                target,
                slot: i.slot,
                bypass: i.bypass,
            })
            .unwrap();
        }
    }

    /// Spielt `plan` mit den Inserts auf Kette 0 live ab und rendert `frames` Frames.
    fn play_live(mut plan: Plan, ins: &[InsertSetting], frames: usize) -> AudioBuffer {
        plan.tracks[0].inserts = Some(0);
        let (mut tx, rx) = command_queue(SR as f32);
        let mut engine = Engine::new(SR as f32, rx, Vec::new());
        tx.set_plan(Box::new(plan)).unwrap();
        send_inserts(&mut tx, 0, ins);
        tx.send(Command::SetMaster(1.0)).unwrap();
        tx.send(Command::Play).unwrap();
        render_aligned(&mut engine, SR, frames)
    }

    /// Das Projekt der Tests: eine Audio Spur mit einem Clip ab Tick 960 (0,5 s) und einem
    /// MIDI Clip dahinter, Fader und Pan nicht in der Mitte.
    fn song() -> Project {
        let mut p = project(120.0);
        add_clip(&mut p, 0, 1, (960, 3_840, 0), -3.0);
        add_midi_clip(&mut p, 0, (5_760, 1_920, 0), &[(0, 960, 64, 100)]);
        p.tracks[0].volume_db = -6.0;
        p.tracks[0].pan = 0.25;
        p.tracks[0].inserts[0] = Slot::Plugin {
            name: "Delay".into(),
            bypass: false,
            external: None,
        };
        p.tracks[0].inserts[3] = Slot::Plugin {
            name: "Chorus".into(),
            bypass: false,
            external: None,
        };
        p
    }

    fn max_diff(a: &AudioBuffer, b: &AudioBuffer) -> f32 {
        let n = a.left.len().min(b.left.len());
        (0..n)
            .map(|i| {
                (a.left[i] - b.left[i])
                    .abs()
                    .max((a.right[i] - b.right[i]).abs())
            })
            .fold(0.0, f32::max)
    }

    fn peak(b: &AudioBuffer) -> f32 {
        b.left
            .iter()
            .chain(&b.right)
            .fold(0.0, |p, s| p.max(s.abs()))
    }

    /// Das Projekt mit der gerenderten Datei statt Clips und Inserts, wie `ui::freeze::apply` es
    /// macht (Quelle 99).
    fn substituted(p: &Project, frames: usize) -> Project {
        let mut q = p.clone();
        q.tracks[0].clips.clear();
        q.tracks[0].inserts = std::array::from_fn(|_| Slot::Empty);
        add_clip(&mut q, 0, 99, (0, 20_000, 0), 0.0);
        assert!(frames > 0);
        q
    }

    #[test]
    fn the_frozen_render_sounds_like_the_live_track_through_fader_and_pan() {
        let p = song();
        let ins = delay_and_eq();
        // Live: das ganze Projekt wie die Engine es spielt, mit Fader -6 dB und Pan 0,25.
        // Das Songende liegt bei 4 s (Ende des MIDI Clips), danach springt die Wiedergabe zurück.
        let frames = 4 * SR as usize;
        let live = play_live(build_plan(1, SR, &p, &timing(), source), &ins, frames);
        assert!(peak(&live) > 0.02, "der Test braucht Signal");

        // Eingefroren: Datei rendern, dann nur die Datei durch dieselben Fader und Pan.
        let rendered = render_track(&p, TrackId(0), SR, &timing(), (&ins, None), source, &|_| {})
            .expect("Render");
        assert!(rendered.left.len() >= 4 * SR as usize);
        let file = Arc::new(ClipAudio::new(
            rendered.left.clone(),
            rendered.right.clone(),
        ));
        let q = substituted(&p, rendered.left.len());
        let q_timing = [AssetTiming {
            id: AssetId(99),
            duration_seconds: rendered.left.len() as f64 / f64::from(SR),
            nominal_ticks: rustdaw_model::Tick(20_000),
        }];
        let plan = build_plan(2, SR, &q, &q_timing, |a| {
            (a == AssetId(99)).then(|| Source::Memory(file.clone()))
        });
        assert_eq!(plan.regions.len(), 1, "genau ein Bereich");
        let frozen = play_live(plan, &[], frames);
        let diff = max_diff(&live, &frozen);
        assert!(diff < 1e-6, "eingefroren weicht um {diff} ab");
    }

    fn lane(id: u32, target: AutoTarget, points: &[(u64, f32)]) -> AutoLane {
        let mut lane = AutoLane::new(LaneId(id), target);
        for &(tick, value) in points {
            lane.insert_point(AutoPoint {
                tick: Tick(tick),
                value,
                curve: PointCurve::Linear,
            });
        }
        lane
    }

    /// Fader, Pan und Stumm liegen hinter der Datei und wirken live, auch als Automation. Sie
    /// dürfen nicht zusätzlich in der Datei stecken. Regler der Effekte stecken in der Datei, auf
    /// beiden Kanälen.
    #[test]
    fn automation_sounds_the_same_frozen_and_live() {
        let track = TrackId(0);
        let volume = lane(1, AutoTarget::TrackVolume(track), &[(0, 0.3), (5_000, 0.8)]);
        let pan = lane(2, AutoTarget::TrackPan(track), &[(0, 0.1), (5_000, 0.9)]);
        let mute = lane(3, AutoTarget::TrackMute(track), &[(0, 0.0), (3_000, 1.0)]);
        let mix = AutoTarget::Insert {
            track,
            slot: 0,
            param: ParamId(2),
        };
        let mix = lane(4, mix, &[(0, 0.0), (5_000, 1.0)]);
        let master = lane(5, AutoTarget::MasterVolume, &[(0, 0.4), (5_000, 0.8)]);
        let cases = [
            ("Pegel", vec![volume.clone()], vec![]),
            ("Pan", vec![pan], vec![]),
            ("Stumm", vec![mute], vec![]),
            ("Regler", vec![mix.clone()], vec![]),
            ("Master", vec![volume, mix], vec![master]),
        ];
        let frames = 4 * SR as usize;
        for (name, lanes, master_lanes) in cases {
            let mut p = song();
            p.tracks[0].lanes = lanes;
            p.master_lanes = master_lanes;
            let ins = delay_and_eq();
            let live = play_live(build_plan(1, SR, &p, &timing(), source), &ins, frames);
            assert!(peak(&live) > 0.01, "{name}: der Test braucht Signal");
            let rendered = render_track(&p, track, SR, &timing(), (&ins, None), source, &|_| {})
                .expect("Render");
            let file = Arc::new(ClipAudio::new(
                rendered.left.clone(),
                rendered.right.clone(),
            ));
            let q = substituted(&p, rendered.left.len());
            let q_timing = [AssetTiming {
                id: AssetId(99),
                duration_seconds: rendered.left.len() as f64 / f64::from(SR),
                nominal_ticks: Tick(20_000),
            }];
            let plan = build_plan(2, SR, &q, &q_timing, |a| {
                (a == AssetId(99)).then(|| Source::Memory(file.clone()))
            });
            let frozen = play_live(plan, &[], frames);
            let diff = max_diff(&live, &frozen);
            assert!(diff < 1e-5, "{name}: eingefroren weicht um {diff} ab");
        }
    }

    /// Die Rauschunterdrueckung mit Staerke 0 verzoegert nur, um 1024 Frames (ADR 0055).
    fn pure_delay() -> Vec<InsertSetting> {
        vec![InsertSetting {
            slot: 0,
            kind: InsertKind::Denoise,
            bypass: false,
            values: vec![0.0, 0.0],
            plugin: None,
        }]
    }

    #[test]
    fn a_latent_insert_leaves_no_leading_gap_when_frozen_or_rendered_offline() {
        let mut p = song();
        p.tracks[0].inserts = std::array::from_fn(|_| Slot::Empty);
        p.tracks[0].clips.truncate(1);
        let plain =
            render_track(&p, TrackId(0), SR, &timing(), (&[], None), source, &|_| {}).unwrap();
        let ins = pure_delay();
        let latent =
            render_track(&p, TrackId(0), SR, &timing(), (&ins, None), source, &|_| {}).unwrap();
        assert!(peak(&plain) > 0.1, "der Test braucht Signal");
        assert_eq!(latent.left.len(), plain.left.len());
        let diff = max_diff(&plain, &latent);
        assert!(diff < 1e-5, "eingefroren versetzt, Abweichung {diff}");

        let frames = 2 * SR as usize;
        let plan = || build_plan(1, SR, &p, &timing(), source);
        let plain = play_live(plan(), &[], frames);
        let latent = play_live(plan(), &ins, frames);
        let diff = max_diff(&plain, &latent);
        assert!(diff < 1e-5, "Offline Render versetzt, Abweichung {diff}");
    }

    #[test]
    fn the_render_is_the_signal_before_the_fader() {
        // Ohne Inserts ist die Datei der Clip mit seinem Pegel: -3 dB, ab 0,5 s, unabhängig von
        // Fader (-6 dB) und Pan (0,25) der Spur.
        let mut p = song();
        p.tracks[0].inserts = std::array::from_fn(|_| Slot::Empty);
        p.tracks[0].clips.truncate(1);
        let out =
            render_track(&p, TrackId(0), SR, &timing(), (&[], None), source, &|_| {}).unwrap();
        let src = material();
        let gain = 10.0f32.powf(-3.0 / 20.0);
        let at = SR as usize / 2;
        assert!(
            out.left[..at].iter().all(|s| s.abs() < 1e-7),
            "vorher still"
        );
        for i in [0usize, 1, 2, 3, 100, 4_000, 50_000, 90_000] {
            let want_l = src.left()[i] * gain;
            let want_r = src.right()[i] * gain;
            assert!((out.left[at + i] - want_l).abs() < 1e-5, "links {i}");
            assert!((out.right[at + i] - want_r).abs() < 1e-5, "rechts {i}");
        }
    }

    #[test]
    fn the_tail_of_the_inserts_is_rendered_past_the_last_clip() {
        let mut p = song();
        p.tracks[0].clips.truncate(1);
        let ins = delay_and_eq();
        let out =
            render_track(&p, TrackId(0), SR, &timing(), (&ins, None), source, &|_| {}).unwrap();
        // Der Clip endet bei Tick 4800 (2,5 s). Das Echo (Rückkopplung 0,5) klingt danach aus.
        let end = 5 * SR as usize / 2;
        assert!(out.left.len() > end + 4_800, "Ausklang dabei");
        assert!(
            out.left[end + 2_400..end + 4_800]
                .iter()
                .any(|s| s.abs() > 1e-4),
            "Echo hinter dem Clip"
        );
        assert!(
            out.left.len() < end + MAX_TAIL_SECONDS * SR as usize,
            "nicht endlos"
        );
        let last = out.left.len() - 1;
        assert!(out.left[last].abs() < 1e-3 && out.right[last].abs() < 1e-3);
    }

    #[test]
    fn midi_clips_render_through_the_built_in_instrument() {
        let mut p = project(120.0);
        add_midi_clip(&mut p, 0, (960, 1_920, 0), &[(0, 960, 60, 100)]);
        let out = render_track(&p, TrackId(0), SR, &[], (&[], None), |_| None, &|_| {}).unwrap();
        assert!(out.left[..SR as usize / 2].iter().all(|s| s.abs() < 1e-7));
        assert!(out.left[SR as usize / 2..].iter().any(|s| s.abs() > 0.01));
    }

    #[test]
    fn progress_climbs_to_one_and_a_track_without_content_fails() {
        let p = song();
        let seen = std::cell::RefCell::new(Vec::new());
        let ins = delay_and_eq();
        render_track(&p, TrackId(0), SR, &timing(), (&ins, None), source, &|f| {
            seen.borrow_mut().push(f)
        })
        .unwrap();
        let seen = seen.into_inner();
        assert!(seen.len() > 10);
        assert!(seen.windows(2).all(|w| w[0] <= w[1]), "steigt");
        assert!(seen.iter().all(|f| (0.0..=1.0).contains(f)));
        assert!(*seen.last().unwrap() > 0.9);
        let empty = project(120.0);
        assert!(render_track(&empty, TrackId(0), SR, &[], (&[], None), |_| None, &|_| {}).is_err());
        assert!(
            render_track(&p, TrackId(42), SR, &timing(), (&[], None), source, &|_| {}).is_err()
        );
    }

    #[test]
    fn insert_settings_read_the_slots_and_reject_unknown_plugins() {
        let mut p = song();
        let resolve = |slot: usize, n: &str| match n {
            "Delay" => Some((InsertKind::Delay, vec![slot as f32])),
            "Chorus" => Some((InsertKind::Chorus, vec![slot as f32])),
            _ => None,
        };
        let ins = insert_settings(&p, TrackId(0), resolve).unwrap();
        assert_eq!(ins.len(), 2);
        assert_eq!((ins[0].slot, ins[0].kind), (0, InsertKind::Delay));
        assert_eq!(ins[1].values, vec![3.0]);
        p.tracks[0].inserts[5] = Slot::Plugin {
            name: "Surge".into(),
            bypass: true,
            external: None,
        };
        let err = insert_settings(&p, TrackId(0), resolve).unwrap_err();
        assert!(err.contains("Surge"));
        assert!(insert_settings(&p, TrackId(9), resolve).is_err());
    }
}

/// Die Tests mit der Oberfläche: Ersetzen im Plan und der ganze Weg bis zur Datei.
#[cfg(all(test, feature = "gui"))]
mod ui_tests {
    use super::*;
    use crate::plan_build::tests::{add_clip, project};
    use rustdaw_engine::{ClipAudio, Plan};
    use rustdaw_model::{Rgb, Tick, Track, TrackKind};
    use rustdaw_ui::song::freeze::{
        FreezeProgress, FreezeRequest, FrozenTrack, FrozenTracks, SlotValues, TrackFreezer, apply,
        frozen_file_name, track_hash,
    };
    use rustdaw_ui::song::publish::AssetSource;
    use rustdaw_ui::tune_melody::Leads;
    use std::path::PathBuf;
    use std::sync::Arc;

    const SR: u32 = 48_000;

    /// Zwei Spuren: die erste mit Fader, Pan, Send, Ausgang, Insert und zwei Clips.
    fn song() -> Project {
        let mut p = project(120.0);
        add_clip(&mut p, 0, 1, (0, 1_920, 0), 0.0);
        add_clip(&mut p, 0, 1, (3_840, 960, 0), -3.0);
        let bus = p.next_track_id();
        p.tracks
            .push(Track::new(bus, "bus", Rgb(1, 2, 3), TrackKind::Bus));
        let t = &mut p.tracks[0];
        t.volume_db = -4.5;
        t.pan = -0.3;
        t.solo = true;
        t.output = Some(bus);
        t.sends[0].target = Some(bus);
        t.sends[0].level_db = -9.0;
        t.inserts[2] = Slot::Plugin {
            name: "Reverb".into(),
            bypass: false,
            external: None,
        };
        p
    }

    fn frozen_of(p: &Project) -> FrozenTracks {
        let mut f = FrozenTracks::new();
        f.insert(
            TrackId(0),
            FrozenTrack {
                path: PathBuf::from("/x/f.wav"),
                hash: track_hash(p, TrackId(0), &Leads::default()).unwrap(),
                bpm: 120.0,
                frames: 3 * SR as u64,
                sample_rate: SR,
            },
        );
        f
    }

    fn source(asset: AssetId) -> Option<Source> {
        let frames = 3 * SR as usize;
        let audio = Arc::new(ClipAudio::new(vec![0.1; frames], vec![0.2; frames]));
        // Dieselbe Quelle für das Original und die eingefrorene Datei.
        matches!(asset.0, 1 | 3).then(|| Source::Memory(audio))
    }

    fn timings() -> Vec<AssetTiming> {
        [1, 3]
            .into_iter()
            .map(|id| AssetTiming {
                id: AssetId(id),
                duration_seconds: 3.0,
                nominal_ticks: Tick(6 * 960),
            })
            .collect()
    }

    fn sources() -> Vec<AssetSource> {
        timings()
            .iter()
            .map(|t| AssetSource {
                id: t.id,
                path: PathBuf::from(format!("/x/{}.wav", t.id.0)),
                duration_seconds: t.duration_seconds,
                nominal_ticks: t.nominal_ticks,
            })
            .collect()
    }

    fn frozen_plan(p: &Project, frozen: &FrozenTracks) -> (Project, Plan) {
        let mut q = p.clone();
        let mut assets = vec![sources()[0].clone()];
        apply(&mut q, &mut assets, frozen, &frozen.frozen_ids(p, 120.0));
        let mut timing = timings();
        for a in &assets {
            if a.id.0 > 3 {
                timing.push(AssetTiming {
                    id: a.id,
                    duration_seconds: a.duration_seconds,
                    nominal_ticks: a.nominal_ticks,
                });
            }
        }
        let frozen_asset = assets.last().unwrap().id;
        let plan = build_plan(1, SR, &q, &timing, |a| {
            if a == frozen_asset {
                let frames = 3 * SR as usize;
                Some(Source::Memory(Arc::new(ClipAudio::new(
                    vec![0.3; frames],
                    vec![0.3; frames],
                ))))
            } else {
                source(a)
            }
        });
        (q, plan)
    }

    #[test]
    fn a_frozen_track_plans_one_region_and_no_inserts() {
        let p = song();
        let live = build_plan(1, SR, &p, &timings(), source);
        assert_eq!(live.regions.len(), 2);
        let (q, plan) = frozen_plan(&p, &frozen_of(&p));
        assert_eq!(plan.regions.len(), 1, "ein Bereich statt zwei");
        assert_eq!(plan.regions[0].track, 0);
        assert_eq!(plan.regions[0].start_sample, 0);
        assert!(plan.tracks.iter().all(|t| t.inserts.is_none()));
        assert!(q.tracks[0].inserts.iter().all(|s| *s == Slot::Empty));
        // Fader, Pan, Solo und Ausgang kommen unverändert in den Plan.
        assert_eq!(plan.tracks, live.tracks);
        // Die Sends der Spur bleiben im Modell, sie hängen am eingefrorenen Signal.
        assert_eq!(q.tracks[0].sends, p.tracks[0].sends);
        assert_eq!(plan.tracks[0].output, Some(1));
    }

    #[test]
    fn unfreezing_restores_the_live_plan() {
        let p = song();
        let mut frozen = frozen_of(&p);
        let (_, during) = frozen_plan(&p, &frozen);
        assert_eq!(during.regions.len(), 1);
        frozen.remove(TrackId(0));
        let (q, after) = frozen_plan(&p, &frozen);
        let live = build_plan(1, SR, &p, &timings(), source);
        assert_eq!(q, p);
        assert_eq!(after.regions.len(), live.regions.len());
        let spans = |plan: &Plan| {
            plan.regions
                .iter()
                .map(|r| (r.start_sample, r.len_samples, r.gain, r.track))
                .collect::<Vec<_>>()
        };
        assert_eq!(spans(&after), spans(&live));
        assert_eq!(after.tracks, live.tracks);
        assert_eq!(after.song_end, live.song_end);
    }

    #[test]
    fn an_edited_track_plays_live_again_until_the_edit_is_undone() {
        let p = song();
        let frozen = frozen_of(&p);
        let mut edited = p.clone();
        edited.tracks[0].clips[0].length = Tick(1_000);
        let (_, stale) = frozen_plan(&edited, &frozen);
        assert_eq!(stale.regions.len(), 2, "die Bearbeitung läuft live");
        let (_, undone) = frozen_plan(&p, &frozen);
        assert_eq!(undone.regions.len(), 1, "Undo friert wieder ein");
    }

    /// Schreibt eine kurze Stereo WAV Datei.
    fn write_fixture(path: &std::path::Path, frames: u32) {
        let spec = hound::WavSpec {
            channels: 2,
            sample_rate: SR,
            bits_per_sample: 32,
            sample_format: hound::SampleFormat::Float,
        };
        let mut w = hound::WavWriter::create(path, spec).unwrap();
        for i in 0..frames {
            let s = (i as f32 * 0.05).sin() * 0.5;
            w.write_sample(s).unwrap();
            w.write_sample(-s).unwrap();
        }
        w.finalize().unwrap();
    }

    #[test]
    fn the_file_freezer_writes_a_float_wav_and_reports_progress() {
        let dir = std::env::temp_dir().join(format!("arpeo-freeze-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let wav = dir.join("in.wav");
        write_fixture(&wav, SR);
        let mut p = project(120.0);
        add_clip(&mut p, 0, 1, (0, 1_920, 0), 0.0);
        p.tracks[0].inserts[0] = Slot::Plugin {
            name: "Delay".into(),
            bypass: false,
            external: None,
        };
        let request = FreezeRequest {
            project: Arc::new(p.clone()),
            assets: vec![AssetSource {
                id: AssetId(1),
                path: wav,
                duration_seconds: 1.0,
                nominal_ticks: Tick(1_920),
            }],
            track: TrackId(0),
            params: vec![SlotValues {
                slot: 0,
                kind: rustdaw_ui::fx_params::FxKind::Delay,
                values: vec![100.0, 0.3, 0.5, 0.0, 8_000.0],
            }],
            file_name: frozen_file_name(TrackId(0), 7),
        };
        let progress = FreezeProgress::new();
        let freezer = FileFreezer::new(dir.join("frozen"));
        let file = freezer.freeze(&request, &progress).expect("eingefroren");
        assert_eq!(
            file.path,
            dir.join("frozen").join("spur-0-0000000000000007.wav")
        );
        assert!(progress.get() >= 1.0 - 1e-6);
        let reader = hound::WavReader::open(&file.path).unwrap();
        let spec = reader.spec();
        assert_eq!(spec.sample_format, hound::SampleFormat::Float);
        assert_eq!(spec.bits_per_sample, 32);
        assert_eq!(spec.channels, 2);
        assert_eq!(u64::from(reader.duration()), file.frames);
        // Eine Sekunde Clip, dazu der Ausklang des Echos.
        assert!(file.frames > u64::from(file.sample_rate), "Ausklang dabei");
        // Ein Plugin ohne eingebauten Effekt lässt sich nicht einfrieren.
        let mut q = p.clone();
        q.tracks[0].inserts[1] = Slot::Plugin {
            name: "Surge XT".into(),
            bypass: false,
            external: None,
        };
        let bad = FreezeRequest {
            project: Arc::new(q),
            ..request
        };
        let err = freezer.freeze(&bad, &FreezeProgress::new()).unwrap_err();
        assert!(err.contains("Surge XT"), "{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn the_frozen_dir_follows_xdg_then_home() {
        use std::ffi::OsStr;
        assert_eq!(
            frozen_dir(Some(OsStr::new("/data")), Some(OsStr::new("/home/u"))),
            Some(PathBuf::from("/data/arpeo/frozen"))
        );
        assert_eq!(
            frozen_dir(None, Some(OsStr::new("/home/u"))),
            Some(PathBuf::from("/home/u/.local/share/arpeo/frozen"))
        );
        assert_eq!(frozen_dir(Some(OsStr::new("rel")), None), None);
    }
}
