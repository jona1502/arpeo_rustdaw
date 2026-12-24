//! Die Anbindung an die Oberfläche: lädt alle Dateien des Songs in den Speicher, rendert Mix und
//! Stems in eigenen Engines und schreibt sie (ADR 0054).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rustdaw_analysis::{LiveLoudness, LiveReading};
use rustdaw_io::{FlacDepth, WavFormat, WriteOptions, write_flac, write_wav_with};
use rustdaw_model::{ClipContent, Project, Slot, TrackId};
use rustdaw_ui::fx_params::FxKind;
use rustdaw_ui::fx_values::defaults;
use rustdaw_ui::loudness::SongLoudness;
use rustdaw_ui::song::export::{
    ExportDepth, ExportFormat, ExportProgress, ExportRange, ExportRequest, ExportSettings,
    Exporter, SAMPLE_RATES, export_blockers,
};
use rustdaw_ui::song::freeze::SlotValues;

use super::files::{Parts, sanitize_name};
use super::render::{ExportJob, Length, render, span, stem_tracks};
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
/// Bis hierhin geht der Fortschritt beim Messen des Songs für das Rendern.
const RENDER_SHARE: f32 = 0.9;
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
}

impl FileExporter {
    /// Exportiert auch die Plugins in `rack`.
    pub fn with_rack(mut self, rack: Arc<PluginRack>) -> Self {
        self.rack = Some(rack);
        self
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

    fn export(
        &self,
        request: &ExportRequest,
        progress: &ExportProgress,
    ) -> Result<Vec<PathBuf>, String> {
        let settings = &request.settings;
        let project = &*request.project;
        let rate = settings.sample_rate;
        if !SAMPLE_RATES.contains(&rate) {
            return Err(format!("Abtastrate {rate} wird nicht angeboten"));
        }
        if !settings.format.depths().contains(&settings.depth) {
            return Err(format!(
                "{} kann {} nicht",
                settings.format.label(),
                settings.depth.label()
            ));
        }
        let ready = self.prepare(request, progress)?;
        let job = ready.job(request, self.rack.as_deref());
        let check = || match progress.is_cancelled() {
            true => Err("Abgebrochen".to_owned()),
            false => Ok(()),
        };
        let mut audio = |a| ready.loader.source(a);
        let range = span(&job, settings.range == ExportRange::Loop).map_err(|e| e.to_string())?;
        let stems = if settings.stems {
            stem_tracks(&job, range, &mut audio)
        } else {
            Vec::new()
        };
        let files = (1 + stems.len()) as f32;
        let body = usize::try_from(range.1 - range.0).map_err(|e| e.to_string())?;
        let report = |done: usize, f: f32| {
            progress.set(LOAD_SHARE + (0.99 - LOAD_SHARE) * (done as f32 + f) / files);
            !progress.is_cancelled()
        };

        let length = if settings.tail {
            Length::Tail
        } else {
            Length::Exact(body)
        };
        let mix = render(&job, None, range, length, &mut audio, &|f| report(0, f))
            .map_err(|e| e.to_string())?;
        let mut parts = Parts::new(&settings.dir).map_err(|e| folder_error(&settings.dir, &e))?;
        write(&parts.add(""), &mix, settings, 0)?;
        let frames = mix.left.len();
        drop(mix);
        for (k, &track) in stems.iter().enumerate() {
            check()?;
            let buffer = render(
                &job,
                Some(track),
                range,
                Length::Exact(frames),
                &mut audio,
                &|f| report(k + 1, f),
            )
            .map_err(|e| e.to_string())?;
            let name = project.tracks.get(track).map_or("", |t| t.name.as_str());
            let tail = format!(" - {:02} {}", track + 1, sanitize_name(name, TRACK_BYTES));
            write(&parts.add(&tail), &buffer, settings, k as u64 + 1)?;
        }
        check()?;
        let base = ExportSettings {
            name: sanitize_name(&settings.name, NAME_BYTES),
            ..settings.clone()
        }
        .file_stem();
        let paths = parts
            .publish(&base, settings.format.extension())
            .map_err(|e| folder_error(&settings.dir, &e))?;
        progress.set(1.0);
        Ok(paths)
    }

    fn measure(
        &self,
        request: &ExportRequest,
        progress: &ExportProgress,
    ) -> Result<SongLoudness, String> {
        let ready = self.prepare(request, progress)?;
        let job = ready.job(request, self.rack.as_deref());
        let mut audio = |a| ready.loader.source(a);
        let range = span(&job, false).map_err(|e| e.to_string())?;
        let report = |from: f32, to: f32, f: f32| {
            progress.set(from + (to - from) * f);
            !progress.is_cancelled()
        };
        let mix = render(&job, None, range, Length::Tail, &mut audio, &|f| {
            report(LOAD_SHARE, RENDER_SHARE, f)
        })
        .map_err(|e| e.to_string())?;
        let measured = measure_buffer(&mix, &|f| report(RENDER_SHARE, 1.0, f))?;
        let place = measured.peak_frame.map(|frame| {
            let seconds = (range.0 + frame) as f64 / f64::from(job.sample_rate);
            request.project.tempo_map.seconds_to_tick(seconds)
        });
        let finite = |v: f64| v.is_finite().then_some(v as f32);
        Ok(SongLoudness {
            integrated: finite(measured.reading.integrated_lufs),
            true_peak: finite(measured.reading.true_peak_dbtp),
            peak_tick: place,
        })
    }
}

/// Alles, was Export und Messung vor dem Rendern brauchen.
struct Prepared {
    loader: ClipLoader,
    timings: Vec<AssetTiming>,
    inserts: Vec<(TrackId, Vec<InsertSetting>)>,
    master_inserts: Vec<InsertSetting>,
    /// Gedehnte Dateien darf bis zum Ende kein Aufräumen löschen.
    _held: crate::stretch_refs::Hold,
}

impl Prepared {
    fn job<'a>(
        &'a self,
        request: &'a ExportRequest,
        rack: Option<&'a PluginRack>,
    ) -> ExportJob<'a> {
        ExportJob {
            project: &request.project,
            assets: &self.timings,
            sample_rate: request.settings.sample_rate,
            inserts: &self.inserts,
            master_inserts: &self.master_inserts,
            master_gain: request.master_gain,
            rack,
        }
    }
}

impl FileExporter {
    /// Prüft den Auftrag, lädt alle Dateien und sammelt die Reglerwerte.
    fn prepare(
        &self,
        request: &ExportRequest,
        progress: &ExportProgress,
    ) -> Result<Prepared, String> {
        let project = &*request.project;
        let blockers = export_blockers(project, request.settings.range);
        if !blockers.is_empty() {
            return Err(blockers.join(", "));
        }
        if progress.is_cancelled() {
            return Err("Abgebrochen".to_owned());
        }
        if let Some(rack) = &self.rack {
            rack.refresh(REFRESH);
        }
        let held = crate::stretch_refs::hold(request.assets.iter().map(|a| a.path.clone()));
        let loader = load(request, progress)?;
        let timings = request.assets.iter().map(|a| AssetTiming {
            id: a.id,
            duration_seconds: a.duration_seconds,
            nominal_ticks: a.nominal_ticks,
        });
        let inserts = project.tracks.iter().map(|t| {
            let knobs = request.params.iter().filter(|(id, _)| *id == t.id);
            (t.id, settings_of(&t.inserts, knobs.map(|(_, v)| v)))
        });
        Ok(Prepared {
            loader,
            timings: timings.collect(),
            inserts: inserts.collect(),
            master_inserts: settings_of(&project.master_inserts, request.master_params.iter()),
            _held: held,
        })
    }
}

/// Messwerte eines fertigen Mix und das Frame, in dessen Nähe die größte Spitze liegt.
struct Measured {
    reading: LiveReading,
    peak_frame: Option<u64>,
}

/// Misst `mix` mit derselben Messung wie live. `progress` wie bei [`render`].
fn measure_buffer(
    mix: &rustdaw_io::AudioBuffer,
    progress: &dyn Fn(f32) -> bool,
) -> Result<Measured, String> {
    /// Frames je Stück, dazwischen Fortschritt und Abbruch.
    const PIECE: usize = 1 << 14;
    let mut meter = LiveLoudness::new(mix.sample_rate).ok_or("Abtastrate nicht messbar")?;
    let mut top = f64::NEG_INFINITY;
    let mut peak_frame = None;
    let mut frames = Vec::with_capacity(2 * PIECE);
    let mut done = 0;
    for (left, right) in mix.left.chunks(PIECE).zip(mix.right.chunks(PIECE)) {
        frames.clear();
        frames.extend(left.iter().zip(right).flat_map(|(&l, &r)| [l, r]));
        meter.add_each(&frames, |step| {
            if step.true_peak_dbtp > top {
                top = step.true_peak_dbtp;
                peak_frame = Some((done + step.end).saturating_sub(1) as u64);
            }
        });
        done += left.len();
        if !progress(done as f32 / mix.left.len().max(1) as f32) {
            return Err("Abgebrochen".to_owned());
        }
    }
    Ok(Measured {
        reading: meter.reading(),
        peak_frame,
    })
}

fn folder_error(dir: &std::path::Path, e: &std::io::Error) -> String {
    format!("{} nicht beschreibbar: {e}", dir.display())
}

/// Alle Dateien der Audio Clips ganz im Speicher, auf die Rate des Exports. Ein Strom braucht
/// den Lese Thread und hat beim schnellen Rendern Lücken.
fn load(request: &ExportRequest, progress: &ExportProgress) -> Result<ClipLoader, String> {
    let mut loader = ClipLoader::new(request.settings.sample_rate, DEFAULT_WORKERS)
        .map_err(|e| e.to_string())?;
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
    path: &std::path::Path,
    buffer: &rustdaw_io::AudioBuffer,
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
