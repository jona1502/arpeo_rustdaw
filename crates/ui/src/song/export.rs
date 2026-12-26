//! Den Song exportieren (ADR 0054): Einstellungen, Auftrag an die app und was sich vorab nicht
//! exportieren lässt, ohne gpui. Das Rechnen und Schreiben erledigt die app ([`Exporter`]).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use rustdaw_model::{Project, Slot, TrackId};

use crate::fx_params::FxKind;
use crate::song::freeze::SlotValues;
use crate::song::publish::AssetSource;

/// Wählbare Abtastraten.
pub const SAMPLE_RATES: [u32; 3] = [44_100, 48_000, 96_000];

/// Was exportiert wird.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportRange {
    /// Vom Anfang bis zum Ende des letzten Clips.
    #[default]
    Song,
    /// Der Loop Bereich der Zeitleiste.
    Loop,
}

/// Auflösung der Datei.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportDepth {
    /// 16 Bit Ganzzahl.
    Pcm16,
    /// 24 Bit Ganzzahl.
    #[default]
    Pcm24,
    /// 32 Bit Fließkomma.
    Float32,
}

impl ExportDepth {
    /// Alle Auflösungen in der Reihenfolge des Fensters.
    pub const ALL: [ExportDepth; 3] = [Self::Pcm16, Self::Pcm24, Self::Float32];

    /// Kurzer Name für Fenster und Dateiname.
    pub fn label(self) -> &'static str {
        match self {
            Self::Pcm16 => "16bit",
            Self::Pcm24 => "24bit",
            Self::Float32 => "32float",
        }
    }
}

/// Dateiformat.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportFormat {
    /// WAV.
    #[default]
    Wav,
    /// FLAC, verlustfrei gepackt.
    Flac,
    /// MP3 mit fester Bitrate, über ein Programm auf dem Rechner.
    Mp3,
}

/// Feste Bitrate eines MP3.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportBitrate {
    /// 320 kbit/s.
    #[default]
    K320,
    /// 256 kbit/s.
    K256,
    /// 192 kbit/s.
    K192,
    /// 128 kbit/s.
    K128,
}

impl ExportBitrate {
    /// Alle Bitraten in der Reihenfolge des Fensters.
    pub const ALL: [ExportBitrate; 4] = [Self::K320, Self::K256, Self::K192, Self::K128];

    /// In kbit/s.
    pub fn kbit(self) -> u32 {
        match self {
            Self::K320 => 320,
            Self::K256 => 256,
            Self::K192 => 192,
            Self::K128 => 128,
        }
    }
}

impl ExportFormat {
    /// Alle Formate in der Reihenfolge des Fensters.
    pub const ALL: [ExportFormat; 3] = [Self::Wav, Self::Flac, Self::Mp3];

    /// Name im Fenster.
    pub fn label(self) -> &'static str {
        match self {
            Self::Wav => "WAV",
            Self::Flac => "FLAC",
            Self::Mp3 => "MP3",
        }
    }

    /// Endung der Datei.
    pub fn extension(self) -> &'static str {
        match self {
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Mp3 => "mp3",
        }
    }

    /// Die Auflösungen, die das Format kann. FLAC kennt nur Ganzzahl, MP3 hat stattdessen eine
    /// Bitrate.
    pub fn depths(self) -> &'static [ExportDepth] {
        match self {
            Self::Wav => &ExportDepth::ALL,
            Self::Flac => &[ExportDepth::Pcm16, ExportDepth::Pcm24],
            Self::Mp3 => &[],
        }
    }

    /// Die Abtastraten, die das Format kann. MP3 endet bei 48 kHz.
    pub fn rates(self) -> &'static [u32] {
        match self {
            Self::Wav | Self::Flac => &SAMPLE_RATES,
            Self::Mp3 => &[44_100, 48_000],
        }
    }
}

/// Die Abtastrate als Text, etwa "44.1kHz".
pub fn rate_label(rate: u32) -> String {
    let khz = format!("{}", f64::from(rate) / 1000.0);
    format!("{khz}kHz")
}

/// Die Angaben aus dem Fenster "Exportieren".
#[derive(Clone, Debug, PartialEq)]
pub struct ExportSettings {
    /// Ganzer Song oder Loop Bereich.
    pub range: ExportRange,
    /// Abtastrate der Datei.
    pub sample_rate: u32,
    /// Dateiformat.
    pub format: ExportFormat,
    /// Auflösung.
    pub depth: ExportDepth,
    /// Bitrate, wirkt nur bei MP3.
    pub bitrate: ExportBitrate,
    /// TPDF Dither, wirkt nur bei 16 Bit.
    pub dither: bool,
    /// Ausklang der Effekte hinter dem Bereich.
    pub tail: bool,
    /// Zusätzlich eine Datei je Spur.
    pub stems: bool,
    /// Zielordner.
    pub dir: PathBuf,
    /// Name ohne Endung und ohne Angabe des Formats.
    pub name: String,
}

impl ExportSettings {
    /// Die Vorgaben für Ordner, Name und Abtastrate.
    pub fn new(dir: PathBuf, name: String, sample_rate: u32) -> Self {
        Self {
            range: ExportRange::default(),
            sample_rate,
            format: ExportFormat::default(),
            depth: ExportDepth::default(),
            bitrate: ExportBitrate::default(),
            dither: true,
            tail: true,
            stems: false,
            dir,
            name,
        }
    }

    /// Wechselt das Format. Kann es die Auflösung nicht, gilt die Vorgabe, kann es die
    /// Abtastrate nicht, seine höchste.
    pub fn set_format(&mut self, format: ExportFormat) {
        self.format = format;
        let depths = format.depths();
        if !depths.is_empty() && !depths.contains(&self.depth) {
            self.depth = ExportDepth::default();
        }
        let rates = format.rates();
        if !rates.contains(&self.sample_rate)
            && let Some(&highest) = rates.last()
        {
            self.sample_rate = highest;
        }
    }

    /// Der Dateiname mit Endung.
    pub fn file_name(&self) -> String {
        format!("{}.{}", self.file_stem(), self.format.extension())
    }

    /// Der Dateiname ohne Endung: Name, Rate und Auflösung oder Bitrate.
    pub fn file_stem(&self) -> String {
        let quality = match self.format {
            ExportFormat::Mp3 => format!("{}kbit", self.bitrate.kbit()),
            ExportFormat::Wav | ExportFormat::Flac => self.depth.label().to_owned(),
        };
        let rate = rate_label(self.sample_rate);
        format!("{} {rate} {quality}", self.name.trim())
    }
}

/// Auftrag an die app, mit einer unveränderlichen Kopie des Songs.
#[derive(Clone, Debug)]
pub struct ExportRequest {
    /// Das Projekt, wie die Engine es bekommt (Tempo der Transportleiste, Loop Bereich,
    /// eingefrorene Spuren ersetzt).
    pub project: Arc<Project>,
    /// Die Dateien der Audio Clips, nach Kennung sortiert.
    pub assets: Vec<AssetSource>,
    /// Reglerwerte der Inserts je Spur. Plätze ohne Eintrag bekommen die Standardwerte.
    pub params: Vec<(TrackId, SlotValues)>,
    /// Reglerwerte der Inserts des Masters.
    pub master_params: Vec<SlotValues>,
    /// Master Lautstärke als linearer Faktor.
    pub master_gain: f32,
    /// Die Angaben aus dem Fenster.
    pub settings: ExportSettings,
}

/// Fortschritt (0 bis 1) und Abbruch, geteilt mit dem Hintergrund Thread.
#[derive(Clone, Debug, Default)]
pub struct ExportProgress(Arc<ProgressState>);

#[derive(Debug, Default)]
struct ProgressState {
    fraction: AtomicU32,
    cancelled: AtomicBool,
    notes: Mutex<Vec<String>>,
}

impl ExportProgress {
    /// Bei 0, nicht abgebrochen.
    pub fn new() -> Self {
        Self::default()
    }

    /// Setzt den Fortschritt, außerhalb von 0 bis 1 begrenzt.
    pub fn set(&self, fraction: f32) {
        let f = if fraction.is_finite() {
            fraction.clamp(0.0, 1.0)
        } else {
            0.0
        };
        self.0.fraction.store(f.to_bits(), Ordering::Relaxed);
    }

    /// Der Fortschritt.
    pub fn get(&self) -> f32 {
        f32::from_bits(self.0.fraction.load(Ordering::Relaxed))
    }

    /// Bittet den Export aufzuhören.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
    }

    /// Merkt sich einen Hinweis zu einem Export, der trotzdem gelingt. Doppelte zählen einmal.
    pub fn note(&self, text: String) {
        let mut notes = self.0.notes.lock().unwrap_or_else(PoisonError::into_inner);
        if !notes.contains(&text) {
            notes.push(text);
        }
    }

    /// Alle Hinweise.
    pub fn notes(&self) -> Vec<String> {
        let notes = self.0.notes.lock().unwrap_or_else(PoisonError::into_inner);
        notes.clone()
    }

    /// Ob abgebrochen wurde.
    pub fn is_cancelled(&self) -> bool {
        self.0.cancelled.load(Ordering::Relaxed)
    }
}

/// Warum sich der Song so nicht exportieren lässt, leer wenn es geht: kein Inhalt, kein Loop
/// Bereich oder Inserts, die offline nicht gerendert werden (fremde Plugins). Ein umgangener
/// Platz klingt nicht und stört nicht.
pub fn export_blockers(project: &Project, range: ExportRange) -> Vec<String> {
    let mut found = Vec::new();
    match range {
        ExportRange::Song if project.tracks.iter().all(|t| t.clips.is_empty()) => {
            found.push("Der Song ist leer".to_owned());
        }
        ExportRange::Loop if !project.loop_range.is_some_and(|(a, b)| a < b) => {
            found.push("Es ist kein Loop Bereich gesetzt".to_owned());
        }
        _ => {}
    }
    let mut unknown = |place: &str, slots: &[Slot]| {
        for slot in slots {
            if let Slot::Plugin {
                name,
                bypass: false,
                external: None,
                ..
            } = slot
                && FxKind::from_name(name).is_none()
            {
                found.push(format!(
                    "{place}: Plugin „{name}“ wird offline nicht gerendert"
                ));
            }
        }
    };
    for track in &project.tracks {
        unknown(&format!("Spur {}", track.name), &track.inserts);
    }
    unknown("Master", &project.master_inserts);
    found
}

/// Rendert und schreibt den Export. Die app setzt das um (`rustdaw_app::export`), die
/// Oberfläche ruft es in einem Hintergrund Task.
pub trait Exporter: Send + Sync {
    /// Vorgeschlagener Zielordner (`Bounced Files`), `None` wenn es keinen gibt.
    fn default_dir(&self) -> Option<PathBuf>;
    /// Vorgeschlagene Abtastrate, die der laufenden Engine.
    fn default_rate(&self) -> u32;
    /// Vorgeschlagener Name aus Projektname und Datum.
    fn default_name(&self, project: &str) -> String;
    /// Warum das Format gerade nicht geht, `None` wenn es geht. MP3 braucht ein Programm.
    fn missing(&self, _format: ExportFormat) -> Option<String> {
        None
    }
    /// Exportiert und liefert die geschriebenen Dateien. Nach einem Abbruch
    /// ([`ExportProgress::cancel`]) oder Fehler liegt nichts da.
    fn export(
        &self,
        request: &ExportRequest,
        progress: &ExportProgress,
    ) -> Result<Vec<PathBuf>, String>;
}

/// Vorgabe ohne app: exportiert nichts.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoExporter;

impl Exporter for NoExporter {
    fn default_dir(&self) -> Option<PathBuf> {
        None
    }

    fn default_rate(&self) -> u32 {
        SAMPLE_RATES[1]
    }

    fn default_name(&self, project: &str) -> String {
        project.to_owned()
    }

    fn export(&self, _: &ExportRequest, _: &ExportProgress) -> Result<Vec<PathBuf>, String> {
        Err("Export nicht verfügbar".to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustdaw_model::{Clip, ClipContent, Rgb, Tick, Track, TrackKind};

    fn project_with_clip() -> Project {
        let mut p = Project::new("Lied");
        let id = p.next_track_id();
        let mut track = Track::new(id, "Bass", Rgb(0, 0, 0), TrackKind::Midi);
        track.clips.push(Clip {
            id: p.next_clip_id(),
            start: Tick(0),
            length: Tick(960),
            offset: Tick(0),
            name: "c".into(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
            comp_of: None,
        });
        p.tracks.push(track);
        p
    }

    fn plugin(name: &str, bypass: bool) -> Slot {
        Slot::Plugin {
            name: name.into(),
            bypass,
            external: None,
            sidechain: None,
        }
    }

    #[test]
    fn unknown_plugins_are_reported_with_their_place_unless_bypassed() {
        let mut p = project_with_clip();
        assert!(export_blockers(&p, ExportRange::Song).is_empty());
        p.tracks[0].inserts[0] = plugin("Delay", false);
        p.tracks[0].inserts[1] = plugin("Surge", true);
        p.master_inserts[0] = plugin("EQ", false);
        assert!(export_blockers(&p, ExportRange::Song).is_empty());
        p.tracks[0].inserts[2] = plugin("Vital", false);
        p.master_inserts[1] = plugin("Ozone", false);
        let found = export_blockers(&p, ExportRange::Song);
        assert_eq!(
            found,
            [
                "Spur Bass: Plugin „Vital“ wird offline nicht gerendert",
                "Master: Plugin „Ozone“ wird offline nicht gerendert",
            ]
        );
    }

    #[test]
    fn an_empty_song_and_a_missing_loop_block_the_export() {
        let empty = Project::new("t");
        assert_eq!(
            export_blockers(&empty, ExportRange::Song),
            ["Der Song ist leer"]
        );
        let mut p = project_with_clip();
        assert_eq!(
            export_blockers(&p, ExportRange::Loop),
            ["Es ist kein Loop Bereich gesetzt"]
        );
        p.loop_range = Some((Tick(0), Tick(960)));
        assert!(export_blockers(&p, ExportRange::Loop).is_empty());
    }

    #[test]
    fn the_file_name_carries_rate_and_depth() {
        let mut s = ExportSettings::new("/x".into(), "Lied 2026-12-22".into(), 44_100);
        assert_eq!(s.file_stem(), "Lied 2026-12-22 44.1kHz 24bit");
        s.sample_rate = 96_000;
        s.depth = ExportDepth::Float32;
        assert_eq!(s.file_stem(), "Lied 2026-12-22 96kHz 32float");
        assert_eq!(rate_label(48_000), "48kHz");
    }

    #[test]
    fn defaults_are_24_bit_with_tail_and_dither_and_no_stems() {
        let s = ExportSettings::new("/x".into(), "n".into(), 48_000);
        assert_eq!(s.range, ExportRange::Song);
        assert_eq!(s.depth, ExportDepth::Pcm24);
        assert!(s.dither && s.tail && !s.stems);
    }

    #[test]
    fn flac_offers_only_integer_depths() {
        let mut s = ExportSettings::new("/x".into(), "Lied".into(), 48_000);
        assert_eq!(s.format, ExportFormat::Wav);
        assert_eq!(s.file_name(), "Lied 48kHz 24bit.wav");
        assert_eq!(ExportFormat::Wav.depths(), ExportDepth::ALL);
        assert_eq!(
            ExportFormat::Flac.depths(),
            [ExportDepth::Pcm16, ExportDepth::Pcm24]
        );
        s.depth = ExportDepth::Float32;
        s.set_format(ExportFormat::Flac);
        assert_eq!(s.depth, ExportDepth::Pcm24);
        assert_eq!(s.file_name(), "Lied 48kHz 24bit.flac");
        s.depth = ExportDepth::Pcm16;
        s.set_format(ExportFormat::Flac);
        assert_eq!(s.depth, ExportDepth::Pcm16);
    }

    #[test]
    fn mp3_has_a_bitrate_instead_of_a_depth_and_ends_at_48_khz() {
        let mut s = ExportSettings::new("/x".into(), "Lied".into(), 96_000);
        assert_eq!(s.bitrate, ExportBitrate::K320);
        s.depth = ExportDepth::Float32;
        s.set_format(ExportFormat::Mp3);
        assert_eq!(s.sample_rate, 48_000);
        assert_eq!(s.file_name(), "Lied 48kHz 320kbit.mp3");
        s.sample_rate = 44_100;
        s.bitrate = ExportBitrate::K128;
        s.set_format(ExportFormat::Mp3);
        assert_eq!(s.file_name(), "Lied 44.1kHz 128kbit.mp3");
        // Zurück gilt wieder die Auflösung von vorher.
        s.set_format(ExportFormat::Wav);
        assert_eq!(s.file_name(), "Lied 44.1kHz 32float.wav");
        assert_eq!(ExportFormat::Flac.rates(), SAMPLE_RATES);
        let kbit = ExportBitrate::ALL.map(ExportBitrate::kbit);
        assert_eq!(kbit, [320, 256, 192, 128]);
    }

    #[test]
    fn progress_is_clamped_and_cancel_is_shared() {
        let a = ExportProgress::new();
        let b = a.clone();
        a.set(2.0);
        assert_eq!(b.get(), 1.0);
        a.set(f32::NAN);
        assert_eq!(b.get(), 0.0);
        assert!(!a.is_cancelled());
        b.cancel();
        assert!(a.is_cancelled());
    }
}
