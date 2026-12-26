//! Audio Import auf die Song Seite: aus abgelegten Dateien werden Clips (und bei Bedarf neue
//! Audio Spuren), als ein einziger Undo Schritt.
//!
//! Alles hier ist reine Logik ohne gpui und ohne Dateizugriff. Das Lesen der Dateien steht hinter
//! dem Trait [`AudioProbe`], den die app mit `hound` (WAV) und `symphonia` (MP3, FLAC, OGG) umsetzt:
//! `ui` kennt laut TECHSTACK nur `protocol` und `model`, nie `io`. Der Ablauf:
//!
//! 1. [`drop_target`] macht aus der Mausposition ein [`DropTarget`] (Spur und gerasteter Tick).
//! 2. [`probe_files`] liest die Dateien (im Hintergrund, nie im Audio Thread).
//! 3. [`plan_import`] baut daraus einen [`ImportAudioEdit`] und trägt die Dateien in die
//!    [`AssetTable`] ein. Der Edit ist noch nicht angewendet.

use super::record_place::{Placement, TakeTiming, place};
use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use rustdaw_model::{
    AssetId, Clip, ClipContent, ClipId, Project, Rgb, TempoMap, Tick, Track, TrackId, TrackKind,
};

use crate::design::HEADER_H;
use crate::dnd::is_audio_path;
use crate::history::{Commands, Edit, insert_track_in_order};
use crate::persist::Moved;
use crate::song::colors::free_color_among;
use crate::song::peak_levels::PeakLevels;
use crate::song::retime::nominal_ticks;
use crate::song::warp::MAX_LOOP_SECONDS;
use crate::song::wiring::is_placeholder;
use crate::theme::Theme;
use crate::timeline::edit::edge_fade_ticks;
use crate::timeline::geometry::row_at;
use crate::timeline::input::seek_tick;
use crate::timeline::rows::RowHeights;
use crate::timeline::viewport::{Snap, Viewport};

/// Obergrenze für die Spitzenwerte je Datei. Größere Listen werden beim Eintragen in die
/// [`AssetTable`] zusammengefasst, das begrenzt den Speicher (256 KiB je Datei).
pub const MAX_ASSET_PEAKS: usize = 65_536;

/// Angaben zu einer gelesenen Audio Datei.
#[derive(Clone, Debug, PartialEq)]
pub struct AudioInfo {
    /// Dauer in Sekunden.
    pub duration_seconds: f64,
    /// Grobe Spitzenwerte über die ganze Datei, jeder in `0.0..=1.0`: der größte Betrag eines
    /// Blocks von Samples (alle Kanäle), von vorn nach hinten.
    pub peaks: Vec<f32>,
    /// Feine Min/Max Wellenform in mehreren Auflösungen für den Zoom, falls die Leseschicht sie
    /// liefert (Demo und einfache Leseschichten: `None`).
    pub detail: Option<PeakLevels>,
}

/// Warum eine Datei nicht gelesen werden konnte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeError {
    /// Das Format kann die Leseschicht (noch) nicht.
    Unsupported,
    /// Die Datei ließ sich nicht öffnen oder ist beschädigt.
    Unreadable(String),
}

/// Liest Audio Dateien. Die app setzt das Trait mit ihrer Dateischicht um.
///
/// Der Aufruf darf blockieren, die Oberfläche ruft ihn nur aus einem Hintergrund Task.
pub trait AudioProbe: Send + Sync {
    /// Öffnet die Datei und liefert Dauer und grobe Spitzenwerte.
    fn probe(&self, path: &Path) -> Result<AudioInfo, ProbeError>;

    /// Schreibt den Kanal `side` (0 links, 1 rechts) der Aufnahme als einkanalige Datei daneben
    /// und liefert deren Pfad. Die Aufnahme selbst bleibt, wie sie ist. Wer nur liest, lehnt ab
    /// (Voreinstellung).
    fn mono_copy(&self, path: &Path, side: u16) -> Result<PathBuf, String> {
        let _ = (path, side);
        Err("hier nicht möglich".to_owned())
    }
}

/// Leseschicht, die nichts liest: jede Datei ist "nicht unterstützt". Vorgabe, bis die app eine
/// echte Leseschicht einspeist.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoProbe;

impl AudioProbe for NoProbe {
    fn probe(&self, _path: &Path) -> Result<AudioInfo, ProbeError> {
        Err(ProbeError::Unsupported)
    }
}

/// Warum aus einer Datei kein Clip wurde.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Skip {
    /// Keine Audio Endung.
    NotAudio,
    /// Audio Endung, aber ein Format, das die Leseschicht nicht kann.
    Unsupported,
    /// Nicht lesbar.
    Unreadable(String),
    /// Keine Daten oder keine gültige Dauer.
    Empty,
}

/// Eine gelesene (oder abgelehnte) Datei.
#[derive(Clone, Debug, PartialEq)]
pub struct Probed {
    /// Pfad der Datei.
    pub path: PathBuf,
    /// Angaben, oder der Grund der Ablehnung.
    pub result: Result<AudioInfo, Skip>,
}

/// Eine Audio Datei im Projekt: Pfad, Dauer und grobe Spitzenwerte.
#[derive(Clone, Debug, PartialEq)]
pub struct AssetInfo {
    /// Pfad der Datei.
    pub path: PathBuf,
    /// Dauer in Sekunden.
    pub duration_seconds: f64,
    /// Länge in Ticks bei der Tempo Karte zum Zeitpunkt des Imports, ab Tick 0 gerechnet.
    /// Die Wellenform bezieht Beginn und Länge eines Clips darauf.
    pub nominal_ticks: Tick,
    /// Grobe Spitzenwerte über die ganze Datei, höchstens [`MAX_ASSET_PEAKS`].
    pub peaks: Vec<f32>,
    /// Feine Min/Max Wellenform, siehe [`AudioInfo::detail`].
    pub detail: Option<PeakLevels>,
}

/// Zuordnung von [`AssetId`] zu Datei. Das Datenmodell hat nur die Kennung, die Tabelle liegt
/// bewusst in der Oberfläche (ADR 0008, Nachtrag), `model` bleibt unberührt.
#[derive(Clone, Debug, Default)]
pub struct AssetTable {
    assets: HashMap<AssetId, AssetInfo>,
    next: u32,
    /// Die Tempo Karte, zu der [`AssetInfo::nominal_ticks`] gehört.
    tempo: TempoMap,
    /// Längen, die nicht ab Tick 0 gerechnet sind (Loop Aufnahme an einer Stelle mit anderem
    /// Tempo), mit ihrer Karte. Zurück auf dieser Karte gelten sie wieder.
    own_nominal: HashMap<AssetId, (TempoMap, Tick)>,
}

impl AssetTable {
    /// Die Kennung der Datei `path`, wenn sie eingetragen ist.
    pub fn id_of(&self, path: &Path) -> Option<AssetId> {
        let (id, _) = self.assets.iter().find(|(_, a)| a.path == path)?;
        Some(*id)
    }

    /// Leere Tabelle, Kennungen ab 0.
    pub fn new() -> Self {
        Self::default()
    }

    /// Leere Tabelle, deren Kennungen über allen Audio Clips des Projekts beginnen, damit sie
    /// sich nicht mit schon vergebenen (etwa im Demo Projekt) überschneiden.
    pub fn seeded_from(project: &Project) -> Self {
        let mut used = BTreeSet::new();
        project_assets(project, &mut used);
        Self {
            tempo: project.tempo_map.clone(),
            next: used.last().map_or(0, |h| h.0.saturating_add(1)),
            ..Self::default()
        }
    }

    /// Tabelle aus einer Projektdatei: die Kennungen bleiben, neue beginnen ab `next`.
    pub fn restore(entries: impl IntoIterator<Item = (AssetId, AssetInfo)>, next: AssetId) -> Self {
        let assets = entries
            .into_iter()
            .map(|(id, mut info)| {
                info.peaks = limit_peaks(&info.peaks, MAX_ASSET_PEAKS);
                (id, info)
            })
            .collect();
        Self {
            assets,
            next: next.0,
            ..Self::default()
        }
    }

    /// Stellt die Pfade nach dem Verschieben von Dateien um, die Kennungen bleiben.
    pub fn relocate(&mut self, moved: &[Moved]) {
        for info in self.assets.values_mut() {
            if let Some(m) = moved.iter().find(|m| m.from == info.path) {
                info.path.clone_from(&m.to);
            }
        }
    }

    /// Die Tempo Karte, zu der die Längen in Ticks gehören.
    pub fn tempo(&self) -> &TempoMap {
        &self.tempo
    }

    /// Stellt die Längen in Ticks auf die Tempo Karte `map` um. Gleichzeitig müssen die Offsets
    /// der Clips folgen (siehe [`crate::song::retime`]), sie zählen als Anteil daran.
    pub fn follow_tempo(&mut self, map: &TempoMap) {
        if self.tempo == *map {
            return;
        }
        self.tempo.clone_from(map);
        for (id, info) in &mut self.assets {
            info.nominal_ticks = match self.own_nominal.get(id) {
                Some((own, ticks)) if own == map => *ticks,
                _ => nominal_ticks(map, info.duration_seconds.max(0.0)),
            };
        }
    }

    /// Die Datei zu einer Kennung.
    pub fn get(&self, id: AssetId) -> Option<&AssetInfo> {
        self.assets.get(&id)
    }

    /// Zahl der Dateien.
    pub fn len(&self) -> usize {
        self.assets.len()
    }

    /// Ob die Tabelle leer ist.
    pub fn is_empty(&self) -> bool {
        self.assets.is_empty()
    }

    /// Wirft alle Einträge weg, deren Kennung nicht in `keep` steht, samt Spitzenwerten und
    /// Detail Pyramide. Gibt die Zahl der entfernten Einträge zurück. Die Zählung der Kennungen
    /// bleibt, eine Kennung kommt nie zweimal vor.
    pub fn retain_assets(&mut self, keep: &BTreeSet<AssetId>) -> usize {
        let before = self.assets.len();
        self.assets.retain(|id, _| keep.contains(id));
        self.own_nominal.retain(|id, _| keep.contains(id));
        before - self.assets.len()
    }

    /// Die Pfade aller Dateien in der Tabelle.
    pub fn paths(&self) -> HashSet<PathBuf> {
        self.assets.values().map(|a| a.path.clone()).collect()
    }

    /// Räumt auf: behält nur Einträge, die ein Clip in `project` nutzt oder die `history`
    /// nennt (die Dateien aus Undo und Redo, siehe [`crate::history::History::referenced_assets`]).
    /// Gibt die Zahl der entfernten Einträge zurück.
    pub fn sweep(&mut self, project: &Project, history: &BTreeSet<AssetId>) -> usize {
        let mut keep = history.clone();
        project_assets(project, &mut keep);
        self.retain_assets(&keep)
    }

    /// Trägt eine Datei ein und gibt ihre Kennung zurück. Steht der Pfad schon drin, bleibt es
    /// bei der alten Kennung. Zu viele Spitzenwerte werden auf [`MAX_ASSET_PEAKS`] gekürzt.
    pub fn register(&mut self, mut info: AssetInfo) -> AssetId {
        if let Some((id, _)) = self.assets.iter().find(|(_, a)| a.path == info.path) {
            return *id;
        }
        info.peaks = limit_peaks(&info.peaks, MAX_ASSET_PEAKS);
        let id = AssetId(self.next);
        self.next = self.next.saturating_add(1);
        if info.nominal_ticks != nominal_ticks(&self.tempo, info.duration_seconds.max(0.0)) {
            let own = (self.tempo.clone(), info.nominal_ticks);
            self.own_nominal.insert(id, own);
        }
        self.assets.insert(id, info);
        id
    }
}

/// Trägt die Audio Datei des Clips in `out` ein, bei MIDI nichts.
pub fn clip_assets(clip: &Clip, out: &mut BTreeSet<AssetId>) {
    if let ClipContent::Audio { asset, .. } = clip.content {
        out.insert(asset);
    }
}

/// Trägt die Audio Dateien aller Clips und Takes der Spur in `out` ein.
pub fn track_assets(track: &Track, out: &mut BTreeSet<AssetId>) {
    for clip in &track.clips {
        clip_assets(clip, out);
    }
    let takes = track.take_groups.iter().flat_map(|g| &g.takes);
    out.extend(takes.map(|t| t.asset));
}

/// Trägt die Audio Dateien aller Clips des Projekts in `out` ein.
pub fn project_assets(project: &Project, out: &mut BTreeSet<AssetId>) {
    for track in &project.tracks {
        track_assets(track, out);
    }
}

/// Pfad der Audio Datei eines Clips, `None` bei MIDI, unbekanntem Clip oder einem Asset ohne
/// Eintrag in der Tabelle (etwa im Demo Projekt).
pub fn clip_audio_path(project: &Project, assets: &AssetTable, clip: ClipId) -> Option<PathBuf> {
    let content = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .find(|c| c.id == clip)
        .map(|c| &c.content)?;
    match content {
        ClipContent::Audio { asset, .. } => assets.get(*asset).map(|info| info.path.clone()),
        ClipContent::Midi { .. } => None,
    }
}

/// Quelle für "Tempo erkennen": der gewählte Clip, wenn er eine Datei hat, sonst der erste
/// Audio Clip des Projekts mit Datei (Spurreihenfolge, dann Clipreihenfolge).
pub fn tempo_source_path(
    project: &Project,
    assets: &AssetTable,
    selected: Option<ClipId>,
) -> Option<PathBuf> {
    selected
        .and_then(|clip| clip_audio_path(project, assets, clip))
        .or_else(|| {
            project
                .tracks
                .iter()
                .flat_map(|t| &t.clips)
                .find_map(|c| clip_audio_path(project, assets, c.id))
        })
}

/// Bringt Spitzenwerte in `0.0..=1.0` (ungültige werden 0) und fasst sie auf höchstens `max`
/// Werte zusammen, indem je eine Gruppe benachbarter Werte ihr Maximum behält.
fn limit_peaks(peaks: &[f32], max: usize) -> Vec<f32> {
    let clean = |v: f32| {
        if v.is_finite() {
            v.clamp(0.0, 1.0)
        } else {
            0.0
        }
    };
    let group = peaks.len().div_ceil(max.max(1)).max(1);
    peaks
        .chunks(group)
        .map(|chunk| chunk.iter().copied().map(clean).fold(0.0, f32::max))
        .collect()
}

/// Wohin eine Ablage zielt: eine Spur (oder keine, dann entsteht eine neue) und der gerastete
/// Tick unter der Maus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DropTarget {
    /// Die Spur unter der Maus, `None` unterhalb der letzten Spur oder auf leerer Fläche.
    pub track: Option<TrackId>,
    /// Beginn des Clips, auf das Raster eingerastet.
    pub tick: Tick,
    /// Alt war gedrückt: der Clip kommt auf die Spur unter der Maus, ohne neue Spur und ohne
    /// Umbenennen (das alte Verhalten). Sonst bekommt jede Datei eine eigene neue Spur.
    pub keep_track: bool,
}

impl DropTarget {
    /// Ablage auf leerer Fläche: neue Spur ab `tick`.
    pub fn new_track(tick: Tick) -> Self {
        Self {
            track: None,
            tick,
            keep_track: false,
        }
    }

    /// Dasselbe Ziel mit gesetztem oder gelöschtem `keep_track` (Alt beim Ablegen).
    pub fn with_keep_track(mut self, keep_track: bool) -> Self {
        self.keep_track = keep_track;
        self
    }
}

/// Zielt eine Ablage auf `(x, y)` (lokal zur Zeitleiste) auf eine Spur und einen Tick. Wie
/// beim Klick ins Lineal rastet der Tick auf `snap` ein. Im Kopfbereich (Lineal, Sektionen)
/// und unterhalb der letzten Spur gibt es keine Spur.
pub fn drop_target(
    project: &Project,
    viewport: &Viewport,
    snap: Snap,
    row_h: impl RowHeights,
    scroll_y: f32,
    x: f32,
    y: f32,
) -> DropTarget {
    drop_target_in(project, viewport, snap, row_h, scroll_y, HEADER_H, x, y)
}

/// Wie [`drop_target`], mit der tatsächlichen Höhe des Kopfbereichs der Zeitleiste.
#[allow(clippy::too_many_arguments)]
pub fn drop_target_in(
    project: &Project,
    viewport: &Viewport,
    snap: Snap,
    row_h: impl RowHeights,
    scroll_y: f32,
    header_h: f32,
    x: f32,
    y: f32,
) -> DropTarget {
    let tick = seek_tick(project, viewport, snap, x);
    // Die Zeile "+ Spur" ist in der Zeitleiste eine leere Platzhalter Spur, aber keine Spur.
    let track = row_at(y - header_h, project.tracks.len(), row_h, scroll_y)
        .and_then(|index| project.tracks.get(index))
        .map(|t| t.id)
        .filter(|&id| !is_placeholder(id));
    DropTarget {
        track,
        tick,
        keep_track: false,
    }
}

/// Ob die Zielspur keine Audio Clips annimmt (MIDI und Send Spuren). Das gilt nur mit Alt
/// (`keep_track`): sonst bekommt jede Datei eine neue Audio Spur und kein Ziel lehnt ab. Eine
/// fehlende Spur ist kein Hindernis, dann entsteht eine neue.
pub fn target_rejects_audio(project: &Project, target: DropTarget) -> bool {
    target.keep_track
        && target
            .track
            .and_then(|id| project.track(id))
            .is_some_and(|t| t.kind != TrackKind::Audio)
}

/// Der Name für Spur und Clip aus dem Dateinamen: ohne Endung, bei leerem Namen "Audio".
pub fn name_from_path(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Audio".to_string())
}

/// Liest die Dateien nacheinander. Dateien ohne Audio Endung werden gar nicht erst geöffnet,
/// bei allen anderen entscheidet die Leseschicht, ob sie das Format kann.
pub fn probe_files(probe: &dyn AudioProbe, paths: &[PathBuf]) -> Vec<Probed> {
    paths
        .iter()
        .map(|path| Probed {
            path: path.clone(),
            result: probe_one(probe, path),
        })
        .collect()
}

fn probe_one(probe: &dyn AudioProbe, path: &Path) -> Result<AudioInfo, Skip> {
    if !is_audio_path(path) {
        return Err(Skip::NotAudio);
    }
    match probe.probe(path) {
        Ok(info) if info.duration_seconds.is_finite() && info.duration_seconds > 0.0 => Ok(info),
        Ok(_) => Err(Skip::Empty),
        Err(ProbeError::Unsupported) => Err(Skip::Unsupported),
        Err(ProbeError::Unreadable(msg)) => Err(Skip::Unreadable(msg)),
    }
}

/// Zeile für stderr, wenn eine Ablage von `count` Dateien im UI Thread ankommt.
pub fn drop_log_line(count: usize) -> String {
    format!("arpeo: Ablage: {count} Datei(en)")
}

/// Was ein Import erreicht hat, für die Meldung in der Titelleiste.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ImportReport {
    /// Angelegte Clips.
    pub imported: usize,
    /// Neu angelegte Spuren.
    pub new_tracks: usize,
    /// Dateien ohne Audio Endung.
    pub non_audio: usize,
    /// Audio Formate, die die Leseschicht nicht kann (etwa AIFF).
    pub unsupported: usize,
    /// Nicht lesbare Dateien.
    pub unreadable: usize,
    /// Leere Dateien.
    pub empty: usize,
    /// Die Zielspur ist MIDI oder Send und nimmt kein Audio an.
    pub wrong_track: bool,
    /// Namen der neu angelegten Spuren, in der Reihenfolge der Dateien.
    pub track_names: Vec<String>,
    /// Dateinamen (mit Endung) der angelegten Clips, in der Reihenfolge der Dateien. Die Frage
    /// nach der Tempo Erkennung nennt sie.
    pub file_names: Vec<String>,
    /// Pfade derselben Clips in derselben Reihenfolge. Die Tempo Erkennung liest sie.
    pub file_paths: Vec<PathBuf>,
}

impl ImportReport {
    /// Meldung für die Titelleiste, etwa "2 Clips angelegt, 1 Datei noch nicht unterstützt".
    pub fn message(&self) -> String {
        if self.wrong_track {
            return "Diese Spur nimmt kein Audio an (MIDI und Send Spuren)".to_string();
        }
        let files = |n: usize| if n == 1 { "Datei" } else { "Dateien" };
        let mut parts = Vec::new();
        if self.new_tracks > 0 {
            let noun = if self.new_tracks == 1 {
                "Spur"
            } else {
                "Spuren"
            };
            let names = self.track_names.join(", ");
            parts.push(format!("{} {noun} angelegt: {names}", self.new_tracks));
        }
        // Clips auf neuen Spuren stecken schon in der Spurmeldung.
        let on_existing = self.imported.saturating_sub(self.new_tracks);
        if on_existing > 0 {
            let noun = if on_existing == 1 { "Clip" } else { "Clips" };
            parts.push(format!("{on_existing} {noun} angelegt"));
        }
        if self.unsupported > 0 {
            let n = self.unsupported;
            parts.push(format!(
                "{n} {} noch nicht unterstützt (lesbar: WAV, MP3, FLAC, OGG)",
                files(n)
            ));
        }
        if self.unreadable > 0 {
            let n = self.unreadable;
            parts.push(format!("{n} {} nicht lesbar", files(n)));
        }
        if self.empty > 0 {
            let n = self.empty;
            parts.push(format!("{n} {} leer", files(n)));
        }
        if self.non_audio > 0 {
            parts.push(format!("{} ignoriert", self.non_audio));
        }
        if parts.is_empty() {
            "Keine Datei abgelegt".to_string()
        } else {
            parts.join(", ")
        }
    }
}

/// Umbenennen einer bestehenden Spur, mit altem Namen für Undo.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrackRename {
    /// Name vor dem Import.
    pub from: String,
    /// Name aus dem Dateinamen.
    pub to: String,
}

/// Ein Clip samt Ziel: bei einer neuen Spur gehört die Spur (ohne Clips) mit dazu.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportEntry {
    /// Die neue Spur, wenn für diesen Clip eine angelegt wird.
    pub new_track: Option<Track>,
    /// Hinter welcher Spur die neue Spur eingefügt wird. `None`: ans Ende der normalen Spuren,
    /// vor die Send Spuren.
    pub insert_after: Option<TrackId>,
    /// Neuer Name für die (bestehende, leere) Spur, die den Clip trägt.
    pub rename: Option<TrackRename>,
    /// Die Spur, die den Clip trägt.
    pub track: TrackId,
    /// Der Clip.
    pub clip: Clip,
}

/// Legt Clips (und neue Spuren) für eine Ablage an. Eine Ablage ist ein Schritt, auch mit
/// mehreren Dateien. Die Kennungen vergibt der Aufrufer vor dem Aufzeichnen.
#[derive(Clone, Debug, PartialEq)]
pub struct ImportAudioEdit {
    /// Die Einträge in der Reihenfolge der Dateien.
    pub entries: Vec<ImportEntry>,
}

impl Edit for ImportAudioEdit {
    fn approx_bytes(&self) -> usize {
        let entries = std::mem::size_of_val(self.entries.as_slice());
        let heap = |e: &ImportEntry| {
            e.new_track
                .as_ref()
                .map_or(0, crate::history_size::track_heap)
                + crate::history_size::clip_heap(&e.clip)
                + e.rename.as_ref().map_or(0, |r| r.from.len() + r.to.len())
        };
        std::mem::size_of_val(self) + entries + self.entries.iter().map(heap).sum::<usize>()
    }

    fn assets(&self, out: &mut BTreeSet<AssetId>) {
        for entry in &self.entries {
            if let Some(track) = &entry.new_track {
                track_assets(track, out);
            }
            clip_assets(&entry.clip, out);
        }
    }

    fn apply(&self, _out: &mut Commands) {}

    fn revert(&self, _out: &mut Commands) {}

    fn apply_project(&self, project: &mut Project) {
        for entry in &self.entries {
            if let Some(track) = &entry.new_track
                && project.track(track.id).is_none()
            {
                let after = entry
                    .insert_after
                    .and_then(|id| project.tracks.iter().position(|t| t.id == id));
                match after {
                    Some(index) => project.tracks.insert(index + 1, track.clone()),
                    None => insert_track_in_order(project, track.clone()),
                }
            }
            if let Some(rename) = &entry.rename
                && let Some(track) = project.track_mut(entry.track)
            {
                track.name.clone_from(&rename.to);
            }
            if let Some(track) = project.track_mut(entry.track)
                && !track.clips.iter().any(|c| c.id == entry.clip.id)
            {
                track.clips.push(entry.clip.clone());
            }
        }
    }

    fn revert_project(&self, project: &mut Project) {
        for entry in self.entries.iter().rev() {
            if let Some(track) = project.track_mut(entry.track) {
                track.clips.retain(|c| c.id != entry.clip.id);
            }
            if let Some(rename) = &entry.rename
                && let Some(track) = project.track_mut(entry.track)
            {
                track.name.clone_from(&rename.from);
            }
            if let Some(new) = &entry.new_track {
                project.tracks.retain(|t| t.id != new.id);
            }
        }
    }

    fn label(&self) -> String {
        match self.entries.as_slice() {
            [] => "Audio importieren".to_string(),
            [one] => format!("Clip {} anlegen", one.clip.name),
            many => format!("{} Clips anlegen", many.len()),
        }
    }
}

/// Ergebnis von [`plan_import`].
#[derive(Clone, Debug, PartialEq)]
pub struct ImportPlan {
    /// Der Edit, `None` wenn nichts zu tun ist.
    pub edit: Option<ImportAudioEdit>,
    /// Zählung für die Meldung.
    pub report: ImportReport,
}

/// Plant den Import: trägt die Dateien in `assets` ein, vergibt Kennungen aus `project` und
/// baut den Edit. Das Projekt wird nur für die Kennungen verändert, der Edit ist nicht
/// angewendet.
///
/// Alle Clips beginnen bei `target.tick`.
///
/// Normal (ohne Alt) bekommt jede Datei eine neue Audio Spur mit dem Dateinamen, direkt unter
/// der Spur unter der Maus (mehrere Dateien untereinander in Ablagereihenfolge). Fehlt die Spur
/// oder ist es eine Send Spur, kommen die neuen Spuren hinter die normalen Spuren. Ausnahme: ist
/// die Spur unter der Maus eine Audio Spur ohne Clips, nimmt sie die erste Datei auf und wird
/// nach ihr benannt.
///
/// Mit Alt (`keep_track`) gilt das alte Verhalten: die erste Datei kommt auf die Zielspur, jede
/// weitere auf die nächste Audio Spur darunter (MIDI und Send Spuren werden übersprungen),
/// hinter der letzten Spur entstehen neue Audio Spuren. Fehlt die Zielspur, entstehen nur neue
/// Spuren.
pub fn plan_import(
    project: &mut Project,
    assets: &mut AssetTable,
    theme: &Theme,
    probed: Vec<Probed>,
    target: DropTarget,
) -> ImportPlan {
    plan_import_at(project, assets, theme, probed, target, |_| target.tick)
}

/// Wo eine abgelegte Datei der Dauer `seconds` beginnt: an der Maus, wenn es ein Loop ist. Ganze
/// Songs (länger als [`MAX_LOOP_SECONDS`]) und die erste Ablage in ein leeres Projekt beginnen am
/// Anfang des Songs. Mit Alt (`keep_track`) gilt immer die Maus.
pub fn drop_start(first: bool, target: DropTarget, seconds: f64) -> Tick {
    if !target.keep_track && (first || seconds > MAX_LOOP_SECONDS) {
        Tick::ZERO
    } else {
        target.tick
    }
}

/// Wie [`plan_import`], aber `start` bestimmt aus der Dauer jeder Datei, wo ihr Clip beginnt.
pub fn plan_import_at(
    project: &mut Project,
    assets: &mut AssetTable,
    theme: &Theme,
    probed: Vec<Probed>,
    target: DropTarget,
    start: impl Fn(f64) -> Tick,
) -> ImportPlan {
    let mut report = ImportReport::default();
    if target_rejects_audio(project, target) {
        report.wrong_track = true;
        return ImportPlan { edit: None, report };
    }
    let mut used: Vec<Rgb> = project.tracks.iter().map(|t| t.color).collect();
    // Nächste Zeile, die eine Datei aufnehmen kann. Ohne (gültige) Zielspur hinter der letzten.
    let mut cursor = target
        .track
        .and_then(|id| project.tracks.iter().position(|t| t.id == id))
        .unwrap_or(project.tracks.len());
    // Ohne Alt: die Spur, hinter die die nächste neue Spur kommt, und die leere Zielspur, die
    // die erste Datei aufnimmt.
    let hovered = target.track.and_then(|id| project.track(id));
    let mut anchor = hovered.filter(|t| t.kind != TrackKind::Bus).map(|t| t.id);
    let mut reusable = hovered
        .filter(|t| t.kind == TrackKind::Audio && t.clips.is_empty())
        .map(|t| (t.id, t.name.clone()));
    let mut reusable_name: Option<String> = None;
    let mut entries = Vec::new();
    for item in probed {
        let info = match item.result {
            Ok(info) => info,
            Err(skip) => {
                match skip {
                    Skip::NotAudio => report.non_audio += 1,
                    Skip::Unsupported => report.unsupported += 1,
                    Skip::Unreadable(_) => report.unreadable += 1,
                    Skip::Empty => report.empty += 1,
                }
                continue;
            }
        };
        let name = name_from_path(&item.path);
        report.file_names.push(
            item.path
                .file_name()
                .map_or_else(|| name.clone(), |f| f.to_string_lossy().into_owned()),
        );
        report.file_paths.push(item.path.clone());
        let existing = if target.keep_track {
            loop {
                match project.tracks.get(cursor) {
                    Some(t) => {
                        cursor += 1;
                        if t.kind == TrackKind::Audio {
                            break Some(t.id);
                        }
                    }
                    None => break None,
                }
            }
        } else {
            reusable.take().map(|(id, old)| {
                reusable_name = Some(old);
                id
            })
        };
        let mut insert_after = None;
        let mut rename = None;
        let (track, new_track) = match existing {
            Some(id) => {
                if !target.keep_track {
                    let old = reusable_name.take().unwrap_or_default();
                    if old != name {
                        rename = Some(TrackRename {
                            from: old,
                            to: name.clone(),
                        });
                    }
                    anchor = Some(id);
                }
                (id, None)
            }
            None => {
                let color = free_color_among(&used, &theme.track_palette);
                used.push(color);
                let id = project.next_track_id();
                report.new_tracks += 1;
                report.track_names.push(name.clone());
                if !target.keep_track {
                    insert_after = anchor;
                    anchor = Some(id);
                }
                (
                    id,
                    Some(Track::new(id, name.clone(), color, TrackKind::Audio)),
                )
            }
        };
        let asset = assets.register(AssetInfo {
            path: item.path,
            duration_seconds: info.duration_seconds,
            nominal_ticks: length_in_ticks(project, Tick::ZERO, info.duration_seconds),
            peaks: info.peaks,
            detail: info.detail,
        });
        let start = start(info.duration_seconds);
        let clip = Clip {
            comp_of: None,
            id: project.next_clip_id(),
            start,
            length: length_in_ticks(project, start, info.duration_seconds),
            offset: Tick::ZERO,
            name,
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset,
                gain_db: 0.0,
                fades: rustdaw_model::Fades::NONE,
            },
        };
        report.imported += 1;
        entries.push(ImportEntry {
            new_track,
            insert_after,
            rename,
            track,
            clip,
        });
    }
    let edit = (!entries.is_empty()).then_some(ImportAudioEdit { entries });
    ImportPlan { edit, report }
}

/// Die Spuren, die eine Aufnahme bekommen: Audio Spuren mit `rec_arm`, in Spurreihenfolge.
pub fn armed_audio_tracks(project: &Project) -> Vec<TrackId> {
    project
        .tracks
        .iter()
        .filter(|t| t.kind == TrackKind::Audio && t.rec_arm && !is_placeholder(t.id))
        .map(|t| t.id)
        .collect()
}

/// Wo der Clip einer Aufnahme nach dem Punch liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PunchTrim {
    /// Beginn auf der Zeitleiste.
    pub start: Tick,
    /// Länge auf der Zeitleiste.
    pub length: Tick,
    /// Wie weit der Clip in die Datei hineinreicht.
    pub offset: Tick,
    /// Der Anfang der Datei wurde gekürzt (Punch In liegt in der Datei).
    pub cut_start: bool,
    /// Das Ende der Datei wurde gekürzt (Punch Out liegt in der Datei).
    pub cut_end: bool,
}

/// Kürzt eine Aufnahme zerstörungsfrei auf den Punch Bereich `[punch_in, punch_out)`.
///
/// `file_start` ist der Beginn der Datei auf der Zeitleiste, schon um die Latenz nach vorn
/// geschoben (so liegt jedes Sample dort, wo es erklang). Gerechnet wird über die Tempo Karte in
/// Sekunden, der `offset` wie im Plan Bauer als Anteil der nominalen Ticks der Datei. `None`,
/// wenn die Datei den Bereich nicht berührt (sie endet vor dem Punch In oder beginnt nach dem
/// Punch Out).
pub fn punch_trim(
    project: &Project,
    file_start: Tick,
    duration_seconds: f64,
    punch: (Tick, Tick),
) -> Option<PunchTrim> {
    window_trim(project, file_start.into(), duration_seconds, Some(punch))
}

/// Das Fenster einer Aufnahme: ab `at.start`, was davor in der Datei liegt fällt per Offset weg,
/// mit `punch` nur im Punch Bereich.
fn window_trim(
    project: &Project,
    at: Placement,
    duration_seconds: f64,
    punch: Option<(Tick, Tick)>,
) -> Option<PunchTrim> {
    let map = &project.tempo_map;
    let clip_s = map.tick_to_seconds(at.start);
    let file_s = clip_s - at.skip_seconds;
    let mut keep_from = clip_s;
    let mut keep_to = file_s + duration_seconds;
    if let Some((punch_in, punch_out)) = punch {
        keep_from = keep_from.max(map.tick_to_seconds(punch_in));
        keep_to = keep_to.min(map.tick_to_seconds(punch_out));
    }
    let touches = keep_to > keep_from && duration_seconds > 0.0;
    if !touches {
        return None;
    }
    let start = map.seconds_to_tick(keep_from).max(at.start);
    let end = map.seconds_to_tick(keep_to);
    let nominal = length_in_ticks(project, Tick::ZERO, duration_seconds);
    let offset = ((keep_from - file_s) / duration_seconds * nominal.0 as f64).round();
    Some(PunchTrim {
        start,
        length: Tick(end.saturating_sub(start).0.max(1)),
        offset: Tick(offset.max(0.0) as u64),
        cut_start: keep_from > file_s,
        cut_end: keep_to < file_s + duration_seconds,
    })
}

/// Der Ausschnitt der Datei einer Aufnahme. Ohne etwas zu kürzen ist er die ganze Datei.
fn recorded_trim(
    project: &Project,
    at: Placement,
    duration_seconds: f64,
    punch: Option<(Tick, Tick)>,
) -> Option<PunchTrim> {
    if punch.is_none() && at.skip_seconds <= 0.0 {
        return Some(whole_file(project, at.start, duration_seconds));
    }
    window_trim(project, at, duration_seconds, punch)
}

/// Die ganze Datei ab `start`.
fn whole_file(project: &Project, start: Tick, duration_seconds: f64) -> PunchTrim {
    PunchTrim {
        start,
        length: length_in_ticks(project, start, duration_seconds),
        offset: Tick::ZERO,
        cut_start: false,
        cut_end: false,
    }
}

/// Blenden eines Punch Clips: nur an den gekürzten Kanten eine kurze Blende
/// ([`edge_fade_ticks`]), gleiche Leistung, nie länger als der Clip.
pub(crate) fn punch_fades(
    project: &Project,
    start: Tick,
    length: Tick,
    cut_start: bool,
    cut_end: bool,
) -> rustdaw_model::Fades {
    if !cut_start && !cut_end {
        return rustdaw_model::Fades::NONE;
    }
    rustdaw_model::Fades {
        fade_in: if cut_start {
            edge_fade_ticks(project, start)
        } else {
            Tick::ZERO
        },
        fade_out: if cut_end {
            edge_fade_ticks(project, Tick(start.0 + length.0))
        } else {
            Tick::ZERO
        },
        curve: rustdaw_model::FadeCurve::EqualPower,
    }
    .clamped(length)
}

/// Eine aufgenommene Datei und die Spuren, auf die sie gehört.
#[derive(Clone, Debug, PartialEq)]
pub struct RecordedFile {
    /// Die gelesene Datei.
    pub probed: Probed,
    /// Ihre Spuren, meist eine.
    pub tracks: Vec<TrackId>,
    /// Name des Clips, `None` nimmt den der Datei.
    pub name: Option<String>,
}

impl RecordedFile {
    /// Eine Datei für jede scharfe Audio Spur.
    pub fn for_armed(project: &Project, probed: Probed) -> Self {
        Self {
            probed,
            tracks: armed_audio_tracks(project),
            name: None,
        }
    }

    /// Name des Clips.
    pub fn clip_name(&self) -> String {
        let own = self.name.clone();
        own.unwrap_or_else(|| name_from_path(&self.probed.path))
    }
}

/// Plant den Clip einer Aufnahme (ADR 0027): `probed` ist die aufgenommene Datei, auf jeder
/// scharfen Audio Spur entsteht ein Clip ab `start`. Mit `punch` (Punch In und Out) wird er auf
/// den Bereich gekürzt, die Datei bleibt ganz, und berührt sie den Bereich nicht, gibt es keinen
/// Clip. Es gibt weder neue Spuren noch
/// Umbenennungen. Ohne scharfe Spur oder mit unlesbarer Datei ist der Edit leer.
pub fn plan_recording(
    project: &mut Project,
    assets: &mut AssetTable,
    probed: Probed,
    at: impl Into<Placement>,
    punch: Option<(Tick, Tick)>,
) -> ImportPlan {
    let file = RecordedFile::for_armed(project, probed);
    plan_recordings(project, assets, vec![file], at, punch)
}

/// Wie [`plan_recording`] für mehrere Dateien derselben Aufnahme, jede auf ihre Spuren (Eingang
/// je Spur). Alles ist ein Undo Schritt. Spuren, die es nicht mehr gibt, bekommen nichts.
pub fn plan_recordings(
    project: &mut Project,
    assets: &mut AssetTable,
    files: Vec<RecordedFile>,
    at: impl Into<Placement>,
    punch: Option<(Tick, Tick)>,
) -> ImportPlan {
    let at = at.into();
    let mut report = ImportReport::default();
    let mut entries = Vec::new();
    for mut file in files {
        file.tracks.retain(|&id| project.track(id).is_some());
        let name = file.clip_name();
        let info = match file.probed.result {
            Ok(info) if !file.tracks.is_empty() => info,
            Ok(_) => continue,
            Err(skip) => {
                match skip {
                    Skip::NotAudio => report.non_audio += 1,
                    Skip::Unsupported => report.unsupported += 1,
                    Skip::Unreadable(_) => report.unreadable += 1,
                    Skip::Empty => report.empty += 1,
                }
                continue;
            }
        };
        let Some(trim) = recorded_trim(project, at, info.duration_seconds, punch) else {
            continue;
        };
        report.file_paths.push(file.probed.path.clone());
        let asset = assets.register(AssetInfo {
            path: file.probed.path,
            duration_seconds: info.duration_seconds,
            nominal_ticks: length_in_ticks(project, Tick::ZERO, info.duration_seconds),
            peaks: info.peaks,
            detail: info.detail,
        });
        // Gekürzte Kanten bekommen eine kurze Blende, damit Punch In und Out nicht knacken.
        let fades = punch_fades(
            project,
            trim.start,
            trim.length,
            trim.cut_start,
            trim.cut_end,
        );
        for track in file.tracks {
            entries.push(ImportEntry {
                new_track: None,
                insert_after: None,
                rename: None,
                track,
                clip: Clip {
                    comp_of: None,
                    id: project.next_clip_id(),
                    start: trim.start,
                    length: trim.length,
                    offset: trim.offset,
                    name: name.clone(),
                    color: None,
                    content: ClipContent::Audio {
                        warp: None,
                        asset,
                        gain_db: 0.0,
                        fades,
                    },
                },
            });
            report.imported += 1;
        }
    }
    ImportPlan {
        edit: (!entries.is_empty()).then_some(ImportAudioEdit { entries }),
        report,
    }
}

/// `start` um `lead_seconds` nach vorn geschoben (Latenzausgleich einer Aufnahme), über die
/// Tempo Karte, nicht vor Tick 0.
pub fn shift_earlier(project: &Project, start: Tick, lead_seconds: f64) -> Tick {
    let map = &project.tempo_map;
    map.seconds_to_tick((map.tick_to_seconds(start) - lead_seconds).max(0.0))
}

/// Wo der Clip auf einer neuen Spur liegt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Anchor {
    /// Der Clip beginnt an diesem Tick.
    Starts(Tick),
    /// Der Clip endet an diesem Tick (der Beginn folgt aus der Länge der Datei, nie vor 0).
    Ends(Tick),
    /// Eine Aufnahme: der Platz folgt aus ihrer Zeitlage (siehe [`place`]).
    Take(TakeTiming),
}

/// Plant einen Clip der Datei `probed` auf einer neuen Audio Spur namens `track_name` (ADR 0030),
/// zum Beispiel für den Mitschnitt des Audio Loggers. Die Spur kommt hinter die letzte Spur.
/// Mit unlesbarer Datei ist der Edit leer.
pub fn plan_new_track_clip(
    project: &mut Project,
    assets: &mut AssetTable,
    theme: &Theme,
    probed: Probed,
    anchor: Anchor,
    track_name: &str,
) -> ImportPlan {
    let mut report = ImportReport::default();
    let info = match probed.result {
        Ok(info) => info,
        Err(skip) => {
            match skip {
                Skip::NotAudio => report.non_audio += 1,
                Skip::Unsupported => report.unsupported += 1,
                Skip::Unreadable(_) => report.unreadable += 1,
                Skip::Empty => report.empty += 1,
            }
            return ImportPlan { edit: None, report };
        }
    };
    let seconds = info.duration_seconds;
    let trim = match anchor {
        Anchor::Starts(tick) => Some(whole_file(project, tick, seconds)),
        Anchor::Ends(tick) => {
            let map = &project.tempo_map;
            let start = map.seconds_to_tick((map.tick_to_seconds(tick) - seconds).max(0.0));
            Some(whole_file(project, start, seconds))
        }
        Anchor::Take(timing) => recorded_trim(project, place(project, timing), seconds, None),
    };
    let Some(PunchTrim {
        start,
        length,
        offset,
        cut_start,
        cut_end,
    }) = trim
    else {
        report.empty += 1;
        return ImportPlan { edit: None, report };
    };
    let used: Vec<Rgb> = project.tracks.iter().map(|t| t.color).collect();
    let color = free_color_among(&used, &theme.track_palette);
    let track = Track::new(
        project.next_track_id(),
        track_name.to_owned(),
        color,
        TrackKind::Audio,
    );
    let name = name_from_path(&probed.path);
    report.file_paths.push(probed.path.clone());
    let asset = assets.register(AssetInfo {
        path: probed.path,
        duration_seconds: info.duration_seconds,
        nominal_ticks: length_in_ticks(project, Tick::ZERO, info.duration_seconds),
        peaks: info.peaks,
        detail: info.detail,
    });
    let clip = Clip {
        comp_of: None,
        id: project.next_clip_id(),
        start,
        length,
        offset,
        name,
        color: None,
        content: ClipContent::Audio {
            warp: None,
            asset,
            gain_db: 0.0,
            fades: punch_fades(project, start, length, cut_start, cut_end),
        },
    };
    report.imported += 1;
    report.new_tracks += 1;
    report.track_names.push(track_name.to_owned());
    ImportPlan {
        edit: Some(ImportAudioEdit {
            entries: vec![ImportEntry {
                track: track.id,
                new_track: Some(track),
                insert_after: None,
                rename: None,
                clip,
            }],
        }),
        report,
    }
}

/// Länge einer Datei der Dauer `seconds` ab `start` in Ticks, über die Tempo Karte (Ende in
/// Ticks minus Beginn). Mindestens ein Tick.
pub fn length_in_ticks(project: &Project, start: Tick, seconds: f64) -> Tick {
    let map = &project.tempo_map;
    let end = map.seconds_to_tick(map.tick_to_seconds(start) + seconds);
    Tick(end.saturating_sub(start).0.max(1))
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{ClipContent, FadeCurve, Fades, PPQ, TimeSig, TrackKind};

    /// Leseschicht für Tests: feste Antworten je Dateiname.
    struct FakeProbe {
        seconds: f64,
        peaks: Vec<f32>,
    }

    impl AudioProbe for FakeProbe {
        fn probe(&self, path: &Path) -> Result<AudioInfo, ProbeError> {
            match path.file_name().and_then(|n| n.to_str()) {
                Some("broken.wav") => Err(ProbeError::Unreadable("kaputt".into())),
                Some("x.aiff") => Err(ProbeError::Unsupported),
                Some("zero.wav") => Ok(AudioInfo {
                    duration_seconds: 0.0,
                    peaks: Vec::new(),
                    detail: None,
                }),
                _ => Ok(AudioInfo {
                    duration_seconds: self.seconds,
                    peaks: self.peaks.clone(),
                    detail: None,
                }),
            }
        }
    }

    fn fake(seconds: f64) -> FakeProbe {
        FakeProbe {
            seconds,
            peaks: vec![0.25, 0.5, 1.0, 0.5],
        }
    }

    fn p(s: &str) -> PathBuf {
        PathBuf::from(s)
    }

    fn project_with(kinds: &[TrackKind]) -> Project {
        let mut project = Project::new("t");
        for (i, kind) in kinds.iter().enumerate() {
            let id = project.next_track_id();
            // Spurfarben, die nie in der Palette vorkommen.
            project
                .tracks
                .push(Track::new(id, format!("Spur {i}"), Rgb(1, 2, 3), *kind));
        }
        project
    }

    fn plan(
        project: &mut Project,
        assets: &mut AssetTable,
        files: &[&str],
        target: DropTarget,
    ) -> ImportPlan {
        let paths: Vec<PathBuf> = files.iter().map(|f| p(f)).collect();
        let probed = probe_files(&fake(2.0), &paths);
        plan_import(project, assets, &Theme::dark(), probed, target)
    }

    fn at(track: Option<TrackId>, tick: u64) -> DropTarget {
        DropTarget {
            track,
            tick: Tick(tick),
            keep_track: false,
        }
    }

    /// Ablage mit Alt: Clip auf die Spur unter der Maus.
    fn alt(track: Option<TrackId>, tick: u64) -> DropTarget {
        at(track, tick).with_keep_track(true)
    }

    #[test]
    fn a_recording_start_moves_earlier_by_the_lead_and_not_before_zero() {
        // 120 bpm: eine Viertel dauert 0,5 s, PPQ Ticks.
        let project = Project::new("t");
        let beat = Tick(PPQ);
        let early = shift_earlier(&project, Tick(PPQ * 4), 0.5);
        assert_eq!(early, Tick(PPQ * 3));
        assert_eq!(shift_earlier(&project, beat, 5.0), Tick::ZERO);
        assert_eq!(shift_earlier(&project, beat, 0.0), beat);
    }

    #[test]
    fn the_report_lists_the_file_names_of_imported_clips_only() {
        let mut project = Project::new("t");
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &[
                "/m/kick.mp3",
                "/m/broken.wav",
                "/m/notes.txt",
                "/m/snare.wav",
            ],
            at(None, 0),
        );
        assert_eq!(out.report.file_names, vec!["kick.mp3", "snare.wav"]);
    }

    // --- Dauer in Ticks ---

    #[test]
    fn length_at_120_bpm() {
        let project = Project::new("t");
        // 2 s bei 120 bpm sind vier Viertel.
        assert_eq!(length_in_ticks(&project, Tick::ZERO, 2.0), Tick(4 * PPQ));
        assert_eq!(length_in_ticks(&project, Tick::ZERO, 0.5), Tick(PPQ));
    }

    #[test]
    fn length_at_124_bpm() {
        let mut project = Project::new("t");
        project.tempo_map = TempoMap::new(124.0, TimeSig::COMMON);
        // 2 s * 124 / 60 Viertel * 960 Ticks.
        assert_eq!(length_in_ticks(&project, Tick::ZERO, 2.0), Tick(3968));
    }

    #[test]
    fn length_counts_from_the_start_across_a_tempo_change() {
        let mut project = Project::new("t");
        project.tempo_map.set_tempo(Tick(3840), 60.0);
        // Ab dem Wechsel dauert eine Viertel 1 s, eine Sekunde sind also 960 Ticks.
        assert_eq!(
            length_in_ticks(&project, Tick(3840), 1.0),
            Tick(PPQ),
            "nach dem Wechsel"
        );
        // Davor 120 bpm: eine Sekunde sind 1920 Ticks.
        assert_eq!(length_in_ticks(&project, Tick::ZERO, 1.0), Tick(2 * PPQ));
    }

    #[test]
    fn length_is_at_least_one_tick() {
        let project = Project::new("t");
        assert_eq!(length_in_ticks(&project, Tick::ZERO, 1e-9), Tick(1));
    }

    // --- Namen, Farben ---

    #[test]
    fn name_is_the_file_stem() {
        assert_eq!(name_from_path(Path::new("/a/Kick Loop.wav")), "Kick Loop");
        assert_eq!(name_from_path(Path::new("x.tar.wav")), "x.tar");
        assert_eq!(name_from_path(Path::new("")), "Audio");
    }

    #[test]
    fn new_tracks_never_repeat_a_color_even_with_a_full_palette() {
        let theme = Theme::dark();
        let mut project = Project::new("t");
        for (i, c) in theme.track_palette.iter().enumerate() {
            let id = project.next_track_id();
            let color = Rgb(c.r, c.g, c.b);
            project
                .tracks
                .push(Track::new(id, format!("S{i}"), color, TrackKind::Audio));
        }
        let before = project.tracks.len();
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/a.wav", "/a/b.wav"],
            at(None, 0),
        );
        let edit = out.edit.expect("edit");
        let mut seen: Vec<Rgb> = project.tracks.iter().map(|t| t.color).collect();
        for entry in &edit.entries {
            let color = entry.new_track.as_ref().expect("neue Spur").color;
            assert!(!seen.contains(&color), "{color:?} doppelt vergeben");
            seen.push(color);
        }
        assert_eq!(project.tracks.len(), before, "plan ändert die Spuren nicht");
    }

    #[test]
    fn new_tracks_take_the_next_free_palette_colors() {
        let theme = Theme::dark();
        let mut project = Project::new("t");
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/a.wav", "/a/b.wav"],
            at(None, 0),
        );
        let edit = out.edit.expect("edit");
        let got: Vec<Rgb> = edit
            .entries
            .iter()
            .map(|e| e.new_track.as_ref().expect("neue Spur").color)
            .collect();
        let want: Vec<Rgb> = theme.track_palette[..2]
            .iter()
            .map(|c| Rgb(c.r, c.g, c.b))
            .collect();
        assert_eq!(got, want);
    }

    // --- Zielspur ---

    #[test]
    fn drop_on_an_audio_track_adds_a_clip_there() {
        let mut project = project_with(&[TrackKind::Audio, TrackKind::Audio]);
        let mut assets = AssetTable::new();
        let id = project.tracks[1].id;
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/kick.wav"],
            alt(Some(id), 1920),
        );
        let edit = out.edit.expect("edit");
        assert_eq!(edit.entries.len(), 1);
        let entry = &edit.entries[0];
        assert_eq!(entry.track, id);
        assert!(entry.new_track.is_none());
        assert_eq!(entry.clip.start, Tick(1920));
        assert_eq!(entry.clip.length, Tick(4 * PPQ));
        assert_eq!(entry.clip.name, "kick");
        assert_eq!(out.report.imported, 1);
        assert_eq!(out.report.new_tracks, 0);
        assert!(matches!(
            entry.clip.content,
            ClipContent::Audio { gain_db, .. } if gain_db == 0.0
        ));
    }

    #[test]
    fn drop_below_the_last_track_creates_a_named_coloured_track() {
        let mut project = project_with(&[TrackKind::Audio]);
        let mut assets = AssetTable::new();
        let theme = Theme::dark();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/Bass Line.wav"],
            at(None, 960),
        );
        let edit = out.edit.expect("edit");
        let entry = &edit.entries[0];
        let track = entry.new_track.as_ref().expect("new track");
        assert_eq!(track.name, "Bass Line");
        assert_eq!(track.kind, TrackKind::Audio);
        assert_eq!(entry.track, track.id);
        assert_ne!(track.id, project.tracks[0].id);
        let c0 = theme.track_palette[0];
        assert_eq!(track.color, Rgb(c0.r, c0.g, c0.b));
        assert!(track.clips.is_empty());
        assert_eq!(out.report.new_tracks, 1);
    }

    #[test]
    fn a_missing_target_track_falls_back_to_a_new_track() {
        let mut project = project_with(&[TrackKind::Audio]);
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/x.wav"],
            at(Some(TrackId(99)), 0),
        );
        assert!(out.edit.expect("edit").entries[0].new_track.is_some());
    }

    #[test]
    fn midi_and_bus_tracks_reject_audio() {
        let mut project = project_with(&[TrackKind::Audio, TrackKind::Midi, TrackKind::Bus]);
        let (audio, midi, bus) = (
            project.tracks[0].id,
            project.tracks[1].id,
            project.tracks[2].id,
        );
        assert!(!target_rejects_audio(&project, alt(Some(audio), 0)));
        assert!(target_rejects_audio(&project, alt(Some(midi), 0)));
        assert!(target_rejects_audio(&project, alt(Some(bus), 0)));
        assert!(!target_rejects_audio(&project, at(None, 0)));
        assert!(!target_rejects_audio(&project, alt(Some(TrackId(77)), 0)));

        let mut assets = AssetTable::new();
        let out = plan(&mut project, &mut assets, &["/a/x.wav"], alt(Some(midi), 0));
        assert!(out.edit.is_none());
        assert!(out.report.wrong_track);
        assert_eq!(out.report.imported, 0);
        assert!(out.report.message().contains("MIDI"));
        assert!(assets.is_empty(), "nichts eingetragen");
    }

    // --- Mehrere Dateien ---

    #[test]
    fn several_files_go_down_the_audio_tracks_then_make_new_ones() {
        let mut project = project_with(&[
            TrackKind::Audio,
            TrackKind::Audio,
            TrackKind::Midi,
            TrackKind::Audio,
        ]);
        let ids: Vec<TrackId> = project.tracks.iter().map(|t| t.id).collect();
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/a.wav", "/a/b.wav", "/a/c.wav", "/a/d.wav"],
            alt(Some(ids[1]), 480),
        );
        let edit = out.edit.expect("edit");
        let tracks: Vec<TrackId> = edit.entries.iter().map(|e| e.track).collect();
        // Spur 1, dann Spur 3 (die MIDI Spur 2 wird übersprungen), dann zwei neue.
        assert_eq!(tracks[0], ids[1]);
        assert_eq!(tracks[1], ids[3]);
        assert!(edit.entries[2].new_track.is_some());
        assert!(edit.entries[3].new_track.is_some());
        assert_ne!(tracks[2], tracks[3]);
        assert!(edit.entries.iter().all(|e| e.clip.start == Tick(480)));
        assert_eq!(out.report.imported, 4);
        assert_eq!(out.report.new_tracks, 2);
        // Alle Clip Kennungen sind verschieden.
        let mut clips: Vec<u32> = edit.entries.iter().map(|e| e.clip.id.0).collect();
        clips.sort_unstable();
        clips.dedup();
        assert_eq!(clips.len(), 4);
    }

    #[test]
    fn several_new_tracks_get_different_colours() {
        let mut project = Project::new("t");
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/a.wav", "/a/b.wav", "/a/c.wav"],
            at(None, 0),
        );
        let colors: Vec<Rgb> = out
            .edit
            .expect("edit")
            .entries
            .iter()
            .filter_map(|e| e.new_track.as_ref().map(|t| t.color))
            .collect();
        assert_eq!(colors.len(), 3);
        assert_ne!(colors[0], colors[1]);
        assert_ne!(colors[1], colors[2]);
        assert_ne!(colors[0], colors[2]);
    }

    // --- Neue Spur je Datei (ADR 0008, Nachtrag Drop legt neue Spuren an) ---

    /// Hängt einen Clip an die Spur `index`, damit sie nicht mehr leer ist.
    fn with_clip(project: &mut Project, index: usize) {
        let clip = Clip {
            comp_of: None,
            id: project.next_clip_id(),
            start: Tick::ZERO,
            length: Tick(960),
            offset: Tick::ZERO,
            name: "alt".into(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(500),
                gain_db: 0.0,
                fades: rustdaw_model::Fades::NONE,
            },
        };
        project.tracks[index].clips.push(clip);
    }

    fn names(project: &Project) -> Vec<&str> {
        project.tracks.iter().map(|t| t.name.as_str()).collect()
    }

    #[test]
    fn every_file_gets_its_own_track_directly_below_the_hovered_one() {
        let mut project = project_with(&[TrackKind::Audio, TrackKind::Audio, TrackKind::Audio]);
        with_clip(&mut project, 1);
        let hovered = project.tracks[1].id;
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/a.mp3", "/a/b.mp3"],
            at(Some(hovered), 960),
        );
        let edit = out.edit.expect("edit");
        edit.apply_project(&mut project);
        assert_eq!(names(&project), ["Spur 0", "Spur 1", "a", "b", "Spur 2"]);
        assert_eq!(
            project.tracks[1].clips.len(),
            1,
            "die Spur bleibt, wie sie ist"
        );
        assert_eq!(project.tracks[2].clips[0].start, Tick(960));
        assert_eq!(project.tracks[3].clips.len(), 1);
        assert_eq!(out.report.new_tracks, 2);
        assert_eq!(out.report.track_names, ["a", "b"]);
    }

    #[test]
    fn an_empty_audio_track_takes_the_first_file_and_its_name() {
        let mut project = project_with(&[TrackKind::Audio, TrackKind::Audio]);
        let hovered = project.tracks[0].id;
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/kick.mp3", "/a/snare.mp3"],
            at(Some(hovered), 0),
        );
        let edit = out.edit.expect("edit");
        let before = project.clone();
        edit.apply_project(&mut project);
        assert_eq!(names(&project), ["kick", "snare", "Spur 1"]);
        assert_eq!(project.tracks[0].id, hovered);
        assert_eq!(project.tracks[0].clips.len(), 1);
        assert_eq!(out.report.new_tracks, 1);
        assert_eq!(out.report.track_names, ["snare"]);
        edit.revert_project(&mut project);
        assert_eq!(project, before, "Undo bringt auch den alten Namen zurück");
    }

    #[test]
    fn a_track_with_clips_is_not_renamed_or_reused() {
        let mut project = project_with(&[TrackKind::Audio]);
        with_clip(&mut project, 0);
        let hovered = project.tracks[0].id;
        let mut assets = AssetTable::new();
        let edit = plan(
            &mut project,
            &mut assets,
            &["/a/x.wav"],
            at(Some(hovered), 0),
        )
        .edit
        .expect("edit");
        edit.apply_project(&mut project);
        assert_eq!(names(&project), ["Spur 0", "x"]);
        assert_eq!(project.tracks[0].clips.len(), 1);
    }

    #[test]
    fn alt_puts_the_clip_on_the_empty_track_without_renaming() {
        let mut project = project_with(&[TrackKind::Audio]);
        let hovered = project.tracks[0].id;
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/x.wav"],
            alt(Some(hovered), 0),
        );
        let edit = out.edit.expect("edit");
        assert!(edit.entries[0].new_track.is_none());
        assert!(edit.entries[0].rename.is_none());
        edit.apply_project(&mut project);
        assert_eq!(names(&project), ["Spur 0"]);
        assert_eq!(project.tracks[0].clips.len(), 1);
        assert_eq!(out.report.new_tracks, 0);
    }

    #[test]
    fn a_midi_track_gets_a_new_audio_track_below() {
        let mut project = project_with(&[TrackKind::Midi, TrackKind::Audio]);
        let hovered = project.tracks[0].id;
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/x.wav"],
            at(Some(hovered), 0),
        );
        assert!(!out.report.wrong_track);
        let edit = out.edit.expect("edit");
        assert!(!target_rejects_audio(&project, at(Some(hovered), 0)));
        edit.apply_project(&mut project);
        assert_eq!(names(&project), ["Spur 0", "x", "Spur 1"]);
        assert_eq!(project.tracks[0].kind, TrackKind::Midi);
        assert_eq!(project.tracks[1].kind, TrackKind::Audio);
    }

    #[test]
    fn a_send_track_gets_new_tracks_in_front_of_the_sends() {
        let mut project = project_with(&[TrackKind::Audio, TrackKind::Bus]);
        let hovered = project.tracks[1].id;
        let mut assets = AssetTable::new();
        let edit = plan(
            &mut project,
            &mut assets,
            &["/a/x.wav"],
            at(Some(hovered), 0),
        )
        .edit
        .expect("edit");
        edit.apply_project(&mut project);
        assert_eq!(names(&project), ["Spur 0", "x", "Spur 1"]);
        assert_eq!(project.tracks[2].kind, TrackKind::Bus);
    }

    #[test]
    fn undo_and_redo_of_a_drop_with_rename_are_one_step() {
        use crate::history::History;
        let mut project = project_with(&[TrackKind::Audio, TrackKind::Audio]);
        let hovered = project.tracks[0].id;
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/a.wav", "/a/b.wav"],
            at(Some(hovered), 0),
        );
        let before = project.clone();
        let edit = out.edit.expect("edit");
        edit.apply_project(&mut project);
        let after = project.clone();
        let mut history = History::new();
        history.push(edit);
        history.undo_in(&mut project);
        assert_eq!(project, before);
        assert_eq!(history.undo_in(&mut project), None, "nur ein Schritt");
        history.redo_in(&mut project);
        assert_eq!(project, after);
    }

    #[test]
    fn the_message_names_the_new_tracks() {
        let one = ImportReport {
            imported: 1,
            new_tracks: 1,
            track_names: vec!["kick".into()],
            ..ImportReport::default()
        };
        assert_eq!(one.message(), "1 Spur angelegt: kick");
        let two = ImportReport {
            imported: 2,
            new_tracks: 2,
            track_names: vec!["a".into(), "b".into()],
            unreadable: 1,
            ..ImportReport::default()
        };
        assert_eq!(
            two.message(),
            "2 Spuren angelegt: a, b, 1 Datei nicht lesbar"
        );
    }

    // --- Ablehnungen und Meldungen ---

    #[test]
    fn every_audio_format_goes_to_the_probe_and_the_probe_decides() {
        let paths = [
            p("/a/a.wav"),
            p("/a/b.mp3"),
            p("/a/c.txt"),
            p("/a/d.FLAC"),
            p("/a/e.ogg"),
            p("/a/x.aiff"),
        ];
        let probed = probe_files(&fake(1.0), &paths);
        assert_eq!(probed.len(), 6);
        assert!(probed[0].result.is_ok());
        assert!(probed[1].result.is_ok());
        assert_eq!(probed[2].result, Err(Skip::NotAudio));
        assert!(probed[3].result.is_ok());
        assert!(probed[4].result.is_ok());
        assert_eq!(probed[5].result, Err(Skip::Unsupported));
    }

    #[test]
    fn unreadable_and_empty_files_are_skipped() {
        let paths = [p("/a/broken.wav"), p("/a/zero.wav"), p("/a/ok.wav")];
        let probed = probe_files(&fake(1.0), &paths);
        assert_eq!(probed[0].result, Err(Skip::Unreadable("kaputt".into())));
        assert_eq!(probed[1].result, Err(Skip::Empty));
        assert!(probed[2].result.is_ok());
    }

    #[test]
    fn a_probe_that_cannot_decode_marks_files_unsupported() {
        let probed = probe_files(&NoProbe, &[p("/a/a.wav")]);
        assert_eq!(probed[0].result, Err(Skip::Unsupported));
    }

    #[test]
    fn nothing_importable_gives_no_edit_and_a_message() {
        let mut project = Project::new("t");
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/x.aiff", "/a/c.txt"],
            at(None, 0),
        );
        assert!(out.edit.is_none());
        assert_eq!(out.report.unsupported, 1);
        assert_eq!(out.report.non_audio, 1);
        assert!(out.report.message().contains("noch nicht unterstützt"));
        assert!(project.tracks.is_empty());
    }

    #[test]
    fn messages_count_and_join() {
        let report = ImportReport {
            imported: 2,
            unsupported: 1,
            ..ImportReport::default()
        };
        assert_eq!(
            report.message(),
            "2 Clips angelegt, 1 Datei noch nicht unterstützt (lesbar: WAV, MP3, FLAC, OGG)"
        );
        let one = ImportReport {
            imported: 1,
            ..ImportReport::default()
        };
        assert_eq!(one.message(), "1 Clip angelegt");
        let bad = ImportReport {
            unreadable: 2,
            non_audio: 1,
            ..ImportReport::default()
        };
        assert_eq!(bad.message(), "2 Dateien nicht lesbar, 1 ignoriert");
    }

    #[test]
    fn drop_log_line_names_the_file_count() {
        assert_eq!(drop_log_line(1), "arpeo: Ablage: 1 Datei(en)");
        assert_eq!(drop_log_line(0), "arpeo: Ablage: 0 Datei(en)");
    }

    // --- Edit ---

    #[test]
    fn edit_applies_and_reverts_as_one_step() {
        let mut project = project_with(&[TrackKind::Audio]);
        let track = project.tracks[0].id;
        let mut assets = AssetTable::new();
        let before = project.clone();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/a.wav", "/a/b.wav"],
            alt(Some(track), 0),
        );
        // Planen ändert die Spuren nicht.
        assert_eq!(project.tracks, before.tracks);
        let edit = out.edit.expect("edit");
        let before = project.clone();
        edit.apply_project(&mut project);
        assert_eq!(project.tracks.len(), 2, "eine bestehende, eine neue Spur");
        assert_eq!(project.tracks[0].clips.len(), 1);
        assert_eq!(project.tracks[1].clips.len(), 1);
        assert_eq!(project.tracks[1].name, "b");
        edit.revert_project(&mut project);
        assert_eq!(project, before);
        // Redo ergibt dasselbe wie das erste Anwenden.
        edit.apply_project(&mut project);
        assert_eq!(project.tracks[1].clips.len(), 1);
    }

    #[test]
    fn applying_twice_does_not_duplicate() {
        let mut project = Project::new("t");
        let mut assets = AssetTable::new();
        let out = plan(&mut project, &mut assets, &["/a/a.wav"], at(None, 0));
        let edit = out.edit.expect("edit");
        edit.apply_project(&mut project);
        edit.apply_project(&mut project);
        assert_eq!(project.tracks.len(), 1);
        assert_eq!(project.tracks[0].clips.len(), 1);
    }

    #[test]
    fn revert_removes_only_its_own_clip() {
        let mut project = project_with(&[TrackKind::Audio]);
        let track = project.tracks[0].id;
        let mut assets = AssetTable::new();
        let first = plan(
            &mut project,
            &mut assets,
            &["/a/a.wav"],
            alt(Some(track), 0),
        )
        .edit
        .expect("edit");
        first.apply_project(&mut project);
        let second = plan(
            &mut project,
            &mut assets,
            &["/a/b.wav"],
            alt(Some(track), 960),
        )
        .edit
        .expect("edit");
        second.apply_project(&mut project);
        assert_eq!(project.tracks[0].clips.len(), 2);
        second.revert_project(&mut project);
        assert_eq!(project.tracks[0].clips.len(), 1);
        assert_eq!(project.tracks[0].clips[0].name, "a");
    }

    #[test]
    fn edit_goes_through_the_history_as_one_undo_step() {
        use crate::history::History;
        let mut project = project_with(&[TrackKind::Audio]);
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/a.wav", "/a/b.wav", "/a/c.wav"],
            at(None, 0),
        );
        // Planen vergibt Kennungen, die Zähler gehören also zum Ausgangszustand.
        let before = project.clone();
        let edit = out.edit.expect("edit");
        edit.apply_project(&mut project);
        let mut history = History::new();
        history.push(edit);
        assert_eq!(project.tracks.len(), 4);
        assert_eq!(history.undo_in(&mut project), Some(Vec::new()));
        assert_eq!(project, before);
        assert_eq!(history.redo_in(&mut project), Some(Vec::new()));
        assert_eq!(project.tracks.len(), 4);
    }

    #[test]
    fn edit_label_names_the_file_or_counts() {
        let mut project = Project::new("t");
        let mut assets = AssetTable::new();
        let one = plan(&mut project, &mut assets, &["/a/kick.wav"], at(None, 0))
            .edit
            .expect("edit");
        assert_eq!(one.label(), "Clip kick anlegen");
        let three = plan(
            &mut project,
            &mut assets,
            &["/a/a.wav", "/a/b.wav", "/a/c.wav"],
            at(None, 0),
        )
        .edit
        .expect("edit");
        assert_eq!(three.label(), "3 Clips anlegen");
    }

    // --- Asset Tabelle ---

    fn info(path: &str, peaks: usize) -> AssetInfo {
        AssetInfo {
            path: p(path),
            duration_seconds: 1.0,
            nominal_ticks: Tick(1920),
            peaks: vec![0.5; peaks],
            detail: None,
        }
    }

    #[test]
    fn registering_the_same_path_reuses_the_id() {
        let mut table = AssetTable::new();
        let a = table.register(info("/a/a.wav", 4));
        let b = table.register(info("/a/b.wav", 4));
        let again = table.register(info("/a/a.wav", 4));
        assert_ne!(a, b);
        assert_eq!(a, again);
        assert_eq!(table.len(), 2);
        assert_eq!(table.get(a).map(|i| i.path.clone()), Some(p("/a/a.wav")));
        assert!(table.get(AssetId(999)).is_none());
    }

    #[test]
    fn retain_assets_drops_unlisted_entries_and_never_reuses_an_id() {
        let (project, mut table) = tempo_fixture();
        let unused = table.register(AssetInfo {
            detail: None,
            ..info("/a/unused.wav", 4)
        });
        assert_eq!(table.len(), 3);
        let mut keep = BTreeSet::new();
        project_assets(&project, &mut keep);
        // Der Eintrag ohne Datei (77) steht im Projekt, hat aber nichts zu entfernen.
        assert_eq!(keep.len(), 3);
        assert_eq!(table.retain_assets(&keep), 1);
        assert!(table.get(unused).is_none());
        assert_eq!(table.len(), 2);
        assert!(table.get(AssetId(0)).is_some() && table.get(AssetId(1)).is_some());
        // Die frei gewordene Kennung wird nicht noch einmal vergeben.
        let again = table.register(info("/a/unused.wav", 4));
        assert_ne!(again, unused);
        // Ohne Verweise bleibt nichts.
        assert_eq!(table.retain_assets(&BTreeSet::new()), 3);
        assert!(table.is_empty());
    }

    #[test]
    fn sweep_keeps_what_the_project_or_the_history_needs() {
        let (project, mut table) = tempo_fixture();
        let in_history = table.register(info("/a/gone.wav", 4));
        let nobody = table.register(info("/a/nobody.wav", 4));
        assert_eq!(table.len(), 4);
        let history = BTreeSet::from([in_history]);
        assert_eq!(table.sweep(&project, &history), 1);
        assert!(table.get(nobody).is_none());
        assert!(table.get(in_history).is_some(), "Undo braucht die Datei");
        assert_eq!(table.len(), 3);
        // Ist die Historie weg, geht auch diese Datei.
        assert_eq!(table.sweep(&project, &BTreeSet::new()), 1);
        assert!(table.get(in_history).is_none());
        // Ein zweiter Lauf findet nichts mehr.
        assert_eq!(table.sweep(&project, &BTreeSet::new()), 0);
    }

    // --- Quelle für Tempo erkennen ---

    /// Zwei Audio Spuren: Clip 1 (Asset a.wav), Clip 2 (Asset ohne Eintrag), Clip 3 (b.wav),
    /// dazu eine MIDI Spur mit Clip 4.
    fn tempo_fixture() -> (Project, AssetTable) {
        let mut project = Project::new("t");
        let mut table = AssetTable::new();
        let a = table.register(info("/a/a.wav", 2));
        let b = table.register(info("/a/b.wav", 2));
        let audio = |id: u32, asset: AssetId| Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick::ZERO,
            length: Tick(960),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset,
                gain_db: 0.0,
                fades: rustdaw_model::Fades::NONE,
            },
        };
        let t1 = project.next_track_id();
        let mut t1 = Track::new(t1, "1", Rgb(1, 2, 3), TrackKind::Audio);
        t1.clips.push(audio(2, AssetId(77)));
        t1.clips.push(audio(1, a));
        let t2 = project.next_track_id();
        let mut t2 = Track::new(t2, "2", Rgb(1, 2, 3), TrackKind::Audio);
        t2.clips.push(audio(3, b));
        project.tracks.push(t1);
        project.tracks.push(t2);
        (project, table)
    }

    #[test]
    fn clip_audio_path_follows_the_asset_table() {
        let (project, table) = tempo_fixture();
        assert_eq!(
            clip_audio_path(&project, &table, ClipId(1)),
            Some(p("/a/a.wav"))
        );
        assert_eq!(
            clip_audio_path(&project, &table, ClipId(3)),
            Some(p("/a/b.wav"))
        );
        // Asset ohne Eintrag und unbekannter Clip.
        assert_eq!(clip_audio_path(&project, &table, ClipId(2)), None);
        assert_eq!(clip_audio_path(&project, &table, ClipId(99)), None);
    }

    #[test]
    fn tempo_source_prefers_the_selected_clip() {
        let (project, table) = tempo_fixture();
        assert_eq!(
            tempo_source_path(&project, &table, Some(ClipId(3))),
            Some(p("/a/b.wav"))
        );
    }

    #[test]
    fn tempo_source_falls_back_to_the_first_clip_with_a_file() {
        let (project, table) = tempo_fixture();
        // Ohne Auswahl und bei einer Auswahl ohne Datei: erster Clip mit Datei ist Clip 1.
        assert_eq!(
            tempo_source_path(&project, &table, None),
            Some(p("/a/a.wav"))
        );
        assert_eq!(
            tempo_source_path(&project, &table, Some(ClipId(2))),
            Some(p("/a/a.wav"))
        );
    }

    #[test]
    fn tempo_source_is_none_without_any_file() {
        let (project, _) = tempo_fixture();
        assert_eq!(tempo_source_path(&project, &AssetTable::new(), None), None);
        assert_eq!(
            tempo_source_path(&Project::new("leer"), &AssetTable::new(), None),
            None
        );
    }

    #[test]
    fn seeded_table_starts_above_the_assets_of_the_project() {
        let mut project = Project::new("t");
        let id = project.next_track_id();
        let mut track = Track::new(id, "t", Rgb(1, 2, 3), TrackKind::Audio);
        let clip_id = project.next_clip_id();
        track.clips.push(Clip {
            comp_of: None,
            id: clip_id,
            start: Tick::ZERO,
            length: Tick(960),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset: AssetId(7),
                gain_db: 0.0,
                fades: rustdaw_model::Fades::NONE,
            },
        });
        project.tracks.push(track);
        let mut table = AssetTable::seeded_from(&project);
        assert_eq!(table.register(info("/a/a.wav", 1)), AssetId(8));
        let empty = AssetTable::seeded_from(&Project::new("t"));
        assert!(empty.is_empty());
    }

    #[test]
    fn too_many_peaks_are_reduced_keeping_the_maximum() {
        let mut table = AssetTable::new();
        let mut big = info("/a/big.wav", MAX_ASSET_PEAKS * 3 + 5);
        big.peaks[12_345] = 1.0;
        let id = table.register(big);
        let stored = &table.get(id).expect("asset").peaks;
        assert!(stored.len() <= MAX_ASSET_PEAKS);
        assert!(stored.len() > MAX_ASSET_PEAKS / 2);
        assert!(stored.contains(&1.0));
    }

    #[test]
    fn plan_registers_the_assets_with_nominal_length() {
        let mut project = Project::new("t");
        let mut assets = AssetTable::new();
        let out = plan(&mut project, &mut assets, &["/a/a.wav"], at(None, 960));
        let edit = out.edit.expect("edit");
        let ClipContent::Audio { asset, .. } = edit.entries[0].clip.content else {
            panic!("audio clip");
        };
        let stored = assets.get(asset).expect("asset");
        assert_eq!(stored.path, p("/a/a.wav"));
        assert_eq!(stored.nominal_ticks, Tick(4 * PPQ));
        assert_eq!(stored.peaks, vec![0.25, 0.5, 1.0, 0.5]);
    }

    // --- Mausposition ---

    #[test]
    fn drop_target_finds_row_and_snaps_the_tick() {
        use crate::design::{HEADER_H, TRACK_ROW_H};
        let project = project_with(&[TrackKind::Audio, TrackKind::Audio]);
        let viewport = Viewport::new(1000.0, 0.1);
        // 0.1 px je Tick: x = 100 sind 1000 Ticks, Snap 1/4 rastet auf 960 ein.
        let y1 = HEADER_H + TRACK_ROW_H * 1.5;
        let t = drop_target(
            &project,
            &viewport,
            Snap::Div(4),
            TRACK_ROW_H,
            0.0,
            100.0,
            y1,
        );
        assert_eq!(t.track, Some(project.tracks[1].id));
        assert_eq!(t.tick, Tick(960));
        // Unter der letzten Spur: keine Spur.
        let y_below = HEADER_H + TRACK_ROW_H * 5.0;
        let t = drop_target(
            &project,
            &viewport,
            Snap::Div(4),
            TRACK_ROW_H,
            0.0,
            100.0,
            y_below,
        );
        assert_eq!(t.track, None);
        assert_eq!(t.tick, Tick(960));
        // Im Kopfbereich auch keine.
        let t = drop_target(
            &project,
            &viewport,
            Snap::Div(4),
            TRACK_ROW_H,
            0.0,
            100.0,
            5.0,
        );
        assert_eq!(t.track, None);
    }

    /// Das Projekt wie die Zeitleiste es sieht: mit der Platzhalter Zeile "+ Spur".
    fn timeline_view(project: &Project) -> Project {
        crate::song::wiring::ordered_project(project, &Default::default())
    }

    #[test]
    fn a_drop_on_the_plus_track_row_targets_no_track() {
        use crate::design::{HEADER_H, TRACK_ROW_H};
        let project = project_with(&[TrackKind::Audio, TrackKind::Audio, TrackKind::Bus]);
        let seen = timeline_view(&project);
        let viewport = Viewport::new(1000.0, 0.1);
        let drop_at = |row: f32| {
            drop_target(
                &seen,
                &viewport,
                Snap::Div(4),
                TRACK_ROW_H,
                0.0,
                100.0,
                HEADER_H + TRACK_ROW_H * (row + 0.5),
            )
        };
        assert_eq!(drop_at(1.0).track, Some(project.tracks[1].id));
        // Zeile 2 ist "+ Spur".
        assert_eq!(drop_at(2.0).track, None);
        // Zeile 3 ist die Send Spur.
        assert_eq!(drop_at(3.0).track, Some(project.tracks[2].id));
    }

    #[test]
    fn a_drop_on_the_plus_track_row_creates_a_new_track_behind_the_normal_ones() {
        use crate::design::{HEADER_H, TRACK_ROW_H};
        let mut project = project_with(&[TrackKind::Audio, TrackKind::Bus]);
        let seen = timeline_view(&project);
        let viewport = Viewport::new(1000.0, 0.1);
        let target = drop_target(
            &seen,
            &viewport,
            Snap::Div(4),
            TRACK_ROW_H,
            0.0,
            100.0,
            HEADER_H + TRACK_ROW_H * 1.5,
        );
        let mut assets = AssetTable::new();
        let paths = vec![p("/a/kick.wav")];
        let probed = probe_files(&fake(2.0), &paths);
        let out = plan_import(&mut project, &mut assets, &Theme::dark(), probed, target);
        assert!(!out.report.wrong_track);
        assert_eq!(out.report.new_tracks, 1);
        let edit = out.edit.expect("edit");
        edit.apply_project(&mut project);
        let kinds: Vec<TrackKind> = project.tracks.iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            [TrackKind::Audio, TrackKind::Audio, TrackKind::Bus],
            "die neue Spur steht vor der Send Spur"
        );
        edit.revert_project(&mut project);
        assert_eq!(project.tracks.len(), 2);
    }

    #[test]
    fn new_tracks_of_an_import_stay_in_front_of_the_send_tracks() {
        let mut project = project_with(&[TrackKind::Audio, TrackKind::Bus, TrackKind::Bus]);
        let mut assets = AssetTable::new();
        let out = plan(
            &mut project,
            &mut assets,
            &["/a/a.wav", "/a/b.wav"],
            at(None, 0),
        );
        let edit = out.edit.expect("edit");
        // Die erste Datei kommt auf die vorhandene Audio Spur nur bei Ziel, hier ohne: beide neu.
        edit.apply_project(&mut project);
        let kinds: Vec<TrackKind> = project.tracks.iter().map(|t| t.kind).collect();
        assert_eq!(
            kinds,
            [
                TrackKind::Audio,
                TrackKind::Audio,
                TrackKind::Audio,
                TrackKind::Bus,
                TrackKind::Bus
            ]
        );
        let names: Vec<&str> = project.tracks.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(&names[1..3], ["a", "b"], "Reihenfolge der Dateien bleibt");
        edit.revert_project(&mut project);
        assert_eq!(project.tracks.len(), 3);
    }

    #[test]
    fn drop_target_respects_vertical_scroll() {
        use crate::design::{HEADER_H, TRACK_ROW_H};
        let project = project_with(&[TrackKind::Audio, TrackKind::Audio, TrackKind::Audio]);
        let viewport = Viewport::new(1000.0, 0.1);
        let y = HEADER_H + TRACK_ROW_H * 0.5;
        let t = drop_target(
            &project,
            &viewport,
            Snap::Off,
            TRACK_ROW_H,
            TRACK_ROW_H,
            0.0,
            y,
        );
        assert_eq!(t.track, Some(project.tracks[1].id));
        assert_eq!(t.tick, Tick::ZERO);
    }

    fn armed(project: &mut Project, index: usize) {
        project.tracks[index].rec_arm = true;
    }

    fn recorded(project: &mut Project, assets: &mut AssetTable, start: u64) -> ImportPlan {
        let probed = probe_files(&fake(2.0), &[p("/r/rec-1.wav")]).remove(0);
        plan_recording(project, assets, probed, Tick(start), None)
    }

    #[test]
    fn a_recording_becomes_a_clip_on_each_armed_audio_track_at_the_start_tick() {
        let mut project = project_with(&[
            TrackKind::Audio,
            TrackKind::Audio,
            TrackKind::Audio,
            TrackKind::Midi,
        ]);
        armed(&mut project, 0);
        armed(&mut project, 2);
        armed(&mut project, 3);
        let ids: Vec<TrackId> = project.tracks.iter().map(|t| t.id).collect();
        assert_eq!(armed_audio_tracks(&project), [ids[0], ids[2]]);
        let mut assets = AssetTable::new();
        let out = recorded(&mut project, &mut assets, 3840);
        let edit = out.edit.expect("armed tracks get clips");
        let tracks: Vec<TrackId> = edit.entries.iter().map(|e| e.track).collect();
        assert_eq!(tracks, [ids[0], ids[2]]);
        for entry in &edit.entries {
            assert_eq!(entry.clip.start, Tick(3840));
            assert!(entry.new_track.is_none() && entry.rename.is_none());
            assert!(matches!(entry.clip.content, ClipContent::Audio { .. }));
        }
        assert_ne!(edit.entries[0].clip.id, edit.entries[1].clip.id);
        assert_eq!(assets.len(), 1, "one file, one asset");
        edit.apply_project(&mut project);
        assert_eq!(project.tracks[0].clips.len(), 1);
        assert!(project.tracks[1].clips.is_empty());
        assert_eq!(project.tracks[2].clips.len(), 1);
        assert!(project.tracks[3].clips.is_empty());
        edit.revert_project(&mut project);
        assert!(project.tracks.iter().all(|t| t.clips.is_empty()));
    }

    #[test]
    fn a_recording_without_an_armed_track_or_a_readable_file_makes_no_edit() {
        let mut project = project_with(&[TrackKind::Audio]);
        let mut assets = AssetTable::new();
        assert!(recorded(&mut project, &mut assets, 0).edit.is_none());
        armed(&mut project, 0);
        let broken = probe_files(&fake(2.0), &[p("/r/broken.wav")]).remove(0);
        let out = plan_recording(&mut project, &mut assets, broken, Tick(0), None);
        assert!(out.edit.is_none());
        assert!(assets.is_empty());
    }

    /// Eine Aufnahme von 2 s (bei 120 BPM vier Viertel) auf zwei scharfen Spuren, der Clip
    /// beginnt bei `start` (schon um die Latenz verschoben), mit dem Punch Bereich `punch`.
    fn punched(start: u64, punch: (u64, u64)) -> (Project, ImportPlan) {
        let mut project = project_with(&[TrackKind::Audio, TrackKind::Audio]);
        armed(&mut project, 0);
        armed(&mut project, 1);
        let mut assets = AssetTable::new();
        let probed = probe_files(&fake(2.0), &[p("/r/rec-1.wav")]).remove(0);
        let plan = plan_recording(
            &mut project,
            &mut assets,
            probed,
            Tick(start),
            Some((Tick(punch.0), Tick(punch.1))),
        );
        (project, plan)
    }

    fn placed(plan: &ImportPlan) -> Vec<(u64, u64, u64)> {
        plan.edit
            .as_ref()
            .map(|e| {
                e.entries
                    .iter()
                    .map(|e| (e.clip.start.0, e.clip.length.0, e.clip.offset.0))
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn a_punch_range_inside_the_recording_trims_start_length_and_offset() {
        let q = PPQ;
        let (_, plan) = punched(0, (q, 3 * q));
        assert_eq!(placed(&plan), [(q, 2 * q, q), (q, 2 * q, q)]);
    }

    #[test]
    fn the_latency_shift_moves_the_offset_but_not_the_punch_range() {
        let q = PPQ;
        // Die Datei beginnt eine halbe Zählzeit (0,25 s) vor 4q, der Bereich liegt auf 4q bis 6q.
        let (_, plan) = punched(4 * q - q / 2, (4 * q, 6 * q));
        assert_eq!(
            placed(&plan),
            [(4 * q, 2 * q, q / 2), (4 * q, 2 * q, q / 2)]
        );
    }

    #[test]
    fn a_recording_that_ends_inside_the_range_keeps_what_there_is() {
        let q = PPQ;
        let (_, plan) = punched(0, (2 * q, 8 * q));
        assert_eq!(
            placed(&plan),
            [(2 * q, 2 * q, 2 * q), (2 * q, 2 * q, 2 * q)]
        );
    }

    #[test]
    fn a_recording_that_starts_inside_the_range_keeps_its_start() {
        let q = PPQ;
        let (_, plan) = punched(3 * q, (2 * q, 8 * q));
        assert_eq!(placed(&plan), [(3 * q, 4 * q, 0), (3 * q, 4 * q, 0)]);
    }

    #[test]
    fn a_recording_that_does_not_reach_punch_in_makes_no_clip() {
        let q = PPQ;
        // Die Datei endet genau auf 4q, der Bereich beginnt dort.
        let (_, plan) = punched(0, (4 * q, 6 * q));
        assert!(plan.edit.is_none());
        let (_, plan) = punched(0, (5 * q, 6 * q));
        assert!(plan.edit.is_none());
        // Eine Aufnahme, die nach dem Bereich beginnt, auch nicht.
        let (_, plan) = punched(10 * q, (4 * q, 6 * q));
        assert!(plan.edit.is_none());
    }

    fn fades_of(plan: &ImportPlan) -> Vec<Fades> {
        plan.edit
            .as_ref()
            .map(|e| {
                e.entries
                    .iter()
                    .map(|e| match e.clip.content {
                        ClipContent::Audio { fades, .. } => fades,
                        ClipContent::Midi { .. } => panic!("Audio"),
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    #[test]
    fn a_punch_inside_the_recording_fades_both_trimmed_edges_by_five_ms() {
        let q = PPQ;
        let (_, plan) = punched(0, (q, 3 * q));
        let fades = fades_of(&plan);
        assert_eq!(fades.len(), 2);
        for f in fades {
            // 5 ms bei 120 BPM sind 9,6 Ticks.
            assert!((9..=10).contains(&f.fade_in.0), "{f:?}");
            assert!((9..=10).contains(&f.fade_out.0), "{f:?}");
            assert_eq!(f.curve, FadeCurve::EqualPower);
        }
    }

    #[test]
    fn only_the_edge_that_was_trimmed_gets_a_fade() {
        let q = PPQ;
        // Die Datei endet bei 4q, im Bereich: nur der Anfang ist gekürzt.
        let f = fades_of(&punched(0, (2 * q, 8 * q)).1);
        assert!(f[0].fade_in.0 > 0);
        assert_eq!(f[0].fade_out, Tick::ZERO);
        // Die Datei beginnt bei 3q, im Bereich, und endet vor dem Ende: nichts gekürzt.
        let f = fades_of(&punched(3 * q, (2 * q, 8 * q)).1);
        assert_eq!(f[0].fade_in, Tick::ZERO);
        assert_eq!(f[0].fade_out, Tick::ZERO);
        // Die Datei reicht über das Ende des Bereichs hinaus: nur das Ende ist gekürzt.
        let f = fades_of(&punched(2 * q, (0, 4 * q)).1);
        assert_eq!(f[0].fade_in, Tick::ZERO);
        assert!(f[0].fade_out.0 > 0);
    }

    #[test]
    fn the_fades_never_exceed_a_very_short_clip() {
        let (_, plan) = punched(0, (PPQ, PPQ + 6));
        for f in fades_of(&plan) {
            let length = placed(&plan)[0].1;
            assert!(f.fade_in.0 + f.fade_out.0 <= length, "{f:?} {length}");
        }
    }

    #[test]
    fn a_recording_without_punch_has_no_fades() {
        let mut project = project_with(&[TrackKind::Audio]);
        armed(&mut project, 0);
        let mut assets = AssetTable::new();
        let probed = probe_files(&fake(2.0), &[p("/r/rec-1.wav")]).remove(0);
        let plan = plan_recording(&mut project, &mut assets, probed, Tick(PPQ), None);
        assert_eq!(fades_of(&plan), [Fades::NONE]);
    }

    #[test]
    fn a_punched_recording_is_one_undo_step_and_keeps_the_whole_file() {
        let q = PPQ;
        let (mut project, plan) = punched(0, (q, 3 * q));
        let edit = plan.edit.expect("edit");
        edit.apply_project(&mut project);
        assert!(project.tracks.iter().all(|t| t.clips.len() == 1));
        let ClipContent::Audio { asset, .. } = project.tracks[0].clips[0].content else {
            panic!("Audio");
        };
        // Beide Spuren teilen die ganze Datei, nur der Ausschnitt ist gekürzt.
        assert!(matches!(
            project.tracks[1].clips[0].content,
            ClipContent::Audio { asset: other, .. } if other == asset
        ));
        edit.revert_project(&mut project);
        assert!(project.tracks.iter().all(|t| t.clips.is_empty()));
    }

    #[test]
    fn no_punch_range_places_the_whole_file() {
        let q = PPQ;
        let mut project = project_with(&[TrackKind::Audio]);
        armed(&mut project, 0);
        let mut assets = AssetTable::new();
        let probed = probe_files(&fake(2.0), &[p("/r/rec-1.wav")]).remove(0);
        let plan = plan_recording(&mut project, &mut assets, probed, Tick(q), None);
        assert_eq!(placed(&plan), [(q, 4 * q, 0)]);
    }

    fn on_new_track(project: &mut Project, assets: &mut AssetTable, anchor: Anchor) -> ImportPlan {
        let probed = probe_files(&fake(2.0), &[p("/r/log-1.wav")]).remove(0);
        plan_new_track_clip(project, assets, &Theme::dark(), probed, anchor, "Audio Log")
    }

    #[test]
    fn a_clip_on_a_new_track_starts_where_asked_and_undoes_cleanly() {
        let mut project = project_with(&[TrackKind::Audio]);
        let mut assets = AssetTable::new();
        let edit = on_new_track(&mut project, &mut assets, Anchor::Starts(Tick(960)))
            .edit
            .expect("edit");
        let [entry] = edit.entries.as_slice() else {
            panic!("one entry");
        };
        let new = entry.new_track.as_ref().expect("new track");
        assert_eq!(
            (new.name.as_str(), new.kind),
            ("Audio Log", TrackKind::Audio)
        );
        assert_eq!((entry.clip.start, entry.track), (Tick(960), new.id));
        assert_eq!(assets.len(), 1);
        edit.apply_project(&mut project);
        assert_eq!(project.tracks.len(), 2);
        assert_eq!(project.tracks[1].clips.len(), 1);
        edit.revert_project(&mut project);
        assert_eq!(project.tracks.len(), 1);
    }

    #[test]
    fn a_clip_that_ends_at_a_tick_starts_one_file_length_earlier_but_never_before_zero() {
        let mut project = project_with(&[]);
        let mut assets = AssetTable::new();
        // 2 s bei 120 BPM sind 4 Viertel.
        let end = Tick(8 * PPQ);
        let edit = on_new_track(&mut project, &mut assets, Anchor::Ends(end))
            .edit
            .unwrap();
        assert_eq!(edit.entries[0].clip.start, Tick(4 * PPQ));
        assert_eq!(
            edit.entries[0]
                .clip
                .start
                .saturating_add(edit.entries[0].clip.length),
            end
        );
        let early = on_new_track(&mut project, &mut assets, Anchor::Ends(Tick(PPQ)))
            .edit
            .unwrap();
        assert_eq!(early.entries[0].clip.start, Tick::ZERO);
    }

    #[test]
    fn an_unreadable_file_on_a_new_track_makes_no_edit() {
        let mut project = project_with(&[]);
        let mut assets = AssetTable::new();
        let broken = probe_files(&fake(2.0), &[p("/r/broken.wav")]).remove(0);
        let out = plan_new_track_clip(
            &mut project,
            &mut assets,
            &Theme::dark(),
            broken,
            Anchor::Starts(Tick(0)),
            "x",
        );
        assert!(out.edit.is_none() && out.report.unreadable == 1);
        assert!(assets.is_empty());
    }
}
