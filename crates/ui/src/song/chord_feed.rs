//! Verbindet Projekt, Dateitabelle und Zwischenspeicher der Akkord Spur, ohne gpui: welche
//! Clips der Bezugsspur analysiert werden müssen und wie aus den fertigen Ergebnissen die Blöcke
//! der Zeitleiste werden.
//!
//! Die Analyse selbst läuft über denselben Port wie das Akkord Panel ([`ChordAnalyzer`]) und
//! hält ihre Ergebnisse im selben Zwischenspeicher Typ ([`ChordCache`]).
//!
//! [`ChordAnalyzer`]: crate::chords::ChordAnalyzer

use std::collections::HashSet;
use std::sync::Arc;

use rustdaw_model::{ClipContent, Project, TrackId};

use crate::chords::{
    AnalysisKey, ChordBlock, ChordCache, ChordReport, ChordRequest, chord_request,
};
use crate::song::import::AssetTable;
use crate::timeline::chordlane::lane_blocks;

/// So viele Ergebnisse hält der Zwischenspeicher der Spur: mehr als das Panel, ein Song hat
/// viele Clips.
pub const LANE_CACHE_CAPACITY: usize = 64;

/// Die Anfragen aller Audio Clips der Spur `reference`, nach Beginn sortiert. Clips ohne Eintrag
/// in der Dateitabelle fehlen.
pub fn lane_requests(
    project: &Project,
    assets: &AssetTable,
    reference: Option<TrackId>,
) -> Vec<ChordRequest> {
    let Some(track) = reference.and_then(|id| project.track(id)) else {
        return Vec::new();
    };
    let mut requests: Vec<ChordRequest> = track
        .clips
        .iter()
        .filter(|c| matches!(c.content, ClipContent::Audio { .. }))
        .filter_map(|c| chord_request(project, assets, Some(c.id)))
        .collect();
    requests.sort_by_key(|r| r.clip_start);
    requests
}

/// Zwischenspeicher und Buchführung der Analysen der Spur.
#[derive(Debug)]
pub struct LaneJobs {
    cache: ChordCache,
    pending: HashSet<AnalysisKey>,
    failed: HashSet<AnalysisKey>,
}

impl Default for LaneJobs {
    fn default() -> Self {
        Self::new()
    }
}

impl LaneJobs {
    /// Leerer Speicher.
    pub fn new() -> Self {
        Self {
            cache: ChordCache::new(LANE_CACHE_CAPACITY),
            pending: HashSet::new(),
            failed: HashSet::new(),
        }
    }

    /// Die Anfragen aus `requests`, die noch keine Analyse haben, laufen oder gescheitert sind,
    /// je Schlüssel eine. Sie gelten danach als laufend.
    pub fn start(&mut self, requests: &[ChordRequest]) -> Vec<(AnalysisKey, ChordRequest)> {
        let mut started = Vec::new();
        for request in requests {
            let key = request.key();
            if self.cache.get(&key).is_some()
                || self.pending.contains(&key)
                || self.failed.contains(&key)
            {
                continue;
            }
            self.pending.insert(key.clone());
            started.push((key, request.clone()));
        }
        started
    }

    /// Nimmt ein Ergebnis an. Gescheiterte Anfragen werden nicht erneut versucht.
    pub fn finish(&mut self, key: AnalysisKey, result: Result<Arc<ChordReport>, String>) {
        self.pending.remove(&key);
        match result {
            Ok(report) => self.cache.insert(key, report),
            Err(_) => {
                self.failed.insert(key);
            }
        }
    }

    /// Die fertigen Ergebnisse zu `requests`, Anfragen ohne Ergebnis fehlen.
    pub fn parts(&self, requests: &[ChordRequest]) -> Vec<(ChordRequest, Arc<ChordReport>)> {
        requests
            .iter()
            .filter_map(|r| self.cache.get(&r.key()).map(|report| (r.clone(), report)))
            .collect()
    }
}

/// Die Blöcke der Spur aus den fertigen Ergebnissen.
pub fn build_blocks(
    project: &Project,
    assets: &AssetTable,
    reference: Option<TrackId>,
    jobs: &LaneJobs,
) -> Vec<ChordBlock> {
    let requests = lane_requests(project, assets, reference);
    lane_blocks(&jobs.parts(&requests), &project.tempo_map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chords::ChordSpan;
    use crate::song::import::AssetInfo;
    use rustdaw_model::{AssetId, Clip, ClipId, Fades, Note, Rgb, Tick, Track, TrackKind};
    use std::path::PathBuf;

    fn clip(id: u32, asset: AssetId, start: u64, length: u64, offset: u64) -> Clip {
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

    fn info(path: &str) -> AssetInfo {
        AssetInfo {
            path: PathBuf::from(path),
            duration_seconds: 4.0,
            nominal_ticks: Tick(7680),
            peaks: Vec::new(),
            detail: None,
        }
    }

    /// Spur 1 (Audio) mit drei Clips (einer ohne Dateieintrag, einer mit Offset, später
    /// angelegt, aber früher liegend), Spur 2 (Audio) mit einem Clip, Spur 3 (MIDI).
    fn setup() -> (Project, AssetTable) {
        let mut assets = AssetTable::new();
        let a = assets.register(info("/m/a.wav"));
        let b = assets.register(info("/m/b.wav"));
        let mut t1 = Track::new(TrackId(1), "A", Rgb(1, 2, 3), TrackKind::Audio);
        t1.clips = vec![
            clip(1, a, 7680, 3840, 960),
            clip(2, a, 0, 3840, 0),
            clip(3, AssetId(99), 20_000, 3840, 0),
        ];
        let mut t2 = Track::new(TrackId(2), "B", Rgb(1, 2, 3), TrackKind::Audio);
        t2.clips = vec![clip(4, b, 0, 3840, 0)];
        let mut t3 = Track::new(TrackId(3), "M", Rgb(1, 2, 3), TrackKind::Midi);
        t3.clips = vec![Clip {
            content: ClipContent::Midi {
                notes: vec![Note {
                    start: Tick(0),
                    length: Tick(10),
                    pitch: 60,
                    velocity: 100,
                }],
            },
            ..clip(5, a, 0, 100, 0)
        }];
        let mut p = Project::new("T");
        p.tracks = vec![t1, t2, t3];
        (p, assets)
    }

    fn report(label: &str) -> Arc<ChordReport> {
        Arc::new(ChordReport {
            key: None,
            key_sym: None,
            spans: vec![ChordSpan {
                start_sec: 0.0,
                end_sec: 10.0,
                label: Some(label.to_string()),
                sym: None,
                confidence: 0.9,
            }],
        })
    }

    #[test]
    fn requests_cover_the_audio_clips_of_the_reference_in_time_order() {
        let (p, assets) = setup();
        let reqs = lane_requests(&p, &assets, Some(TrackId(1)));
        // Der Clip ohne Dateieintrag fehlt, der frühere kommt zuerst.
        let spans: Vec<(u64, u64)> = reqs
            .iter()
            .map(|r| (r.clip_start.0, r.clip_end.0))
            .collect();
        assert_eq!(spans, vec![(0, 3840), (7680, 11_520)]);
        assert!(
            reqs.iter()
                .all(|r| r.path.as_path() == std::path::Path::new("/m/a.wav"))
        );
    }

    #[test]
    fn a_clip_offset_moves_the_analysed_range_in_the_file() {
        let (p, assets) = setup();
        let reqs = lane_requests(&p, &assets, Some(TrackId(1)));
        assert_eq!(reqs[0].src_start_sec, 0.0);
        // 960 von 7680 Ticks bei 4 s Dauer sind 0,5 s.
        assert!((reqs[1].src_start_sec - 0.5).abs() < 1e-9);
    }

    #[test]
    fn midi_tracks_and_unknown_tracks_have_no_requests() {
        let (p, assets) = setup();
        assert!(lane_requests(&p, &assets, Some(TrackId(3))).is_empty());
        assert!(lane_requests(&p, &assets, Some(TrackId(9))).is_empty());
        assert!(lane_requests(&p, &assets, None).is_empty());
    }

    #[test]
    fn starting_returns_each_missing_analysis_once() {
        let (p, assets) = setup();
        let reqs = lane_requests(&p, &assets, Some(TrackId(1)));
        let mut jobs = LaneJobs::new();
        assert_eq!(jobs.start(&reqs).len(), 2);
        // Sie laufen schon.
        assert!(jobs.start(&reqs).is_empty());
    }

    #[test]
    fn finished_results_are_not_started_again_and_failures_are_not_retried() {
        let (p, assets) = setup();
        let reqs = lane_requests(&p, &assets, Some(TrackId(1)));
        let mut jobs = LaneJobs::new();
        let started = jobs.start(&reqs);
        let mut it = started.into_iter();
        let (k1, _) = it.next().expect("erste");
        let (k2, _) = it.next().expect("zweite");
        jobs.finish(k1, Ok(report("C")));
        jobs.finish(k2, Err("kaputt".to_string()));
        assert!(jobs.start(&reqs).is_empty());
        assert_eq!(jobs.parts(&reqs).len(), 1);
    }

    #[test]
    fn two_clips_of_the_same_range_share_one_analysis() {
        let (mut p, assets) = setup();
        let a = AssetId(0);
        p.tracks[0].clips = vec![clip(1, a, 0, 3840, 0), clip(2, a, 7680, 3840, 0)];
        let reqs = lane_requests(&p, &assets, Some(TrackId(1)));
        let mut jobs = LaneJobs::new();
        assert_eq!(jobs.start(&reqs).len(), 1);
    }

    #[test]
    fn blocks_follow_the_clips_and_change_when_a_clip_moves() {
        let (mut p, assets) = setup();
        let reqs = lane_requests(&p, &assets, Some(TrackId(1)));
        let mut jobs = LaneJobs::new();
        for (key, req) in jobs.start(&reqs) {
            let label = if req.src_start_sec == 0.0 { "C" } else { "G" };
            jobs.finish(key, Ok(report(label)));
        }
        let blocks = build_blocks(&p, &assets, Some(TrackId(1)), &jobs);
        let spans: Vec<(u64, u64, &str)> = blocks
            .iter()
            .map(|b| (b.start.0, b.end.0, b.label.as_deref().unwrap_or("")))
            .collect();
        assert_eq!(spans, vec![(0, 3840, "C"), (7680, 11_520, "G")]);
        // Der zweite Clip wandert, das Ergebnis aus dem Speicher gilt weiter.
        p.tracks[0].clips[0].start = Tick(1_000);
        let blocks = build_blocks(&p, &assets, Some(TrackId(1)), &jobs);
        assert_eq!(blocks[1].start, Tick(1_000));
        assert_eq!(blocks[1].end, Tick(4_840));
    }

    #[test]
    fn blocks_are_empty_until_results_arrive() {
        let (p, assets) = setup();
        let jobs = LaneJobs::new();
        assert!(build_blocks(&p, &assets, Some(TrackId(1)), &jobs).is_empty());
    }
}
