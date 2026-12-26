//! Akkord Erkennung für den gewählten Audio Clip, ohne gpui.
//!
//! Das Trait [`ChordAnalyzer`] setzt die app um (Dekodieren und Analyse), `ui` liest nie selbst
//! Dateien, so wie bei [`crate::tempo_detect::TempoDetector`]. Dieses Modul hält die Logik des
//! Panels: welcher Bereich der Datei zum Clip gehört ([`ChordRequest`]), der Schlüssel des
//! Zwischenspeichers ([`AnalysisKey`]), der Ablauf von Anfrage über Warten bis Ergebnis
//! ([`ChordFlow`]) und die Abbildung der Abschnitte auf die Zeitleiste ([`blocks`]).
//!
//! Ergebnisse stehen in Sekunden ab dem Anfang des analysierten Bereichs. So bleiben sie beim
//! Verschieben des Clips und bei Tempoänderungen gültig, nur [`blocks`] rechnet mit der aktuellen
//! Tempo Karte auf Ticks um. Nichts davon kommt ins Projekt.

use std::collections::VecDeque;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use rustdaw_model::{ChordSym, ClipContent, ClipId, KeyMode, Project, TempoMap, Tick};

use crate::song::import::AssetTable;

/// So viele Ergebnisse hält der Zwischenspeicher, danach fliegt das älteste hinaus.
pub const CACHE_CAPACITY: usize = 16;

/// Ein Abschnitt mit gleichbleibendem Akkord, in Sekunden ab dem Anfang des Bereichs.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordSpan {
    /// Beginn in Sekunden.
    pub start_sec: f64,
    /// Ende in Sekunden.
    pub end_sec: f64,
    /// Name des Akkords, `None` heißt "kein Akkord".
    pub label: Option<String>,
    /// Der Akkord als Zahlen für die Akkord Spur, `None` wie beim Namen.
    pub sym: Option<ChordSym>,
    /// Zuverlässigkeit in `[0, 1]`.
    pub confidence: f32,
}

/// Ergebnis der Analyse eines Bereichs.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordReport {
    /// Name der Tonart wie "C Major", `None` ohne tonales Material.
    pub key: Option<String>,
    /// Dieselbe Tonart als Grundton und Geschlecht.
    pub key_sym: Option<(u8, KeyMode)>,
    /// Die Akkord Abschnitte in zeitlicher Reihenfolge.
    pub spans: Vec<ChordSpan>,
}

/// Erkennt die Akkorde eines Bereichs einer Audio Datei. Der Aufruf darf lange blockieren, die
/// Oberfläche ruft ihn nur aus einem Hintergrund Task.
pub trait ChordAnalyzer: Send + Sync {
    /// Analysiert `len_sec` Sekunden ab `start_sec` der Datei. Die Zeiten des Ergebnisses zählen
    /// ab `start_sec`.
    fn analyze(&self, path: &Path, start_sec: f64, len_sec: f64) -> Result<ChordReport, String>;
}

/// Erkennung, die nichts erkennt. Vorgabe, bis die app eine echte einspeist.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoAnalyzer;

impl ChordAnalyzer for NoAnalyzer {
    fn analyze(&self, _path: &Path, _start: f64, _len: f64) -> Result<ChordReport, String> {
        Err("keine Akkord Erkennung angeschlossen".to_string())
    }
}

/// Was zu analysieren ist: der vom Clip gezeigte Bereich einer Datei und seine Lage im Song.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordRequest {
    /// Pfad der Datei.
    pub path: PathBuf,
    /// Beginn des Bereichs in der Datei, in Sekunden.
    pub src_start_sec: f64,
    /// Länge des Bereichs, in Sekunden.
    pub len_sec: f64,
    /// Beginn und Ende (exklusiv) des Clips auf der Zeitleiste.
    pub clip_start: Tick,
    /// Ende des Clips (exklusiv).
    pub clip_end: Tick,
}

/// Schlüssel des Zwischenspeichers: Datei und Bereich, auf die Millisekunde gerundet. Wo der
/// Clip im Song liegt, spielt keine Rolle.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct AnalysisKey {
    path: PathBuf,
    start_ms: u64,
    len_ms: u64,
}

/// Sekunden in ganze Millisekunden, gerundet. Negativ und NaN ergeben 0.
fn millis(seconds: f64) -> u64 {
    // `as` sättigt und macht aus NaN 0.
    (seconds * 1000.0).round().max(0.0) as u64
}

impl ChordRequest {
    /// Schlüssel für den Zwischenspeicher.
    pub fn key(&self) -> AnalysisKey {
        AnalysisKey {
            path: self.path.clone(),
            start_ms: millis(self.src_start_sec),
            len_ms: millis(self.len_sec),
        }
    }
}

/// Die Anfrage für den Clip `selected`: seine Datei und der Ausschnitt, den er zeigt. Das Material
/// läuft in Originalgeschwindigkeit, der Versatz wird wie bei der Wellenform und im Wiedergabeplan
/// über den Anteil an den nominalen Ticks der Datei gerechnet. `None` ohne Auswahl, bei MIDI, ohne
/// Eintrag in der Tabelle und wenn vom Material nichts übrig bleibt.
pub fn chord_request(
    project: &Project,
    assets: &AssetTable,
    selected: Option<ClipId>,
) -> Option<ChordRequest> {
    let id = selected?;
    let clip = project
        .tracks
        .iter()
        .flat_map(|t| &t.clips)
        .find(|c| c.id == id)?;
    let ClipContent::Audio { asset, .. } = &clip.content else {
        return None;
    };
    let info = assets.get(*asset)?;
    let map = &project.tempo_map;
    let src_start_sec = if clip.offset == Tick::ZERO {
        0.0
    } else if info.nominal_ticks.0 > 0
        && info.duration_seconds.is_finite()
        && info.duration_seconds > 0.0
    {
        clip.offset.0 as f64 / info.nominal_ticks.0 as f64 * info.duration_seconds
    } else {
        map.tick_to_seconds(clip.offset)
    };
    let mut len_sec = map.tick_to_seconds(clip.end()) - map.tick_to_seconds(clip.start);
    if info.duration_seconds.is_finite() && info.duration_seconds > 0.0 {
        len_sec = len_sec.min(info.duration_seconds - src_start_sec);
    }
    // Auch NaN fällt hier heraus.
    if len_sec.is_nan() || len_sec <= 0.0 {
        return None;
    }
    Some(ChordRequest {
        path: info.path.clone(),
        src_start_sec,
        len_sec,
        clip_start: clip.start,
        clip_end: clip.end(),
    })
}

/// Ein Akkordblock auf der Zeitleiste.
#[derive(Clone, Debug, PartialEq)]
pub struct ChordBlock {
    /// Beginn auf der Zeitleiste.
    pub start: Tick,
    /// Ende, exklusiv.
    pub end: Tick,
    /// Name des Akkords, `None` heißt "kein Akkord".
    pub label: Option<String>,
    /// Der Akkord als Zahlen.
    pub sym: Option<ChordSym>,
    /// Zuverlässigkeit in `[0, 1]`.
    pub confidence: f32,
}

/// Legt die Abschnitte des Ergebnisses auf die Zeitleiste: Sekunde 0 des Ergebnisses liegt am
/// Anfang des Clips, die Umrechnung läuft über `tempo`. Blöcke werden auf den Clip begrenzt,
/// leere und rückwärts laufende Abschnitte fallen weg.
pub fn blocks(report: &ChordReport, request: &ChordRequest, tempo: &TempoMap) -> Vec<ChordBlock> {
    let origin = tempo.tick_to_seconds(request.clip_start);
    let to_tick = |sec: f64| {
        tempo
            .seconds_to_tick(origin + sec)
            .max(request.clip_start)
            .min(request.clip_end)
    };
    report
        .spans
        .iter()
        .filter_map(|s| {
            let (start, end) = (to_tick(s.start_sec), to_tick(s.end_sec));
            (end > start).then(|| ChordBlock {
                start,
                end,
                label: s.label.clone(),
                sym: s.sym,
                confidence: s.confidence,
            })
        })
        .collect()
}

/// Position als "Takt.Zählzeit", etwa "3.2".
pub fn position_label(tempo: &TempoMap, tick: Tick) -> String {
    let p = tempo.tick_to_barbeat(tick);
    format!("{}.{}", p.bar, p.beat)
}

/// Zwischenspeicher der Ergebnisse, begrenzt, das älteste fliegt zuerst hinaus.
#[derive(Debug)]
pub struct ChordCache {
    capacity: usize,
    entries: VecDeque<(AnalysisKey, Arc<ChordReport>)>,
}

impl ChordCache {
    /// Leerer Speicher für höchstens `capacity` Ergebnisse (mindestens 1).
    pub fn new(capacity: usize) -> Self {
        Self {
            capacity: capacity.max(1),
            entries: VecDeque::new(),
        }
    }

    /// Der Speicher für das Ergebnis zum Schlüssel.
    pub fn get(&self, key: &AnalysisKey) -> Option<Arc<ChordReport>> {
        self.entries
            .iter()
            .find(|(k, _)| k == key)
            .map(|(_, r)| r.clone())
    }

    /// Legt ein Ergebnis ab und ersetzt ein altes mit demselben Schlüssel.
    pub fn insert(&mut self, key: AnalysisKey, report: Arc<ChordReport>) {
        self.entries.retain(|(k, _)| *k != key);
        self.entries.push_back((key, report));
        while self.entries.len() > self.capacity {
            self.entries.pop_front();
        }
    }

    /// Anzahl der gehaltenen Ergebnisse.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Ob nichts gehalten wird.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Was das Panel zeigt.
#[derive(Clone, Debug, PartialEq)]
pub enum ChordPanel {
    /// Kein Audio Clip gewählt.
    NoClip,
    /// Die Analyse läuft.
    Analyzing,
    /// Das Ergebnis liegt vor.
    Ready(Arc<ChordReport>),
    /// Die Analyse ist gescheitert, mit der Meldung.
    Failed(String),
}

/// Ablauf von Anfrage über Warten bis Ergebnis. Die Shell ruft [`ChordFlow::update`] mit der
/// aktuellen Anfrage, startet bei einem Schlüssel die Analyse im Hintergrund und meldet das
/// Ergebnis mit [`ChordFlow::finish`].
#[derive(Debug)]
pub struct ChordFlow {
    cache: ChordCache,
    current: Option<AnalysisKey>,
    panel: ChordPanel,
}

impl Default for ChordFlow {
    fn default() -> Self {
        Self::new()
    }
}

impl ChordFlow {
    /// Leerer Ablauf ohne Clip.
    pub fn new() -> Self {
        Self {
            cache: ChordCache::new(CACHE_CAPACITY),
            current: None,
            panel: ChordPanel::NoClip,
        }
    }

    /// Was das Panel gerade zeigt.
    pub fn panel(&self) -> &ChordPanel {
        &self.panel
    }

    /// Meldet die aktuelle Anfrage. Gibt den Schlüssel zurück, wenn eine Analyse zu starten ist.
    /// Dieselbe Anfrage startet nie zweimal, auch nicht nach einem Fehler. Ein Ergebnis im
    /// Zwischenspeicher ist sofort fertig.
    pub fn update(&mut self, request: Option<&ChordRequest>) -> Option<AnalysisKey> {
        let Some(request) = request else {
            self.current = None;
            self.panel = ChordPanel::NoClip;
            return None;
        };
        let key = request.key();
        if self.current.as_ref() == Some(&key) {
            return None;
        }
        self.current = Some(key.clone());
        if let Some(report) = self.cache.get(&key) {
            self.panel = ChordPanel::Ready(report);
            return None;
        }
        self.panel = ChordPanel::Analyzing;
        Some(key)
    }

    /// Nimmt ein Ergebnis an. Erfolge kommen in den Zwischenspeicher, auch wenn die Anfrage
    /// inzwischen eine andere ist. Gibt zurück, ob sich die Anzeige geändert hat.
    pub fn finish(&mut self, key: AnalysisKey, result: Result<Arc<ChordReport>, String>) -> bool {
        let current = self.current.as_ref() == Some(&key);
        match result {
            Ok(report) => {
                self.cache.insert(key, report.clone());
                if current {
                    self.panel = ChordPanel::Ready(report);
                }
            }
            Err(message) => {
                if current {
                    self.panel = ChordPanel::Failed(message);
                }
            }
        }
        current
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::song::import::{AssetInfo, AssetTable};
    use rustdaw_model::{
        AssetId, Clip, ClipContent, ClipId, Fades, Project, Rgb, Tick, Track, TrackKind,
    };

    /// Eine 10 s lange Datei, die bei 120 BPM importiert wurde (19200 Ticks).
    fn file(path: &str, seconds: f64, nominal: u64) -> AssetInfo {
        AssetInfo {
            path: PathBuf::from(path),
            duration_seconds: seconds,
            nominal_ticks: Tick(nominal),
            peaks: Vec::new(),
            detail: None,
        }
    }

    fn audio_clip(id: u32, asset: AssetId, start: u64, length: u64, offset: u64) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick(start),
            length: Tick(length),
            offset: Tick(offset),
            name: String::new(),
            color: None,
            content: ClipContent::Audio {
                warp: None,
                asset,
                gain_db: 0.0,
                fades: Fades::NONE,
            },
        }
    }

    fn midi_clip(id: u32) -> Clip {
        Clip {
            comp_of: None,
            id: ClipId(id),
            start: Tick::ZERO,
            length: Tick(1920),
            offset: Tick::ZERO,
            name: String::new(),
            color: None,
            content: ClipContent::Midi { notes: Vec::new() },
        }
    }

    /// Projekt bei 120 BPM (1 s = 1920 Ticks) mit den Clips auf einer Audio Spur.
    fn project_with(clips: Vec<Clip>) -> Project {
        let mut project = Project::new("t");
        let id = project.next_track_id();
        let mut track = Track::new(id, "1", Rgb(1, 2, 3), TrackKind::Audio);
        track.clips = clips;
        project.tracks.push(track);
        project
    }

    fn setup(
        clip: impl FnOnce(AssetId) -> Clip,
        seconds: f64,
        nominal: u64,
    ) -> (Project, AssetTable) {
        let mut assets = AssetTable::new();
        let id = assets.register(file("/m/pad.wav", seconds, nominal));
        (project_with(vec![clip(id)]), assets)
    }

    fn request(path: &str, src_start: f64, len: f64, start: u64, end: u64) -> ChordRequest {
        ChordRequest {
            path: PathBuf::from(path),
            src_start_sec: src_start,
            len_sec: len,
            clip_start: Tick(start),
            clip_end: Tick(end),
        }
    }

    fn span(start: f64, end: f64, label: Option<&str>) -> ChordSpan {
        ChordSpan {
            start_sec: start,
            end_sec: end,
            label: label.map(str::to_string),
            sym: None,
            confidence: 0.8,
        }
    }

    fn report(spans: Vec<ChordSpan>) -> ChordReport {
        ChordReport {
            key: Some("C Major".to_string()),
            key_sym: None,
            spans,
        }
    }

    // --- Anfrage aus dem gewählten Clip ---

    #[test]
    fn a_whole_file_clip_covers_its_duration() {
        // Clip ab 2 s, 2 s lang, ohne Versatz.
        let (project, assets) = setup(|a| audio_clip(1, a, 3840, 3840, 0), 10.0, 19_200);
        let req = chord_request(&project, &assets, Some(ClipId(1))).expect("request");
        assert_eq!(req.path, PathBuf::from("/m/pad.wav"));
        assert!((req.src_start_sec - 0.0).abs() < 1e-9);
        assert!((req.len_sec - 2.0).abs() < 1e-9);
        assert_eq!((req.clip_start, req.clip_end), (Tick(3840), Tick(7680)));
    }

    #[test]
    fn the_offset_follows_the_nominal_ticks_of_the_file() {
        // Die Datei ist 5 s lang und hat 19200 nominale Ticks: 1920 Ticks Versatz sind 0,5 s.
        let (project, assets) = setup(|a| audio_clip(1, a, 0, 3840, 1920), 5.0, 19_200);
        let req = chord_request(&project, &assets, Some(ClipId(1))).expect("request");
        assert!(
            (req.src_start_sec - 0.5).abs() < 1e-9,
            "{}",
            req.src_start_sec
        );
        assert!((req.len_sec - 2.0).abs() < 1e-9);
    }

    #[test]
    fn the_length_stops_at_the_end_of_the_file() {
        // 3 s Datei, 2 s Versatz: nur 1 s Material bleibt, obwohl der Clip 4 s lang ist.
        let (project, assets) = setup(|a| audio_clip(1, a, 0, 7680, 3840), 3.0, 5760);
        let req = chord_request(&project, &assets, Some(ClipId(1))).expect("request");
        assert!(
            (req.src_start_sec - 2.0).abs() < 1e-9,
            "{}",
            req.src_start_sec
        );
        assert!((req.len_sec - 1.0).abs() < 1e-9, "{}", req.len_sec);
    }

    #[test]
    fn no_selection_midi_and_unknown_files_give_no_request() {
        let (project, assets) = setup(|a| audio_clip(1, a, 0, 1920, 0), 10.0, 19_200);
        assert!(chord_request(&project, &assets, None).is_none());
        assert!(chord_request(&project, &assets, Some(ClipId(9))).is_none());
        assert!(chord_request(&project, &AssetTable::new(), Some(ClipId(1))).is_none());
        let midi = project_with(vec![midi_clip(2)]);
        assert!(chord_request(&midi, &assets, Some(ClipId(2))).is_none());
    }

    #[test]
    fn an_offset_past_the_file_gives_no_request() {
        let (project, assets) = setup(|a| audio_clip(1, a, 0, 1920, 19_200), 5.0, 19_200);
        assert!(chord_request(&project, &assets, Some(ClipId(1))).is_none());
    }

    // --- Schlüssel des Zwischenspeichers ---

    #[test]
    fn the_key_is_path_plus_range() {
        let a = request("/m/a.wav", 0.0, 2.0, 0, 3840).key();
        // Ein Versatz der Clipposition auf der Zeitleiste ändert die Analyse nicht.
        assert_eq!(a, request("/m/a.wav", 0.0, 2.0, 7680, 11_520).key());
        assert_ne!(a, request("/m/b.wav", 0.0, 2.0, 0, 3840).key());
        assert_ne!(a, request("/m/a.wav", 0.5, 2.0, 0, 3840).key());
        assert_ne!(a, request("/m/a.wav", 0.0, 1.5, 0, 3840).key());
    }

    #[test]
    fn the_key_ignores_rounding_noise_below_a_millisecond() {
        let a = request("/m/a.wav", 0.5, 2.0, 0, 3840).key();
        let b = request("/m/a.wav", 0.500_000_1, 1.999_999_9, 0, 3840).key();
        assert_eq!(a, b);
    }

    // --- Abschnitte auf die Zeitleiste legen ---

    #[test]
    fn spans_start_at_the_clip_not_at_the_file() {
        let tempo = Project::new("t").tempo_map;
        // Clip ab 2 s (Tick 3840), Material ab 1 s: der erste Abschnitt beginnt am Clipanfang.
        let req = request("/m/a.wav", 1.0, 2.0, 3840, 7680);
        let r = report(vec![span(0.0, 1.0, Some("C")), span(1.0, 2.0, Some("G"))]);
        let blocks = blocks(&r, &req, &tempo);
        assert_eq!(blocks.len(), 2);
        assert_eq!((blocks[0].start, blocks[0].end), (Tick(3840), Tick(5760)));
        assert_eq!((blocks[1].start, blocks[1].end), (Tick(5760), Tick(7680)));
        assert_eq!(blocks[0].label.as_deref(), Some("C"));
        assert_eq!(blocks[1].label.as_deref(), Some("G"));
    }

    #[test]
    fn blocks_are_cut_at_the_clip_end() {
        let tempo = Project::new("t").tempo_map;
        // Clip nur 1,5 s lang, die Analyse reicht darüber hinaus.
        let req = request("/m/a.wav", 0.0, 1.5, 0, 2880);
        let r = report(vec![
            span(0.0, 1.0, Some("C")),
            span(1.0, 3.0, Some("F")),
            span(3.0, 4.0, Some("G")),
        ]);
        let blocks = blocks(&r, &req, &tempo);
        assert_eq!(blocks.len(), 2);
        assert_eq!(blocks[1].end, Tick(2880));
    }

    #[test]
    fn no_chord_spans_stay_as_blocks_without_a_label() {
        let tempo = Project::new("t").tempo_map;
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        let r = report(vec![span(0.0, 1.0, None), span(1.0, 2.0, Some("Am"))]);
        let blocks = blocks(&r, &req, &tempo);
        assert_eq!(blocks[0].label, None);
        assert_eq!(blocks[1].label.as_deref(), Some("Am"));
    }

    #[test]
    fn empty_and_backwards_spans_are_dropped() {
        let tempo = Project::new("t").tempo_map;
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        let r = report(vec![
            span(0.5, 0.5, Some("C")),
            span(1.0, 0.5, Some("D")),
            span(1.0, 2.0, Some("E")),
        ]);
        let blocks = blocks(&r, &req, &tempo);
        assert_eq!(blocks.len(), 1);
        assert_eq!(blocks[0].label.as_deref(), Some("E"));
    }

    #[test]
    fn the_tempo_map_decides_the_ticks() {
        let mut project = Project::new("t");
        project.tempo_map = rustdaw_model::TempoMap::new(60.0, rustdaw_model::TimeSig::COMMON);
        // Bei 60 BPM ist 1 s ein Viertel, also 960 Ticks.
        let req = request("/m/a.wav", 0.0, 2.0, 960, 2880);
        let r = report(vec![span(0.0, 1.0, Some("C")), span(1.0, 2.0, Some("G"))]);
        let blocks = blocks(&r, &req, &project.tempo_map);
        assert_eq!((blocks[0].start, blocks[0].end), (Tick(960), Tick(1920)));
        assert_eq!(blocks[1].end, Tick(2880));
    }

    #[test]
    fn positions_read_as_bar_and_beat() {
        let tempo = Project::new("t").tempo_map;
        assert_eq!(position_label(&tempo, Tick::ZERO), "1.1");
        assert_eq!(position_label(&tempo, Tick(960)), "1.2");
        assert_eq!(position_label(&tempo, Tick(3840)), "2.1");
    }

    // --- Zwischenspeicher ---

    fn ready(label: &str) -> Arc<ChordReport> {
        Arc::new(report(vec![span(0.0, 1.0, Some(label))]))
    }

    #[test]
    fn the_cache_returns_what_it_stored() {
        let mut cache = ChordCache::new(2);
        let key = request("/m/a.wav", 0.0, 1.0, 0, 1920).key();
        assert!(cache.get(&key).is_none());
        cache.insert(key.clone(), ready("C"));
        assert_eq!(
            cache.get(&key).expect("hit").spans[0].label.as_deref(),
            Some("C")
        );
    }

    #[test]
    fn the_cache_drops_the_oldest_entry_when_full() {
        let mut cache = ChordCache::new(2);
        let k = |p: &str| request(p, 0.0, 1.0, 0, 1920).key();
        cache.insert(k("/m/a.wav"), ready("A"));
        cache.insert(k("/m/b.wav"), ready("B"));
        cache.insert(k("/m/c.wav"), ready("C"));
        assert_eq!(cache.len(), 2);
        assert!(cache.get(&k("/m/a.wav")).is_none());
        assert!(cache.get(&k("/m/b.wav")).is_some());
        assert!(cache.get(&k("/m/c.wav")).is_some());
    }

    #[test]
    fn inserting_a_key_twice_replaces_it() {
        let mut cache = ChordCache::new(2);
        let key = request("/m/a.wav", 0.0, 1.0, 0, 1920).key();
        cache.insert(key.clone(), ready("old"));
        cache.insert(key.clone(), ready("new"));
        assert_eq!(cache.len(), 1);
        assert_eq!(
            cache.get(&key).expect("hit").spans[0].label.as_deref(),
            Some("new")
        );
    }

    // --- Ablauf Anfrage, Analyse, Ergebnis ---

    #[test]
    fn without_a_request_the_panel_asks_for_a_clip() {
        let mut flow = ChordFlow::new();
        assert_eq!(flow.update(None), None);
        assert_eq!(*flow.panel(), ChordPanel::NoClip);
    }

    #[test]
    fn a_new_request_starts_one_analysis_and_shows_the_wait() {
        let mut flow = ChordFlow::new();
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        assert_eq!(flow.update(Some(&req)), Some(req.key()));
        assert_eq!(*flow.panel(), ChordPanel::Analyzing);
        // Jeder weitere Takt mit derselben Anfrage startet nichts.
        assert_eq!(flow.update(Some(&req)), None);
        assert_eq!(*flow.panel(), ChordPanel::Analyzing);
    }

    #[test]
    fn the_result_arrives_and_is_shown() {
        let mut flow = ChordFlow::new();
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&req));
        assert!(flow.finish(req.key(), Ok(ready("C"))));
        assert!(matches!(flow.panel(), ChordPanel::Ready(_)));
        assert_eq!(flow.update(Some(&req)), None);
    }

    #[test]
    fn a_failure_is_shown_and_not_retried_every_tick() {
        let mut flow = ChordFlow::new();
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&req));
        flow.finish(req.key(), Err("kaputt".to_string()));
        assert_eq!(*flow.panel(), ChordPanel::Failed("kaputt".to_string()));
        assert_eq!(flow.update(Some(&req)), None);
    }

    #[test]
    fn a_cached_result_needs_no_analysis() {
        let mut flow = ChordFlow::new();
        let a = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        let b = request("/m/b.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&a));
        flow.finish(a.key(), Ok(ready("A")));
        flow.update(Some(&b));
        flow.finish(b.key(), Ok(ready("B")));
        // Zurück zu a: aus dem Speicher, sofort fertig.
        assert_eq!(flow.update(Some(&a)), None);
        match flow.panel() {
            ChordPanel::Ready(r) => assert_eq!(r.spans[0].label.as_deref(), Some("A")),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn a_late_result_for_an_old_request_is_cached_but_not_shown() {
        let mut flow = ChordFlow::new();
        let a = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        let b = request("/m/b.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&a));
        flow.update(Some(&b));
        assert!(!flow.finish(a.key(), Ok(ready("A"))));
        assert_eq!(*flow.panel(), ChordPanel::Analyzing);
        // Später bei a angekommen kostet es keine Analyse mehr.
        assert_eq!(flow.update(Some(&a)), None);
        assert!(matches!(flow.panel(), ChordPanel::Ready(_)));
    }

    #[test]
    fn losing_the_clip_resets_the_panel_and_a_return_restarts_nothing_cached() {
        let mut flow = ChordFlow::new();
        let req = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&req));
        flow.finish(req.key(), Ok(ready("A")));
        assert_eq!(flow.update(None), None);
        assert_eq!(*flow.panel(), ChordPanel::NoClip);
        assert_eq!(flow.update(Some(&req)), None);
        assert!(matches!(flow.panel(), ChordPanel::Ready(_)));
    }

    #[test]
    fn a_failed_request_is_tried_again_after_the_clip_changed_and_returned() {
        let mut flow = ChordFlow::new();
        let a = request("/m/a.wav", 0.0, 2.0, 0, 3840);
        flow.update(Some(&a));
        flow.finish(a.key(), Err("x".to_string()));
        flow.update(None);
        assert_eq!(flow.update(Some(&a)), Some(a.key()));
    }

    #[test]
    fn the_default_analyzer_reports_that_nothing_is_attached() {
        let err = NoAnalyzer
            .analyze(Path::new("/m/a.wav"), 0.0, 1.0)
            .expect_err("no analysis");
        assert!(err.contains("keine"));
    }
}
