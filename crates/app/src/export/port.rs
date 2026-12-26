//! Die Anbindung an die Oberfläche: lädt alle Dateien des Songs in den Speicher, rendert Mix und
//! Stems in eigenen Engines und schreibt sie (ADR 0054).

use std::ffi::OsString;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustdaw_io::{AudioBuffer, FlacDepth, WavFormat, WriteOptions, write_flac, write_wav_with};
use rustdaw_model::{ClipContent, Project, Slot};
use rustdaw_ui::fx_params::FxKind;
use rustdaw_ui::fx_values::defaults;
use rustdaw_ui::song::export::{
    ExportDepth, ExportFormat, ExportProgress, ExportRange, ExportRequest, ExportSettings,
    Exporter, SAMPLE_RATES, StemChoice, StemState, export_blockers,
};
use rustdaw_ui::song::freeze::SlotValues;

use super::files::{Parts, sanitize_name};
use super::mp3::Encoder;
use super::render::{ExportJob, Length, Stem, StemInfo, render, span, stem_infos};
use crate::clip_loader::{ClipLoader, DEFAULT_WORKERS, LoadState};
use crate::freeze::InsertSetting;
use crate::insert_model::insert_kind;
use crate::plan_build::AssetTiming;
use crate::plugin_rack::{NamedPlugin, PluginRack, REFRESH};
use crate::project_dirs::{self, CurrentProject, timestamp_name};
use crate::stretch_file::engine_rate;

/// So lange wartet der Export höchstens auf das Laden der Dateien.
const LOAD_TIMEOUT: Duration = Duration::from_secs(600);
/// So oft schaut das Warten nach einem Abbruch.
const LOAD_POLL: Duration = Duration::from_millis(50);
/// Anteil des Fortschritts, den das Laden bekommt.
const LOAD_SHARE: f32 = 0.05;
/// Anteil je Datei, den das Packen als MP3 bekommt.
const MP3_SHARE: f32 = 0.2;
/// Dasselbe für das Ablegen und Schreiben ohne MP3.
const COPY_SHARE: f32 = 0.05;
/// Ab diesem Betrag übersteuert ein Stem. Etwas über 1, sonst senkte schon der Rundungsfehler
/// eines Clips mit 0 dBFS alles ab.
const OVER: f32 = 1.0001;
/// So laut ist die lauteste Spitze danach, in dB.
const STEM_CEILING_DB: f32 = -0.1;
/// Was fehlt, wenn es kein Programm für MP3 gibt.
const NO_MP3: &str = "MP3 braucht das Paket lame: sudo pacman -S lame";
/// Längste Grundnamen und Spurnamen in Bytes.
const NAME_BYTES: usize = 120;
const TRACK_BYTES: usize = 80;

/// Export der Oberfläche.
#[derive(Clone)]
pub struct FileExporter {
    /// Das laufende Projekt, sein Ordner wechselt mit Speichern und Öffnen.
    current: CurrentProject,
    /// Vorschlag für den Zielordner, solange das Projekt keinen Ordner hat.
    fallback: Option<PathBuf>,
    /// Die Plugins des Projekts.
    rack: Option<Arc<PluginRack>>,
    /// Ordner der Programme, `None` für die des Systems (`PATH`).
    programs: Option<OsString>,
}

impl FileExporter {
    /// Exportiert auch die Plugins in `rack`.
    pub fn with_rack(mut self, rack: Arc<PluginRack>) -> Self {
        self.rack = Some(rack);
        self
    }

    /// Sucht das Programm für MP3 in den Ordnern `path` statt in `PATH`.
    pub fn with_programs(mut self, path: OsString) -> Self {
        self.programs = Some(path);
        self
    }

    fn mp3_encoder(&self) -> Option<Encoder> {
        let path = self.programs.clone().or_else(|| std::env::var_os("PATH"))?;
        Encoder::find(&path)
    }

    /// Export mit dem Zielordner `dir` als Vorschlag.
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self::following(CurrentProject::default(), dir)
    }

    /// Export in den Ordner des Projekts `current`, ohne Ordner nach `fallback`.
    pub fn following(current: CurrentProject, fallback: Option<PathBuf>) -> Self {
        Self {
            current,
            fallback,
            rack: None,
            programs: None,
        }
    }

    /// `Bounced Files` des laufenden Projekts (ADR 0051), ohne Ordner
    /// `~/.local/share/arpeo/bounced`.
    pub fn for_user() -> Self {
        let fallback = std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|h| h.is_absolute())
            .map(|h| h.join(".local/share/arpeo/bounced"));
        Self::following(project_dirs::current().clone(), fallback)
    }
}

impl Exporter for FileExporter {
    fn default_dir(&self) -> Option<PathBuf> {
        self.current
            .dirs()
            .map(|d| d.bounced_files())
            .or_else(|| self.fallback.clone())
    }

    fn default_rate(&self) -> u32 {
        engine_rate()
            .filter(|r| SAMPLE_RATES.contains(r))
            .unwrap_or(SAMPLE_RATES[1])
    }

    fn default_name(&self, project: &str) -> String {
        let secs = std::time::SystemTime::now()
            .duration_since(std::time::SystemTime::UNIX_EPOCH)
            .map_or(0, |d| d.as_secs());
        // Nur das Datum, die Uhrzeit braucht es nicht: gleiche Namen bekommen eine Nummer.
        let date = timestamp_name(secs);
        let date = date.split('_').next().unwrap_or_default();
        format!("{} {date}", sanitize_name(project, NAME_BYTES))
    }

    fn missing(&self, format: ExportFormat) -> Option<String> {
        let missing = format == ExportFormat::Mp3 && self.mp3_encoder().is_none();
        missing.then(|| NO_MP3.to_owned())
    }

    fn stem_choices(&self, request: &ExportRequest) -> Vec<StemChoice> {
        let timings = timings(request);
        // Für die Auswahl zählt nur, was wohin läuft, nicht wie es klingt.
        stem_choices(&ExportJob {
            project: &request.project,
            assets: &timings,
            sample_rate: request.settings.rate(),
            inserts: &[],
            master_inserts: &[],
            master_gain: 1.0,
            rack: None,
        })
    }

    fn export(
        &self,
        request: &ExportRequest,
        progress: &ExportProgress,
    ) -> Result<Vec<PathBuf>, String> {
        let settings = &request.settings;
        let project = &*request.project;
        // Die gewählte Rate selbst: `rate()` weicht für MP3 auf eine kleinere aus.
        if !SAMPLE_RATES.contains(&settings.sample_rate) {
            return Err(format!(
                "Abtastrate {} wird nicht angeboten",
                settings.sample_rate
            ));
        }
        let rate = settings.rate();
        let depths = settings.format.depths();
        if !depths.is_empty() && !depths.contains(&settings.depth) {
            return Err(format!(
                "{} kann {} nicht",
                settings.format.label(),
                settings.depth.label()
            ));
        }
        let blockers = export_blockers(project, settings.range);
        if !blockers.is_empty() {
            return Err(blockers.join(", "));
        }
        // Vor dem Rendern: fehlt das Programm, soll niemand darauf warten.
        let mp3 = match settings.format {
            ExportFormat::Mp3 => Some(self.mp3_encoder().ok_or(NO_MP3)?),
            ExportFormat::Wav | ExportFormat::Flac => None,
        };
        let check = || match progress.is_cancelled() {
            true => Err("Abgebrochen".to_owned()),
            false => Ok(()),
        };
        check()?;
        if let Some(rack) = &self.rack {
            rack.refresh(REFRESH);
        }

        // Gedehnte Dateien darf bis zum Ende kein Aufräumen löschen.
        let _held = crate::stretch_refs::hold(request.assets.iter().map(|a| a.path.clone()));
        let loader = load(request, progress)?;
        let timings = timings(request);
        let inserts: Vec<_> = project
            .tracks
            .iter()
            .map(|t| {
                let knobs = request
                    .params
                    .iter()
                    .filter(|(id, _)| *id == t.id)
                    .map(|(_, v)| v);
                (t.id, settings_of(&t.inserts, knobs))
            })
            .collect();
        let master_inserts = settings_of(&project.master_inserts, request.master_params.iter());
        let job = ExportJob {
            project,
            assets: &timings,
            sample_rate: rate,
            inserts: &inserts,
            master_inserts: &master_inserts,
            master_gain: request.master_gain,
            rack: self.rack.as_deref(),
        };
        let mut audio = |a| loader.source(a);
        let range = span(&job, settings.range == ExportRange::Loop).map_err(|e| e.to_string())?;
        let items = items(&job, settings)?;
        let body = usize::try_from(range.1 - range.0).map_err(|e| e.to_string())?;
        // 32 Bit Fließkomma trägt alles über 0 dBFS, die anderen Formate schnitten es ab.
        let float = settings.format == ExportFormat::Wav && settings.depth == ExportDepth::Float32;
        let levels = settings.content.stems() && !float;
        // Jede Datei klingt anders lang aus, gleich lang sollen trotzdem alle sein, und
        // übersteuert ein Stem, werden alle leiser. Dann wartet jede fertige auf der Platte, bis
        // die längste und die lauteste bekannt sind.
        let waits = levels || settings.tail && items.len() > 1;
        // So viel vom Balken bekommt das Schreiben. Das Packen als MP3 dauert spürbar.
        let writing = match (&mp3, waits) {
            (Some(_), _) => MP3_SHARE,
            (None, true) => COPY_SHARE,
            (None, false) => 0.0,
        };
        let count = items.len() as f32;
        // `at` zählt in Dateien, erst alles Rendern, dann alles Schreiben oder je Datei beides.
        let report = |at: f32| {
            progress.set(LOAD_SHARE + (0.99 - LOAD_SHARE) * at / count);
            !progress.is_cancelled()
        };
        let rendered = |k: usize, f: f32| {
            let share = f * (1.0 - writing);
            report(if waits {
                k as f32 * (1.0 - writing) + share
            } else {
                k as f32 + share
            })
        };
        let written = |k: usize, f: f32| {
            let share = f * writing;
            report(if waits {
                count * (1.0 - writing) + k as f32 * writing + share
            } else {
                k as f32 + (1.0 - writing) + share
            })
        };
        let write = |part: &Path, buffer: &AudioBuffer, k: usize| match &mp3 {
            None => write(part, buffer, settings, k as u64),
            Some(encoder) => {
                let kbit = settings.bitrate.kbit();
                encoder.encode(buffer, kbit, part, &|f| written(k, f))
            }
        };

        let failed = |e: std::io::Error| folder_error(&settings.dir, &e);
        let ext = settings.format.extension();
        let mut parts = Parts::new(&settings.dir, ext).map_err(failed)?;
        let part_of = |parts: &mut Parts, item: &Item| match &item.stem {
            None => Ok(parts.add_mix()),
            Some((_, name)) => parts.add_stem(name).map_err(failed),
        };
        let length = if settings.tail {
            Length::Tail
        } else {
            Length::Exact(body)
        };
        let mut longest = 0;
        let mut loudest = 0.0f32;
        let mut lowered = 0.0;
        for (k, item) in items.iter().enumerate() {
            check()?;
            progress.set_step(item.step.clone());
            let stem = item.stem.as_ref().map(|(stem, _)| *stem);
            let buffer = render(&job, stem, range, length, &mut audio, &|f| rendered(k, f))
                .map_err(|e| match stem {
                    Some(_) => format!("{}: {e}", item.step),
                    None => e.to_string(),
                });
            // Ein Abbruch bleibt ein Abbruch.
            check()?;
            let buffer = buffer?;
            if waits {
                longest = longest.max(buffer.left.len());
                if stem.is_some() {
                    loudest = loudest.max(peak(&buffer));
                }
                let path = parts.spool(k).map_err(failed)?;
                put_aside(&path, &buffer).map_err(failed)?;
            } else {
                write(&part_of(&mut parts, item)?, &buffer, k)?;
            }
        }
        if waits {
            let lower = if levels { headroom(loudest) } else { 1.0 };
            if lower < 1.0 {
                lowered = -20.0 * lower.log10();
            }
            for (k, item) in items.iter().enumerate() {
                check()?;
                progress.set_step(format!("{} wird geschrieben", item.step));
                let path = parts.spool(k).map_err(failed)?;
                let gain = if item.stem.is_some() { lower } else { 1.0 };
                let buffer = take_back(&path, rate, longest, gain).map_err(failed)?;
                write(&part_of(&mut parts, item)?, &buffer, k)?;
                written(k, 1.0);
            }
        }
        check()?;
        let named = ExportSettings {
            name: sanitize_name(&settings.name, NAME_BYTES),
            ..settings.clone()
        };
        let paths = parts
            .publish(&named.file_stem(), &named.stem_folder())
            .map_err(failed)?;
        progress.set_stems_lowered(lowered);
        progress.set(1.0);
        Ok(paths)
    }
}

/// Dauer und Ticks der Dateien.
fn timings(request: &ExportRequest) -> Vec<AssetTiming> {
    let assets = request.assets.iter();
    assets
        .map(|a| AssetTiming {
            id: a.id,
            duration_seconds: a.duration_seconds,
            nominal_ticks: a.nominal_ticks,
        })
        .collect()
}

/// Eine Datei, die entsteht.
struct Item {
    /// Das Signal der Spur und der Dateiname ohne Endung, `None` für den Song.
    stem: Option<(Stem, String)>,
    /// Was im Fenster steht, solange sie entsteht.
    step: String,
}

/// Alle Dateien in ihrer Reihenfolge, der Song zuerst. Die Stems zählen nach der Reihenfolge der
/// Spuren, gleiche Namen unterscheidet damit die Nummer.
fn items(job: &ExportJob, settings: &ExportSettings) -> Result<Vec<Item>, String> {
    let mut items = Vec::new();
    if settings.content.song() {
        items.push(Item {
            stem: None,
            step: "Song".to_owned(),
        });
    }
    if !settings.content.stems() {
        return Ok(items);
    }
    let choices = stem_choices(job);
    let chosen: Vec<(usize, &StemChoice)> = choices
        .iter()
        .enumerate()
        .filter(|(_, c)| settings.stem_tracks.contains(&c.track) && c.possible(settings.dry))
        .collect();
    if chosen.is_empty() {
        return Err("Keine Spur für die Stems gewählt".to_owned());
    }
    let count = chosen.len();
    let digits = count.to_string().len().max(2);
    for (k, (track, choice)) in chosen.into_iter().enumerate() {
        let number = k + 1;
        let name = sanitize_name(&choice.name, TRACK_BYTES);
        let stem = Stem {
            track,
            dry: settings.dry,
        };
        items.push(Item {
            stem: Some((stem, format!("{number:0digits$} {name}"))),
            step: format!("Stem {number} von {count}: {}", choice.name),
        });
    }
    Ok(items)
}

/// Alle Spuren mit dem, was die Auswahl im Fenster zeigt.
fn stem_choices(job: &ExportJob) -> Vec<StemChoice> {
    let tracks = job.project.tracks.iter().zip(stem_infos(job));
    tracks
        .map(|(track, info)| StemChoice {
            track: track.id,
            name: track.name.clone(),
            state: match info {
                StemInfo { content: false, .. } => StemState::Empty,
                StemInfo { audible: true, .. } => StemState::Heard,
                _ if track.mute => StemState::Muted,
                _ => StemState::NotSolo,
            },
            own: info.own,
            frozen: false,
            in_song: info.in_song,
            in_loop: info.in_loop,
        })
        .collect()
}

/// Der größte Betrag im Puffer. Was keine Zahl ist, zählt nicht.
fn peak(buffer: &AudioBuffer) -> f32 {
    let samples = buffer.left.iter().chain(&buffer.right);
    let finite = samples.map(|s| s.abs()).filter(|s| s.is_finite());
    finite.fold(0.0, f32::max)
}

/// Der Faktor, mit dem die Spitze `loudest` nicht übersteuert, 1 wenn sie es nicht tut.
fn headroom(loudest: f32) -> f32 {
    if loudest > OVER {
        10f32.powf(STEM_CEILING_DB / 20.0) / loudest
    } else {
        1.0
    }
}

/// Legt einen fertigen Puffer als rohe Samples ab, erst links, dann rechts.
fn put_aside(path: &Path, buffer: &AudioBuffer) -> std::io::Result<()> {
    let mut out = std::io::BufWriter::new(std::fs::File::create(path)?);
    for sample in buffer.left.iter().chain(&buffer.right) {
        out.write_all(&sample.to_le_bytes())?;
    }
    out.flush()
}

/// Holt ihn mal `gain` zurück, hinten mit Stille auf `frames` Frames verlängert, und löscht die
/// Ablage.
fn take_back(path: &Path, rate: u32, frames: usize, gain: f32) -> std::io::Result<AudioBuffer> {
    let raw = std::fs::read(path)?;
    std::fs::remove_file(path)?;
    let (left, right) = raw.split_at(raw.len() / 2);
    let side = |bytes: &[u8]| {
        let samples = bytes.as_chunks::<4>().0.iter();
        let mut side: Vec<f32> = samples.map(|b| f32::from_le_bytes(*b) * gain).collect();
        side.resize(frames, 0.0);
        side
    };
    Ok(AudioBuffer {
        sample_rate: rate,
        left: side(left),
        right: side(right),
    })
}

fn folder_error(dir: &Path, e: &std::io::Error) -> String {
    format!("{} nicht beschreibbar: {e}", dir.display())
}

/// Alle Dateien der Audio Clips ganz im Speicher, auf die Rate des Exports. Ein Strom braucht
/// den Lese Thread und hat beim schnellen Rendern Lücken.
fn load(request: &ExportRequest, progress: &ExportProgress) -> Result<ClipLoader, String> {
    let mut loader =
        ClipLoader::new(request.settings.rate(), DEFAULT_WORKERS).map_err(|e| e.to_string())?;
    loader.set_stream_threshold(f64::INFINITY);
    for asset in used_assets(&request.project) {
        // Ohne Datei bleibt der Clip still, wie live.
        if let Some(source) = request.assets.iter().find(|a| a.id == asset) {
            loader.request(asset, &source.path);
        }
    }
    let begin = Instant::now();
    loop {
        if progress.is_cancelled() {
            return Err("Abgebrochen".to_owned());
        }
        loader.wait_idle(LOAD_POLL);
        let mut waiting = false;
        for (asset, state) in loader.states() {
            match state {
                LoadState::Failed(why) => {
                    let path = request
                        .assets
                        .iter()
                        .find(|a| a.id == asset)
                        .map(|a| a.path.display().to_string())
                        .unwrap_or_default();
                    return Err(format!("Datei {path} nicht lesbar: {why}"));
                }
                s if !s.is_ready() => waiting = true,
                _ => {}
            }
        }
        if !waiting {
            return Ok(loader);
        }
        if begin.elapsed() > LOAD_TIMEOUT {
            return Err("Dateien laden zu lange".to_owned());
        }
    }
}

fn used_assets(project: &Project) -> std::collections::BTreeSet<rustdaw_model::AssetId> {
    project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .filter_map(|c| match c.content {
            ClipContent::Audio { asset, .. } => Some(asset),
            ClipContent::Midi { .. } => None,
        })
        .collect()
}

/// Die belegten Plätze mit den Reglerwerten der Oberfläche. Plätze mit unbekanntem
/// Namen bleiben leer wie live, nicht umgangene hat [`export_blockers`] schon abgelehnt.
fn settings_of<'a>(
    slots: &[Slot],
    knobs: impl Iterator<Item = &'a SlotValues> + Clone,
) -> Vec<InsertSetting> {
    slots
        .iter()
        .enumerate()
        .filter_map(|(slot, s)| {
            let Slot::Plugin { name, bypass, .. } = s else {
                return None;
            };
            if let Some(plugin) = NamedPlugin::of(s) {
                return Some(plugin.setting(slot, *bypass));
            }
            let kind = FxKind::from_name(name)?;
            let values = knobs
                .clone()
                .find(|v| v.slot == slot && v.kind == kind)
                .map_or_else(|| defaults(kind), |v| v.values.clone());
            Some(InsertSetting {
                slot,
                kind: insert_kind(kind),
                bypass: *bypass,
                values,
                plugin: None,
            })
        })
        .collect()
}

fn write(
    path: &Path,
    buffer: &AudioBuffer,
    settings: &ExportSettings,
    seed: u64,
) -> Result<(), String> {
    let base = WriteOptions::default();
    // Jede Datei bekommt eigenes Rauschen, sonst addierte es sich beim Summieren der Stems.
    let options = WriteOptions {
        dither: settings.dither && settings.depth == ExportDepth::Pcm16,
        seed: base.seed.wrapping_add(seed),
    };
    let wav = |format| write_wav_with(path, buffer, format, &options);
    let flac = |depth| write_flac(path, buffer, depth, &options);
    match (settings.format, settings.depth) {
        (ExportFormat::Wav, ExportDepth::Pcm16) => wav(WavFormat::Pcm16),
        (ExportFormat::Wav, ExportDepth::Pcm24) => wav(WavFormat::Pcm24),
        (ExportFormat::Wav, ExportDepth::Float32) => wav(WavFormat::Float32),
        (ExportFormat::Flac, ExportDepth::Pcm16) => flac(FlacDepth::Bits16),
        (ExportFormat::Flac, ExportDepth::Pcm24) => flac(FlacDepth::Bits24),
        // Das schreibt ein Programm, siehe `super::mp3`.
        (ExportFormat::Mp3, _) => return Err(NO_MP3.to_owned()),
        // Oben schon abgelehnt.
        (ExportFormat::Flac, ExportDepth::Float32) => {
            return Err("FLAC kennt kein 32 Bit Fließkomma".to_owned());
        }
    }
    .map_err(|e| e.to_string())
}

#[cfg(test)]
#[path = "port_tests.rs"]
mod tests;
