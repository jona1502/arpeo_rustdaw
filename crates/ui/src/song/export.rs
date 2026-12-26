//! Den Song exportieren (ADR 0054): Einstellungen, Auftrag an die app und was sich vorab nicht
//! exportieren lässt, ohne gpui. Das Rechnen und Schreiben erledigt die app ([`Exporter`]).

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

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

/// Welche Dateien entstehen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ExportContent {
    /// Der fertige Song in einer Datei.
    #[default]
    Song,
    /// Dazu eine Datei je Spur.
    SongAndStems,
    /// Nur eine Datei je Spur.
    Stems,
}

impl ExportContent {
    /// Alle Möglichkeiten in der Reihenfolge des Fensters.
    pub const ALL: [ExportContent; 3] = [Self::Song, Self::SongAndStems, Self::Stems];

    /// Name im Fenster.
    pub fn label(self) -> &'static str {
        match self {
            Self::Song => "Song",
            Self::SongAndStems => "Song und Stems",
            Self::Stems => "Nur Stems",
        }
    }

    /// Ob der fertige Song dabei ist.
    pub fn song(self) -> bool {
        self != Self::Stems
    }

    /// Ob Stems dabei sind.
    pub fn stems(self) -> bool {
        self != Self::Song
    }
}

/// Wie eine Spur im Song gerade klingt.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StemState {
    /// Zu hören.
    Heard,
    /// Stumm geschaltet.
    Muted,
    /// Eine andere Spur steht auf Solo.
    NotSolo,
    /// Ohne Inhalt.
    Empty,
}

/// Eine Spur in der Auswahl der Stems.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StemChoice {
    /// Die Spur.
    pub track: TrackId,
    /// Ihr Name.
    pub name: String,
    /// Wie sie gerade klingt.
    pub state: StemState,
    /// Ob sie eigenen Inhalt hat, nur dann geht sie ohne Effekte.
    pub own: bool,
    /// Ob sie eingefroren ist, ihre Effekte stecken dann schon im Klang.
    pub frozen: bool,
    /// Ob sie im Song klingt, so wie das gewählte Scratch Pad ihn spielt.
    pub in_song: bool,
    /// Ob sie im Loop Bereich klingt.
    pub in_loop: bool,
}

impl StemChoice {
    /// Ob sie in `range` klingt, von Mute und Solo abgesehen.
    pub fn sounds(&self, range: ExportRange) -> bool {
        match range {
            ExportRange::Song => self.in_song,
            ExportRange::Loop => self.in_loop,
        }
    }

    /// Ob es von ihr eine Datei geben kann, ohne Effekte (`dry`) oder mit.
    pub fn possible(&self, dry: bool) -> bool {
        self.state != StemState::Empty && (self.own || !dry)
    }

    /// Hinweis neben dem Namen.
    pub fn note(&self, dry: bool, range: ExportRange) -> Option<&'static str> {
        match self.state {
            StemState::Empty => Some("leer"),
            _ if dry && !self.own => Some("Bus, nur mit Effekten"),
            _ if !self.sounds(range) => Some("im Bereich leer"),
            StemState::Muted => Some("stumm"),
            StemState::NotSolo => Some("nicht im Solo"),
            StemState::Heard if dry && self.frozen => Some("eingefroren, mit Effekten"),
            StemState::Heard if !self.own => Some("Bus, enthält die Spuren darin"),
            StemState::Heard => None,
        }
    }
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
    /// Gewählte Abtastrate. Was in die Datei kommt, sagt [`ExportSettings::rate`].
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
    /// Der Song, die Stems oder beides.
    pub content: ExportContent,
    /// Die Spuren, die einen Stem bekommen.
    pub stem_tracks: Vec<TrackId>,
    /// Stems ohne Effekte: vor Inserts und Fader, ein Instrument bleibt.
    pub dry: bool,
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
            content: ExportContent::default(),
            stem_tracks: Vec::new(),
            dry: false,
            dir,
            name,
        }
    }

    /// Wechselt das Format. Kann es die Auflösung nicht, gilt die Vorgabe.
    pub fn set_format(&mut self, format: ExportFormat) {
        self.format = format;
        let depths = format.depths();
        if !depths.is_empty() && !depths.contains(&self.depth) {
            self.depth = ExportDepth::default();
        }
    }

    /// Die Abtastrate der Datei: die gewählte, oder die höchste, die das Format kann.
    pub fn rate(&self) -> u32 {
        let rates = self.format.rates();
        let highest = rates.last().copied().unwrap_or(self.sample_rate);
        if rates.contains(&self.sample_rate) {
            self.sample_rate
        } else {
            highest
        }
    }

    /// Der Dateiname mit Endung.
    pub fn file_name(&self) -> String {
        format!("{}.{}", self.file_stem(), self.format.extension())
    }

    /// Der Ordner der Stems im Zielordner.
    pub fn stem_folder(&self) -> String {
        format!("{} Stems", self.name.trim())
    }

    /// Der Dateiname ohne Endung: Name, Rate und Auflösung oder Bitrate.
    pub fn file_stem(&self) -> String {
        let quality = match self.format {
            ExportFormat::Mp3 => format!("{}kbit", self.bitrate.kbit()),
            ExportFormat::Wav | ExportFormat::Flac => self.depth.label().to_owned(),
        };
        let rate = rate_label(self.rate());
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

/// Fortschritt (0 bis 1), woran gerade gerechnet wird, und Abbruch, geteilt mit dem Hintergrund Thread.
#[derive(Clone, Debug, Default)]
pub struct ExportProgress(Arc<ProgressState>);

#[derive(Debug, Default)]
struct ProgressState {
    fraction: AtomicU32,
    cancelled: AtomicBool,
    step: Mutex<String>,
    stems_lowered: AtomicU32,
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

    /// Sagt, woran gerade gerechnet wird, etwa "Stem 2 von 5: Kick".
    pub fn set_step(&self, step: String) {
        *self.0.step.lock().unwrap_or_else(|e| e.into_inner()) = step;
    }

    /// Woran gerade gerechnet wird, leer am Anfang.
    pub fn step(&self) -> String {
        let step = self.0.step.lock().unwrap_or_else(|e| e.into_inner());
        step.clone()
    }

    /// Merkt sich, um wie viel dB alle Stems leiser geschrieben werden.
    pub fn set_stems_lowered(&self, db: f32) {
        let bits = db.to_bits();
        self.0.stems_lowered.store(bits, Ordering::Relaxed);
    }

    /// Um wie viel dB alle Stems leiser sind, damit keiner übersteuert, 0 ohne Absenkung.
    pub fn stems_lowered(&self) -> f32 {
        f32::from_bits(self.0.stems_lowered.load(Ordering::Relaxed))
    }

    /// Bittet den Export aufzuhören.
    pub fn cancel(&self) {
        self.0.cancelled.store(true, Ordering::Relaxed);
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
    /// Alle Spuren des Songs für die Auswahl der Stems, in ihrer Reihenfolge.
    fn stem_choices(&self, request: &ExportRequest) -> Vec<StemChoice>;
    /// Exportiert und liefert die geschriebenen Dateien, erst den Song, dann die Stems. Nach einem Abbruch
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

    fn stem_choices(&self, _: &ExportRequest) -> Vec<StemChoice> {
        Vec::new()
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
        assert!(s.dither && s.tail && !s.dry);
        assert_eq!(s.content, ExportContent::Song);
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
        assert_eq!(s.rate(), 48_000);
        assert_eq!(s.file_name(), "Lied 48kHz 320kbit.mp3");
        // Nur geliehen: beim WAV gilt wieder die gewählte Rate.
        s.set_format(ExportFormat::Wav);
        assert_eq!(s.file_name(), "Lied 96kHz 32float.wav");
        s.set_format(ExportFormat::Mp3);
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
    fn stems_go_into_a_folder_named_after_the_song() {
        let s = ExportSettings::new("/x".into(), " Lied 2026 ".into(), 48_000);
        assert_eq!(s.stem_folder(), "Lied 2026 Stems");
        let parts = ExportContent::ALL.map(|c| (c.song(), c.stems()));
        assert_eq!(parts, [(true, false), (true, true), (false, true)]);
        for c in &ExportContent::ALL[1..] {
            assert!(c.label().contains("Stems"));
        }
    }

    #[test]
    fn a_track_says_why_it_is_not_ticked_or_not_possible() {
        let of = |state, own, frozen| StemChoice {
            track: TrackId(1),
            name: "x".into(),
            state,
            own,
            frozen,
            in_song: true,
            in_loop: true,
        };
        let check = |c: StemChoice, wet: (bool, Option<&str>), dry: (bool, Option<&str>)| {
            assert_eq!(
                (c.possible(false), c.note(false, ExportRange::Song)),
                wet,
                "{c:?}"
            );
            assert_eq!(
                (c.possible(true), c.note(true, ExportRange::Song)),
                dry,
                "{c:?}"
            );
        };
        check(
            of(StemState::Heard, true, false),
            (true, None),
            (true, None),
        );
        let muted = (true, Some("stumm"));
        check(of(StemState::Muted, true, true), muted, muted);
        let empty = (false, Some("leer"));
        check(of(StemState::Empty, false, false), empty, empty);
        let bus = (true, Some("Bus, enthält die Spuren darin"));
        let only_wet = (false, Some("Bus, nur mit Effekten"));
        check(of(StemState::Heard, false, false), bus, only_wet);
        let frozen = (true, Some("eingefroren, mit Effekten"));
        check(of(StemState::Heard, true, true), (true, None), frozen);
        // Außerhalb des Bereichs geht sie noch: ihr Hall kann hineinklingen.
        let outside = StemChoice {
            in_loop: false,
            ..of(StemState::Heard, true, false)
        };
        assert!(outside.possible(false));
        assert_eq!(outside.note(false, ExportRange::Song), None);
        let hint = Some("im Bereich leer");
        assert_eq!(outside.note(false, ExportRange::Loop), hint);
    }

    #[test]
    fn progress_is_clamped_and_cancel_is_shared() {
        let a = ExportProgress::new();
        let b = a.clone();
        a.set(2.0);
        assert_eq!(b.get(), 1.0);
        a.set(f32::NAN);
        assert_eq!(b.get(), 0.0);
        assert_eq!(b.step(), "");
        a.set_step("Stem 1 von 2: Kick".into());
        assert_eq!(b.step(), "Stem 1 von 2: Kick");
        assert_eq!(b.stems_lowered(), 0.0);
        a.set_stems_lowered(3.2);
        assert_eq!(b.stems_lowered(), 3.2);
        assert!(!a.is_cancelled());
        b.cancel();
        assert!(a.is_cancelled());
    }
}
